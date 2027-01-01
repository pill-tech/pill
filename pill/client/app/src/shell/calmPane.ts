/**
 * A new discussion's pane while it is one composition (`design/new-start.css`), for what stands in it. Its title is in the
 * pane's middle, or at the foot of a short window, and is no header to go by: the sync's words, the offline bar and the live
 * sessions' pill stand at the pane's own top, so where the pane is says whether they are on screen.
 */
export const calmPane = (el: Element): HTMLElement | null => el.closest<HTMLElement>(".th.fresh[data-calm]");
