// New project's sheet, open or not, for the controls that open it (the rail's +, Settings, the setup guide), and the
// project just made until the rail shows it. The sheet itself is `NewProject.tsx`, fetched after the first screen.

import { createSignal, untrack } from "solid-js";
import { nameComma } from "../settings/commas";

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

/** Who starts on it, on one line: what it runs on, each model and harness once and in the roles' order (who runs on which is said
 *  open, where there is room). A harness is said only of one model, and only where every role's is known. `none`: what is
 *  said of a role with no model. */
export function teamLine(team: ReadonlyArray<{ role: string; model: string; harness: string }>, none: string): string[] {
  const list = (xs: string[]) => [...new Set(xs)].join(nameComma());
  const without = team.filter((x) => !x.model);
  if (without.length) return without.length === team.length ? [none] : [list(without.map((x) => x.role)), none];
  const models = list(team.map((x) => x.model));
  const one = team.every((x) => x.model === team[0]!.model && x.harness);
  return [models, one ? list(team.map((x) => x.harness)) : ""].filter(Boolean);
}

/** A project just made here, until the rail has brought its button into view. */
const [arriving, setArriving] = createSignal<string | null>(null, { ownedWrite: true });
export { arriving, setArriving };
/** The rail has brought `project`'s button into view. */
export function arrived(project: string): void {
  if (untrack(arriving) === project) setArriving(null);
}
