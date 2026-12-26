// Types for pill-theme.mjs (pulled from board 16a): each theme is a DiffsTheme.
export interface PillTheme { name: string; type: "dark" | "light"; fg: string; bg: string; colors: Record<string, string>; zed: unknown; textmate: unknown }
export const BRAND: Record<string, string>;
export const pillInk: PillTheme;
export const pillPaper: PillTheme;
export const pillThemes: { dark: PillTheme; light: PillTheme };
export const PALETTE: Record<string, Record<string, string>>;
export const PILL_TREE_VARS: Record<string, string>;
export function buildPierreTheme(palette: import("../appearance/types").Palette, type: "dark" | "light", name?: string): PillTheme;
export function treeVars(palette: import("../appearance/types").Palette): Record<string, string>;
