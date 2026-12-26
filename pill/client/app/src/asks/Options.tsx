// An ask's options as rows to pick from: every option on its own row with what it leads to, the one picked marked,
// the asker's recommendation named on its row. One answer is a set of radio buttons, several are checkboxes; both
// are the browser's own inputs under a drawn mark, so the keys, the group and its name work as they always do.

import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Choice } from "./quick";
import { Ic } from "../ui";

export function Options(props: {
  /** The group's name, unique on the page. */
  name: string;
  /** What the group asks, for a screen reader: the question shown above it. */
  legend: string;
  choices: Choice[];
  recommended?: string | null;
  picked: string[];
  several?: boolean;
  onPick: (ids: string[]) => void;
  /** A row after the options (Answer in words, in Quick view). */
  more?: JSX.Element;
  /** What an option shows under its row (its review blocks), by its id. */
  after?: (id: string) => JSX.Element;
}): JSX.Element {
  const toggle = (id: string, on: boolean) => {
    if (!props.several) return props.onPick([id]);
    const now = props.picked.filter((p) => p !== id);
    props.onPick(on ? [...now, id] : now);
  };
  return (
    <fieldset class="aop" data-several={props.several ? "" : undefined}>
      <legend class="sr">{props.legend}</legend>
      {/* The rows in a plain column of their own: a fieldset laid out as a grid keeps stale row heights in WebKit when
          its pane narrows (a file opened beside the thread), so a wrapped option spilled over its neighbours. */}
      <div class="aop-list">
        <For each={props.choices}>
          {(c) => {
            const on = () => props.picked.includes(c.id);
            const rec = () => !!props.recommended && props.recommended === c.id;
            return (
              <>
              <label class="aop-o" data-on={on() ? "" : undefined}>
                <input type={props.several ? "checkbox" : "radio"} name={props.name} value={c.id} checked={on()} onChange={(e) => toggle(c.id, e.currentTarget.checked)} />
                <span class="aop-m" aria-hidden="true">
                  <Ic i="i-check" />
                </span>
                <span class="aop-t">
                  <span class="aop-l">
                    <b>{c.label}</b>
                    <Show when={rec()}>
                      <span class="aop-r">Recommended</span>
                    </Show>
                  </span>
                  <Show when={c.consequence}>
                    <span class="aop-c">{c.consequence}</span>
                  </Show>
                </span>
              </label>
              {props.after?.(c.id)}
              </>
            );
          }}
        </For>
        {props.more}
      </div>
    </fieldset>
  );
}
