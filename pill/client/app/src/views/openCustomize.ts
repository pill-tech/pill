// A row's way to its View's settings. Apart from data.ts, which the first screen loads: only a menu asks for this.

import { go, place } from "../route";
import { viewPlace } from "./data";
import type { ViewRow } from "./model";

/**
 * A View opened with its Customize panel, from a row's menu: the View first, then the panel on it, so Back closes the
 * panel before it leaves the View. The panel once the View's own move is made: one a screen asks about first (words not
 * saved in it) is made only as it is answered, and a move asked meanwhile is dropped.
 */
export function openCustomize(v: Pick<ViewRow, "project" | "slug">): void {
  const here = place();
  const on = here.screen.kind === "view" && here.screen.slug === v.slug && (here.project ?? null) === (v.project ?? null);
  const panel = () => go(viewPlace(v, on ? (here.screen as { params?: Record<string, string> }).params : undefined, true));
  if (on) panel();
  else go(viewPlace(v), { taken: () => queueMicrotask(panel) });
}
