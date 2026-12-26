// What the composer's @ list can cite beside a tag (`feat:composer_ux_v2`): a thread, an outcome or a task, put in the
// words as the chip a drag makes. Offered as Attach reference offers them (`attach/Chips.tsx`): only what the hub lets the
// thread written to carry (`refScope`), never itself, an archived thread, a hidden check-in, or what is settled.

import type { Row } from "@pill/sync";
import type { PendingRef } from "../attach/format";
import { refScope } from "../attach/refScope";
import { outcomeWhere, pickableOutcomes } from "../outcome/pickable";
import { hubCheckIn } from "./messageable";

const s = (v: unknown): string => (typeof v === "string" ? v : "");

/** How many of a kind are offered: this project's own first, then the latest threads and open tasks, the first outcomes. */
export const CITE_READ = 60;
/** How many of them are this project's own where the rest would fill the others: a large project's never take every place. */
export const CITE_OWN = 40;
/** How many of a kind are shown before a name is typed. */
const CITE_FIRST = 3;

export interface Cite {
  /** The row's key in the list: never a tag's (`role:`, `model:`, `project:`). */
  key: string;
  ref: PendingRef;
  icon: string;
  /** Where it is, at the row's end. */
  where: string;
}
export interface CiteGroup {
  label: string;
  items: Cite[];
}

export interface CiteRows {
  /** Every thread read, the latest first: a helper's sealed work is found up its parents, however old they are. */
  threads: readonly Row[];
  outcomes: readonly Row[];
  /** Every open task read, the newest first. */
  items: readonly Row[];
  projects: readonly Row[];
  compartments: readonly Row[];
  /** The owner's assistant thread (`workspace.assistant_thread`). */
  ownAssistant?: string | null;
}

/** Whether a key of the @ list's is one of these, and not a tag's. */
export const isCiteKey = (key: string): boolean => key.startsWith("ref:");

/**
 * What the thread written to (`row`, or the new one started in `project`) can cite, by kind, with nothing for a kind that
 * has none: this project's own first, each kind else in the order it was read.
 */
export function citeGroupsOf(to: { project: string | null; row: Row | null; self?: string | null }, rows: CiteRows): CiteGroup[] {
  const nameOf = new Map(rows.projects.map((p) => [s(p.id), s(p.name)]));
  const scope = refScope({ project: to.project, threadRow: to.row }, { projects: rows.projects, compartments: rows.compartments, threads: rows.threads, ownAssistant: rows.ownAssistant ?? null });
  const near = (r: Row) => (s(r.project) === (to.project ?? "") ? 0 : 1);
  const cite = (kind: PendingRef["kind"], r: Row, icon: string, where: string): Cite => ({ key: `ref:${kind}:${s(r.id)}`, ref: { kind, id: s(r.id), title: s(r.title) }, icon, where });
  // The most offered, counted last, of those that may be cited: this project's own before the rest, so sixty newer ones
  // elsewhere never leave a sealed compartment's thread, or a project's, with none of its own; and never all of them its
  // own while there are others, so a name from another project is found from a project with hundreds.
  const offered = (list: readonly Row[]) => {
    const own = list.filter((r) => near(r) === 0);
    const rest = list.filter((r) => near(r) === 1);
    return [...own.slice(0, Math.max(CITE_OWN, CITE_READ - rest.length)), ...rest].slice(0, CITE_READ);
  };
  const threads = offered(rows.threads.filter((t) => s(t.title) && s(t.id) !== (to.self ?? null) && s(t.state) !== "archived" && !hubCheckIn((t.origin as Row | undefined)?.hidden) && scope.thread(t)));
  const outcomes = offered(pickableOutcomes(rows.outcomes).filter((o) => s(o.title) && scope.outcome(o)));
  const items = offered(rows.items.filter((i) => s(i.title) && !["closed", "dropped"].includes(s(i.state)) && scope.item(i)));
  return [
    { label: "Threads", items: threads.map((t) => cite("thread", t, "i-bubble", scope.where(t, nameOf))) },
    { label: "Outcomes", items: outcomes.map((o) => cite("outcome", o, "i-flag", outcomeWhere(nameOf.get(s(o.project)) ?? "", o.state))) },
    { label: "Tasks", items: items.map((i) => cite("item", i, "i-allow", nameOf.get(s(i.project)) ?? "Home")) },
  ].filter((g) => g.items.length > 0);
}

/**
 * What is offered now, in the order it was first shown (`was`): a thread spoken in or a task filed while the list is up
 * never moves a row from under the key or finger about to take it. One no longer offered goes; one come since is last of
 * its kind.
 */
export function heldOrder(was: readonly CiteGroup[], now: readonly CiteGroup[]): CiteGroup[] {
  const at = new Map(was.flatMap((g) => g.items).map((c, i) => [c.key, i]));
  const placeOf = (c: Cite) => at.get(c.key) ?? at.size;
  return now.map((g) => ({ ...g, items: [...g.items].sort((a, b) => placeOf(a) - placeOf(b)) }));
}

/**
 * Whether the `at`th row of a kind waits for a name: before one is typed, a few show what the list holds. It is in the
 * list all the same, unseen, and passed over by the keys (`Composer.tsx` `pastWaiting`): the menu shuts on a letter none of its rows has, so one put in
 * only once it matched would be too late, and Enter would send the words.
 */
export const citeWaits = (at: number, query: string): boolean => at >= CITE_FIRST && !query.trim();
