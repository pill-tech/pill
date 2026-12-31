// The files an ask pins or a notice delivers, one at a time: a line of tabs over one viewer, in place of every file under
// the last at its full height. Every file is read as the ask opens (`AskPin.tsx`), so a tab shows its file at once, and stays
// as it was left (its scroll, its notes, an edit not saved yet). One file has no tabs.

import { For } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { isPictureType } from "../deliverables/adapters/routing";

export type FileTab = { id: string; name: string; media: string };

const ICONS: ReadonlyArray<[RegExp, string]> = [
  [/csv|sheet|excel/, "i-tbl"],
  [/^video\//, "i-play"],
];
export const fileIcon = (media: string): string => (isPictureType(media) ? "i-img" : (ICONS.find(([re]) => re.test(media))?.[1] ?? "i-doc"));

export function FileTabs(props: { files: readonly FileTab[]; at: string | null; label: string; panel: (id: string) => string; onPick: (id: string) => void }): JSX.Element {
  let line: HTMLDivElement | undefined;
  /** Left and Right move along the tabs, Home and End to their ends; theirs, never a Quick review's own steps. */
  const onKey = (e: KeyboardEvent) => {
    const n = props.files.length;
    const at = props.files.findIndex((f) => f.id === props.at);
    const back = getComputedStyle(e.currentTarget as Element).direction === "rtl" ? "ArrowRight" : "ArrowLeft";
    const to = e.key === "Home" ? 0 : e.key === "End" ? n - 1 : e.key === back ? (at - 1 + n) % n : e.key === "ArrowLeft" || e.key === "ArrowRight" ? (at + 1) % n : -1;
    if (to < 0 || e.metaKey || e.ctrlKey || e.altKey) return;
    e.preventDefault();
    e.stopPropagation();
    props.onPick(props.files[to]!.id);
    queueMicrotask(() => line?.querySelector<HTMLElement>('[aria-selected="true"]')?.focus());
  };
  return (
    <div class="aft" role="tablist" aria-label={props.label} data-scroll-x="" ref={(el) => (line = el)} onKeyDown={onKey}>
      <For each={props.files}>
        {(f) => (
          <button type="button" role="tab" class="aft-t" aria-selected={props.at === f.id ? "true" : "false"} aria-controls={props.panel(f.id)} tabindex={props.at === f.id ? 0 : -1} title={f.name} onClick={() => props.onPick(f.id)}>
            <Ic i={fileIcon(f.media)} class="ic s" />
            <span class="aft-n">{f.name}</span>
          </button>
        )}
      </For>
    </div>
  );
}
