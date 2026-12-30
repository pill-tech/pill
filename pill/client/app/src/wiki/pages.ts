// A project's Wiki docs as rows, cut to what the sidebar, the Views and a doc's name elsewhere read of them (`Wiki.tsx`
// itself reads the whole rows).

import type { Accessor } from "solid-js";
import type { ListSpec, Row } from "@pill/sync";
import { the, usePicksLoaded } from "../sync";

/**
 * What is read of a Wiki doc away from the Wiki: where it is (`project`, `slug`, `archived`), its name (a chip, a Back
 * label) and how fresh (`freshness.ts` `Dated`). Never its body: a project holds hundreds of docs, and a list snapshot
 * of these few fields is one subscription, where the whole rows were one each. One list for all who read it: the copy
 * shares a snapshot only between those that ask for the same fields.
 */
export const WIKI_PICKED: string[] = ["project", "slug", "title", "archived", "needs_review", "stale_reason", "verified_at"];

const spec = (project: string): ListSpec => ({ kind: "wiki_page", where: { project } });

/** A project's pages (`WIKI_PICKED` of each, and its `id`), archived ones too, kept current, and whether they are in. */
export function useWikiPagesLoaded(project: () => string | null): { rows: Accessor<Row[]>; loaded: Accessor<boolean> } {
  return usePicksLoaded(() => (project() ? spec(project()!) : null), WIKI_PICKED);
}

/** A project's pages (`WIKI_PICKED` of each, and its `id`), archived ones too, kept current. */
export function useWikiPages(project: () => string | null): Accessor<Row[]> {
  return useWikiPagesLoaded(project).rows;
}

/**
 * The pages of a project whose list a screen holds now (its sidebar's), read at once: none while no screen does. What
 * names a doc with no watch of its own, as the whole rows the sidebar held did.
 */
export function heldWikiPages(project: string | null | undefined): Row[] {
  if (!project) return [];
  const held = the().picks(spec(project), WIKI_PICKED);
  return held ? held.keys.map((id) => ({ ...held.picked[id], id }) as Row) : [];
}

/** One of them, by its id. */
export function heldWikiPage(project: string | null | undefined, id: string): Row | undefined {
  if (!project) return undefined;
  const picked = the().picks(spec(project), WIKI_PICKED)?.picked;
  return picked && Object.hasOwn(picked, id) ? ({ ...picked[id], id } as Row) : undefined;
}
