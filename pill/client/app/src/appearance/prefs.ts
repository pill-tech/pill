// The synced half of the Appearance choices, read as untrusted: from the hub's record, or this device's own copy of what
// it last said (kept so a reload draws the member's theme before the hub answers). Read and changed by `@pill/sync`'s own
// rules, the ones its rows are read by and its predicted row is drawn with, so the two never part: a field or a value
// this app does not know is left out, an optional color that is no `#RRGGBB` is dropped alone, and a theme goes only
// where one of the five colors it must say is missing.

import { CODE_FONTS, CUSTOM_THEMES_MAX, CUSTOM_THEME_NAME_MAX, READING_FONTS, UI_FONTS, applyMemberUiPrefsPatch, resolveMemberUiPrefs } from "@pill/sync/uiPrefs";
import type { AppearancePatch, AppearancePrefs, CustomTheme } from "./types";

export { CODE_FONTS, READING_FONTS, UI_FONTS };

/** This device's copy of what the hub last said, for the next start. */
export const SYNCED_KEY = "pill.appearance.synced";
/** Themes being edited here and not saved (`drafts.ts`): the member's, so they go with a sign-out. */
export const DRAFTS_KEY = "pill.appearance.drafts";

/** The most themes of a member's own, and the longest name of one: the hub's own bounds. */
export const THEMES_MOST = CUSTOM_THEMES_MAX;
export const NAME_MOST = CUSTOM_THEME_NAME_MAX;

/** A name to show: one line, no control characters, at most 48 characters. */
export function themeName(v: unknown, fallback = "Imported theme"): string {
  const s = typeof v === "string" ? v.replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029\u202a-\u202e\u2066-\u2069]+/g, " ").replace(/\s+/g, " ").trim() : "";
  return [...s].slice(0, NAME_MOST).join("").trim() || fallback;
}

/** Any value as the synced choices, its defaults left out. */
export const cleanPrefs = (v: unknown): AppearancePrefs => resolveMemberUiPrefs({ appearance: (v ?? {}) as AppearancePrefs }).appearance;

/** Any value as one theme of the member's own, or null where it is none. */
export const cleanTheme = (v: unknown): CustomTheme | null => cleanPrefs({ custom_themes: [v] }).custom_themes?.[0] ?? null;

/**
 * The choices with a change made, as the hub makes it: what is left out stays, `null` is back to its default, and the
 * theme in use taken out of the list brings Pill Default back. A change the hub would refuse changes nothing.
 */
export function patched(now: AppearancePrefs, patch: AppearancePatch): AppearancePrefs {
  const kept = applyMemberUiPrefsPatch({ appearance: now }, { appearance: patch });
  return kept.refused ? now : (kept.prefs?.appearance ?? {});
}

export const isDefault = (p: AppearancePrefs): boolean => Object.keys(p).length === 0;
