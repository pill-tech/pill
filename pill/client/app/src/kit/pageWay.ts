// Which way the page reads, and word of it turning: by its own `dir` or its body's.

/** Right to left: the page's or its body's direction. */
export const isRtl = (): boolean => typeof document !== "undefined" && (document.documentElement.dir === "rtl" || document.body?.dir === "rtl");

/** Tells `f` each time the page turns the other way, for a module that keeps what it drew one way. */
export function onPageTurn(f: () => void): void {
  if (typeof document === "undefined" || typeof MutationObserver !== "function") return;
  let was = isRtl();
  const watch = new MutationObserver(() => {
    if (was === isRtl()) return;
    was = !was;
    f();
  });
  for (const el of [document.documentElement, document.body]) if (el) watch.observe(el, { attributeFilter: ["dir"] });
}
