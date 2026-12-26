// How many cloud sandboxes run at once, for all providers or one (settings/SandboxCapacity.tsx): the part with no page.
// One limit on jobs' and threads' sandboxes together, and one on each; what is left out follows as the hub has it
// (crates/proto/src/places.rs `ProviderJobLimits`, `SandboxJobLimits`).

/** A limit as the hub says it: a number, or `"unlimited"`. */
export type Cap = number | "unlimited";
export type CapKind = "sandboxes" | "jobs" | "threads";
/** The limits a member set; one left out follows. */
export type Caps = Partial<Record<CapKind, Cap>>;

/** The most a limit may be set to as a number (`SANDBOX_JOBS_MOST`). */
export const CAP_MOST = 10_000;
/** What Unlimited off sets with nothing finite to follow, unless more run now. */
export const CAP_FLOOR = 10;

const free = (c: Cap | undefined): boolean => c === "unlimited";
export const least = (a: Cap, b: Cap): Cap => (free(a) ? b : free(b) ? a : Math.min(a as number, b as number));

/** A limit as a row keeps it, else none. */
export const capOf = (v: unknown): Cap | undefined => (v === "unlimited" ? v : typeof v === "number" && v > 0 ? v : undefined);

/** Jobs' or threads' limit before the sandboxes' bounds it: its own, else the sandboxes', else its default. */
export const followed = (own: Caps, kind: "jobs" | "threads", jobsDefault: Cap): Cap => own[kind] ?? own.sandboxes ?? (kind === "jobs" ? jobsDefault : "unlimited");

/** The limits as they hold. */
export function effective(own: Caps, jobsDefault: Cap): Record<CapKind, Cap> {
  const sandboxes = own.sandboxes ?? "unlimited";
  return { sandboxes, jobs: least(followed(own, "jobs", jobsDefault), sandboxes), threads: least(followed(own, "threads", jobsDefault), sandboxes) };
}

export const capWords = (c: Cap): string => (free(c) ? "Unlimited" : c.toLocaleString("en-US"));

/** Said under a limit that is Max sandboxes' own. */
export const SAME = "Same as Max sandboxes";
/**
 * Where jobs' or threads' limit comes from while sandboxes are unlimited, in a word or two; nothing for one of its own,
 * nor where sandboxes were said to be unlimited: Max sandboxes is not on the page then.
 */
export const capLine = (own: Caps, kind: "jobs" | "threads"): string => (own[kind] !== undefined || own.sandboxes === "unlimited" ? "" : own.sandboxes === undefined ? "Default" : SAME);
/** What a number set for jobs or threads under Max sandboxes sends: at that most, none of its own (0), so it follows it again. */
export const underMax = (n: number, most: number): number => (n >= most ? 0 : n);

/** What Unlimited off sends for the sandboxes: never under what runs or what either kind may run now. */
export function sandboxesFrom(own: Caps, jobsDefault: Cap, live: number): number {
  const now = effective(own, jobsDefault);
  const finite = [now.jobs, now.threads].filter((c): c is number => typeof c === "number");
  return Math.min(CAP_MOST, Math.max(CAP_FLOOR, live, ...finite));
}

/** What a kind's Unlimited sends: on, no number of its own (0) where it follows one that is unlimited; off, 0 where it follows a number, else a number to start from. */
export function kindUnlimited(own: Caps, kind: "jobs" | "threads", jobsDefault: Cap, on: boolean, live: number): Cap {
  const follows = followed({ ...own, [kind]: undefined }, kind, jobsDefault);
  if (on) return free(follows) ? 0 : "unlimited";
  return free(follows) ? Math.min(CAP_MOST, Math.max(CAP_FLOOR, live)) : 0;
}

/** Whether anything is set that Reset takes back: either kind's own, or Unlimited sandboxes (as none set is). */
export const canReset = (own: Caps): boolean => own.jobs !== undefined || own.threads !== undefined || own.sandboxes === "unlimited";
/** What Reset sends. */
export const resetTo = (own: Caps): Caps => ({ jobs: 0, threads: 0, ...(own.sandboxes === "unlimited" ? { sandboxes: 0 } : {}) });

/** A list of limits' note: how many are awake or running now, of how many, and how many wait. */
export const capacityParts = (live: number, max: Cap, queued: number): string[] => [
  free(max) ? `${live.toLocaleString("en-US")} live` : `${live.toLocaleString("en-US")} of ${capWords(max)} live`,
  ...(queued > 0 ? [`${queued.toLocaleString("en-US")} queued`] : []),
];
