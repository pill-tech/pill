// An integration's Access, by place (a project, or Personal & Home): the places whose access stands apart, a row each,
// then the ones all given the same as one row that says how many and unfolds in place (S8). With few places, or
// none alike, every place has its own row. Access alone: who may use it, and at what level.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../../ui";
import { LRow, LRows } from "../DetailParts";
import { LWords } from "../Form";
import type { PlaceRef } from "./AccessSheet";
import { accessInRow } from "./catalog";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";

/** Fewer places than this are all shown; fewer alike than `ALIKE` are never put together. */
const MANY = 7;
const ALIKE = 4;

/** A place, its access in words, and what that access is (`accessKey`): two places are alike by what it is alone. */
export interface PlaceAccess {
  pl: PlaceRef;
  says: string;
  alike: string;
}

/** The places that stand apart, and the ones given the same: the largest set of places with one access. */
export function accessGroups(places: readonly PlaceAccess[]): { apart: PlaceAccess[]; same: PlaceAccess[]; says: string } {
  const by = new Map<string, number>();
  for (const x of places) by.set(x.alike, (by.get(x.alike) ?? 0) + 1);
  const [most, n] = [...by].sort((a, b) => b[1] - a[1])[0] ?? ["", 0];
  if (places.length < MANY || n < ALIKE) return { apart: [...places], same: [], says: "" };
  const same = places.filter((x) => x.alike === most);
  return { apart: places.filter((x) => x.alike !== most), same, says: same[0]!.says };
}

/** "14 projects and Personal & Home": a place that is no project is named, never counted as one. */
const whoWords = (same: ReadonlyArray<{ pl: PlaceRef }>, others: boolean): string => {
  const n = same.filter((x) => x.pl.key !== "home").length;
  const home = same.find((x) => x.pl.key === "home");
  const projects = t(others ? (n === 1 ? "settingsInline.accessRows.otherProjects.yesOne" : "settingsInline.accessRows.otherProjects.yesMany") : (n === 1 ? "settingsInline.accessRows.otherProjects.noOne" : "settingsInline.accessRows.otherProjects.noMany"), { n });
  return home ? t("settingsInline.accessRows.and", { projects, name: home.pl.name }) : projects;
};

export function AccessRows(props: {
  of: string;
  places: readonly PlaceRef[];
  says: (pl: PlaceRef) => string;
  alike: (pl: PlaceRef) => string;
  /** `row`: the place's row as it is drawn when asked, or the row it is folded into. */
  onOpen: (pl: PlaceRef, row: () => HTMLElement | null) => void;
}): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const g = createMemo(() => accessGroups(props.places.map((pl) => ({ pl, says: props.says(pl), alike: props.alike(pl) }))));
  let list: HTMLUListElement | undefined;
  const rowOf = (key: string): HTMLElement | null =>
    list?.querySelector<HTMLElement>(`[data-acc-place="${CSS.escape(key)}"] > button`) ?? list?.querySelector<HTMLElement>(".um-int-acc-g") ?? list?.querySelector<HTMLElement>("button") ?? null;
  // A place given something else leaves one list for the other, its row drawn anew: the keyboard on it goes along. Read
  // in the first half, before the change is written to the page.
  createEffect(
    () => {
      g();
      const at = document.activeElement;
      return { on: at && list?.contains(at) ? (at.closest("[data-acc-place]")?.getAttribute("data-acc-place") ?? "") : null };
    },
    ({ on }) => {
      const at = document.activeElement;
      if (on !== null && (!at || at === document.body)) rowOf(on)?.focus();
    },
  );
  const Place = (p: { x: PlaceAccess; under?: boolean }) => (
    <LRow
      name={p.x.pl.name}
      class={p.under ? "um-int-acc-u" : undefined}
      line={accessInRow(p.x.says).line}
      value={accessInRow(p.x.says).value}
      label={p.x.says ? t("settingsInline.accessRows.in", { of: props.of, name: p.x.pl.name, says: p.x.says }) : undefined}
      data={{ "data-acc-place": p.x.pl.key }}
      onOpen={() => {
        const key = p.x.pl.key;
        props.onOpen(p.x.pl, () => rowOf(key));
      }}
    />
  );
  return (
    <LRows label={t("settingsInline.accessRows.accessPlace")} ref={(el) => (list = el)}>
      <For each={g().apart} keyed={(x) => x.pl.key}>
        {(x) => <Place x={x()} />}
      </For>
      <Show when={g().same.length}>
        <li>
          <button type="button" class="us-row um-int-acc-g" aria-expanded={open() ? "true" : "false"} onClick={() => setOpen(!open())}>
            <LWords name={whoWords(g().same, g().apart.length > 0)} line={accessInRow(g().says).line} />
            <span class="us-row-e">
              <Show when={accessInRow(g().says).value}>{(v) => <span class="us-row-v">{v()}</span>}</Show>
              <Ic i="i-down" class="ic s" />
            </span>
          </button>
        </li>
        <Show when={open()}>
          <For each={g().same} keyed={(x) => x.pl.key}>
            {(x) => <Place x={x()} under />}
          </For>
        </Show>
      </Show>
    </LRows>
  );
}
