// A foot list with more past its end says so (`data-fade`), and a phone fades its last 24px out there
// (thread-unified.css): never a row cut through its words, and its last row whole at the end of the scroll.

import { watchStripBoxes } from "../kit/stripBoxes";

/** Keeps `list`'s mark in step with its scroll, its own size and its rows'. Returns its stop. */
export function fadeEnd(list: HTMLElement): () => void {
  const read = () => {
    const more = list.scrollHeight - list.clientHeight - list.scrollTop > 1;
    if (more !== list.hasAttribute("data-fade")) list.toggleAttribute("data-fade", more);
  };
  const unwatch = watchStripBoxes(list, read);
  list.addEventListener("scroll", read, { passive: true });
  read();
  return () => {
    unwatch();
    list.removeEventListener("scroll", read);
  };
}
