// A visit to an Inbox with the reading pane (a wide desktop): coming to it opens the first thing that waits beside the
// list, so it can be answered at once (owner, 30 Dec 2026). Once a visit: an ask closed or left with Escape, a row the
// member has gone to, or a list looked at with nothing waiting is theirs from then on, and nothing opens by itself until
// the Inbox is left and come back to, or another one (a project's, Home's own) is turned to. A leaf: the frame says
// where the member is, the list asks.

let visit: { scope: string; decided: boolean } | null = null;

const key = (scope: string | null): string => scope ?? "";

/** The screen shown: an Inbox by its scope (`null`: every place's), and whether something is open in it; `away`: no Inbox. */
export function visiting(at: { scope: string | null; open: boolean } | "away"): void {
  if (at === "away") {
    visit = null;
    return;
  }
  if (!visit || visit.scope !== key(at.scope)) visit = { scope: key(at.scope), decided: false };
  // Something is open, by whoever's hand: closed later, it stays closed.
  if (at.open) visit.decided = true;
}

/** Whether this visit to the Inbox of `scope` may still open the first thing that waits. */
export const mayOpenFirst = (scope: string | null): boolean => !(visit && visit.scope === key(scope) && visit.decided);

/** The visit to `scope` is the member's own from now: something was opened, or they went on by themselves. */
export function visitDecided(scope: string | null): void {
  visit = { scope: key(scope), decided: true };
}

/**
 * For the tests: a harness that drives the bare list says so before the page loads (`browser.mjs`), and nothing opens by
 * itself there. Read only where `__PILL_TEST__` is set, so never in the app.
 */
export const opensFirst = (): boolean => {
  const g = globalThis as { __PILL_TEST__?: boolean; __PILL_BARE_INBOX__?: boolean };
  return !(g.__PILL_TEST__ && g.__PILL_BARE_INBOX__);
};
