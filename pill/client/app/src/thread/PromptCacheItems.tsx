// "Prompt cache" in a thread's More: one line saying the lifetime it has, which opens its three choices in place, the
// ticked one saying it then (never a submenu at its side, which a phone has no room for and a finger cannot rest on).

import { For, Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { MenuItem, MenuItemIndicator, MenuRadioGroup, MenuRadioItem } from "@ui-sdk/solid/menu";
import { CACHE_TTLS } from "../settings/advancedWords";
import { Ic } from "../ui";
import { automaticWord } from "./promptCache";

export function PromptCacheItems(props: { /** The thread's own: "1h", "5m", or "" for its role's. */ ttl: string; roleTtl: string; onPick: (ttl: string, name: string) => void }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const nameOf = (value: string) => (value ? (CACHE_TTLS.find((t) => t.value === value)?.name ?? value) : automaticWord(props.roleTtl));
  return (
    <>
      <MenuItem class="mi pcm" value="prompt-cache" closeOnSelect={false} aria-expanded={open() ? "true" : "false"} onSelect={() => setOpen(!open())}>
        <span>Prompt cache</span>
        <span class="mt pcm-v">
          <Show when={!open()}>{nameOf(props.ttl)}</Show>
          <Ic i="i-chev" class="ic s" />
        </span>
      </MenuItem>
      <Show when={open()}>
        <MenuRadioGroup aria-label="Prompt cache" value={props.ttl || "auto"} onValueChange={(v: string) => props.onPick(v === "auto" ? "" : v, nameOf(v === "auto" ? "" : v))}>
          <For each={CACHE_TTLS}>
            {(t) => (
              <MenuRadioItem class="mi chk pcm-o" value={t.value || "auto"} label={nameOf(t.value)} closeOnSelect>
                <span>{nameOf(t.value)}</span>
                <MenuItemIndicator class="mt chk-i">
                  <Ic i="i-check" class="ic s" />
                </MenuItemIndicator>
              </MenuRadioItem>
            )}
          </For>
        </MenuRadioGroup>
      </Show>
    </>
  );
}
