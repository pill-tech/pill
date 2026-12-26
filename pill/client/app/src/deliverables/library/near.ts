// Which tiles are near the screen, now: true as one comes within about two rows of it and false again as it leaves, so
// what a tile draws is there before it is seen and gone soon after. One observer for every tile of the page.

import { createEffect, createSignal, onCleanup } from "solid-js";

/** How far past the screen a tile still counts as near. */
const MARGIN = "480px";

let io: IntersectionObserver | null = null;
const heard = new Map<Element, (near: boolean) => void>();

function watch(el: Element, on: (near: boolean) => void): () => void {
  io ??= new IntersectionObserver(
    (entries) => {
      for (const e of entries) heard.get(e.target)?.(e.isIntersecting);
    },
    // `scrollMargin` grows the page's own scroller the same way; a browser without it counts from the screen's edge.
    { rootMargin: MARGIN, scrollMargin: MARGIN } as IntersectionObserverInit,
  );
  heard.set(el, on);
  io.observe(el);
  return () => {
    heard.delete(el);
    io?.unobserve(el);
    if (!heard.size) (io?.disconnect(), (io = null));
  };
}

/** Whether `target` is near the screen. Always, where nothing can say (a test with no page). */
export function useNear(target: () => Element | null): () => boolean {
  const can = typeof IntersectionObserver === "function";
  const [near, setNear] = createSignal(!can, { ownedWrite: true });
  let stop: (() => void) | undefined;
  onCleanup(() => stop?.());
  createEffect(target, (el) => {
    stop?.();
    stop = el && can ? watch(el, (n) => void setNear(n)) : undefined;
  });
  return near;
}
