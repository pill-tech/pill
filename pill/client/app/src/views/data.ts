// The Views, pinned Deliverables and pinned Wiki docs the device's copy holds (`sidebar_page`, manifests only), read
// once for every screen that draws them, and the ways to one: its address, opened. A pinned Wiki doc opens the doc in
// its project's Wiki, at the doc's live slug (read from the synced `wiki_page` rows by its id, so a doc moved in the
// Wiki keeps its pin); while that slug is not known here it opens at its own address, which leads on to the doc.

import { createMemo } from "solid-js";
import type { Accessor } from "solid-js";
import { useRows, useRowsLoaded } from "../sync";
import { go, place, type Place } from "../route";
import { projectWiki, wikiPlace } from "../wiki/scope";
import { isWikiPin, viewsOf, type ViewRow, type WikiDocState } from "./model";

/** Every View and pin this member sees, wherever it sits. */
export function useViews(): Accessor<ViewRow[]> {
  const rows = useRows("sidebar_page", () => ({ kind: "sidebar_page" }));
  return createMemo(() => viewsOf(rows()));
}

/** Every View, and whether the device's copy has read them yet (a screen says "not found" only once it has). */
export function useViewsLoaded(): { views: Accessor<ViewRow[]>; loaded: Accessor<boolean> } {
  const { rows, loaded } = useRowsLoaded("sidebar_page", () => ({ kind: "sidebar_page" }));
  return { views: createMemo(() => viewsOf(rows())), loaded };
}

/** The place a View or a pin opens at: its own sidebar's scope, by its slug; `customize`, its panel open beside it. */
export const viewPlace = (v: Pick<ViewRow, "project" | "slug">, params?: Record<string, string>, customize = false): Place => ({
  project: v.project ?? null,
  screen: { kind: "view", slug: v.slug, ...(params && Object.keys(params).length ? { params } : {}), ...(customize ? { customize: true as const } : {}) },
});

/** A sidebar's `All views`. */
export const viewsPlace = (project: string | null): Place => ({ project, screen: { kind: "views" } });

/** The live slug of each of a project's Wiki docs, by its id (archived docs too): what a pinned Wiki doc opens at. */
export type WikiSlugs = ReadonlyMap<string, string>;

/**
 * A project's Wiki docs' slugs, by id, kept current. The same list the sidebar's Wiki row and the Wiki watch (`where:
 * project`), so it costs no second subscription; none for Home, whose sidebar pins no Wiki doc.
 */
export function useWikiSlugs(project: () => string | null): Accessor<WikiSlugs> {
  const rows = useRows("wiki_page", () => (project() ? { kind: "wiki_page", where: { project: project()! } } : null));
  return createMemo(() => {
    const out = new Map<string, string>();
    const p = project();
    for (const r of rows()) if (typeof r.id === "string" && typeof r.slug === "string" && r.slug && r.project === p) out.set(r.id, r.slug);
    return out;
  });
}

/**
 * A project's Wiki docs as the device's copy holds them (the same list as [`useWikiSlugs`], so no second subscription;
 * none with no project): whether it has been read yet, and the live docs. Read with
 * [`wikiDocBlocksPin`], a doc is pinned only once it is known live (#36990): never while the list is still coming.
 */
export function useWikiDocState(project: () => string | null): Accessor<WikiDocState> {
  const { rows, loaded } = useRowsLoaded("wiki_page", () => (project() ? { kind: "wiki_page", where: { project: project()! } } : null));
  return createMemo(() => {
    const live = new Set<string>();
    for (const r of rows()) if (typeof r.id === "string" && r.archived !== true) live.add(r.id);
    return { loaded: loaded(), live };
  });
}

export { wikiDocBlocksPin } from "./model";
export type { WikiDocState } from "./model";

/** Where a pinned Wiki doc opens: the doc in its project's Wiki, at its live slug. */
export const wikiPinPlace = (project: string, slug: string): Place => wikiPlace(projectWiki(project), { slug });

/** A row opened: a View or a pinned Deliverable at its own address; a pinned Wiki doc in the Wiki, when its slug is known. */
export function openView(v: Pick<ViewRow, "project" | "slug"> & Partial<Pick<ViewRow, "wiki_page">>, slugs?: WikiSlugs): void {
  const slug = v.wiki_page && v.project ? slugs?.get(v.wiki_page) : undefined;
  go(slug && v.project ? wikiPinPlace(v.project, slug) : viewPlace(v));
}
export const openViews = (project: string | null): void => go(viewsPlace(project));

/**
 * The View or pin open now, by its id: the sidebar marks its row. A pinned Wiki doc is open while its
 * doc is, in its own project's Wiki (`slugs`, its project's docs).
 */
export function useOpenView(views: Accessor<ViewRow[]>, slugs?: Accessor<WikiSlugs>): Accessor<string | null> {
  return createMemo(() => {
    const p = place();
    if (p.screen.kind === "wiki") {
      const at = p.screen.slug;
      if (!slugs || !at || p.screen.contact || !p.project) return null;
      const known = slugs();
      return views().find((v) => isWikiPin(v) && v.status === "pinned" && v.project === p.project && known.get(v.wiki_page!) === at)?.id ?? null;
    }
    if (p.screen.kind !== "view") return null;
    const slug = p.screen.slug;
    return views().find((v) => v.slug === slug && (v.project ?? null) === (p.project ?? null))?.id ?? null;
  });
}
