// The terminals the member has open, across every machine and sandbox, as the Terminal's tabs and Search's hits show
// them: listed by the hub (`terminalList`), kept here once listed, changed as they open, close and say how they stand.
// No xterm.js here: Search reads it with the Terminal's screen not yet loaded.

import { createSignal } from "solid-js";
import type { TerminalNodeNote, TerminalSessionInfo } from "@pill/sync";
import { labelOf, wordsOf } from "./labels";
import { owed } from "./live";
import { SessionList } from "./sessionList";

export { labelOf, placeOf, programOf } from "./labels";

const [sessions, setSessions] = createSignal<TerminalSessionInfo[]>([], { ownedWrite: true });
const [notes, setNotes] = createSignal<TerminalNodeNote[]>([], { ownedWrite: true });
const [names, setNames] = createSignal<Record<string, string>>({}, { ownedWrite: true });
const [sandboxNames, setSandboxNames] = createSignal<Record<string, string>>({}, { ownedWrite: true });
// What the signal holds, at once: under Solid 2 a set is not read back until it settles.
const list = new SessionList(setSessions);

/** The terminals listed, oldest first: the Terminal's tabs, in order. */
export const terminalSessions = sessions;
/** The machines a list could not hear from, and why (offline, too old). */
export const terminalNotes = notes;

/** Said as `terminalList` is asked for: its answer is given back with it (`listed`). */
export const listAsked = (): number => list.asking();

/**
 * What `terminalList` said, `asked` when it was: what was opened or closed here since stays so, as do the terminals of
 * `away` machines. One a machine back again still has and was never told to close (`dropLater`) is never shown, and is
 * closed there now.
 */
export function listed(got: { sessions: TerminalSessionInfo[]; notes: TerminalNodeNote[] }, asked: number, away: readonly string[] = []): void {
  const shown = got.sessions.filter((t) => !owed.has(t));
  for (const t of got.sessions) if (owed.has(t)) void owed.back(t);
  if (list.listed(shown, new Set([...got.notes.map((n) => n.node), ...away]), asked)) setNotes(got.notes);
}

/** One terminal as it stands now (opened, subscribed), whole. */
export const putSession = (t: TerminalSessionInfo): void => list.set(t);

/** A terminal's status event, read into it. */
export const patchSession = (node: string, id: string, patch: Partial<TerminalSessionInfo>): void => list.patch(node, id, patch);

/** A terminal closed: its tab goes. */
export const dropSession = (node: string, id: string): void => {
  owed.done({ node, id });
  list.drop(node, id);
};

/** A terminal closed while its machine is away: its tab goes now, and it is closed there once that is back (`owed.ts`). */
export const dropLater = (node: string, id: string): void => {
  owed.add({ node, id });
  list.drop(node, id);
};

/** The terminals as held now (not waiting for the signal to settle). */
export const sessionsNow = (): readonly TerminalSessionInfo[] => list.now;

/** The machines of the terminals held that a list may still speak of (not of those that ended here, kept to read). */
export const nodesHeld = (): string[] => list.nodes();

/** The machines' names, by node id, for the tabs' words. */
export function setNodeNames(m: Record<string, string>): void {
  const was = names();
  if (Object.keys(m).length === Object.keys(was).length && Object.entries(m).every(([k, v]) => was[k] === v)) return;
  setNames(m);
}

/** Cloud sandboxes' names, by their links' ids: added to as they are read, and kept once one is gone (its tab may not be). */
export function nameSandboxes(m: Record<string, string>): void {
  setSandboxNames((was) => (Object.entries(m).every(([k, v]) => was[k] === v) ? was : { ...was, ...m }));
}

/** Whether a node is a cloud sandbox: named as one, or no machine of the workspace once those are known. */
export function isSandboxNode(node: string): boolean {
  const machines = names();
  return !(node in machines) && (node in sandboxNames() || Object.keys(machines).length > 0);
}

/** Whether a node's own name is known here. */
export const isNamed = (node: string): boolean => !!(names()[node] || sandboxNames()[node]);

/** A machine's or sandbox's name, by node id; what it is where it has none yet, never its id. */
export function nodeName(node: string): string {
  return names()[node] || sandboxNames()[node] || (isSandboxNode(node) ? "Cloud sandbox" : "Machine");
}

/** A terminal's tab words, its machine by name. */
export function sessionLabel(t: TerminalSessionInfo): string {
  return labelOf(t, nodeName(t.node));
}

/** The same as the words drawn, each its own. */
export function sessionWords(t: TerminalSessionInfo): string[] {
  return wordsOf(t, nodeName(t.node));
}
