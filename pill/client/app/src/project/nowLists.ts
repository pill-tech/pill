// What a project's Overview shows of now: what waits on the member, what is being worked on and what was told, one list at a
// time under a switch (`NowBand.tsx`). Which of them there are and which is open, worked out with no page.

/** The band's lists, in the order they are drawn, and in which the first with anything in it is opened. */
export const NOW = ["waiting", "working", "notices"] as const;
export type Now = (typeof NOW)[number];
export type NowCounts = Readonly<Record<Now, number>>;

/** The list to open on: the first with anything in it, or none. */
export const opensOn = (n: NowCounts): Now | null => NOW.find((k) => n[k] > 0) ?? null;

/**
 * The lists the switch names: each with something in it, and the open one, which stays when it empties (the band never
 * changes list by itself). With nothing in any there is no band, but under the pointer (`held`): what is below never slides
 * up under a press.
 */
export function nowShown(n: NowCounts, open: Now | null, held = false): Now[] {
  if (!opensOn(n) && !held) return [];
  return NOW.filter((k) => n[k] > 0 || k === open);
}
