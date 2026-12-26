// The channel tree: All channels, the member's pinned ones, the paths as a
// tree (a group picks its whole subtree), and the archived. Counts are the
// member's unread, else the threads a channel holds. Each channel has a menu
// beside it: pin, mute, archive or restore, for this member alone where the
// record keeps it so.

import { For, Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Listbox, ListboxGroup, ListboxGroupLabel, ListboxItem } from "@ui-sdk/solid/listbox";
import { Popover, PopoverClose, PopoverContent, PopoverTitle, PopoverTrigger, createPopoverController } from "@ui-sdk/solid/popover";
import { Ic, str } from "../ui";
import type { Scope } from "./words";
import { ALL, inScope, num } from "./words";

export interface Listing {
  head: number;
  channels: Row[];
}

type Item = { kind: "item"; row: number; value: Scope; name: string; depth: number; channel: Row | null; count: number; unread: number };
type Label = { kind: "label"; row: number; text: string };
type Group = { label: Label | null; items: Item[] };

const pathOf = (c: Row) => str(c.path);

function build(list: Row[], current: Scope): Group[] {
  let row = 1;
  const live = list.filter((c) => !c.archived);
  const unreadOf = (c: Row) => (c.muted || inScope(pathOf(c), current) ? 0 : Number(c.unread ?? 0));
  const all: Item = { kind: "item", row: row++, value: ALL, name: "All channels", depth: 0, channel: null, count: live.reduce((s, c) => s + Number(c.threads ?? 0), 0), unread: 0 };
  const groups: Group[] = [{ label: null, items: [all] }];
  const pinned = live.filter((c) => c.pinned);
  if (pinned.length) {
    const label: Label = { kind: "label", row: row++, text: "Pinned" };
    groups.push({ label, items: pinned.map((c) => ({ kind: "item", row: row++, value: pathOf(c), name: `#${pathOf(c)}`, depth: 0, channel: c, count: Number(c.threads ?? 0), unread: unreadOf(c) })) });
  }
  const rest = live.filter((c) => !c.pinned).sort((a, b) => pathOf(a).localeCompare(pathOf(b)));
  if (rest.length) {
    const label: Label = { kind: "label", row: row++, text: "Channels" };
    const items: Item[] = [];
    const seen = new Set<string>();
    for (const c of rest) {
      const parts = pathOf(c).split("/");
      for (let d = 1; d < parts.length; d++) {
        const group = parts.slice(0, d).join("/") + "/";
        if (seen.has(group)) continue;
        seen.add(group);
        const under = rest.filter((x) => pathOf(x).startsWith(group));
        items.push({ kind: "item", row: 0, value: group, name: parts[d - 1]!, depth: d - 1, channel: null, count: under.reduce((s, x) => s + Number(x.threads ?? 0), 0), unread: under.reduce((s, x) => s + unreadOf(x), 0) });
      }
      items.push({ kind: "item", row: 0, value: pathOf(c), name: `#${parts[parts.length - 1]}`, depth: parts.length - 1, channel: c, count: Number(c.threads ?? 0), unread: unreadOf(c) });
    }
    for (const it of items) it.row = row++;
    groups.push({ label, items });
  }
  const archived = list.filter((c) => c.archived);
  if (archived.length) {
    const label: Label = { kind: "label", row: row++, text: "Archived" };
    groups.push({ label, items: archived.map((c) => ({ kind: "item", row: row++, value: pathOf(c), name: `#${pathOf(c)}`, depth: 0, channel: c, count: Number(c.threads ?? 0), unread: 0 })) });
  }
  return groups;
}

export interface ChannelActions {
  pin: (path: string, on: boolean) => void;
  mute: (path: string, on: boolean) => void;
  archive: (path: string, on: boolean) => void;
}

export function Tree(props: { listing: Listing | null; scope: Scope; pick: (scope: Scope) => void; actions: ChannelActions }): JSX.Element {
  const groups = createMemo(() => build(props.listing?.channels ?? [], props.scope));
  const byPath = createMemo(() => new Map((props.listing?.channels ?? []).map((c) => [pathOf(c), c])));
  const menu = createPopoverController<string>();
  const [hot, setHot] = createSignal("", { ownedWrite: true });
  const [menuFor, setMenuFor] = createSignal("", { ownedWrite: true });
  const items = createMemo(() => groups().flatMap((g) => g.items));
  return (
    <div class="ab-tree-list">
      <Listbox class="ab-lb" aria-label="Channels" activation="manual" value={props.scope} onValueChange={(v: string | null) => v && props.pick(v)}>
        <For each={groups()}>
          {(g) => (
            <ListboxGroup class="ab-lg">
              <Show when={g.label}>{(l) => <ListboxGroupLabel class="ab-gl" style={{ "grid-row": String(l().row) }}>{l().text}</ListboxGroupLabel>}</Show>
              <For each={g.items} keyed={(it) => `${it.value}:${it.row}`}>
                {(it) => (
                  <ListboxItem
                    class={`ab-li${it().channel?.muted ? " muted" : ""}${!it().channel && it().value !== ALL ? " group" : ""}`}
                    value={it().value}
                    label={it().name}
                    style={{ "grid-row": String(it().row), "--d": String(it().depth) }}
                    onPointerEnter={() => setHot(it().value)}
                    onPointerLeave={() => setHot("")}
                  >
                    <span class="ab-nm" dir="auto">{it().name}</span>
                    <Show when={it().channel?.pinned && g.label?.text !== "Pinned"}>
                      <Ic i="i-pin" class="ab-i ab-pin" />
                    </Show>
                    <span class={{ "ab-ct": true, num: true, unread: it().unread > 0 }}>
                      {it().unread > 0 ? (it().unread > 999 ? "999+" : num(it().unread)) : it().count ? num(it().count) : ""}
                    </span>
                    <Show when={it().unread > 0}>
                      <span class="sr"> unread</span>
                    </Show>
                  </ListboxItem>
                )}
              </For>
            </ListboxGroup>
          )}
        </For>
      </Listbox>
      <For each={items().filter((it) => it.channel)} keyed={(it) => `${it.value}:${it.row}`}>
        {(it) => (
          <PopoverTrigger
            controller={menu}
            payload={it().value}
            class={hot() === it().value ? "ab-more on" : "ab-more"}
            style={{ "grid-row": String(it().row) }}
            aria-label={`Options for #${it().value}`}
            onPointerEnter={() => setHot(it().value)}
            onPointerLeave={() => setHot("")}
          >
            <Ic i="i-more" class="ab-i" />
          </PopoverTrigger>
        )}
      </For>
      <Popover controller={menu} onPayloadChange={(p: unknown) => setMenuFor(String(p ?? ""))} onOpenChange={(o: boolean) => o && setMenuFor(String(menu.getPayload() ?? ""))}>
        <PopoverContent class="upop ab-menu" side="bottom" align="end" sideOffset={4} collisionPadding={8}>
          <Show when={byPath().get(menuFor())}>
            {(c) => (
              <>
                <PopoverTitle class="sr">#{menuFor()}</PopoverTitle>
                <Show
                  when={!c().archived}
                  fallback={
                    <PopoverClose class="ab-mi" onClick={() => props.actions.archive(menuFor(), false)}>
                      Restore
                    </PopoverClose>
                  }
                >
                  <PopoverClose class="ab-mi" onClick={() => props.actions.pin(menuFor(), !c().pinned)}>
                    {c().pinned ? "Unpin" : "Pin"}
                  </PopoverClose>
                  <PopoverClose class="ab-mi" onClick={() => props.actions.mute(menuFor(), !c().muted)}>
                    {c().muted ? "Unmute" : "Mute"}
                  </PopoverClose>
                  <PopoverClose class="ab-mi" onClick={() => props.actions.archive(menuFor(), true)}>
                    Archive
                  </PopoverClose>
                </Show>
              </>
            )}
          </Show>
        </PopoverContent>
      </Popover>
    </div>
  );
}
