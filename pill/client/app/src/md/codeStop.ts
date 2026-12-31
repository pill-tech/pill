// A code block's `pre` as a tab stop: a fenced block's (`md/Words`) and a command's (`jobs/Play`). Plain DOM, no page
// needed to read it, so its unit test runs it with no browser (peer-consult-cards checks the same in a headless Chrome).

/**
 * A code block's `pre` is a tab stop while its lines scroll sideways inside the frame; wrapped, every line is read whole
 * and there is nothing to scroll, so it leaves the tab order (still a group named for its language), as a table that
 * fits does (`focusScroller`). Said again on every paint and on each press of Wrap. A command's block (`jobs/Play`)
 * says `wrapped` for a block that fits too (`commandStop`), so only one that scrolls is a stop.
 */
export function codeStop(pre: HTMLElement | null | undefined, wrapped: boolean): void {
  if (!pre) return;
  if (wrapped) pre.removeAttribute("tabindex");
  else if (pre.getAttribute("tabindex") !== "0") pre.setAttribute("tabindex", "0");
}

/** A command's `pre` (`jobs/Play`): a tab stop only while unwrapped and its lines run past the frame (a pixel's rounding aside). */
export function commandStop(pre: HTMLElement | null | undefined, wrapped: boolean): void {
  if (!pre) return;
  codeStop(pre, wrapped || !(pre.scrollWidth > pre.clientWidth + 1));
}

/** The code face (fonts.css) as `FontFaceSet.load` takes it: what a command's block (`jobs/Play`) is drawn in. */
export const CODE_FACE = '1em "JetBrains Mono"';

/**
 * As much of `document.fonts` as `afterFonts` reads: each part may be missing (an older engine, a test's stand-in).
 * Its members are the DOM's own (lib.dom's `FontFaceSet`), never a type of the app's: called from Play's `pre` ref, a
 * member of the app's own that nothing fills could hold anything, and test/ref-scope.test.mjs could not read it.
 */
export type Faces = Partial<Pick<FontFaceSet, "ready" | "load" | "addEventListener" | "removeEventListener">>;

/**
 * Runs `again` once the page's web fonts are in, while `el` is still in the page. JetBrains Mono comes with
 * `font-display: swap` (fonts.css): its glyphs' advance changes how wide the lines are with no change to the block's own
 * box, so no ResizeObserver on it fires, and on an overlay scrollbar (the Mac app, an iPad) nothing else says the lines
 * now scroll (#51214 m2). As `thread/Picker` reads its row again.
 *
 * `ready` alone is not enough on a cold load: a face is fetched only once text first uses it, so a block that comes
 * after the page's first faces are in finds `ready` long settled while its own face has yet to start (#51924 m1). So
 * `face` (`CODE_FACE`), when given, is asked for outright (`fonts.load`, which waits for it, or starts it), and every
 * face that loads later (`loadingdone`) reads it again too. `again` may so run more than once: it is a read.
 * WebKit was never seen to fire `loadingdone` (17.4, 18.2, 26.0): there `face` alone hears of one `ready` did not wait for.
 * `text`: the words drawn in it, where a sign of theirs may come from a file of its own (`unicode-range`); a space's
 * file alone is asked for without it.
 *
 * The returned call lets it go (the block left, or a new `pre` came): `again` never runs after it, and the listener
 * goes with it. A read that finds `el` gone from the page, once it has been seen in it, lets go by itself; one that
 * finds it not yet in (a ref runs before its element is placed) reads nothing and waits for the next. So an element
 * that may never be placed is never let go by itself: its caller must call the release, from an `onCleanup` in the
 * component's body (never from `onSettled`, which does not run for an owner disposed before it settles).
 *
 * No `document.fonts` (an older engine), a `ready` or `load` that fails, or a set with no events, is nothing.
 */
export function afterFonts(
  el: { readonly isConnected: boolean },
  again: () => void,
  fonts: Faces | null | undefined = typeof document === "undefined" ? undefined : document.fonts,
  face?: string,
  text?: string,
): () => void {
  let gone = false;
  let seen = false;
  const release = () => {
    if (gone) return;
    gone = true;
    fonts?.removeEventListener?.("loadingdone", read);
  };
  function read() {
    if (gone) return;
    if (!el.isConnected) {
      if (seen) release();
      return;
    }
    seen = true;
    again();
  }
  const quiet = () => {};
  void fonts?.ready?.then(read, quiet);
  if (face && typeof fonts?.load === "function") {
    try {
      void fonts.load(face, text).then(read, quiet);
    } catch {
      // A face it cannot parse: `ready` and `loadingdone` still read it.
    }
  }
  fonts?.addEventListener?.("loadingdone", read);
  return release;
}
