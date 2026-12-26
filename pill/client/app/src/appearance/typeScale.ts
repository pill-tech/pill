// Every size of type the app draws, at any text size (wiki design/appearance-and-theming/ui-and-palettes/type-and-scale,
// sections 2 to 4). The stylesheets keep saying their sizes in px, as drawn at 100%; the build reads each as a token of
// this scale (`tools/postcss-appearance.mjs`): `font:500 13px/20px` is drawn as `var(--u-fs-13)` over `var(--u-ls-20)`,
// whose values are said once on the root by `typeScaleCss`. The app works the same numbers out here where script needs
// them (a turn's height before it is drawn). Pure: no page, no signals. At 100% every token is its own number exactly.

/** The three things that size by themselves: the interface, what is read, and code. */
export type Channel = "ui" | "read" | "mono";

/** A size of type and its line, each channel's token names and the root variable it follows. */
export const CHANNELS: Readonly<Record<Channel, { size: string; line: string; scale: string }>> = {
  ui: { size: "--u-fs-", line: "--u-ls-", scale: "--u-scale" },
  read: { size: "--u-fr-", line: "--u-lr-", scale: "--u-read-scale" },
  mono: { size: "--u-fm-", line: "--u-lm-", scale: "--u-mono-scale" },
};

/** The sizes and lines a token is made for, px at 100%. One not here is still scaled, by a sum of its own. */
export const SIZES: readonly number[] = [9, 10, 10.5, 11, 11.5, 12, 12.5, 13, 13.5, 14, 15, 16, 17, 18, 20, 22, 24, 26, 28, 32, 42];
export const LINES: readonly number[] = [12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 28, 29, 30, 32, 34, 36, 38, 40, 46];

/**
 * The smallest a size is ever drawn, px: at 85% a label still reads. 16 never shrinks: it is the size of a field under a
 * finger, and iOS zooms the page into any smaller one.
 */
export function floorOf(size: number): number {
  if (size === 16) return 16;
  if (size <= 10) return size;
  if (size < 12) return 10;
  if (size < 13) return 10.5;
  if (size < 14) return 11;
  if (size < 15) return 12;
  if (size < 18) return 13;
  if (size < 26) return 15;
  return size === 26 ? 22 : 0;
}
/** A dock label's line keeps 13px under its 10px words. */
export const lineFloorOf = (line: number): number => (line === 14 ? 13 : 0);

/** To the nearest `step`, a half rounded up, as CSS `round(nearest, …)`. The nudge takes 0.92 * 12.5's last bit out. */
const near = (v: number, step: number): number => Math.floor(v / step + 0.5 + 1e-9) * step;

/** A size of type at `scale` (1 is 100%), px: to the half pixel, never under its floor. */
export const fontPx = (size: number, scale: number): number => Math.max(floorOf(size), near(size * scale, 0.5));
/** A line's height at `scale`, px: whole. */
export const linePx = (line: number, scale: number): number => Math.max(lineFloorOf(line), near(line * scale, 1));

/** A number as a name may hold it: `12.5` is `12_5`. */
export const nameOf = (n: number): string => String(n).replace(".", "_");

const sum = (px: number, scale: string, floor: number, step: number | null): string => {
  const at = `${px}px * var(${scale})`;
  const v = step === null ? `calc(${at})` : `round(nearest, ${at}, ${step}px)`;
  return floor ? `max(${floor}px, ${v})` : v;
};

/** One channel's tokens as declarations. `rounded`: for an engine with `round()`; without it a size is not snapped. */
export function typeScaleDecls(channel: Channel, rounded: boolean): Array<[name: string, value: string]> {
  const c = CHANNELS[channel];
  return [
    ...SIZES.map((n): [string, string] => [c.size + nameOf(n), sum(n, c.scale, floorOf(n), rounded ? 0.5 : null)]),
    ...LINES.map((n): [string, string] => [c.line + nameOf(n), sum(n, c.scale, lineFloorOf(n), rounded ? 1 : null)]),
  ];
}
