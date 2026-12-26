// An adapter's tool row, drawn where the surface keeps tools: the top bar's center slot (or a phone's bottom bar).
// Outside a surface it stays in the adapter's own body. Nothing is drawn on the server (a portal has no page there).
//
// And the parts every tool row is made of, wherever it is drawn (the bar's slots, an editor's own row, the inspector):
// a tool as an icon (`IconTool`), tools that belong together (`ToolGroup`), and the rule between two groups
// (`ToolSep`). An icon tool is always named: its `label` is its accessible name and its tip, so the row reads as
// glyphs and still says every tool to a pointer that rests on it and to a screen reader. A tool keeps a word instead
// only where no glyph says it (a paragraph's style, a number format, a decision).

import { Show } from "solid-js";
import { Portal, isServer, type JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { useDeliverableHost } from "./hostContext";
import { stripEnds, watchStripBoxes } from "../kit/stripBoxes";

/** A class list from its parts, the empty ones left out. */
const cx = (...parts: Array<string | false | null | undefined>): string => parts.filter(Boolean).join(" ");

/**
 * `kept`: a tool the file keeps in the bar at any width (a PDF's Edit), while the rest of its tools take the row under
 * a narrow bar: a row is never drawn for one icon. It stands at its toolbar's anchored end, the one the tools that
 * come and go beside it never move, a rule between it and them: last in the top bar, whose slot ends against the bar's
 * own actions; first where the tools fill their bar from its start (`host.keptFirst`: a phone's bottom bar). Pressed,
 * it is still under the pointer to be pressed again. One tool, two at most: beside a file's name the bar has no room
 * for more.
 */
export function ChromeTools(props: { label: string; kept?: JSX.Element; children: JSX.Element }) {
  const host = useDeliverableHost();
  if (isServer || host?.noTools) return null;
  const keeps = "kept" in props;
  /** The bar, while the rest of the tools stand elsewhere (the row under 880px of surface): the kept tool's own place. */
  const apart = () => {
    const bar = keeps ? (host?.toolsMount(true) ?? null) : null;
    return bar && bar !== host?.toolsMount() ? bar : null;
  };
  const first = () => !!host?.keptFirst?.();
  const kept = () => <span class="dlv-tools-kept">{props.kept}</span>;
  const row = () => (
    <div class="dlv-tools" role="toolbar" aria-label={props.label}>
      <Show when={keeps && !apart() && first()}>{kept()}</Show>
      {props.children}
      <Show when={keeps && !apart() && !first()}>{kept()}</Show>
    </div>
  );
  return (
    <>
      <Show when={host?.toolsMount()} keyed fallback={row()}>
        {(el) => <Portal mount={el}>{row()}</Portal>}
      </Show>
      {/* Alone in the bar it takes no name of its own: the slot it stands in is the surface's Tools. */}
      <Show when={apart()} keyed>
        {(el) => (
          <Portal mount={el}>
            <div class="dlv-tools">{kept()}</div>
          </Portal>
        )}
      </Show>
    </>
  );
}

export interface IconToolProps {
  /** The sprite's symbol (`design/sprite.svg`). */
  icon: string;
  /** Its name: what a screen reader says and what its tip shows. */
  label: string;
  /** A two-way tool (Bold, Speaker notes): pressed or not. Left out, a plain button. */
  pressed?: boolean;
  /** A tool that shows and hides something of its own (an outline): open or not, drawn as pressed is. */
  expanded?: boolean;
  disabled?: boolean;
  /** The one tool that matters now (Save, with edits to save): the surface's primary fill. */
  primary?: boolean;
  busy?: boolean;
  /** The keys that press it, as `aria-keyshortcuts` says them (`Meta+S Control+S`). */
  keys?: string;
  class?: string;
  onClick?: (e: MouseEvent) => void;
  ref?: (el: HTMLButtonElement) => void;
  /** What stands beside the glyph (a count). */
  children?: JSX.Element;
}

/** A tool drawn as its icon, named by `label`. */
export function IconTool(props: IconToolProps): JSX.Element {
  return (
    <button
      type="button"
      class={cx("dlv-tool", "is-icon", props.primary && "is-primary", props.class)}
      aria-label={props.label}
      title={props.label}
      aria-pressed={props.pressed === undefined ? undefined : props.pressed ? "true" : "false"}
      aria-expanded={props.expanded === undefined ? undefined : props.expanded ? "true" : "false"}
      aria-busy={props.busy ? "true" : undefined}
      aria-keyshortcuts={props.keys}
      disabled={props.disabled}
      ref={(el) => props.ref?.(el)}
      onClick={(e) => props.onClick?.(e)}
    >
      <Ic i={props.icon} />
      {props.children}
    </button>
  );
}

/** Tools that belong together (a text's formats, a slide's order), named for a screen reader. */
export function ToolGroup(props: { label: string; class?: string; children: JSX.Element }): JSX.Element {
  return (
    <div class={cx("dlv-tool-group", props.class)} role="group" aria-label={props.label}>
      {props.children}
    </div>
  );
}

/** The rule between two groups of tools. */
export function ToolSep(props: { class?: string }): JSX.Element {
  return <span class={cx("dlv-tool-sep", props.class)} aria-hidden="true" />;
}

/**
 * Marks which ends of a sideways strip have more past them (`data-more`: its far end; `data-scrolled`: its near one),
 * for the edge fades its stylesheet draws, in either direction of writing: on its scroll, its own size changing (a
 * turned tablet, a resized panel), its tools coming and going, and a tool changing width in place with no node added
 * or taken (a font's name under the caret, a late web font's reflow, a padding or border changing): each tool's own
 * border box is watched as well as the strip's, and a tool's words changing are heard too (`watchStripBoxes`). A child
 * drawn as `display: contents` has no box: its own children are watched in its place, read again as children come and
 * go (`childList`), not as a class or a container query turns `display: contents` on or off in place. Docs' strip has
 * one child, the block its tools stand in (`.dlv-strip-run`): that block's box is what is watched there, never each
 * tool's. It is as wide as all of them, and never narrower than the strip (`min-width: 100%`), so it changes size
 * whenever a tool's width changes what the strip has to scroll. Only marks are set, never a size, so a watch never
 * wakes itself. Returns what takes every listener and watch off again.
 */
export function watchScrollEnds(row: HTMLElement): () => void {
  const update = () => {
    const { near, far } = stripEnds(row);
    row.toggleAttribute("data-more", far);
    row.toggleAttribute("data-scrolled", near);
  };
  update();
  row.addEventListener("scroll", update, { passive: true });
  const unwatch = watchStripBoxes(row, update);
  return () => {
    row.removeEventListener("scroll", update);
    unwatch();
  };
}

/**
 * Where an editor's one strip of tools stands: in its own head, or (`foot`: a phone) in the surface's bottom bar, as a
 * native editor's formatting bar does over the keys, above the Steer bar and clear of the home bar. Nothing is drawn
 * at the foot until the bar is there.
 */
export function StripHome(props: { foot: boolean; children: JSX.Element }): JSX.Element {
  const host = useDeliverableHost();
  return (
    <Show when={props.foot && !!host} fallback={props.children}>
      <Show when={host?.toolsMount() ?? null} keyed>
        {(el) => <Portal mount={el}>{props.children}</Portal>}
      </Show>
    </Show>
  );
}
