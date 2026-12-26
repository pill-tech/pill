import { drawer, phone, place } from "../route";
import { footsUp } from "../kit/PhoneFoot";
import { dockState } from "./dock";
import { isPopoutWindow } from "./popoutDesktop";
import { swipePeeking } from "./swipePeek";

/**
 * Whether the phone's dock is up to stay: on the phone, on a screen that keeps it (`dock.ts`), or with the root list up;
 * never while a flow's own foot is up (K20, ruling 9, `kit/PhoneFoot`), nor in a pop-out, which draws no dock. What waits for the dock to say something, or stands
 * over it (the update notices, `Update.tsx`, `Updating.tsx`), reads this one: a list only peeked at under a finger may be
 * let go of again.
 */
export const dockSettled = (): boolean => phone() && !isPopoutWindow() && dockState(place(), phone() && drawer()).shown && footsUp() === 0;

/**
 * Whether the phone's dock is drawn: up to stay, or under a swipe back that peeks at the root list, which has it from the
 * peek's first frame whatever screen or foot the finger is leaving: the list is drawn as it lands, its dock with it. A
 * leaf, so what reads it never reaches `Dock.tsx`, which reaches the sidebar.
 */
export const dockOn = (): boolean => dockSettled() || (phone() && swipePeeking());
