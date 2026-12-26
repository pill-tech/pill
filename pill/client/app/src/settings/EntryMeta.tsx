// What a model is and can do, on one quiet line under its name (Add models, OpenCode's and Pi's models): how it is paid
// for (API, Subscription) the one chip, everything else plain words apart from it, so a list reads by its names. One that
// cannot serve now says so first, in the text's own colour.

import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { AddEntry } from "./addModels";
import "../design/add-models.css";

/** Nothing at all where none of it is known. `tier` or `context` false: that is said elsewhere (over the rows, at their end). */
export function EntryMeta(props: { e: Pick<AddEntry, "origins" | "caps" | "context" | "available">; tier?: boolean; context?: boolean }): JSX.Element {
  const tiers = () => (props.tier === false ? [] : props.e.origins);
  const words = () => [...props.e.caps, ...(props.e.context && props.context !== false ? [props.e.context] : [])];
  return (
    <Show when={tiers().length || words().length || !props.e.available}>
      <span class="ms-says">
        <Show when={!props.e.available}>
          <span class="ms-tok ms-off">Unavailable</span>
        </Show>
        <For each={tiers()}>{(t) => <span class="u-chip">{t}</span>}</For>
        {/* One part of the line: with no room beside the chips it goes under them whole, never its last word alone. */}
        <Show when={words().length}>
          <span class="ms-words">
            <For each={words()}>{(w) => <span class="ms-tok">{w}</span>}</For>
          </span>
        </Show>
      </span>
    </Show>
  );
}
