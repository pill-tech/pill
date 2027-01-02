// What a refused read of `places.targets` means, kept apart from the page so the unit tests read it with no page.

/** A read tried again after a refusal, at most this often: then only a change of what the targets are made of asks. */
const TRIES = 6;

/**
 * Whether a refusal says the hub has no such read (one from before Places' targets): it offers none, and never will on
 * this line. Any other refusal says nothing of the targets.
 */
export const hubLacksRead = (e: unknown): boolean => /is not one of the reads$/.test(e instanceof Error ? e.message : typeof e === "string" ? e : "");

/** How long to wait before a refused read is tried again, once it was tried again `tried` times: 1 s, doubled each time; null: no more. */
export const retryIn = (tried: number): number | null => (tried < TRIES ? 1000 * 2 ** tried : null);
