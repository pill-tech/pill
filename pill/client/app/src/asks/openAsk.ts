// Opening an ask from the Inbox, and going back to the list (Asks v2, slice 4, Focus): the open ask takes the list's
// place in the main column, at its own address (`#/inbox/<ask>`, `#/p/<project>/inbox/<ask>`), and Back returns to
// the list on the row that was open. Kept in the place the list is shown in (Home or a project), so its filters and
// its order hold. An ask opened from the list is an entry of its own; the next one stepped to (J, K, the stepper, the
// next after an answer or a dismiss) is written over it in place, so one Back always returns to the list rather than
// replaying the asks already answered.

import { inboxHistoryActive } from "./historyOffered";
import { go, goBack, place, previousPlace, hashOf, type GoOpts, type Place } from "../route";
import { inboxBeside } from "../shell/inboxSplit";
import { markOpened } from "./focusQueue";

/** What runs as an ask opens from the list (never a sibling stepped to in place): the Quick review's resume. */
const fromListHooks = new Set<(id: string) => void>();
/**
 * Calls `fn` with an ask's id each time one opens from the list, not in place (`replace`): `reviewQueue.ts` resumes a
 * session on an ask it had acted on (Undo, a refused answer). Says how to stop. Kept here so this module imports nothing
 * of the queue's (the queue imports `openAsk`).
 */
export function onAskOpenedFromList(fn: (id: string) => void): () => void {
  fromListHooks.add(fn);
  return () => void fromListHooks.delete(fn);
}

/**
 * Opens an ask: from the list (a row, the first one), or `replace` for a sibling stepped to in place (the stepper, J
 * or K, the next after an answer or a dismiss). Only an ask opened on the Inbox (its list, or an ask stepped from
 * there) is the list's (`fromList`): its Back returns to the list and an answer steps on to the next. One opened from
 * anywhere else (a thread's card, its composer, Hive's overlap) goes Back to where it was opened, and an answer there
 * never steps on into the Inbox's other asks. `taken` runs as the move is made, never for one a leave guard holds.
 * `under` as `go` takes it (`GoOpts.under`): null from a toast, which is over whatever screen the member is on.
 */
export function openAsk(id: string, opts?: { replace?: boolean; fromList?: boolean; project?: string | null; taken?: () => void; under?: GoOpts["under"] }): void {
  const s = place().screen;
  // Beside the Inbox's list (`inboxBeside`), whatever is open there (an ask, a notice) leaves the list in sight, so an
  // ask opened now is the list's as one opened from the bare list is: its keys, its stepping on after an answer.
  const besideList = s.kind === "needs" && inboxBeside();
  // Inbox History is no list an ask steps on from: its asks go Back to it, never into the Inbox's queue.
  const fromList = opts?.fromList ?? (s.kind === "needs" && !inboxHistoryActive(s) && (!s.notice || besideList));
  // An ask opened from the list (Undo, a refused answer, a row): its hooks run (the Quick review runs on from an ask it
  // had acted on, `reviewQueue.ts`). Never a sibling stepped to in place: a step never takes back what was done.
  if (fromList && !opts?.replace) for (const fn of [...fromListHooks]) fn(id);
  markOpened(fromList ? id : null);
  // From elsewhere (a thread's card): a jump across the app; Back goes to where it was opened (the sidebar's on a
  // desktop or an iPad, #38479).
  // `project`: the Inbox it opens in (the Review queue started from the command bar), else the place shown now.
  const project = opts?.project !== undefined ? opts.project : place().project;
  // One open beside the list already is written over: the list keeps one entry behind it, so closing it and then Back
  // leaves the Inbox rather than reopening the one read before (`switchesBeside`).
  const replace = opts?.replace || switchesBeside(project);
  const how: GoOpts | undefined = replace ? { replace: true } : fromList ? undefined : { via: "jump" };
  const more: GoOpts = { ...(opts?.taken ? { taken: opts.taken } : {}), ...(opts?.under !== undefined ? { under: opts.under } : {}) };
  go({ project, screen: { kind: "needs", ask: id } }, Object.keys(more).length ? { ...how, ...more } : how);
}

/**
 * Whether what opens now in `project`'s Inbox takes the place of an ask or a notice open beside its list (the reading
 * pane, `inboxBeside`): written over that entry, never stacked on it.
 */
export function switchesBeside(project: string | null): boolean {
  const p = place();
  return inboxBeside() && p.screen.kind === "needs" && !!(p.screen.ask || p.screen.notice) && (p.project ?? null) === (project ?? null);
}

/** `p`, or the Inbox drawn at its address where Inbox History is not offered. */
const drawnAs = (p: Place): Place => (p.screen.kind === "needs" && p.screen.history && !inboxHistoryActive(p.screen) ? { project: p.project, screen: { kind: "needs" } } : p);

/** The list the ask open now was opened from: the Inbox of the place it is shown in. */
export function listPlace(): Place {
  return { project: place().project, screen: { kind: "needs" } };
}

/**
 * Back to the list, where the row of the ask just left takes the keyboard: a step back to the list's own entry when
 * it is the screen behind, so Back from the list leaves the Inbox rather than reopening the ask; otherwise the list
 * written over the ask's entry (a list never stacked on the ask it closed). The list may stand at Inbox History's
 * address (a hub that does not offer it): that entry is the list's too.
 */
export function backToList(): void {
  markOpened(null);
  const list = listPlace();
  const prev = previousPlace();
  if (prev && hashOf(drawnAs(prev)) === hashOf(list)) goBack(list);
  else go(list, { replace: true });
}
