// The palette the page is drawn with now, for what draws its own colors: highlighted code, the Terminal, a View's frame,
// a chart, a Pal's stage. `palette()` is a signal: a draw that reads it is drawn again when it changes. `activePalette()`
// is the same read at once, for script outside a draw. Written by `store.ts` alone.

import { createSignal } from "solid-js";
import { PILL, accentOn } from "./palettes";
import type { AccentFill, Palette, Shade } from "./types";

export interface Look {
  palette: Palette;
  accent: string | null;
  /** Moves whenever the palette's own colors do: what was highlighted or drawn with another key is drawn again. */
  key: string;
  /** The Terminal draws Pill Default where the member keeps it off the theme. */
  terminal: Palette;
}

let now: Look = { palette: PILL, key: "pill", accent: null, terminal: PILL };
const [look, setLook] = createSignal<Look>(now, { ownedWrite: true });

export const palette = (): Palette => look().palette;
/** Names the palette's colors: a signal, `pill` at the default. */
export const paletteKey = (): string => look().key;
export const activePaletteKey = (): string => now.key;
export const terminalPalette = (): Palette => look().terminal;

export const activePalette = (): Palette => now.palette;
export const activeTerminalPalette = (): Palette => now.terminal;
/** The accent as drawn in `shade`, or null: the monochrome button. */
export const activeAccent = (shade: Shade): AccentFill | null => accentOn(now.accent, now.palette[shade], shade);

const [sizesDrawn, setSizesDrawn] = createSignal(0, { ownedWrite: true });
/** `metrics().revision` as a signal, for a draw that works a size out from `metrics()` and must follow it. */
export { setSizesDrawn, sizesDrawn };

const heard = new Set<() => void>();
/** Tells `f` when the palette's colors change, for a module that keeps what it drew with them outside any draw. */
export function onPalette(f: () => void): () => void {
  heard.add(f);
  return () => void heard.delete(f);
}

export function setActive(next: Look): void {
  const turned = next.key !== now.key;
  now = next;
  setLook(next);
  if (turned) for (const f of [...heard]) f();
}

/** The page's mode word as a palette's. */
export const shadeFor = (mode: "ink" | "paper"): Shade => (mode === "ink" ? "dark" : "light");
