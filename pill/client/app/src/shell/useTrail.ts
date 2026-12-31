// The trail of the screen the main pane shows, kept current (wiki ux/structured-breadcrumbs, "resolver"): read from the
// frame shown (`shownPlace`, `shownUnder`), never the address moving under it, so a header keeps its trail while a move
// waits on its thread. The rules are `breadcrumbs.ts`'s.
//
// A thread's parents may not be on this device. The thread's own row names the one above it, so its crumb is there at once
// as "Thread", its link working; one read of the hub (`threadsAbove`) then names the whole chain in place, and one the hub
// no longer has is left out. A trail through an ask or a task may hold threads of two lineages: one read for each, since
// the hub answers for the thread asked about alone.

import { createEffect, createMemo, untrack, type Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import { firstPlace, hashOf, phone, withoutPanel, type Place, type Under } from "../route";
import { link, the, threadsAbove, useRows } from "../sync";
import { threadOrFetched } from "../paging";
import { indexThread, lineageUp } from "../thread/lineage";
import { useParked } from "../thread/parked";
import { aboveOf, crumbAt, hubNow, isCrumbOf, learnAbove, liveRows, nameCrumb, pinnedPage, stepsHere, trailDrawn, trailIn, trailOf, type Above, type Crumb, type Frame, type Rows } from "./breadcrumbs";
import { docked } from "./dock";
import { inboxBeside } from "./inboxSplit";
import { overviewOffered } from "../project/overviewOffered";
import { isPopoutWindow } from "./popoutDesktop";
import { sidebarOff } from "./SidebarResize";
import { shownPlace, shownUnder } from "./shownPlace";

export interface TrailOptions {
  /** What only the screen itself knows of what stands beside it (the Assistant's list, the wiki's tree, a split pane). */
  frame?: () => Partial<Frame>;
  /** Another screen than the one shown (the list a task is open beside), under its default parent; null: the one shown. */
  at?: () => Place | null | undefined;
  /** A split's second pane: the way back to a pop-out's first screen is the other pane's. */
  second?: boolean;
  /**
   * The steps between the address and what is drawn, for a screen opened in place with no address of its own (a routine's
   * run, its form, a file attached to a new channel): root first, the shown address's own screen the first of them.
   */
  here?: () => readonly Above[];
}

export interface Trail {
  /** Every screen above, root first, as this pane holds them: what the full path lists. */
  all: Accessor<Crumb[]>;
  /** The same, or none while every one of them is on screen beside the pane: what the header draws. */
  drawn: Accessor<Crumb[]>;
}

/** The screen shown, as a trail names it. */
const shownScreenOf = (): Place => screenOf(shownPlace());

/** Off a phone `/lineage` opens a panel beside its thread, `/customize` one beside its View, and Compare is a way to see a file: none is a screen of its own. */
function screenOf(p: Place): Place {
  const c = p.screen;
  if (c.kind === "thread" && c.lineage && !phone()) return { project: p.project, screen: { kind: "thread", id: c.id, ...(c.run ? { run: c.run } : {}) } };
  return withoutPanel(p);
}

const crumbKey = (c: Crumb): string => [c.key, c.label, c.pending, c.icon.kind === "project" ? `p ${c.icon.id}` : c.icon.i].join("\u0000");
const sameTrail = (a: readonly Crumb[], b: readonly Crumb[]): boolean => a.length === b.length && a.every((c, i) => crumbKey(c) === crumbKey(b[i]!) && c.run === b[i]!.run);

/** One lineage on the way up: the thread to ask the hub about, and those of it this device answered it does not hold. */
export interface MissingAbove {
  ask: string;
  missing: string[];
}

/**
 * The threads on the way up from `p` this device does not hold, by lineage: each thread with those above it by their own
 * rows. A thread reached another way (the ask a discussion was opened under, a task) starts a lineage of its own.
 */
export function threadsMissing(p: Place, under: Under | null, rows: Rows): MissingAbove[] {
  const lineages: Array<{ ask: string; next: string | null; missing: string[] }> = [];
  const seen = new Set<string>();
  for (const x of [p, ...aboveOf(p, under, rows)]) {
    if (x.screen.kind !== "thread" || seen.has(x.screen.id)) continue;
    const id = x.screen.id;
    seen.add(id);
    const row = rows.row("thread", id);
    let line = lineages.find((l) => l.next === id);
    if (!line) lineages.push((line = { ask: id, next: null, missing: [] }));
    line.next = lineageUp(row, (up) => rows.row("thread", up) ?? null);
    if (row === null && !rows.gone?.(id)) line.missing.push(id);
  }
  return lineages.filter((l) => l.missing.length).map(({ ask, missing }) => ({ ask, missing }));
}

/** What `threads.index` says a thread came from: its kind alone, never the routine or the contact. */
const originKind = (e: unknown): unknown => (e as { lineage?: { origin_kind?: unknown } } | null)?.lineage?.origin_kind;

/**
 * Reads the threads above `ask` and tells the trail what there is: `missing` are those of its own lineage. A topmost one
 * a routine or a contact started stands under that, which only its own row names, so it is read too. One the hub answers
 * without is gone once its own read finds nothing either (a thread of another project a discussion began in is there, but
 * above none here). Nothing is kept of an answer that comes once the app is on another hub.
 */
export async function readAbove(ask: string, missing: readonly string[]): Promise<void> {
  const hub = hubNow();
  const read = (id: string) => threadOrFetched(the(), id).catch(() => null);
  const [entries, own] = await Promise.all([threadsAbove(ask), missing.includes(ask) ? read(ask) : null]);
  if (hub !== hubNow()) return;
  const rows = new Map<string, Row>();
  const byId: string[] = [];
  for (const e of entries) {
    const t = indexThread(e);
    if (!t) continue;
    if (t.title) nameCrumb({ project: null, screen: { kind: "thread", id: t.thread } }, t.title);
    rows.set(t.thread, { id: t.thread, project: t.project, parent: t.parent ? { thread: t.parent } : null });
    if (!t.parent && (originKind(e) === "routine" || originKind(e) === "channel")) byId.push(t.thread);
  }
  byId.push(...missing.filter((id) => id !== ask && !rows.has(id)));
  const found = byId.length ? await Promise.all(byId.map(read)) : [];
  if (hub !== hubNow()) return;
  for (const row of [own, ...found]) {
    if (!row || typeof row.id !== "string") continue;
    if (typeof row.title === "string") nameCrumb({ project: null, screen: { kind: "thread", id: row.id } }, row.title);
    rows.set(row.id, row);
  }
  // The thread asked about is never among those above it: only its own read says whether it is there.
  learnAbove(
    [...rows.values()],
    missing.filter((id) => id !== ask),
  );
}

/**
 * The reads on their way: a trail drawn again meanwhile (another lineage answered, a second pane) asks for none twice.
 * Each by what it is missing too: a thread found missing while one is on its way is asked about in its turn.
 */
const reading = new Set<string>();
function readOnce(m: MissingAbove): void {
  const key = JSON.stringify([hubNow(), link(), m]);
  if (reading.has(key)) return;
  reading.add(key);
  void readAbove(m.ask, m.missing)
    .catch(() => {})
    .finally(() => reading.delete(key));
}

export function useTrail(opts: TrailOptions = {}): Trail {
  const samePlace = (a: Place | null, b: Place | null) => JSON.stringify(a) === JSON.stringify(b);
  // In a thread's pane kept out of sight the screen shown is another's: the trail stays as it was, and nothing is read
  // for it, until the pane is back.
  const parked = useParked();
  const other = createMemo(() => opts.at?.() ?? null, { equals: samePlace });
  const at = createMemo<Place>((was) => (was && parked() ? was : screenOf(other() ?? shownPlace())), { equals: samePlace });
  const under = () => (other() ? null : shownUnder());
  // Watched while a View is shown: whether it stands in the sidebar says where it lives.
  const pages = useRows("sidebar_page", () => (at().screen.kind === "view" ? { kind: "sidebar_page" } : null));
  const rows: Rows = { ...liveRows, pinned: (slug, project) => pages().some((r) => pinnedPage(r, slug, project)) };
  /** The screen a pop-out was opened on, while another is shown. */
  const backToFirst = (): Crumb | null => {
    const first = firstPlace();
    if (opts.second || !first || hashOf(first) === hashOf(at()) || hashOf(first) === hashOf(shownPlace())) return null;
    const c = crumbAt(first, rows);
    // The same screen seen another way (a file compared) is no way up from itself.
    return isCrumbOf(c, at()) ? null : c;
  };
  const frame = (): Frame => {
    const popout = isPopoutWindow();
    return {
      phone: phone(),
      ...(!phone() && !popout && !sidebarOff() ? { sidebar: shownPlace().project } : {}),
      inbox: inboxBeside(),
      ...(at().screen.kind === "outcome" && overviewOffered() ? { unlisted: true } : {}),
      ...(popout ? { popout: { first: firstPlace(), back: backToFirst() } } : {}),
      ...opts.frame?.(),
    };
  };
  /** With nothing above it in any case: the screen a pop-out was opened on, and on a phone one of Home's own with the dock under it. */
  const top = (): boolean => {
    const first = isPopoutWindow() ? firstPlace() : null;
    return (!!first && hashOf(first) === hashOf(at())) || (phone() && !isPopoutWindow() && !at().project && docked(at()));
  };
  const all = createMemo<Crumb[]>(
    (was) => {
      if (was && parked()) return was;
      if (top() && !opts.here?.().length) return [];
      const steps = opts.here?.() ?? [];
      const above = trailOf(at(), under(), rows);
      return trailIn(steps.length ? [...above, ...stepsHere(steps, rows)] : above, frame());
    },
    { equals: sameTrail },
  );
  const drawn = createMemo<Crumb[]>((was) => (was && parked() ? was : trailDrawn(all(), frame()) ? all() : []), { equals: sameTrail });
  // One read for each lineage, again only on a new line to the hub: one that failed is asked for then.
  const wanted = createMemo(
    () => {
      const all = parked() ? [] : threadsMissing(at(), under(), rows);
      return { all, key: all.length ? JSON.stringify([hubNow(), link(), all]) : "" };
    },
    { equals: (a, b) => a.key === b.key },
  );
  createEffect(wanted, ({ all }) => untrack(() => all.forEach(readOnce)));
  return { all, drawn };
}

/** The screen right above the one shown: where a screen that could not be drawn leads, by name. */
export const parentCrumb = (): Crumb | null => trailOf(shownScreenOf(), shownUnder(), liveRows).at(-1) ?? null;

/** The thread right above the screen shown, if one is: a line that says "in ‹thread›" under its trail need not. */
export function trailThread(): string | null {
  const up = parentCrumb()?.to?.screen;
  return up?.kind === "thread" ? up.id : null;
}
