// The clock of a restart the desktop app counts down to, as each screen reads it (`DesktopCountdown.tsx`): when it comes by
// this device's own clock, and whether it was seen to begin. Apart from `desktopStanding.ts`, which the first screen reads.
//
// No page imports: the unit tests (`desktopUpdater.test.mjs`) read it as it is.

import type { DesktopStanding } from "./desktopStanding";

/** How long the app leaves before it restarts by itself (`update::AUTO_RESTART_DELAY_MS`). */
export const COUNTDOWN_MS = 30_000;

/**
 * How long a screen has to have heard, on the line it has, that nothing counts down, to have seen one begin (`comesAt`).
 * Longer than a line may be gone before the page is told so (`RESUME_QUIET_MS`, @pill/sync), and than one that looked
 * well as the app came back takes to be found dead (`RETURN_CHECK_MS`).
 */
export const HEARD_FOR_MS = 8_000;
/** How often a screen that hears so notes that it does, and the longest between two before it was asleep meanwhile. */
export const HEARD_EVERY_MS = 2_000;
const ASLEEP_AFTER_MS = 5_000;

/**
 * Since when this screen has heard that nothing counts down, without a break: what may have hidden one that began starts
 * it afresh. All moments are this device's own. `hears`: it is so now, said every `HEARD_EVERY_MS` while it is; later
 * than that by much, the device slept, which no event of the page has to say. `again`: the page was put away or shown.
 * `lost`: the hub is not caught up with, or one counts down. `begins`: whether one first seen at `now` was seen to begin,
 * on the line opened at `lineOpenedAt`: what comes on a line just opened may be old, though the page was never told
 * that the one before went.
 */
export function quietWatch() {
  let since: number | null = null;
  let last = 0;
  const slept = (now: number) => now - last > ASLEEP_AFTER_MS;
  return {
    hears(now: number): void {
      if (since === null || slept(now)) since = now;
      last = now;
    },
    again(now: number): void {
      if (since !== null) since = last = now;
    },
    lost(): void {
      since = null;
    },
    begins: (now: number, lineOpenedAt: number): boolean => since !== null && !slept(now) && now - Math.max(since, lineOpenedAt) >= HEARD_FOR_MS,
  };
}

/**
 * When such a restart comes by this device's own clock, which may be ahead of that computer's or behind it. `seenAt`: now,
 * as the countdown is first seen here; `begins`: it was seen to begin, so all of it is still to come, whatever moment
 * was said. Else the moment said holds, but never further off than the countdown is long: a clock that is ahead cannot
 * be told from a screen that came late, so what is left is only a guess, and Restart now goes by the app's word and not
 * by it. In the desktop app itself the clock is the same one: the moment said is the moment.
 */
export function comesAt(s: DesktopStanding, seenAt: number, begins: boolean): number {
  const at = s.state.restart_at ?? seenAt;
  const said = s.movedAt === null ? COUNTDOWN_MS : at - s.movedAt;
  const lasts = said > 0 ? said : COUNTDOWN_MS;
  if (begins && s.at === "hub") return seenAt + lasts;
  return Math.min(at, seenAt + lasts);
}
