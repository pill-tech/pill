// Which of the thread's children is the last, said in an attribute. A sheet could ask the page itself, and did
// (`:nth-last-child(1 of :not(.sr))`). What WebKit then has to look at again as anything is added or taken away there is
// every turn drawn, and all in them; the long list draws and lets go of turns as the reader scrolls, so that was some
// milliseconds a turn in the middle of a fling (measured: waves/active #55513). Asked of an attribute, only what it changes
// is looked at, when it changes.
//
// Told a moment after the change that drew it: only for what never leaves the thread shorter meanwhile. Where a pointer
// hovers, a row laid out of the flow by it would, so message-actions.css still asks the page there.

/** Marks the last child of `list` but a screen reader's line (`.sr`) `data-last` from now on; returns what stops it. */
export function markLast(list: HTMLElement): () => void {
  let last: Element | null = null;
  const mark = () => {
    let n = list.lastElementChild;
    while (n?.classList.contains("sr")) n = n.previousElementSibling;
    if (n === last) return;
    last?.removeAttribute("data-last");
    n?.setAttribute("data-last", "");
    last = n;
  };
  mark();
  if (typeof MutationObserver !== "function") return () => {};
  // Told once the change that drew it is done, and before the frame.
  const seen = new MutationObserver(mark);
  seen.observe(list, { childList: true });
  return () => seen.disconnect();
}
