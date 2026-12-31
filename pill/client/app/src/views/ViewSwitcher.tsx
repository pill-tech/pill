// From one View to another without leaving for the list: a menu at the View's name with its sidebar's pinned rows in
// their order, the open one checked, and All views. On a phone, and with the sidebar folded, it is the only way across.
//
// Kept apart from `ViewScreen`, which mounts the View's frame and never reads the sidebar's list (#19528 Note 4): this
// is the app's own chrome, and nothing of it reaches the frame.

import { Show, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Menu, type MenuLine } from "../kit/Menu";
import { Ic } from "../ui";
import { ICON_NAMES } from "../sidebar-pages/icons";
import { ViewIcon } from "./ViewIcon";
import { iconOf, inScope, pinnedIn, titleOf } from "./model";
import { openView, openViews, useViews, useWikiSlugs } from "./data";
import "../i18n/catalogs/en/views";
import { t } from "../i18n/t";

/** The most rows the menu lists before All views, so that one is in sight at its foot with a finger's rows too: past it,
 * a list to search is the better way. */
const SWITCH_MOST = 7;
const ALL = "all-views";

export function ViewSwitcher(props: { id: string; project: string | null }): JSX.Element {
  const views = useViews();
  const slugs = useWikiSlugs(() => props.project);
  // The open one is always among them, in the last place when it is past the most.
  const rows = createMemo(() => {
    const all = pinnedIn(views(), props.project);
    const first = all.slice(0, SWITCH_MOST);
    const open = all.find((v) => v.id === props.id);
    return open && !first.includes(open) ? [...first.slice(0, -1), open] : first;
  });
  const total = () => views().filter((v) => inScope(v, props.project)).length;
  const items = (): MenuLine[] => [
    ...rows().map((v) => ({ value: v.id, label: titleOf(v), mark: <ViewIcon name={iconOf(v, ICON_NAMES)} own={v.own} class="vw-ic u-ic" place="u-menu-mark" />, checked: v.id === props.id })),
    "-",
    { value: ALL, label: t("views.screen.allViews"), icon: "i-layers", hint: String(total()) },
  ];
  const onItem = (value: string) => {
    if (value === ALL) return openViews(props.project);
    const v = rows().find((x) => x.id === value);
    if (v && v.id !== props.id) openView(v, slugs());
  };
  return (
    <Show when={rows().some((v) => v.id !== props.id)}>
      <Menu label={t("views.switcher.switchView")} triggerClass="u-ib vw-switch" trigger={<Ic i="i-down" class="u-ic" />} items={items()} onSelect={onItem} />
    </Show>
  );
}
