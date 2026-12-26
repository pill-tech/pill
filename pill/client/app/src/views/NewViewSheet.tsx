// New view (Sidebar Pages S4, Surface 2): what a new View may start from, as six shapes, or nothing at all. Each opens
// the same unsent brief (`newViewBrief`), worded for its shape: nothing is made here and nothing is ever sent.

import { For } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Sheet } from "../kit/Sheet";
import { Btn } from "../kit/Button";
import { discussBrief } from "../route";
import { ViewIcon } from "./SidebarSlot";
import { STARTERS, newViewBrief, type Starter } from "./briefs";

/** The shapes, each a press to its brief: in the sheet, and in All views while it is empty. */
export function Starters(props: { onPick: (s: Starter) => void }): JSX.Element {
  return (
    <ul class="vw-starts" aria-label="Start from">
      <For each={STARTERS as Starter[]}>
        {(s) => (
          <li>
            <button type="button" class="vw-start" onClick={() => props.onPick(s)}>
              <ViewIcon name={s.icon} />
              <span class="vw-start-t">
                <span class="vw-ln">{s.title}</span>
                <span class="vw-start-h">{s.holds}</span>
              </span>
            </button>
          </li>
        )}
      </For>
    </ul>
  );
}

export function NewViewSheet(props: { open: boolean; project: string | null; projectName: string | null; onClose: () => void }): JSX.Element {
  const start = (s: Starter | null) => {
    props.onClose();
    discussBrief(newViewBrief(props.project, props.projectName, s));
  };
  return (
    <Sheet open={props.open} title="New view" onClose={props.onClose} class="vw-sheet vw-new" foot={<Btn onClick={() => start(null)}>Start blank</Btn>}>
      <Starters onPick={start} />
    </Sheet>
  );
}
