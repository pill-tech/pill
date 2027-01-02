// The rows a reach is read with, and what reaches a thread, with no page: the composer asks these, so the pickers and
// the Access section (`Reach.tsx`) come only with what draws them. Never import one from here.

import { createEffect, createMemo } from "solid-js";
import type { Accessor } from "solid-js";
import { coversThread, reachOf, reachingWork } from "@pill/sync";
import type { Reaching, Row } from "@pill/sync";
import { hydrator, link, useReachParents, useRows, useRowsOf, workingSetActive } from "../sync";
import { useSharedRows } from "../thread/sharedRows";
import { str } from "../ui";
import { parentStateFrom, resolveThreadReaching, sameReaching } from "./threadReach";
import "../i18n/catalogs/en/fleet";
import { t } from "../i18n/t";

/** By name, as a list ordered by `name` has them (the sync package's `comparer`): no locale, then by id. */
const byName = (a: Row, b: Row): number => {
  const [x, y] = str(a.name) === str(b.name) ? [str(a.id), str(b.id)] : [str(a.name), str(b.name)];
  return x < y ? -1 : x > y ? 1 : 0;
};

/** The rows a reach reads, kept current: projects, compartments, threads and lines. */
export function useReachRows() {
  const projects = useRows("project", () => ({ kind: "project", order: [{ field: "name" }] }));
  // The list every pane shares comes in no order: the pickers list these by name.
  const sharedCompartments = useSharedRows("compartment").rows;
  const compartments = createMemo(() => [...sharedCompartments()].sort(byName));
  const byId = createMemo(() => new Map([...projects(), ...compartments()].map((r) => [str(r.id), r])));
  const look = {
    project: (id: string) => byId().get(id),
    compartment: (id: string) => byId().get(id),
  };
  const name = {
    project: (id: string) => str(byId().get(id)?.name) || t("fleet.reachRows.project"),
    compartment: (id: string) => str(byId().get(id)?.name) || t("fleet.reachRows.compartment"),
  };
  return { projects, compartments, look, name };
}

/**
 * The chosen Home threads, kept current, each one the working set lacks asked for by id (`hydrator`), so a thread named
 * long ago never reads "Untitled". Keyed on a memo of the line and the ids: a busier row never asks again.
 */
export function useChosenThreads(ids: () => readonly string[]): () => Map<string, Row> {
  const keys = createMemo(() => [...ids()], { equals: (a, b) => a.length === b.length && a.every((x, i) => x === b[i]) });
  const rows = useRowsOf("thread", keys);
  const want = createMemo(() => (workingSetActive() && keys().length ? `${link()}\u0000${keys().join(",")}` : ""));
  createEffect(want, (w) => {
    if (!w) return;
    for (const id of w.slice(w.indexOf("\u0000") + 1).split(",")) if (id) hydrator.want("thread", id);
  });
  return createMemo(() => new Map(rows().map((r) => [str(r.id), r] as const)));
}

/**
 * A project's work as a reach sees it, read from the device's rows, and whether a row's reach covers it. A thread's own
 * reach is `useThreadReaching`'s: it watches the thread's parents as they come.
 */
export function useReaching() {
  const { look } = useReachRows();
  const ofProject = (project: string | null): Reaching => reachingWork(project, look);
  return { ofProject, covers: (row: Row | undefined, at: Reaching) => coversThread(reachOf(row), at) };
}

/**
 * A thread's reach, kept current as its parents come (`useReachParents`, up to `ROOT_DEPTH`), for the composer's
 * picker. `incomplete`: a parent has not come yet, or is none the device holds, so the picker reads the hub's
 * `reaching` where it has it. `pending`: only the first of these, so the reach is the loaded part's and still says what
 * it reaches; a missing parent's fails closed. With no thread, the work of `fallbackProject`.
 */
export function useThreadReaching(thread: () => Row | null | undefined, fallbackProject: () => string | null): Accessor<{ reaching: Reaching; incomplete: boolean; pending: boolean }> {
  const { look } = useReachRows();
  const parents = useReachParents(thread);
  return createMemo(
    () => {
      const t = thread();
      if (!t) return { reaching: reachingWork(fallbackProject(), look), incomplete: false, pending: false };
      const r = resolveThreadReaching(t, parentStateFrom(parents(), str(t.id)), look);
      return { reaching: r.reaching, incomplete: r.loading || r.missing, pending: r.loading };
    },
    { equals: (a, b) => a.incomplete === b.incomplete && a.pending === b.pending && sameReaching(a.reaching, b.reaching) },
  );
}
