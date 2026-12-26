// The trail (wiki ux/structured-breadcrumbs, "visual spec"): the screens above the one shown, root first, each a real link.
// It holds ancestors only: the screen's own title is the next element, as it always was. An empty trail draws nothing at
// all, so a header with none is exactly the header it is today.
//
// A plain press climbs (`shell/breadcrumbs.ts` `climb`); one with a key held is the browser's (a new tab) or a pop-out's.
// What does not fit folds into `…`, whose menu always lists every screen above, so its rows never change with the width.
// The room is read from the header's width in steps, by one ResizeObserver a header, never from the words.
//
// Imported from here, never through `kit/index.ts`: it reads the app's structure (names, rows, pop-outs), which no other
// kit part needs.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { hashOf } from "../route";
import { climb, crumbsShown, isRootCrumb, roomOf, type Crumb, type Room } from "../shell/breadcrumbs";
import { askPopoutTarget, deliverablePopoutTarget, takePopoutClick, threadPopoutTarget, type PopoutTarget } from "../shell/popout";
import { useRow } from "../sync";
import { Ic, ProjectIcon, str } from "../ui";
import { phone } from "./frame";
import { Menu } from "./Menu";
import "./crumbs.css";

export interface CrumbsProps {
  /** The screens above, root first (`useTrail` `drawn`). None: nothing is drawn. */
  trail: readonly Crumb[];
  /** On the title's row, or a row over it. */
  shape?: "inline" | "stacked";
  /** The trail's name for a screen reader: "Breadcrumb", "Path" in Files, "Breadcrumb, second pane" in a split. */
  label?: string;
  /** The room there is, where the header knows better than its width (a file's bar). Left out: by the header's width. */
  room?: Room;
  /** Files' path bar: the folder shown is the last of the path, with no title after it. */
  leaf?: string;
  /** What a press does in place of `climb`: a file open in place runs its close steps first (`leaveInPlace`). */
  onGo?: (to: Crumb) => void;
}

/** What a crumb opens in a window of its own, for the press that asks for one. */
function popoutOf(c: Crumb): PopoutTarget | null {
  const s = c.to?.screen;
  const title = c.pending ? null : c.label;
  if (s?.kind === "thread" && !s.run && !s.lineage) return threadPopoutTarget(s.id, c.to!.project, title);
  if (s?.kind === "needs" && s.ask) return askPopoutTarget(s.ask, c.to!.project, title);
  if (s?.kind === "deliverable" && !s.page) return deliverablePopoutTarget(s.id, c.to!.project, title);
  return null;
}

/** A crumb's icon: a project's own, else the sprite's. */
function CrumbMark(props: { crumb: Crumb }): JSX.Element {
  const icon = () => props.crumb.icon;
  const project = useRow("project", () => {
    const i = icon();
    return i.kind === "project" ? i.id : null;
  });
  const drawn = () => {
    const i = icon();
    return i.kind === "sprite" ? i.i : null;
  };
  return (
    <Show when={drawn()} fallback={<ProjectIcon name={str(project()?.name) || props.crumb.label} icon={project()?.icon} class="u-cr-i" />}>
      {(i) => <Ic i={i()} class="u-ic u-cr-i" />}
    </Show>
  );
}

const Chevron = (): JSX.Element => <Ic i="i-chev" class="u-ic u-cr-c" />;

export function Crumbs(props: CrumbsProps): JSX.Element {
  const [nav, setNav] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const [measured, setMeasured] = createSignal<Room>("wide", { ownedWrite: true });
  const shape = () => props.shape ?? "inline";
  const room = (): Room => props.room ?? (phone() ? "tight" : measured());
  const drawn = createMemo(() => crumbsShown(props.trail, room()));
  const any = createMemo(() => props.trail.length > 0 || !!props.leaf);

  // The header it stands in says its shape for the sheets (`data-trail`), only while a trail is drawn, and its width in
  // steps: written when the step changes, so a drag of the sidebar's edge between two steps draws nothing again.
  createEffect(
    // The last one drawn stays in `nav` once the trail is gone: none then.
    () => [any() ? nav() : null, shape()] as const,
    ([el, as]) => {
      const header = el?.closest<HTMLElement>("header, [data-trail-host]") ?? el?.parentElement;
      if (!header) return undefined;
      header.setAttribute("data-trail", as);
      // Its first word comes before the frame is painted, after layout: nothing is measured in this step.
      const ro =
        typeof ResizeObserver === "undefined"
          ? null
          : new ResizeObserver((all) => {
              const e = all[all.length - 1]!;
              const width = e.borderBoxSize?.[0]?.inlineSize ?? e.contentRect.width;
              if (width > 0) setMeasured(roomOf(width));
            });
      ro?.observe(header);
      return () => {
        ro?.disconnect();
        header.removeAttribute("data-trail");
      };
    },
  );

  const go = (c: Crumb) => (props.onGo ? props.onGo(c) : climb(c));
  const press = (e: MouseEvent, c: Crumb) => {
    const own = popoutOf(c);
    if (own && takePopoutClick(e, () => own)) return;
    // With a key held a link is the browser's: a new tab, a new window.
    if (c.to && (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey)) return;
    // Taken here, ahead of the app's own link handler, which would open it as a jump (`route.ts` `linkMove`).
    e.preventDefault();
    go(c);
  };
  const inside = (c: () => Crumb, first: boolean) => (
    <>
      <span class="u-cr-g">
        <Show when={first && isRootCrumb(c())}>
          <CrumbMark crumb={c()} />
        </Show>
        <span class="u-cr-l">
          <bdi>{c().label}</bdi>
        </span>
      </span>
      <Chevron />
    </>
  );
  /** `at`: where it stands in the row: the first alone may carry its icon; the parent is cut last. */
  const item = (c: () => Crumb, at: { first: boolean; parent: () => boolean }) => (
    <li class="u-cr-it" data-parent={at.parent() ? "" : undefined} data-short={c().label.length < 6 ? "" : undefined}>
      <Show
        when={c().to}
        fallback={
          <button type="button" class="u-cr-a" title={c().label} onClick={(e) => press(e, c())}>
            {inside(c, at.first)}
          </button>
        }
      >
        {(to) => (
          <a class="u-cr-a" href={hashOf(to())} title={c().label} draggable="false" onClick={(e) => press(e, c())}>
            {inside(c, at.first)}
          </a>
        )}
      </Show>
    </li>
  );
  const menu = createMemo(() => props.trail.map((c) => ({ value: c.key, label: c.label, lead: () => <span class="u-ic u-cr-lead"><CrumbMark crumb={c} /></span> })));
  return (
    <Show when={any()}>
      <nav class="u-cr" aria-label={props.label ?? "Breadcrumb"} data-shape={shape()} data-room={room()} ref={(el: HTMLElement) => void setNav(() => el)}>
        <ol role="list">
          <For each={drawn().lead} keyed={false}>
            {(c, i) => item(c, { first: i === 0, parent: () => !drawn().folded && i === drawn().lead.length - 1 })}
          </For>
          <Show when={drawn().folded}>
            <li class="u-cr-it u-cr-fold">
              <Menu
                label="Show full path"
                triggerClass="u-cr-a u-cr-more"
                menuClass="u-cr-menu"
                trigger={
                  <>
                    <span class="u-cr-g" aria-hidden="true">
                      …
                    </span>
                    <Chevron />
                  </>
                }
                items={menu()}
                onSelect={(key) => {
                  const c = props.trail.find((x) => x.key === key);
                  if (c) go(c);
                }}
              />
            </li>
          </Show>
          <For each={drawn().tail} keyed={false}>
            {(c, i) => item(c, { first: false, parent: () => i === drawn().tail.length - 1 })}
          </For>
          <Show when={props.leaf}>
            {(leaf) => (
              <li class="u-cr-it u-cr-leaf">
                <span class="u-cr-l" aria-current="page" title={leaf()}>
                  <bdi>{leaf()}</bdi>
                </span>
              </li>
            )}
          </Show>
        </ol>
      </nav>
    </Show>
  );
}
