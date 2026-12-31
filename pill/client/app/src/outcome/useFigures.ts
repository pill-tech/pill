// How the open tasks of a project's outcomes stand (`figures.ts`), kept current: of the rows the device holds, and, on a
// working set, of what the hub counts of each outcome's tasks (`useCounts.ts`), read in the list's own order: the top
// settles first.

import { createMemo, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import { status, the, useRows, workingSetActive } from "../sync";
import { figureOf, heldBy, listsOf, rollUp } from "./figures";
import type { Figure } from "./figures";
import { stand } from "./stand";
import { useCounts } from "./useCounts";

export interface Figures {
  /** An outcome's, one of `tops`. */
  of: (outcome: string) => Figure;
  /** The tasks held in no outcome. */
  loose: () => Figure;
  /** Every open task held, whatever it is in. */
  owed: Accessor<Row[]>;
}

/** `outcomes`: every one of the project's, parts and settled ones too. `tops`: those a figure is drawn for, as listed. */
export function useFigures(project: () => string, outcomes: Accessor<Row[]>, tops: () => string[]): Figures {
  const items = useRows("item", () => ({ kind: "item", where: { project: project() } }));
  const owed = createMemo(() => items().filter((i) => i.state === "open" || i.state === "later"));
  const tallies = createMemo(() => {
    const me = status()?.member ?? null;
    return rollUp(outcomes(), owed(), (i) => stand(i, me));
  });
  const lists = createMemo(() => listsOf(outcomes(), tops()));
  // The copy holds every open task: a hub that keeps no working set, once caught up with. Before that nothing says so.
  const whole = createMemo<boolean>((was) => !workingSetActive() && (!!was || !!status()?.caughtUp));
  const held = createMemo(() => heldBy(owed()));
  const counts = useCounts(
    createMemo(() => [...lists().values()].flat()),
    held,
    (outcome) => the().itemsPage({ project: untrack(project), outcome, limit: 1 }),
  );
  return {
    of: (outcome) => figureOf(tallies().get(outcome), lists().get(outcome) ?? [outcome], counts(), whole()),
    loose: () => figureOf(tallies().get(""), [], counts(), true),
    owed,
  };
}
