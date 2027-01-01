// A gesture's own `touchmove` listener, one that may refuse the browser's scroll (`passive: false`). While a page has one,
// the first moves of every scroll under it wait for this thread to say whether they are refused: with the thread busy, a
// scroll in Chromium began in 0.59 s with one on the document and 0.15 s with none. So it is there only while its gesture
// may want it, where the engine lets one added as the finger comes down refuse that same finger's moves.
//
// Chromium does while the page keeps up: every move of the touch, from the first. With the page busy for 20 ms or more as
// the finger lands, the browser may let the first moves go before it knows of the listener, and those are past refusing.
// So this is for a gesture that goes on without refusing them: the swipe back follows its finger all the same, and at worst
// a steep one scrolls the page under it. A pull (`kit/pullAway.ts`) begins only on a move it can refuse: it listens always.
//
// WebKit takes the first moves after it as already allowed (https://bugs.webkit.org/show_bug.cgi?id=185656), so on iOS a
// swipe could begin to scroll the page under it; Gecko has not been tried. There, as ever, it is listened for from the start.

/** Whether a `touchmove` listener added in a finger's `touchstart` can refuse its moves, the page not being busy. */
export const refusesLate = (ua: string | undefined): boolean => /Chrom(e|ium)\//.test(ua ?? "");

export interface TouchMoves {
  /** The gesture may begin, or is over: listened for, or not. Said twice, it is once. */
  want(on: boolean): void;
  /** No more of it, wanted or not. */
  stop(): void;
}

/** `late`: listened for only while wanted; else from now until it is stopped. */
export function touchMoves(target: EventTarget, move: (e: TouchEvent) => void, { late, capture = false }: { late: boolean; capture?: boolean }): TouchMoves {
  const fn = move as EventListener;
  let on = false;
  const set = (next: boolean) => {
    if (next === on) return;
    on = next;
    if (next) target.addEventListener("touchmove", fn, { capture, passive: false });
    else target.removeEventListener("touchmove", fn, { capture });
  };
  if (!late) set(true);
  return { want: (next) => void (late && set(next)), stop: () => set(false) };
}

/**
 * Whether an agent's page may refuse a finger's moves: the kit's kanban does once a card is held (`sidebar-pages/ui.ts`),
 * or a script of its own. Neither can without the word.
 */
export const refusesMoves = (html: string): boolean => /kanban|touchmove/i.test(html);

/**
 * Keeps a finger's moves refusable in a sandboxed frame of `html`, until it is stopped; nothing for a page that refuses none.
 * It refuses nothing itself: under a layer as large as the window, even one that takes no press (the toasts' host was one,
 * `kit/Toast.tsx`), and where the frame runs in the app's process (Android's web view), Chromium lets a finger's moves go
 * past every listener in it, one on its own document too: what the finger drags there is dropped as the page scrolls under
 * it. One on the app's document has them wait for the frame's again. Only while such a frame is there.
 */
export const frameMoves = (doc: EventTarget, html: string): TouchMoves | undefined => (refusesMoves(html) ? touchMoves(doc, () => {}, { late: false }) : undefined);
