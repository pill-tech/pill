// Settings → Integrations, the sign-in sheet: Your Browser's choice of browser, as pills that wrap (wiki
// `architecture/integrations/your-browser-and-dia-unification` 3.2). One to thirteen browsers never clip or scroll
// sideways at 390px: the machine's own first, the rest under "Other browsers". A radio group: one is always chosen,
// the arrow keys move the choice, and Tab enters on the one chosen. The sheet keeps it, over either body
// (SetupSheet.tsx), so a press or an arrow onto Dia never loses the focus or folds what was opened.

import { For, Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../../ui";
import { browserChoices, shownBrowsers } from "./browserPick";
import type { BrowserOption } from "./browserPick";

let seq = 0;

/** What the sheet hands the choice, from whichever body is drawn. */
export interface BrowserPicking {
  options: readonly BrowserOption[];
  /** The browsers the machine has; `undefined` while it is being asked. */
  detected: readonly string[] | undefined;
  /** Those with a profile there already, said on their own chip ("Added": its health is its page's to say). */
  connected: readonly string[];
  value: string;
  machine: string;
  onChange: (id: string) => void;
}

export function BrowserChips(props: { x: BrowserPicking }): JSX.Element {
  const kid = `um-int-br-${++seq}`;
  const [more, setMore] = createSignal(false, { ownedWrite: true });
  const found = () => props.x.detected ?? [];
  const shown = () => shownBrowsers(props.x.options, found(), props.x.value, more());
  const rest = () => browserChoices(props.x.options, found()).others.length > 0;
  /** Chosen, and not on this machine: the one thing about what was found that the chips do not say themselves. */
  const missing = () => (found().length && !found().includes(props.x.value) ? props.x.options.find((o) => o.id === props.x.value)?.name : undefined);
  let group: HTMLDivElement | undefined;
  const pick = (id: string) => {
    if (id !== props.x.value) props.x.onChange(id);
  };
  // A radio group's keys: the arrows move the choice and the focus with it, Home and End go to the ends.
  const keys = (ev: KeyboardEvent) => {
    const list = shown();
    const i = list.findIndex((o) => o.id === props.x.value);
    const rtl = !!group && getComputedStyle(group).direction === "rtl";
    const step: Record<string, number> = { ArrowRight: rtl ? -1 : 1, ArrowDown: 1, ArrowLeft: rtl ? 1 : -1, ArrowUp: -1 };
    const to = ev.key === "Home" ? 0 : ev.key === "End" ? list.length - 1 : ev.key in step ? (i + step[ev.key]! + list.length) % list.length : -1;
    if (to < 0 || !list[to]) return;
    ev.preventDefault();
    const id = list[to]!.id;
    pick(id);
    requestAnimationFrame(() => group?.querySelector<HTMLButtonElement>(`[data-browser="${id}"]`)?.focus());
  };
  return (
    <div class="um-int-f" data-k="browser">
      <span class="um-int-k" id={kid}>
        Browser
      </span>
      <div class="um-int-chips" role="radiogroup" aria-labelledby={kid} data-wait={props.x.detected ? undefined : ""} ref={(el) => (group = el)} onKeyDown={keys}>
        <For each={shown()} keyed={(o) => o.id}>
          {(o) => (
            <button
              type="button"
              role="radio"
              class="um-int-chip"
              data-browser={o().id}
              aria-checked={o().id === props.x.value ? "true" : "false"}
              tabindex={o().id === props.x.value ? 0 : -1}
              onClick={() => pick(o().id)}
            >
              {o().name}
              <Show when={props.x.connected.includes(o().id)}>
                <span class="um-int-chip-s">Added</span>
              </Show>
            </button>
          )}
        </For>
      </div>
      <Show when={missing()}>{(name) => <p class="u-field-h">{`${name()} was not found on ${props.x.machine}.`}</p>}</Show>
      <Show when={rest()}>
        <button type="button" class="um-int-chips-more" aria-expanded={more() ? "true" : "false"} onClick={() => setMore((m) => !m)}>
          {more() ? "Fewer browsers" : "Other browsers"}
          <Ic i="i-chev" class="u-ic" />
        </button>
      </Show>
    </div>
  );
}
