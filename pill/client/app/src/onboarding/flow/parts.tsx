// What every screen of the rebuilt guide stands in: its words, what there is to do, and its actions, always in that
// order and on one edge. The heading is the guide's one `h1`, focused on each move.

import { Show } from "solid-js";
import type { JSX } from "@solidjs/web";

/** `coming`: it is on its way in, over what is still leaving (flow.css). */
export function Pane(props: { h: JSX.Element; lede?: JSX.Element; acts: JSX.Element; children?: JSX.Element; big?: boolean; coming?: boolean }): JSX.Element {
  return (
    <section class={{ "ofl-pane": true, big: !!props.big }} data-in={props.coming ? "" : undefined} aria-labelledby="onb-h">
      <div class="ofl-body">
        <h1 class="onb-h ofl-h" id="onb-h" tabindex="-1">
          {props.h}
        </h1>
        <Show when={props.lede}>
          <p class="ofl-lede">{props.lede}</p>
        </Show>
        {props.children}
      </div>
      <div class="onb-acts ofl-acts">{props.acts}</div>
    </section>
  );
}
