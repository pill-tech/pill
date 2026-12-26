// The fixed words Wave 1 (`pill_proto::terminal`) refuses with, and which of them mean a terminal can't be watched here
// again. Pure, with no imports.

export const REMOTE_OFF = "Remote commands are off on this machine";
export const NODE_TOO_OLD = "Update this machine's Pill Node";
export const NOT_FOUND = "Terminal not found";
export const OWNER_ONLY = "Only the workspace's owner";
const NO_ANSWER = "did not answer";

/** `TERMINAL_GONE` of `@pill/sync` (`client.ts`): what it lets a terminal go for. Any other refusal it asks again after. */
export const GONE: readonly string[] = [NOT_FOUND, OWNER_ONLY, NODE_TOO_OLD];

/** Whether a refused subscribe is the end of it here; if not (the line dropped, no answer in time, offline) it passes. */
export const isGone = (reason: string): boolean => GONE.some((g) => reason.includes(g));

/** What an ask of a machine that is away for now fails with: it, or this device's own line, is down, or it never answered. */
const AWAY: readonly string[] = ["offline", "the line dropped", "went away", "did not answer"];

/** Whether an ask failed because its machine could not be asked, not because it said no. */
export const isAway = (reason: string): boolean => AWAY.some((a) => reason.includes(a));

export const reasonOf = (err: unknown): string => (err instanceof Error ? err.message : String(err));

/** Each of them as it is drawn: a token, never the sentence it is refused with. */
const WORDS: readonly (readonly [string, string])[] = [
  [NODE_TOO_OLD, "Update needed"],
  [REMOTE_OFF, "Remote commands off"],
  [NOT_FOUND, "Closed"],
  [OWNER_ONLY, "Owner only"],
  // The hub's words and this device's own line's (`AWAY`): "This machine is offline", "the machine went away".
  ["offline", "Offline"],
  ["went away", "Offline"],
  ["the line dropped", "Offline"],
  [NO_ANSWER, "No answer"],
];

/** The token for a reason; `other` for one with none of its own (a folder that is not there says so itself). */
export const wordOf = (reason: string, other: string): string => WORDS.find(([r]) => reason.includes(r))?.[1] ?? other;
