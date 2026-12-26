// What this device keeps of the member's Appearance choices, and what each comes to (wiki
// design/appearance-and-theming/ui-and-palettes/type-and-scale). Pure: what is kept is read and written by `store.ts`,
// put on the page by `apply.ts`.

import type { Density, DevicePrefs, MotionChoice, ReadingWidth } from "./types";

/** One key, one value: another window of the app hears one change, never half of one. */
export const DEVICE_KEY = "pill.appearance.device";

/** The sizes offered, percent. */
export const TEXT_STEPS = [85, 92, 100, 108, 116, 125] as const;
export const READING_STEPS = [90, 95, 100, 105, 110, 120, 130] as const;
export const CODE_STEPS = [85, 92, 100, 108, 116, 125, 135] as const;
const DENSITIES: readonly Density[] = ["compact", "default", "comfortable"];
const WIDTHS: readonly ReadingWidth[] = ["narrow", "default", "wide", "full"];
const MOTIONS: readonly MotionChoice[] = ["system", "full", "reduced"];

export const DEVICE_DEFAULTS: Readonly<DevicePrefs> = { fontScale: 100, readingScale: null, codeScale: null, density: "default", readingWidth: "default", motion: "system" };

/** The offered step nearest to `v`; `or` where it is no number. */
function step<T>(v: unknown, steps: readonly number[], or: T): number | T {
  if (typeof v !== "number" || !Number.isFinite(v)) return or;
  return steps.reduce((a, b) => (Math.abs(b - v) < Math.abs(a - v) ? b : a));
}
const one = <T extends string>(v: unknown, of: readonly T[], or: T): T => (of.includes(v as T) ? (v as T) : or);

/** Any value as this device's choices: what does not read is its default, never a fault. */
export function cleanDevice(v: unknown): DevicePrefs {
  const o = (typeof v === "object" && v !== null ? v : {}) as Record<string, unknown>;
  return {
    fontScale: step(o.fontScale, TEXT_STEPS, 100),
    readingScale: step(o.readingScale, READING_STEPS, null),
    codeScale: step(o.codeScale, CODE_STEPS, null),
    density: one(o.density, DENSITIES, "default"),
    readingWidth: one(o.readingWidth, WIDTHS, "default"),
    motion: one(o.motion, MOTIONS, "system"),
  };
}

export function readDevice(text: string | null | undefined): DevicePrefs {
  if (!text) return { ...DEVICE_DEFAULTS };
  try {
    return cleanDevice(JSON.parse(text));
  } catch {
    return { ...DEVICE_DEFAULTS };
  }
}

/** What is kept: only what is not its default. Null: nothing to keep. */
export function keptDevice(d: DevicePrefs): string | null {
  const said = Object.fromEntries(Object.entries(d).filter(([k, v]) => v !== DEVICE_DEFAULTS[k as keyof DevicePrefs]));
  return Object.keys(said).length ? JSON.stringify(said) : null;
}

/** The next text size up or down, held at the ends; 0 puts it back to 100%. */
export function stepText(now: number, dir: -1 | 0 | 1): number {
  if (dir === 0) return 100;
  const i = TEXT_STEPS.indexOf(step(now, TEXT_STEPS, 100) as (typeof TEXT_STEPS)[number]);
  return TEXT_STEPS[Math.max(0, Math.min(TEXT_STEPS.length - 1, i + dir))]!;
}

/** The three scales as numbers, 1 at 100%. A reading or code size said is its own, whatever the text size is. */
export const scalesOf = (d: DevicePrefs): { text: number; read: number; mono: number } => ({
  text: d.fontScale / 100,
  read: (d.readingScale ?? d.fontScale) / 100,
  mono: (d.codeScale ?? d.fontScale) / 100,
});

/** The thread's reading column by default, px: `--th-col` (design/app.css). */
export const COLUMN = 768;
/** The end gutter Full leaves for the turn scrubber: under a mouse, under a finger. */
export const FULL_GUTTER = { fine: 56, coarse: 64 } as const;

/** The thread's reading column in a pane `width` wide, px. Full takes the pane less a gutter at each side. */
export function columnOf(choice: ReadingWidth, width: number, coarse = false): number {
  switch (choice) {
    case "narrow":
      return 640;
    case "wide":
      return 960;
    case "full":
      return Math.max(COLUMN, width - 2 * (coarse ? FULL_GUTTER.coarse : FULL_GUTTER.fine));
    default:
      return COLUMN;
  }
}

/** A member's bubble: at most this share of the column, and at most this wide, px. */
export const bubbleOf = (choice: ReadingWidth): { share: number; most: number } =>
  choice === "narrow" ? { share: 0.88, most: 520 } : choice === "wide" ? { share: 0.8, most: 680 } : choice === "full" ? { share: 0.72, most: 880 } : { share: 0.88, most: 560 };

/** Between two turns, px (`--u-gap-turn`): a mouse's; a finger's Compact keeps 16. */
export const turnGapOf = (d: Density, coarse = false): number => (d === "compact" ? (coarse ? 16 : 14) : d === "comfortable" ? 28 : 20);
