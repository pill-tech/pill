// Whether the member has the Terminal: the hub offers it (`feat:terminal`), and they are the workspace's owner, the only
// one it opens a terminal for (`TERMINAL_OWNER_ONLY`). And so which terminal they have: the screen of its own, or a
// thread's drawer (`jobs/Terminal.tsx`) where not. A leaf that imports nothing of the app, as `asks/historyOffered.ts`
// is: it is told the hub's word by `features.ts` as that loads, and whether they are the owner by `model.ts`.

import type { Screen } from "../route";

let offered: () => boolean = () => false;

/** Says how to ask whether the hub offers the Terminal; until it is said, it does not. */
export function terminalOfferedBy(ask: () => boolean): void {
  offered = ask;
}

let owner: () => boolean = () => true;

/** Says how to ask whether the member is the workspace's owner; until it is said, only the hub's word counts. */
export function terminalOwnerBy(ask: () => boolean): void {
  owner = ask;
}

/** Whether the member has the Terminal's screen. Read as it draws, so it follows the hub's next welcome and their role. */
export const terminalOffered = (): boolean => offered() && owner();

/**
 * Whether `screen` is the Terminal's address for a member who does not have it (or is not known to yet): Home is drawn
 * in its place, and everything that tells the two apart asks here. The address is left as it is, so a reload on it shows
 * the Terminal once the hub's welcome and the member's row say it may.
 */
export const terminalAway = (screen: Screen): boolean => screen.kind === "terminal" && !terminalOffered();
