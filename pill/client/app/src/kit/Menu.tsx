// A menu of actions (spec 5.1; rulings 34 and 41; K15; K18), on the library's Menu: beside its button on the desktop,
// walked with the arrow keys; a sheet of rows from the foot on the phone. A choice of one value from a list is the
// native select instead (ruling 41); a menu is for actions.
//
// K15: a choice may carry a second line under its name, small and quiet, wrapping and never cut (what the choice
// gives, shown as it is chosen). K18: the menu closes when the address changes under it.

import { For, Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Menu as UiMenu, MenuContent, MenuGroup, MenuGroupLabel, MenuItem, MenuSeparator, MenuTrigger } from "@ui-sdk/solid/menu";
import { Ic } from "../ui";
import { onAddressChange, phone } from "./frame";

/** One choice. `sub`: its second line (K15). `checked`: the one in force, with a check at the row's end. */
export interface MenuChoice {
  value: string;
  label: string;
  sub?: string;
  icon?: string;
  /** A drawn mark in the icon's place, for one the sprite does not hold (a View's own icon). */
  mark?: JSX.Element;
  /** What it leads with in place of both, made as the row is drawn (a crumb's own icon, a project's). */
  lead?: () => JSX.Element;
  /** A quiet word at the end, such as a key. */
  hint?: string;
  checked?: boolean;
  danger?: boolean;
  disabled?: boolean;
}

/** A choice, or "-" for a rule between groups. */
export type MenuLine = MenuChoice | "-";

/** Choices under a name of their own ("" draws none). */
export interface MenuSection {
  head: string;
  items: readonly MenuChoice[];
}

export interface MenuProps {
  /** The button's name for a screen reader. */
  label: string;
  /** What the button shows. */
  trigger: JSX.Element;
  /** The button's class: the kit's icon button by default. */
  triggerClass?: string;
  items?: readonly MenuLine[];
  /** Its choices in named groups, after `items`. */
  groups?: readonly MenuSection[];
  onSelect: (value: string) => void;
  /** Where it opens beside its button. */
  side?: "top" | "bottom";
  align?: "start" | "end";
  disabled?: boolean;
  /** A class of its own on what opens, beside the kit's. */
  menuClass?: string;
}

export function Menu(props: MenuProps): JSX.Element {
  const [open, setOpen] = createSignal(false);
  onAddressChange(() => open() && setOpen(false));
  const choice = (it: () => MenuChoice) => (
    <MenuItem class={it().danger ? "u-menu-i danger" : "u-menu-i"} value={it().value} disabled={it().disabled}>
      <Show
        when={it().lead}
        fallback={
          <Show when={it().icon} fallback={it().mark}>
            {(i) => <Ic i={i()} class="u-ic" />}
          </Show>
        }
      >
        {(lead) => lead()()}
      </Show>
      <span class="u-menu-l">
        {it().label}
        <Show when={it().sub}>
          <span class="u-sr">, </span>
          <small class="u-menu-s">{it().sub}</small>
        </Show>
        <Show when={it().checked}>
          <span class="u-sr">, chosen</span>
        </Show>
      </span>
      <Show when={it().hint}>
        <span class="u-menu-h">{it().hint}</span>
      </Show>
      <Show when={it().checked}>
        <Ic i="i-check" class="u-ic u-menu-c" />
      </Show>
    </MenuItem>
  );
  return (
    <UiMenu open={open()} onOpenChange={(o: boolean) => setOpen(o)} onAction={(v: string) => props.onSelect(v)} presentation={phone() ? "sheet" : "popover"}>
      <MenuTrigger class={props.triggerClass ?? "u-ib"} aria-label={props.label} title={props.label} disabled={props.disabled}>
        {props.trigger}
      </MenuTrigger>
      <MenuContent class={`${phone() ? "u-menu u-menu-sheet u-on-float" : "u-menu u-on-float"}${props.menuClass ? ` ${props.menuClass}` : ""}`} side={props.side ?? "bottom"} align={props.align ?? "start"} sideOffset={4} collisionPadding={8}>
        {/* Rows by position, not by the line's identity: items computed again (a status that moved) keep each row, so the
            focused one is never destroyed under the keyboard. */}
        <For each={props.items ?? []} keyed={false}>
          {(line) => (
            <Show when={line() !== "-"} fallback={<MenuSeparator class="u-menu-r" />}>
              {choice(() => line() as MenuChoice)}
            </Show>
          )}
        </For>
        <For each={props.groups ?? []} keyed={false}>
          {(g) => (
            <MenuGroup class="u-menu-gp">
              <Show when={g().head}>
                <MenuGroupLabel class="u-menu-g">{g().head}</MenuGroupLabel>
              </Show>
              <For each={g().items} keyed={false}>
                {(it) => choice(it)}
              </For>
            </MenuGroup>
          )}
        </For>
      </MenuContent>
    </UiMenu>
  );
}
