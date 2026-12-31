// New project's sheet, open or not, for the controls that open it (the rail's +, Settings, the setup guide), and the
// project just made until the rail shows it. The sheet itself is `NewProject.tsx`, fetched after the first screen.

import { createSignal, untrack } from "solid-js";

const [isOpen, setOpen] = createSignal(false, { ownedWrite: true });
export { isOpen, setOpen };

/** Makes the sheet's draft anew: the sheet's own, given once it is here. */
let fresh: (() => void) | null = null;
export function onNewProject(make: () => void): void {
  fresh = make;
  if (untrack(isOpen)) make();
}

/** Opens New project over wherever the member is. */
export function openNewProject(): void {
  if (untrack(isOpen)) return;
  fresh?.();
  setOpen(true);
}

/** Who starts on it, on one line: the one model both run on and its harness (each role's, where they differ), else each role's own model. `none`: what a role with no model says. */
export function teamLine(team: ReadonlyArray<{ role: string; model: string; harness: string }>, none: string): string[] {
  const [first] = team;
  if (!first) return [];
  if (team.every((x) => x.model === first.model && x.harness === first.harness)) return first.model ? [first.model, first.harness].filter(Boolean) : [none];
  if (first.model && team.every((x) => x.model === first.model && x.harness)) return [first.model, ...team.map((x) => `${x.role} ${x.harness}`)];
  return team.map((x) => `${x.role} ${x.model || none}`);
}

/** A project just made here, until the rail has brought its button into view. */
const [arriving, setArriving] = createSignal<string | null>(null, { ownedWrite: true });
export { arriving, setArriving };
/** The rail has brought `project`'s button into view. */
export function arrived(project: string): void {
  if (untrack(arriving) === project) setArriving(null);
}
