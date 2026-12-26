// How old the data a View shows is, in its bar: read from the View's own datasets (`sidebar_page.read`), never from when
// the View was last edited (#50508 took that off the bar: it read as the age of live data). A View that keeps no dataset
// says nothing. A press opens About this view, where each dataset has its own line.

import { Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { read } from "../sync";
import { Ic, now } from "../ui";
import { dataNow, dataWord, datasetsOf, liveDatasets, whenWords, type ViewDataset, type ViewRow } from "./model";

/** How often an open View's data is asked after again: only while it is on screen, and only one that keeps any or may. */
const DATA_MS = 30_000;

/** A View's datasets while it is open and `on` (the hub offers them; nothing is asked before), and a way to ask again. */
export function useDatasets(view: Accessor<ViewRow>, on: Accessor<boolean>): { sets: Accessor<ViewDataset[]>; reload: () => Promise<void> } {
  const page = untrack(view).id;
  const [kept, setKept] = createSignal<ViewDataset[]>([]);
  const sets = createMemo(() => liveDatasets(kept(), view()));
  let heard = false;
  let gone = false;
  const reload = async () => {
    if (!untrack(on)) return;
    try {
      const got = datasetsOf(await read("sidebar_page.read", { page }));
      heard = true;
      if (!gone) setKept(got);
    } catch {
      // Not read now (offline, an older hub): what was last read stays, its age still counted from when it was filled.
    }
  };
  // Now, or once a welcome says it: a View kept on this device is drawn before one.
  createEffect(on, (offered) => {
    if (offered) void reload();
  });
  // One that keeps none is asked once. Until an answer is heard, or while its actions name one not filled yet, it goes on.
  const may = () => !heard || kept().length > 0 || view().actions.some((a) => a.dataset);
  const timer = setInterval(() => {
    if (document.visibilityState === "visible" && untrack(may)) void reload();
  }, DATA_MS);
  onCleanup(() => {
    gone = true;
    clearInterval(timer);
  });
  return { sets, reload };
}

/**
 * The bar's fact: `Data` and its age, or what is wrong first and then the age (`Refresh failed`, `Data 2 h ago`): the
 * age is always the data's own, never when a refresh failed.
 */
export function DataAge(props: { sets: readonly ViewDataset[]; onOpen: () => void }): JSX.Element {
  const at = createMemo(() => dataNow(props.sets));
  const word = () => (at()?.state === "fresh" ? "Data" : dataWord(at()?.state ?? "fresh"));
  const age = () => {
    const d = at();
    if (!d?.at) return "";
    const when = whenWords(d.at, now()).toLowerCase();
    return d.state === "fresh" ? when : `Data ${when}`;
  };
  return (
    <Show when={at()}>
      {(d) => (
        <button type="button" class="vw-data" data-state={d().state} aria-label={`${word()} ${age()}`.trim()} title="Data in this view" onClick={() => props.onOpen()}>
          <Show when={d().state === "failed"}>
            <Ic i="i-fault" class="u-ic" />
          </Show>
          <span class="vw-data-w">{word()}</span>
          <Show when={age()}>
            <span class="vw-data-at">{age()}</span>
          </Show>
        </button>
      )}
    </Show>
  );
}
