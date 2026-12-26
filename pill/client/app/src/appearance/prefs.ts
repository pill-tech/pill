// The synced half of the Appearance choices, read as untrusted: from the hub's record, or this device's own copy of what
// it last said (kept so a reload draws the member's theme before the hub answers). A field or a value this app does not
// know is left out, never a fault; a theme with a color that is no `#RRGGBB` is dropped whole.

import { isHex } from "./color";
import type { AppearancePatch, AppearancePrefs, CodeFont, CustomSyntaxPalette, CustomTheme, CustomThemePalette, ReadingFont, UiFont } from "./types";

/** This device's copy of what the hub last said, for the next start. */
export const SYNCED_KEY = "pill.appearance.synced";

export const UI_FONTS: readonly UiFont[] = ["instrument_sans", "system", "inter", "atkinson"];
export const READING_FONTS: readonly ReadingFont[] = ["same", "instrument_sans", "system", "inter", "newsreader", "atkinson"];
export const CODE_FONTS: readonly CodeFont[] = ["jetbrains_mono", "system_mono", "ibm_plex_mono", "fira_code"];

/** The most themes of a member's own, and the longest name of one: the hub's own bounds. */
export const THEMES_MOST = 16;
export const NAME_MOST = 48;

/** A name to show: one line, no control characters, at most 48 characters. */
export function themeName(v: unknown, fallback = "Imported theme"): string {
  const s = typeof v === "string" ? v.replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029\u202a-\u202e\u2066-\u2069]+/g, " ").replace(/\s+/g, " ").trim() : "";
  return [...s].slice(0, NAME_MOST).join("").trim() || fallback;
}

const obj = (v: unknown): Record<string, unknown> | null => (typeof v === "object" && v !== null && !Array.isArray(v) ? (v as Record<string, unknown>) : null);

function cleanHalf(v: unknown): CustomThemePalette | null {
  const o = obj(v);
  if (!o) return null;
  const out: Record<string, unknown> = {};
  for (const k of ["ground", "panel", "control", "text", "text_muted"]) {
    if (!isHex(o[k])) return null;
    out[k] = o[k].toUpperCase();
  }
  for (const k of ["float", "line", "button", "on_button", "fault"]) {
    if (o[k] === undefined || o[k] === null) continue;
    if (!isHex(o[k])) return null;
    out[k] = o[k].toUpperCase();
  }
  const s = obj(o.syntax);
  if (s) {
    const syntax: Record<string, string> = {};
    for (const k of ["key", "string", "number", "name", "added", "deleted", "modified", "renamed"] satisfies Array<keyof CustomSyntaxPalette>) {
      if (s[k] === undefined || s[k] === null) continue;
      if (!isHex(s[k])) return null;
      syntax[k] = s[k].toUpperCase();
    }
    if (Object.keys(syntax).length) out.syntax = syntax;
  }
  return out as unknown as CustomThemePalette;
}

export function cleanTheme(v: unknown): CustomTheme | null {
  const o = obj(v);
  if (!o || typeof o.id !== "string" || !/^[a-z0-9_-]{1,32}$/.test(o.id)) return null;
  const dark = cleanHalf(o.dark);
  const light = cleanHalf(o.light);
  if (!dark || !light) return null;
  return { id: o.id, name: themeName(o.name, "Theme"), ...(typeof o.base === "string" && /^[a-z0-9-]{1,32}$/.test(o.base) ? { base: o.base } : {}), dark, light };
}

/** Any value as the synced choices, its defaults left out. */
export function cleanPrefs(v: unknown): AppearancePrefs {
  const o = obj(v) ?? {};
  const out: AppearancePrefs = {};
  if (typeof o.theme === "string" && o.theme !== "pill" && /^(?:custom:[a-z0-9_-]{1,32}|[a-z0-9-]{1,32})$/.test(o.theme)) out.theme = o.theme;
  if (typeof o.accent === "string" && o.accent !== "default") {
    if (isHex(o.accent)) out.accent = o.accent.toUpperCase();
    else if (/^[a-z0-9-]{1,24}$/.test(o.accent)) out.accent = o.accent;
  }
  if (o.ui_font !== "instrument_sans" && UI_FONTS.includes(o.ui_font as UiFont)) out.ui_font = o.ui_font as UiFont;
  if (o.reading_font !== "same" && READING_FONTS.includes(o.reading_font as ReadingFont)) out.reading_font = o.reading_font as ReadingFont;
  if (o.code_font !== "jetbrains_mono" && CODE_FONTS.includes(o.code_font as CodeFont)) out.code_font = o.code_font as CodeFont;
  if (o.code_wrap === true) out.code_wrap = true;
  if (o.terminal_sync === false) out.terminal_sync = false;
  if (Array.isArray(o.custom_themes)) {
    const seen = new Set<string>();
    const themes = o.custom_themes
      .map(cleanTheme)
      .filter((t): t is CustomTheme => t !== null && !seen.has(t.id) && !!seen.add(t.id))
      .slice(0, THEMES_MOST);
    if (themes.length) out.custom_themes = themes;
  }
  return out;
}

/** The choices with a change made, as the hub makes it: what is left out stays, `null` is back to its default. */
export function patched(now: AppearancePrefs, patch: AppearancePatch): AppearancePrefs {
  const next: Record<string, unknown> = { ...now };
  for (const [k, v] of Object.entries(patch)) {
    if (v === undefined) continue;
    if (v === null) delete next[k];
    else next[k] = v;
  }
  const out = cleanPrefs(next);
  // The theme in use taken out of the list in the same change: Pill Default comes back.
  if (patch.custom_themes !== undefined && patch.theme === undefined && out.theme?.startsWith("custom:") && !out.custom_themes?.some((t) => `custom:${t.id}` === out.theme)) delete out.theme;
  return out;
}

export const isDefault = (p: AppearancePrefs): boolean => Object.keys(p).length === 0;
