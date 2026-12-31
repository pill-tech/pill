// Whether this hub tunes in-app notifications and pushes apart, and the member's choices as it weighs them. A hub that
// does not offer it (Stable, or one from before it) weighs one list for both ways: the pages draw that list, and send
// neither `in_app` nor `push`.

import type { Row } from "@pill/sync";
import { hasFeature } from "../features";
import { status } from "../sync";
import { deviceZone, prefsOf, withoutChannels } from "./notificationsModel";
import type { Prefs } from "./notificationsModel";

/** Only once the hub's welcome says so: before the first one, and with no line since the app opened, the one list. */
export const channelsApart = (): boolean => hasFeature("notification_channels");

/**
 * The hub has said what it offers. A device's choices are sent whole, so none are before this: read by a page that does
 * not know yet, they are without `in_app` and `push`, and sent so they would let the device's own go.
 */
export const offersKnown = (): boolean => !!status()?.features;

/** The member's choices as this hub weighs them. */
export const prefsHere = (member: Row | null | undefined): Prefs => {
  const p = prefsOf(member, deviceZone());
  return channelsApart() ? p : withoutChannels(p);
};
