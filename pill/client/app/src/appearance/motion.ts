// Whether the page moves (wiki design/appearance-and-theming/ui-and-palettes/type-and-scale, section 7). The member's
// choice on this device wins over the device's own setting, both ways: Full moves on a device that asks for less, Reduced
// is still on one that does not. System follows the device. The choice stands on the root (`html[data-u-motion]`), where
// the stylesheets read it (`tools/postcss-appearance.mjs`), the boot guard puts it before the first paint, and this reads
// it back: one answer for script and style. Every script asks `lessMotion()`; none asks `matchMedia` itself.

/** The page as far as this reads it: a test hands one of its own. */
export type MotionView = { matchMedia?: ((query: string) => { matches: boolean }) | undefined; document?: { documentElement?: { dataset?: DOMStringMap } | null } | null } | null | undefined;

const here = (): MotionView => ({ matchMedia: typeof matchMedia === "function" ? (q) => matchMedia(q) : undefined, document: typeof document === "undefined" ? null : document });

/** The device's own answer, whatever the member chose. */
function deviceAsksLess(view: MotionView): boolean {
  try {
    return !!view?.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
  } catch {
    return false;
  }
}

/** Whether things change in place: the member chose Reduced, or left it to a device that asks for less. */
export function lessMotion(view: MotionView = here()): boolean {
  const choice = view?.document?.documentElement?.dataset?.uMotion;
  if (choice === "reduced") return true;
  if (choice === "full") return false;
  return deviceAsksLess(view);
}

const heard = new Set<(less: boolean) => void>();
let last: boolean | null = null;
let query: MediaQueryList | null = null;

/** Asked again: told to those who listen, where the answer is another one. `apply.ts` calls it as the choice changes. */
export function motionChanged(): void {
  const now = lessMotion();
  if (now === last) return;
  last = now;
  for (const f of [...heard]) f(now);
}

/** Tells `f` whenever the answer changes: the member's choice, here or in another window, or the device's. Returns the way out. */
export function onMotion(f: (less: boolean) => void): () => void {
  if (!heard.size) {
    last = lessMotion();
    query = typeof matchMedia === "function" ? matchMedia("(prefers-reduced-motion: reduce)") : null;
    query?.addEventListener?.("change", motionChanged);
  }
  heard.add(f);
  return () => {
    if (!heard.delete(f) || heard.size) return;
    query?.removeEventListener?.("change", motionChanged);
    query = null;
  };
}
