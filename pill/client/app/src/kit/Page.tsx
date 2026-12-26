// The page shell and its bar (spec 5.1; K14): one bar, one body, on a measure. The bar holds the screen's one name, a
// sub line, Back and the tools. Back is an icon whose name says where it goes ("Back to Settings", K14): that name is
// what a screen reader says and the tip. On the desktop Back shows only where a screen replaced a list in the same
// pane (ruling 32: `deskBack`); on the phone it is the step back of the stack (ruling 51).
//
// layout: "wide" (a list or a table, centred on --u-wide beyond it), "reading" (760, a page), "full" or "split" (the
// screen lays out its own body; the bar runs the pane's width). The bar gets its rule once something scrolls under it.

import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { phone } from "./frame";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";

export type PageLayout = "wide" | "reading" | "full" | "split";

/** Back's name: "Back to" and where it goes; plain "Back" when the screen does not say. */
export const backName = (where?: string | null) => (where?.trim() ? `Back to ${where.trim()}` : "Back");

export interface PageProps {
  title: string;
  sub?: string;
  /** Where Back goes: an address, or what a press does. Left out: a root screen, with no Back. */
  back?: string | (() => void);
  /** Where Back goes, in words, for its name: "Settings" makes "Back to Settings". */
  backLabel?: string;
  /**
   * On the phone, a root that has a Back all the same (`rootBack`, shell/wideBack.ts: a pop-out as narrow as one): it keeps
   * a root's title, at the start, and only moves over for its Back. A pushed screen's is centred, in the bar's voice.
   */
  root?: boolean;
  /** On the desktop too (ruling 32). */
  deskBack?: boolean;
  tools?: JSX.Element;
  layout?: PageLayout;
  /** The title's id, for a detail that names itself by it (ruling 11 moves the focus to it). */
  titleId?: string;
  /** The heading level of the title: 1 for a screen, 2 for a detail beside its list (ruling 11). */
  level?: 1 | 2;
  class?: string;
  ref?: (el: HTMLElement) => void;
  titleRef?: (el: HTMLHeadingElement) => void;
  /**
   * What stands right after the title in the bar, outside the heading (a tier chip: "Custom"), so the title's own
   * words stay the page's name. Left out: nothing, and the bar is as it always was.
   */
  titleEnd?: JSX.Element;
  /**
   * What stays at the page's foot under its body (a form's saving action on the phone): outside the body that scrolls,
   * so nothing the body holds is ever drawn under it. Left out: none.
   */
  foot?: JSX.Element;
  children?: JSX.Element;
}

export function Page(props: PageProps): JSX.Element {
  const [under, setUnder] = createSignal(false);
  const own = () => props.layout === "full" || props.layout === "split";
  const showBack = () => props.back !== undefined && (phone() || !!props.deskBack);
  const name = () => backName(props.backLabel);
  const title = () =>
    props.level === 2 ? (
      <h2 class="u-bar-t" id={props.titleId} tabindex={-1} ref={(el) => props.titleRef?.(el)}>
        {props.title}
      </h2>
    ) : (
      <h1 class="u-bar-t" id={props.titleId} tabindex={-1} ref={(el) => props.titleRef?.(el)}>
        {props.title}
      </h1>
    );
  return (
    <section class={props.class ? `u-page ${props.class}` : "u-page"} data-layout={props.layout ?? "wide"} ref={(el) => props.ref?.(el)}>
      <header class="u-bar" data-under={under() ? "1" : undefined} data-root={props.root ? "1" : undefined}>
        <Show when={showBack()}>
          <Show
            when={typeof props.back === "string" ? (props.back as string) : null}
            fallback={
              <button type="button" class="u-ib u-bar-back" aria-label={name()} title={name()} onClick={() => typeof props.back === "function" && props.back()}>
                <Ic i="i-back" class="u-ic" />
              </button>
            }
          >
            {(href) => (
              <a class="u-ib u-bar-back" href={href()} aria-label={name()} title={name()}>
                <Ic i="i-back" class="u-ic" />
              </a>
            )}
          </Show>
        </Show>
        <div class="u-bar-who">
          {title()}
          <Show when={props.titleEnd}>{(end) => <span class="u-bar-end">{end()}</span>}</Show>
          <Show when={props.sub}>
            <p class="u-bar-sub">{props.sub}</p>
          </Show>
        </div>
        <div class="u-bar-tools">
          <SyncChromeStatus />
          {props.tools}
        </div>
      </header>
      {/* Offline: a row of its own between the bar and the body (waves/active #19262). */}
      <SyncOfflineBar />
      <div class="u-body" onScroll={(e) => !own() && setUnder(e.currentTarget.scrollTop > 2)}>
        <Show when={!own()} fallback={props.children}>
          <div class="u-col">{props.children}</div>
        </Show>
      </div>
      <Show when={props.foot}>{(foot) => <div class="u-pfoot">{foot()}</div>}</Show>
    </section>
  );
}
