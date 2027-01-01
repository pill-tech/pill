// A file between the Side Panel, Full screen and Compare is one move (Wave N9e). The surface is the same all along
// (sharedSurface.tsx keeps its mount), but its box, its bar and the page around it all change in one frame: that frame was
// the cut. Here the browser's own view transition carries it: the page as it was is held as a picture, the change is made,
// and each part goes from where it stood to where it stands.
//
//   the box     from the panel to the window, or back, over the screen beside it, which is seen until it is covered
//   the file    a picture is one picture all the way, growing or shrinking; a page's words keep their size, never scaled
//   the bar     its buttons are never stretched: the old ones go, the new ones come where they are
//   Compare     the revision before slides out from behind the one on screen
//
// The change waits for one frame, the one that takes the picture, and never for more: the file is live the moment it is in
// its new place, and a press meanwhile ends the move and is the file's (`morphPress.ts`). Where the browser has none, a phone
// (its Full screen slides), or less motion is asked, it is as it was before: `spatialTransition.ts`'s own.

import { flush } from "solid-js";
import { SHARED_BOX } from "../deliverables/sharedNames";
import { plays } from "../kit/pieces";
import { pressThrough } from "./morphPress";
import { reducedMotion } from "./spatialTransition";

export type FilePlace = "panel" | "fullpage" | "compare";

interface ViewTransition {
  finished: Promise<void>;
  ready: Promise<void>;
  updateCallbackDone: Promise<void>;
  skipTransition(): void;
}
type Starts = Document & { startViewTransition?: (change: () => void | Promise<void>) => ViewTransition };

/** How long the change is waited for once made: past it (a question asked about unsaved edits) nothing is shown moving. */
const LAND_MS = 260;
let now: ViewTransition | null = null;
/** The parts named for the move under way. */
const wore: HTMLElement[] = [];
const bare = (): void => {
  for (const el of wore.splice(0)) el.style.removeProperty("view-transition-name");
};
const wear = (dlv: HTMLElement): void => {
  bare();
  for (const [el, name] of parts(dlv)) {
    el.style.setProperty("view-transition-name", name);
    wore.push(el);
  }
};
/** Whether a file is being carried between two places now: nothing else shows the same move. */
export const morphing = (): boolean => now !== null;

const drawn = (el: Element | null | undefined): el is HTMLElement => !!el && el.getClientRects().length > 0;
/** On screen: never one kept out of sight between two hosts, nor a file drawn in a page. */
const live = (el: HTMLElement | null | undefined): el is HTMLElement => drawn(el) && !el.closest("[inert]") && !el.matches("[data-placement=inline]");
const surfaces = (root: ParentNode): HTMLElement | null => [...root.querySelectorAll<HTMLElement>("section.dlv")].find(live) ?? null;
/**
 * The surface that is moved, wherever it is now: `el` itself (an ask or a notice draws one for each file pinned, so the
 * first on the page is not always it), or the one drawn anew in its frame. None named: the one on screen.
 */
function following(el: HTMLElement | null | undefined): () => HTMLElement | null {
  const frame = el?.closest<HTMLElement>(`.akp-file, .${SHARED_BOX}`);
  return () => (el?.isConnected ? (live(el) ? el : null) : surfaces(frame?.isConnected ? frame : document));
}

/** What is carried, and by what name (polish.css draws each by it). */
function parts(dlv: HTMLElement): Array<[HTMLElement, string]> {
  const canvas = dlv.querySelector<HTMLElement>(".dlv-canvas[data-side=main]");
  const picture = canvas?.querySelector<HTMLElement>(".dla-stage:not([data-wait])");
  const named: Array<[HTMLElement | null | undefined, string]> = [
    [dlv, "dlv-file"],
    [dlv.querySelector<HTMLElement>(":scope > .dlv-bar"), "dlv-bar"],
    [dlv.querySelector<HTMLElement>(".dlv-side[data-side=before]"), "dlv-before"],
    [picture ?? canvas, picture ? "dlv-picture" : "dlv-page"],
  ];
  return named.filter((n): n is [HTMLElement, string] => drawn(n[0]));
}

/** Makes `change`, which moves the file from `from` to `to`, and shows it as one move where that can be shown. `el`: its surface. */
export function morph(from: FilePlace, to: FilePlace, change: () => void, el?: HTMLElement | null): void {
  const doc = document as Starts;
  const surface = following(el);
  const was = surface();
  const can = typeof doc.startViewTransition === "function" && plays("files") && !reducedMotion() && document.visibilityState === "visible" && !document.documentElement.matches("[data-u-at=phone]");
  if (!can || !was || from === to) return change();
  // One under way is over at once: this one starts from where the file truly is.
  const last = now;
  now = null;
  last?.skipTransition();
  const root = document.documentElement;
  wear(was);
  root.dataset.morph = `${from}-${to}`;
  let made = false;
  let vt: ViewTransition;
  const land = async () => {
    made = true;
    change();
    flush();
    // Drawn in its new place, or it never is (its leave guard asked first): looked for by a clock, as no frame is drawn
    // while the picture of the last one is up.
    const until = performance.now() + LAND_MS;
    for (;;) {
      // Another move has taken its place meanwhile: the names are that one's now.
      if (now !== vt) return;
      const at = surface();
      if (at?.dataset.placement === to) return wear(at);
      if (performance.now() > until) return vt.skipTransition();
      await new Promise((r) => setTimeout(r, 4));
    }
  };
  try {
    vt = doc.startViewTransition!(land);
  } catch {
    bare();
    delete root.dataset.morph;
    if (!made) change();
    return;
  }
  now = vt;
  const deaf = pressThrough(() => vt.skipTransition());
  const over = () => {
    deaf();
    if (now !== vt) return;
    now = null;
    bare();
    delete root.dataset.morph;
  };
  vt.ready.catch(() => {});
  vt.updateCallbackDone.catch(() => {});
  vt.finished.then(over, over);
}
