// "Last error" beside a Status, said the same on a profile's page (Profile.tsx) and its integration's (Detail.tsx,
// BrowserDetail.tsx): never the Status over again, and never where to go to sign in again, which is the page it is on.

import { AUTH_STATE_WORD } from "./catalog";
import { saysNoMore } from "./failureCopy";
import { sentences } from "../commas";

/** Where the hub's reasons send the member ("— sign in again in Settings → Integrations"), at a reason's end. */
const SENT_HERE = /(?:(?:\s*[—–:;,]|\s+-)\s*sign in again)?\s+in Settings(?:\s*→\s*|,\s*)Integrations[\s.]*$/i;
/** A reason that says "Signed out" in other words. */
export const NOT_SIGNED_IN = /^[^.:;—–]+ is not signed in\.?$/i;

/** A reason as these pages say it: they are where the reason sends the member, so the way here is left off. */
export const saidHere = (reason: string): string => reason.replace(SENT_HERE, "").trim();

/**
 * "Last error" as these pages say it, beside a Status that says `why`: "" where it says no more than that, unless Details
 * does (`more`).
 */
export function lastErrorSays(error: string, why: string, more: boolean): string {
  const text = saidHere(error);
  if (more) return text || error;
  const out = AUTH_STATE_WORD.expired;
  const again = saysNoMore(text, why) || saysNoMore(sentences(out, text), why) || (why.startsWith(out) && NOT_SIGNED_IN.test(text));
  return again ? "" : text;
}
