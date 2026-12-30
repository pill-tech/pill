// The composer's `/vault` picker: what the vault holds, found by a few letters, one entry put into the words as a chip.
// The `/` list's own popover, on the composer's box, with a field of its own over the rows; its last row adds an entry
// (`openVaultAdd`), which goes in once saved. It reads what Settings' vault reads (`vaultEntries`, `secrets.list`):
// names, kinds and a card's last four, never what an entry holds.
//
// The keys are the field's: Up and Down walk the rows, Enter takes one, Escape closes and gives the words the focus back.

import { For, Show, createEffect, createMemo, createSignal, untrack } from "solid-js";
import { Portal } from "@solidjs/web";
import type { JSX } from "@solidjs/web";
import { Command, CommandInput, CommandItem, CommandList } from "@ui-sdk/solid/command";
import { Popover, PopoverContent } from "@ui-sdk/solid/popover";
import { entryTitle } from "@pill/sync";
import type { SecretKind, VaultEntry } from "@pill/sync";
import { Ic } from "../../ui";
import { Btn, Spin } from "../../kit/Button";
import { VaultItem } from "../../settings/vaultItem";
import { nearest, vaultIndex } from "../../settings/vaultFind";
import { refreshVault, useLineAway, useVaultOwner, vaultEntries, vaultFault } from "../../settings/vaultParts";
import { attachable, noneSaid } from "./vaultItems";
import { t } from "../../i18n/t";
import "../../i18n/catalogs/en/composer";
import "../../i18n/catalogs/en/thread";

/** What the picker gives back: an entry by what names it. */
export interface PickedEntry {
  name: string;
  label: string;
  kind: SecretKind;
}

export interface VaultPickerProps {
  open: boolean;
  /** The composer's box, which it stands on. */
  anchor: () => HTMLElement | undefined;
  onPick: (e: PickedEntry) => void;
  /** Add an entry. Never told what was looked for: a card's number or a password pasted in the search is no name. */
  onAdd: () => void;
  /** Let go of with nothing picked. `back`: by Escape, so the words take the focus; a press elsewhere keeps its own. */
  onClose: (back: boolean) => void;
}

/** Rows drawn: a few letters bring any other among them. */
const MOST = 60;

/** The last row's value: no entry's name holds a space. */
const ADD = "add item";

export function VaultPicker(props: VaultPickerProps): JSX.Element {
  // On the screen, apart from the composer, as a quote's popover: its keys are never the field's, nor the form's.
  const screen = () => (document.querySelector(".bd > .scr") as HTMLElement | null) ?? document.body;
  return (
    <Show when={props.open}>
      <Portal mount={screen()}>
        <Picker {...props} />
      </Portal>
    </Show>
  );
}

function Picker(props: VaultPickerProps): JSX.Element {
  const [query, setQuery] = createSignal("");
  let box: HTMLElement | undefined;
  // What was read before shows at once; what the vault holds now takes its place.
  void refreshVault(true);
  const index = createMemo(() => vaultIndex(attachable(vaultEntries())));
  const all = () => index().map((x) => x.e);
  // Nearest first, as the finder in an ask has them.
  const found = createMemo(() => nearest(index(), query()));
  const loaded = () => vaultEntries() !== null;
  const away = useLineAway();
  const owner = useVaultOwner();
  /** In the rows' place, when there are none: why. */
  const state = (): "rows" | "none" | "fault" | "away" | "reading" => (loaded() ? (found().length ? "rows" : "none") : vaultFault() ? "fault" : away() ? "away" : "reading");
  const pick = (value: string) => {
    if (value === ADD) return props.onAdd();
    const e = all().find((x) => x.name === value);
    if (e) props.onPick({ name: e.name, label: entryTitle(e), kind: e.kind });
  };
  // The row Enter takes: the first found, until the member moves to another (a list read again leaves them there). Never
  // Add by default while the vault is not read: still on its way, the first entry takes its place; the hub away or the
  // vault refused, what is added could hardly be kept. It is there to press all the same.
  const [lit, setLit] = createSignal<string | null>(null, { ownedWrite: true });
  let moved = false;
  let was = "";
  createEffect(
    () => ({ q: query(), unread: !["rows", "none"].includes(state()), rows: [...found().slice(0, MOST).map((e) => e.name), ...(owner() ? [ADD] : [])] }),
    ({ q, unread, rows }) => {
      if (q !== was) moved = false;
      was = q;
      const now = untrack(lit);
      if (moved && now !== null && rows.includes(now)) return;
      moved = false;
      setLit(unread ? null : (rows[0] ?? null));
    },
  );
  // Words typed start again at the top. Never returned: `scrollTo` gives a promise in current browsers, and what an
  // effect returns is its cleanup, called as the next letter is typed or the picker closes (Solid throws, and halts).
  createEffect(query, () => {
    void box?.querySelector<HTMLElement>(".vpk-s")?.scrollTo({ top: 0 });
  });
  return (
    <Popover
      open={true}
      onOpenChange={(open: boolean, details?: { reason?: string }) => {
        if (!open) props.onClose(details?.reason === "escape-key");
      }}
    >
      <PopoverContent
        class="mnp upop slp vpk"
        anchor={props.anchor()}
        side="top"
        align="start"
        sideOffset={8}
        collisionPadding={8}
        initialFocus=".vpk-f input"
        finalFocus="none"
        aria-label={t("composer.slash.vault")}
        ref={(el: HTMLElement) => {
          box = el;
          // Under a finger the popover takes the focus itself; the keys are up already (the `/` was typed), so the field has it.
          requestAnimationFrame(() => el.isConnected && el.querySelector<HTMLElement>(".vpk-f input")?.focus({ preventScroll: true }));
          // Escape closes at once, whatever is typed: heard before the field, which would only empty itself.
          el.addEventListener(
            "keydown",
            (e) => {
              if (e.key !== "Escape" || e.isComposing) return;
              e.preventDefault();
              e.stopPropagation();
              props.onClose(true);
            },
            true,
          );
        }}
      >
        <Command
          class="vpk-c"
          value={lit()}
          onValueChange={(v: string | null, details: { reason: string }) => {
            if (details.reason !== "list-navigation" && details.reason !== "item-hover") return;
            moved = true;
            setLit(v);
          }}
          query={query()}
          onQueryChange={(q: string) => setQuery(q)}
          filter={() => true}
          onAction={(v: string) => pick(v)}
        >
          <div class="vpk-f">
            <span class="vpk-m">
              <Ic i="i-search" class="ic s" />
            </span>
            <CommandInput aria-label={t("thread.slash.vaultFind")} placeholder={t("thread.slash.vaultFind")} autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" enterkeyhint="go" />
            <Show when={found().length > MOST}>
              <span class="vpk-n num">{t("composer.box.of", { n: String(MOST), total: String(found().length) })}</span>
            </Show>
          </div>
          <CommandList class="vpk-l" aria-label={t("thread.slash.vaultName")}>
            <div class="vpk-s" role="presentation">
              <Show when={state() === "rows"}>
                <For each={found().slice(0, MOST)} keyed={(e) => e.name}>
                  {(e) => <EntryRow e={e()} />}
                </For>
              </Show>
            </div>
            <Show when={owner()}>
              <CommandItem class="mni vpk-r vpk-add" value={ADD} label={t("thread.slash.vaultAdd")}>
                <span class="vpk-m">
                  <Ic i="i-plus" class="ic s" />
                </span>
                <span class="pkn">{t("thread.slash.vaultAdd")}</span>
              </CommandItem>
            </Show>
          </CommandList>
          <Show when={state() !== "rows"}>
            <div class="vpk-x" data-vault={state()} role={state() === "fault" ? "alert" : "status"}>
              <Show when={state() === "reading"}>
                <Spin label={t("thread.slash.vaultRead")} />
              </Show>
              <Show when={state() === "none"}>
                <span>{t(noneSaid(vaultEntries(), query()))}</span>
              </Show>
              <Show when={state() === "away"}>
                <span>{t("thread.slash.vaultAway")}</span>
              </Show>
              <Show when={state() === "fault"}>
                <span>{t("thread.slash.vaultFault")}</span>
                <Btn onClick={() => void refreshVault(true)}>{t("composer.box.retry")}</Btn>
              </Show>
            </div>
          </Show>
        </Command>
      </PopoverContent>
    </Popover>
  );
}

/** An entry, told apart as it is everywhere else (`VaultItem`). */
function EntryRow(props: { e: VaultEntry }): JSX.Element {
  return (
    <CommandItem class="mni vpk-r" value={props.e.name} label={entryTitle(props.e)} data-secret={props.e.name}>
      <VaultItem e={props.e} size={28} />
    </CommandItem>
  );
}
