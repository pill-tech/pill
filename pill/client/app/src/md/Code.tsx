// Code and changes as pill.dev draws them (round 40): Pierre's @pierre/diffs,
// a file opened to read (16a's @part code) and a before and after (16a's
// @part diff, stacked, bars on changed lines and the changed words marked in
// them), highlighted by @pierre/highlights in the Ink or Paper theme. The
// library is loaded the first time one is drawn; until then the text shows
// plain. A code file's long lines scroll sideways under a sticky gutter, unless the member has
// long lines wrap (Settings, Appearance); writing (and a change) wraps.

import { Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import { render } from "@solidjs/web";
import type { JSX } from "@solidjs/web";
import { codeOptions, diffs, noShadowRing, themeType } from "./pierre";
import { withFileHeaders } from "./patch";
import { paletteKey } from "../appearance/active";
import { prefsInForce } from "../appearance/store";

type Drawn = { cleanUp(): void };

/**
 * Draws into a host with the library once it is here; `draw` again when what it shows changes, and made afresh when
 * `kind` (an option fixed at making, such as how long lines show) changes.
 */
function useDrawn<T extends Drawn>(
  make: (d: NonNullable<ReturnType<typeof diffs.get>>, posted: () => void) => T,
  draw: (v: T, host: HTMLElement) => void,
  deps: () => unknown,
  kind: () => string = () => "",
) {
  let host: HTMLDivElement | undefined;
  let view: T | undefined;
  let made = "";
  // Whether the view has put its lines on screen. The library's first render can come back empty while its
  // highlighter is still loading (it draws again once it is here): until it has drawn, the plain text stays.
  const [drawn, setDrawn] = createSignal(false, { ownedWrite: true });
  // Set every time, never read first: a view made again calls this from inside the same effect pass that set `false`,
  // where a read is still served the settled `true` (Solid 2.0 reads a set back only once it settles), so a guard
  // would skip it and leave the plain text drawn under the lines.
  const posted = () => setDrawn(true);
  diffs.load();
  onSettled(() => () => {
    view?.cleanUp();
    view = undefined;
  });
  createEffect(
    () => [diffs.get(), deps(), kind()] as const,
    ([d]) => {
      if (!d || !host) return;
      if (view && made !== kind()) {
        view.cleanUp();
        view = undefined;
        setDrawn(false);
      }
      made = kind();
      view ??= make(d, posted);
      draw(view, host);
    },
  );
  return { ref: (el: HTMLDivElement) => (host = el), drawn };
}

/** Files read as writing (notes, plans, logs, documents, and names with no type): their lines wrap. Tabular data
 * (csv, tsv) is code here: its rows keep their columns and scroll. */
const WRITING = new Set(["md", "markdown", "txt", "log", "rst", "adoc", "org", "tex"]);

/** How a file's long lines show: writing wraps to be read whole; code keeps each line whole and scrolls sideways. */
export function overflowFor(name: string): "wrap" | "scroll" {
  const base = name.slice(Math.max(name.lastIndexOf("/"), name.lastIndexOf("\\")) + 1);
  const dot = base.lastIndexOf(".");
  const ext = dot > 0 ? base.slice(dot + 1).toLowerCase() : "";
  return !ext || WRITING.has(ext) ? "wrap" : "scroll";
}

/** A reachable scroller's focus inside diffs' shadow root: never a ring (noShadowRing, in every view, wrapped or not),
 * only its scrollbar's thumb in the words' colour. */
let thumbSheet: CSSStyleSheet | undefined;
const THUMB = "[data-code][tabindex]:focus-visible::-webkit-scrollbar-thumb{background-color:color-mix(in srgb,var(--text) 35%,transparent)}";

/** Gives each scroller in `root` its tab stop and name (`on`), or takes them off; returns the first that now has them. */
function mark(root: ShadowRoot, name: string, on: boolean): HTMLElement | null {
  let marked: HTMLElement | null = null;
  for (const el of root.querySelectorAll<HTMLElement>("pre > [data-code]")) {
    if (on) {
      if (el.getAttribute("tabindex") !== "0") el.setAttribute("tabindex", "0");
      if (el.getAttribute("role") !== "group") el.setAttribute("role", "group");
      if (el.getAttribute("aria-label") !== name) el.setAttribute("aria-label", name);
      marked ??= el;
    } else {
      el.removeAttribute("tabindex");
      el.removeAttribute("role");
      el.removeAttribute("aria-label");
    }
  }
  return marked;
}

/**
 * Keyboard reach for a code view whose long lines scroll sideways (`on`), as diffs' `onPostRender`: diffs draws its
 * `[data-code]` scroller in a shadow root with no tab stop, so a line past the edge could not be read without a
 * pointer. After every render (the first, the highlighted one that follows, a note added) each gets a tab stop, `name`
 * and its scrollbar hint (never a ring); a view that wraps gets none. `marked` hears the scroller that holds the stop now, or null.
 */
export function reachScroller(name: () => string, on: () => boolean, marked?: (scroller: HTMLElement | null) => void) {
  return (node: HTMLElement, _view: unknown, phase: "mount" | "update" | "unmount"): void => {
    const root = node.shadowRoot;
    if (phase === "unmount" || !root) return;
    // No ring in any view, a wrapped one too (its gutter's buttons take the focus); the thumb's hint only where it scrolls.
    noShadowRing(node);
    if (on()) {
      thumbSheet ??= (() => {
        const s = new CSSStyleSheet();
        s.replaceSync(THUMB);
        return s;
      })();
      if (!root.adoptedStyleSheets.includes(thumbSheet)) root.adoptedStyleSheets = [...root.adoptedStyleSheets, thumbSheet];
    }
    // Marked first, then heard: `marked?.(mark(…))` would skip the marking itself when no one listens.
    const scroller = mark(root, name(), on());
    marked?.(scroller);
  };
}

/** A file's text, to read: its line numbers and highlighting (by its name's type). Code scrolls sideways, or wraps where
 * the member chose it (over `overflow` too); writing wraps. */
export function Code(props: { name: string; text: string; label?: string; overflow?: "wrap" | "scroll" }): JSX.Element {
  const wraps = createMemo(() => prefsInForce().code_wrap === true);
  const overflow = () => (wraps() ? "wrap" : (props.overflow ?? overflowFor(props.name)));
  const name = () => props.label ?? props.name;
  // Whether code's own scroller holds the stop. Until diffs has marked one (the library, then the highlighter, load
  // the first time), and always for writing, the host is the stop and carries the name.
  const [inner, setInner] = createSignal(false);
  let box: HTMLDivElement | undefined;
  // The stop moves from the host to the scroller: a keyboard on the host goes with it, rather than falling to the page.
  const handOff = (scroller: HTMLElement | null) => {
    if (scroller && !inner() && box && document.activeElement === box) scroller.focus({ preventScroll: true });
    setInner(!!scroller);
  };
  const reach = reachScroller(name, () => overflow() === "scroll", handOff);
  const { ref, drawn } = useDrawn(
    (d, posted) => {
      setInner(false);
      return new d.File({
        ...codeOptions(),
        themeType: themeType(),
        disableFileHeader: true,
        overflow: overflow(),
        onPostRender: (node, view, phase) => {
          reach(node, view, phase);
          if (phase !== "unmount") posted();
        },
      });
    },
    (f, host) => f.render({ file: { name: props.name, contents: props.text }, containerWrapper: host }),
    () => [props.name, props.text, props.label],
    () => `${overflow()} ${paletteKey()}`,
  );
  return (
    <div
      class="pz-d pz-c"
      data-scroll-x={overflow() === "scroll" ? "" : undefined}
      ref={(el: HTMLDivElement) => ref((box = el))}
      tabindex={inner() ? undefined : "0"}
      role={inner() ? undefined : "group"}
      aria-label={inner() ? undefined : name()}
    >
      <Show when={!diffs.get() || !drawn()}>
        <pre class="out fvt">{props.text}</pre>
      </Show>
    </div>
  );
}

/** Words that end without a line end: a diff would say so on each side. */
const line = (t: string) => (!t || t.endsWith("\n") ? t : `${t}\n`);

/** A before and after, stacked (or `split`, side by side): what was taken out, what was put in, the changed words
 * marked. Lines wrap, so a change asked for approval is read whole, its marked words included. With a one-file
 * `patch`, its hunks are drawn as it has them, each line by the file's own number; `before` and `after` are what shows
 * when it cannot be (several files in it). */
export function Diff(props: { name: string; before: string; after: string; patch?: string; label?: string; class?: string; diffStyle?: "unified" | "split" }): JSX.Element {
  const style = () => props.diffStyle ?? "unified";
  const { ref, drawn } = useDrawn(
    (d, posted) =>
      new d.FileDiff({
        ...codeOptions(),
        themeType: themeType(),
        disableFileHeader: true,
        overflow: "wrap",
        diffStyle: style(),
        diffIndicators: "bars",
        lineDiffType: "word-alt",
        hunkSeparators: "line-info",
        onPostRender: (node, _view, phase) => {
          if (phase === "unmount") return;
          noShadowRing(node);
          posted();
        },
      }),
    (f, host) => {
      if (props.patch) {
        let fileDiff: ReturnType<NonNullable<ReturnType<typeof diffs.get>>["getSingularPatch"]> | null = null;
        try {
          fileDiff = diffs.get()!.getSingularPatch(withFileHeaders(props.patch, props.name));
        } catch {
          fileDiff = null;
        }
        if (fileDiff) return void f.render({ fileDiff, containerWrapper: host });
      }
      f.render({ oldFile: { name: props.name, contents: line(props.before) }, newFile: { name: props.name, contents: line(props.after) }, containerWrapper: host });
    },
    () => [props.name, props.before, props.after, props.patch],
    () => `${style()} ${paletteKey()}`,
  );
  return (
    <div class={`pz-d${props.class ? ` ${props.class}` : ""}`} ref={ref} role="group" aria-label={props.label ?? props.name}>
      <Show when={!diffs.get() || !drawn()}>
        <pre class="out">{props.after}</pre>
      </Show>
    </div>
  );
}

// For the tests only: a file's code, or a change, drawn in `el`; `live`, a file's code whose name and text change
// once it is drawn (a writing name and a code name are drawn by different views).
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillCode?: unknown }).__pillCode = {
    code: (el: HTMLElement, name: string, text: string) => render(() => <Code name={name} text={text} />, el),
    live: (el: HTMLElement, name: string, text: string) => {
      let set: ((f: { name: string; text: string }) => void) | null = null;
      const stop = render(() => {
        const [f, setF] = createSignal({ name, text }, { ownedWrite: true });
        set = setF;
        return <Code name={f().name} text={f().text} />;
      }, el);
      return { set: (next: string, words = text) => set?.({ name: next, text: words }), stop };
    },
    diff: (el: HTMLElement, name: string, before: string, after: string) => render(() => <Diff name={name} before={before} after={after} />, el),
    // A change whose layout turns (Unified and Split are made as different views), as an ask's review diff does.
    diffLive: (el: HTMLElement, name: string, before: string, after: string) => {
      let set: ((s: "unified" | "split") => void) | null = null;
      const stop = render(() => {
        const [style, setStyle] = createSignal<"unified" | "split">("unified", { ownedWrite: true });
        set = setStyle;
        return <Diff name={name} before={before} after={after} diffStyle={style()} />;
      }, el);
      return { style: (s: "unified" | "split") => set?.(s), stop };
    },
  };
}
