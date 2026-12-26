// The answer on an ask's row, as the button that changes it: a pill with the answer its tick sends, opening the others
// (`rowChoices.ts`), each with what it does. A pick is held and printed on the row; the tick beside it sends. It stands
// beside the row's own button, never inside it or over it.

import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/solid/menu";
import { hapticTick } from "../platform/haptics";
import { paneWidth } from "../shell/viewport";
import { hasFeature } from "../features";
import { Ic, str } from "../ui";
import { answerOf } from "./answerRows";
import { hold, offersOf, seenRev } from "./held";
import type { RowAnswer } from "./rowAnswer";
import { rowChoices } from "./rowChoices";
import type { RowChoices } from "./rowChoices";

/**
 * The answers a row offers in place, read from what its tick would send now: none on a hub that does not offer the part
 * (`inbox_row_chooser`), where a row says its answer and a digit picks nothing.
 */
export const choicesNow = (ask: Row): RowChoices | null => (hasFeature("inbox_row_chooser") ? rowChoices(ask, answerOf(ask)) : null);

/** Holds an answer picked from the row: its options were read here, so a rewrite after this is said on the row. */
export function pickFromRow(ask: Row, choices: RowChoices, id: string): void {
  const part = str(choices.part.id);
  seenRev(str(ask.id), part, Number(choices.part.updated_rev ?? 0), offersOf(choices.part));
  hold(str(ask.id), part, { picked: [id] });
}

/**
 * What the row's tick sends that its answer does not show (`ownWords`): a pencil for edits, the ask's own comment mark for
 * a comment or notes. Beside the answer, on its line; the words are a pointer's and a screen reader's.
 */
export function RowCarries(props: { answer: Extract<RowAnswer, { ok: true }> }): JSX.Element {
  return (
    <Show when={props.answer.own}>
      {(words) => (
        <span class="akr-mk" title={words()}>
          <Show when={props.answer.parts.some((p) => p.mine === "edit")}>
            <Ic i="i-edit" class="ic s" />
          </Show>
          <Show when={props.answer.parts.some((p) => p.note || p.notes > 0)}>
            <Ic i="i-note" class="ic s" />
          </Show>
          <span class="sr">{words()}</span>
        </span>
      )}
    </Show>
  );
}

/** Under this much pane (640 of list and its 16 either side) the button starts its row (inbox-rows.css), and so does its menu. */
const STARTS_UNDER = 672;

export function RowChooser(props: { ask: Row; choices: RowChoices; title: string; phone?: boolean; disabled?: boolean }): JSX.Element {
  return (
    <Menu
      onAction={(v: string) => {
        // By its id, as the answers stand now: never by the place it had when the menu opened.
        const o = props.choices.options.find((x) => x.id === v);
        if (!o) return;
        hapticTick();
        pickFromRow(props.ask, props.choices, o.id);
      }}
      presentation={props.phone ? "sheet" : "popover"}
    >
      <MenuTrigger class="akr-ch" data-choose="" disabled={props.disabled} aria-label={props.choices.says ? `Answer: ${props.choices.says}. Change the answer to ${props.title}` : `Choose an answer to ${props.title}`}>
        <span class="akr-ch-p">
          <span class="akr-ch-w">{props.choices.says ?? "Choose"}</span>
          <Ic i="i-down" class="ic s akr-ch-c" />
        </span>
      </MenuTrigger>
      <MenuContent class={props.phone ? "u-menu u-menu-sheet u-on-float akr-chm" : "pop upop akr-chm"} side="bottom" align={props.phone ? "center" : paneWidth() > 0 && paneWidth() < STARTS_UNDER ? "start" : "end"} sideOffset={4} collisionPadding={8}>
        <For each={props.choices.options} keyed={(o) => o.id}>
          {(o) => (
            <MenuItem class={props.phone ? "u-menu-i akr-chi" : "mi akr-chi"} value={o().id}>
              <span class="akr-chi-m" aria-hidden="true">
                <Show when={o().picked}>
                  <Ic i="i-check" class="ic s" />
                </Show>
              </span>
              <span class="akr-chi-t">
                <span class="akr-chi-l">
                  {o().label}
                  <Show when={o().picked}>
                    <span class="sr">, picked</span>
                  </Show>
                  <Show when={o().recommended}>
                    <span class="akr-chi-r">Recommended</span>
                  </Show>
                </span>
                <Show when={o().says}>
                  <span class="akr-chi-s">{o().says}</span>
                </Show>
              </span>
            </MenuItem>
          )}
        </For>
      </MenuContent>
    </Menu>
  );
}
