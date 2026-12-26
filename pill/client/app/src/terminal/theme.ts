// The Terminal's colours, Dark and Light, from the page's palette (`appearance/palettes.ts`). Pill Default's: Ink 2 under
// Paper on Dark, Paper 2 under Ink on Light (the code-block surfaces), and the palette's quiet hues for the ANSI eight.
// No orange (Signal is the logo's): yellow is the palette's olive, magenta a mix of its rose and blue. Every colour a
// program prints text in reads at 4.5:1 or more on its ground (`terminal-theme.test.mjs` checks them).

import { contrast, mix } from "../appearance/color";
import { PILL } from "../appearance/palettes";
import { ansiFor } from "../appearance/terminalColors";
import type { Palette } from "../appearance/types";
import { BRAND } from "../design/pill-theme.mjs";

export { contrast, mix };

/** The colours xterm.js takes (`ITheme`), without importing it here: the Terminal's screen loads xterm.js alone. */
export interface TermColors {
  background: string;
  foreground: string;
  cursor: string;
  cursorAccent: string;
  selectionBackground: string;
  selectionInactiveBackground: string;
  scrollbarSliderBackground: string;
  scrollbarSliderHoverBackground: string;
  scrollbarSliderActiveBackground: string;
  black: string;
  red: string;
  green: string;
  yellow: string;
  blue: string;
  magenta: string;
  cyan: string;
  white: string;
  brightBlack: string;
  brightRed: string;
  brightGreen: string;
  brightYellow: string;
  brightBlue: string;
  brightMagenta: string;
  brightCyan: string;
  brightWhite: string;
}

/** `#RRGGBB` with an alpha (0–1), as xterm.js takes a translucent selection. */
const alpha = (c: string, a: number) => `${c}${Math.round(a * 255).toString(16).padStart(2, "0").toUpperCase()}`;

/**
 * A pane's ground: the panel's tone; beside another in Split, the one without the keyboard stands halfway back to the
 * page's own. Its words keep their colours, and gain contrast: the ground moves away from them in both modes.
 */
export function termGround(mode: "ink" | "paper", back = false, palette: Palette = PILL): string {
  const p = palette[mode === "ink" ? "dark" : "light"];
  return back ? mix(p.panel, p.ground, 0.5) : p.panel;
}

/** The Terminal's colours for the page's mode: `ink` Dark, `paper` Light (`back`: on the quieter ground), in `palette`. */
export function termColors(mode: "ink" | "paper", back = false, palette: Palette = PILL): TermColors {
  const dark = mode === "ink";
  const p = palette[dark ? "dark" : "light"];
  const bg = termGround(mode, back, palette);
  return {
    background: bg,
    foreground: p.text,
    cursor: p.text,
    cursorAccent: bg,
    selectionBackground: alpha(p.text_muted, dark ? 0.38 : 0.32),
    selectionInactiveBackground: alpha(p.text_muted, dark ? 0.22 : 0.18),
    scrollbarSliderBackground: alpha(p.text_muted, 0.28),
    scrollbarSliderHoverBackground: alpha(p.text_muted, 0.42),
    scrollbarSliderActiveBackground: alpha(p.text_muted, 0.55),
    ...ansiFor(palette, dark ? "dark" : "light"),
  };
}

/** What Find marks in the output: every match, the one it is on, and both in the scrollbar's lane. */
export function findColors(mode: "ink" | "paper", palette: Palette = PILL): { match: string; active: string; lane: string; activeLane: string } {
  const dark = mode === "ink";
  const p = palette[dark ? "dark" : "light"];
  if (palette.id === "pill") return { match: dark ? "#3A3C36" : "#D6D6D0", active: dark ? "#7FAEDB" : "#2B5986", lane: "#9FA197", activeLane: "#7FAEDB" };
  return { match: mix(p.panel, p.text, dark ? 0.14 : 0.1), active: p.modified, lane: p.text_muted, activeLane: p.modified };
}

/** The colours a program prints text in, by name: each must read on the ground (black on Dark is a ground of its own). */
export const TEXT_COLORS = ["foreground", "red", "green", "yellow", "blue", "magenta", "cyan", "white", "brightBlack", "brightRed", "brightGreen", "brightYellow", "brightBlue", "brightMagenta", "brightCyan", "brightWhite"] as const;

/** The Terminal's type: the brand's mono, until the member chooses another for code (`termFont`). */
export const TERM_FONT = BRAND.mono ?? '"JetBrains Mono", ui-monospace, monospace';
export const FONT_BASE_PX = 13;
export const FONT_STEPS = [70, 80, 90, 100, 110, 125, 140, 160, 180] as const;
const FONT_KEY = "pill.terminal.font";
/** The Terminal's own 100%, chosen while code is drawn at another size: a plain 100 has always meant nothing chosen. */
const OWN_100 = "=100";

/** The typeface code is drawn in now (`--u-mono`, appearance.css), as xterm.js takes one. */
export function termFont(root: Element | undefined = typeof document === "undefined" ? undefined : document.documentElement): string {
  const v = root && typeof getComputedStyle === "function" ? getComputedStyle(root).getPropertyValue("--u-mono").trim() : "";
  return v && !v.includes("var(") ? v : TERM_FONT;
}

/** The Terminal's own zoom, kept on this device, or null: it follows the code size. One set before there was a code size stays. */
export function keptFontPct(): number | null {
  try {
    const kept = localStorage.getItem(FONT_KEY);
    if (kept === OWN_100) return 100;
    const v = Number(kept);
    return v !== 100 && (FONT_STEPS as readonly number[]).includes(v) ? v : null;
  } catch {
    return null;
  }
}
/** Keeps the Terminal's own zoom; null, follow the code size. `code`: the code size now, percent. */
export function keepFontPct(v: number | null, code = 100): void {
  try {
    if (v === null || (v === 100 && code === 100)) localStorage.removeItem(FONT_KEY);
    else localStorage.setItem(FONT_KEY, v === 100 ? OWN_100 : String(v));
  } catch {
    // Kept for this visit only.
  }
}
/** The next step up (`+1`) or down (`-1`) from `pct`, held at the ends; from a code size between two steps, the nearer that way. */
export function fontStep(pct: number, dir: 1 | -1): number {
  if (dir > 0) return FONT_STEPS.find((s) => s > pct) ?? FONT_STEPS[FONT_STEPS.length - 1]!;
  return [...FONT_STEPS].reverse().find((s) => s < pct) ?? FONT_STEPS[0];
}
/** The type's size in px: whole, as xterm.js measures its cells. */
export const termPx = (pct: number): number => Math.round((FONT_BASE_PX * pct) / 100);
