// Which of the thread's children is the last, said in an attribute. A sheet could ask the page itself, and did
// (`:nth-last-child(1 of :not(.sr))`). What WebKit then has to look at again as anything is added or taken away there is
// every turn drawn, and all in them; the long list draws and lets go of turns as the reader scrolls, so that was some
// milliseconds a turn in the middle of a fling (measured: waves/active #55513). Asked of an attribute, only what it changes
// is looked at, when it changes.
//
// Rows are laid out by it (message-actions.css), so it moves in the update that draws the turns, before that update reads
// how the page is laid out: `mark` is the first thing done there (Thread.tsx, virtual.ts `onDrawn`). Told only once that
// update is over, a message just sent would be measured with the last reply's row still pulled up over it, and a reply
// just ended with its row out of the flow, the thread shorter for that moment and the screen of a reader near its end
// pulled up. `watch` marks what comes and goes at the thread's end by itself (a card, a file), once it has, before the frame.

/** The mark on the last child of `list()` but a screen reader's line (`.sr`): `data-last`, on one child at a time. */
export function lastMark(list: () => HTMLElement | undefined): { mark: () => void; watch: () => (() => void) | undefined } {
  let last: Element | null = null;
  const mark = () => {
    const el = list();
    if (!el) return;
    let n = el.lastElementChild;
    while (n?.classList.contains("sr")) n = n.previousElementSibling;
    if (n === last) return;
    last?.removeAttribute("data-last");
    n?.setAttribute("data-last", "");
    last = n;
  };
  const watch = () => {
    const el = list();
    if (!el) return;
    mark();
    if (typeof MutationObserver !== "function") return;
    const seen = new MutationObserver(mark);
    seen.observe(el, { childList: true });
    return () => seen.disconnect();
  };
  return { mark, watch };
}
