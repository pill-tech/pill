// Names a screen says for what it shows, kept for the session: what the device's copy never holds (a deliverable, a
// sub-agent's run) or lets go of (an answered ask, a closed task, a dismissed notice, a thread's parent not synced here).
// A crumb and Back read a name here once the copy has none (`backLabel.ts` `liveNames`, `breadcrumbs.ts`). A leaf: it
// imports nothing of the app that runs, so any screen names what it shows with no cycle.

import { createEffect, createMemo, createSignal } from "solid-js";
import type { Place } from "../route";
import { onHubSwitch } from "./hubSwitch";

/** How many names are kept: the one said longest ago goes first. */
export const NAMES_KEPT_MOST = 500;

type Said = ReadonlyMap<string, { name: string; by: object }>;
const [said, setSaid] = createSignal<Said>(new Map(), { ownedWrite: true });
// Another hub's things are none of this one's.
onHubSwitch(() => void setSaid(() => new Map()));

/** What a name is kept by: the thing a place opens, whatever project or view of it the address says. */
export function nameKey(p: Place): string {
  const s = p.screen;
  switch (s.kind) {
    case "thread":
      return s.run ? `run ${s.id} ${s.run}` : `thread ${s.id}`;
    case "needs":
      return s.ask ? `ask ${s.ask}` : s.notice ? `notice ${s.notice}` : "";
    case "deliverable":
      return `deliverable ${s.id}`;
    case "outcome":
      return s.item ? `item ${s.item}` : `outcome ${s.id}`;
    case "runs":
      return s.id ? `routine ${s.id}` : "";
    case "assistant":
      return s.sel ? `assistant ${s.sel}` : "";
    default:
      return "";
  }
}

/** The name last said for what `p` opens, read as a signal; empty when none was. */
export const saidName = (p: Place): string => {
  const key = nameKey(p);
  return key ? (said().get(key)?.name ?? "") : "";
};

/**
 * Names what `p` opens (a run by its task, a deliverable by its file's name, an ask by its title), kept while the app is
 * open: said again, the newest stands. The function returned takes the name back, unless another said it since; most
 * screens leave it, so a crumb or a Back to them reads it after they are gone. An empty name says nothing.
 */
export function nameCrumb(p: Place, name: string): () => void {
  const key = nameKey(p);
  const words = name.replace(/\s+/g, " ").trim();
  if (!key || !words) return () => {};
  const by = {};
  setSaid((m) => {
    const next = new Map(m);
    next.delete(key);
    next.set(key, { name: words, by });
    while (next.size > NAMES_KEPT_MOST) next.delete(next.keys().next().value!);
    return next;
  });
  return () =>
    void setSaid((m) => {
      if (m.get(key)?.by !== by) return m;
      const left = new Map(m);
      left.delete(key);
      return left;
    });
}

/**
 * Names what a surface shows while it shows it, by the row's own id (`read`), never the one its address has moved on to.
 * Said again as either changes: the next thing shown in place may be called just what the last one was.
 */
export function useCrumbName(screen: (id: string) => Place["screen"], read: () => readonly [id: string, name: string]): void {
  const now = createMemo(read, { equals: (a, b) => a[0] === b[0] && a[1] === b[1] });
  createEffect(now, ([id, name]) => {
    if (id) nameCrumb({ project: null, screen: screen(id) }, name);
  });
}
