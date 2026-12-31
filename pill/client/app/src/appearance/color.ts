// Color arithmetic for palettes: WCAG contrast, OKLCH, and the moves that make a color readable (wiki
// design/appearance-and-theming/ui-and-palettes/palette-checks, section 5). Pure: no page, no signals.
//
// Two orders matter. A color is moved in lightness alone, so its hue stays the member's. And a theme's surfaces are held
// to where text can read on them BEFORE any text is moved: on random themes, moving the text alone leaves four in five
// with some pair no text color can clear.

import type { AccentFill, Hex, Shade } from "./types";

const HEX6 = /^#[0-9a-f]{6}$/i;

/** Whether `v` is exactly `#RRGGBB`: the one shape a color may have before it is written into a style. */
export const isHex = (v: unknown): v is Hex => typeof v === "string" && v.length === 7 && HEX6.test(v);

export type Rgb = [number, number, number];

/** 0 to 255 each. */
export const rgbOf = (c: Hex): Rgb => [parseInt(c.slice(1, 3), 16), parseInt(c.slice(3, 5), 16), parseInt(c.slice(5, 7), 16)];
const byte = (v: number): number => Math.round(Math.max(0, Math.min(255, v)));
export const hexOf = (rgb: Rgb): Hex => `#${rgb.map((v) => byte(v).toString(16).padStart(2, "0")).join("").toUpperCase()}`;

/** `a` moved `t` of the way to `b`, in sRGB as CSS's `color-mix(in srgb, …)`. */
export function mix(a: Hex, b: Hex, t: number): Hex {
  const [x, y] = [rgbOf(a), rgbOf(b)];
  return hexOf([x[0] + (y[0] - x[0]) * t, x[1] + (y[1] - x[1]) * t, x[2] + (y[2] - x[2]) * t]);
}

/** `rgb(r g b / a)`, for a shadow or a wash. */
export const withAlpha = (c: Hex, a: number): string => `rgb(${rgbOf(c).join(" ")} / ${a})`;

const linear = (v: number): number => {
  const s = v / 255;
  return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
};

/** WCAG's relative luminance. */
export function luminance(c: Hex): number {
  const [r, g, b] = rgbOf(c);
  return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
}

/** WCAG's contrast ratio of two colors. */
export function contrast(a: Hex, b: Hex): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

export type Lch = [lightness: number, chroma: number, hue: number];

/** OKLCH: lightness 0 to 1, chroma, hue in degrees. */
export function oklch(c: Hex): Lch {
  const [r, g, b] = rgbOf(c).map(linear) as Rgb;
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  return [L, Math.hypot(A, B), ((Math.atan2(B, A) * 180) / Math.PI + 360) % 360];
}

function linearOf(L: number, C: number, H: number): Rgb {
  const h = (H * Math.PI) / 180;
  const a = C * Math.cos(h);
  const b = C * Math.sin(h);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s];
}
const inGamut = (rgb: Rgb): boolean => rgb.every((v) => v >= -0.0001 && v <= 1.0001);
const encode = (v: number): number => {
  const x = Math.max(0, Math.min(1, v));
  return 255 * (x <= 0.0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - 0.055);
};

/** The sRGB color of an OKLCH one: its lightness and hue kept, its chroma lowered until sRGB holds it. */
export function fromLch(L: number, C: number, H: number): Hex {
  const l = Math.max(0, Math.min(1, L));
  let rgb = linearOf(l, C, H);
  if (!inGamut(rgb)) {
    let lo = 0;
    let hi = C;
    for (let i = 0; i < 24; i++) {
      const mid = (lo + hi) / 2;
      if (inGamut(linearOf(l, mid, H))) lo = mid;
      else hi = mid;
    }
    rgb = linearOf(l, lo, H);
  }
  return hexOf(rgb.map(encode) as Rgb);
}

const other = (shade: Shade): Shade => (shade === "dark" ? "light" : "dark");

/**
 * Each tone's own ink: Pill Default's text, and the wordmark's two drawings (design/pill-dev-lockup-on-dark.svg,
 * -on-light.svg). Neither is pure white or black, so what has 3:1 in one of them has it in those too.
 */
const INK: Readonly<Record<Shade, Hex>> = { dark: "#F4F4F1", light: "#121311" };

/**
 * Which of Dark and Light a ground itself is, whatever its mode is called: a member's own theme may have a dark ground for
 * its Light. The mode where its own ink has 3:1 on `ground`, else the other. The web app's one measure of it: the page's
 * colors, the root's `data-ground` (`groundTone.ts`) and the system's words over the page (`theme.ts`) all go by this. The
 * Android shell has a copy (`barIconsDark` in `PillNativePlugin.kt`), by the same two inks and 3:1: change both together.
 */
export const toneOf = (ground: Hex, shade: Shade): Shade => (contrast(INK[shade], ground) >= 3 ? shade : other(shade));

/** Text that reads on a fill: always at least 4.5:1, as white or black always is. */
export function onFill(fill: Hex): Hex {
  const best = contrast("#121311", fill) > contrast("#FFFFFF", fill) ? "#121311" : "#FFFFFF";
  return contrast(best, fill) >= 4.5 ? best : "#000000";
}

/**
 * What a filled button's own fill takes under the pointer (`--u-wash-pri`, design/hover-fill.css): 14% of its words'
 * color, as the page's default says, or, where the words would fall under 4.5:1 on that, of black or white away from
 * them, which only makes them read better.
 */
export function fillWash(fill: Hex, on: Hex): { color: Hex; alpha: number } {
  const alpha = 0.14;
  if (contrast(on, mix(fill, on, alpha)) >= 4.5) return { color: on, alpha };
  return { color: luminance(on) > luminance(fill) ? "#000000" : "#FFFFFF", alpha };
}

/** What a color must clear: a background, and the least contrast on it. */
export type Pair = readonly [background: Hex, minimum: number];

/** The least move in lightness that clears every pair, hue kept: lighter on Dark, deeper on Light. Null where none does. */
export function autoFix(c: Hex, shade: Shade, pairs: readonly Pair[]): Hex | null {
  const pass = (x: Hex): boolean => pairs.every(([bg, min]) => contrast(x, bg) >= min);
  if (pass(c)) return c;
  const [L, C, H] = oklch(c);
  const dir = shade === "dark" ? 1 : -1;
  for (let i = 1; i <= 400; i++) {
    const l = L + (dir * i) / 400;
    if (l < 0 || l > 1) break;
    const x = fromLch(l, C, H);
    if (pass(x)) return x;
  }
  const end = shade === "dark" ? "#FFFFFF" : "#000000";
  return pass(end) ? end : null;
}

/** `autoFix` the tone's own way first, then the other: a color has one of the two on any ground but a middling one. */
export const fixEither = (c: Hex, tone: Shade, pairs: readonly Pair[]): Hex | null => autoFix(c, tone, pairs) ?? autoFix(c, other(tone), pairs);

/**
 * `c` where it reads on every one of `grounds` at `least`. If not, moved in lightness, hue kept: the shade's own way
 * first, then the other. Where no lightness of its hue does (grounds far apart, one dark and one light), the grey that
 * reads best on the worst of them: over `least` wherever any grey is, and never under 2:1 on two grounds.
 */
export function readable(c: Hex, shade: Shade, grounds: readonly Hex[], least: number): Hex {
  const pairs = grounds.map((g) => [g, least] as const);
  const moved = fixEither(c, shade, pairs);
  if (moved) return moved;
  let best = "#000000";
  let ratio = 0;
  for (let v = 0; v < 256; v++) {
    const grey = hexOf([v, v, v]);
    const worst = Math.min(...grounds.map((g) => contrast(grey, g)));
    if (worst > ratio) [best, ratio] = [grey, worst];
  }
  return best;
}

/** A surface light text (Dark) or dark text (Light) can always read on; one that is already so is left as it is. */
export function clampSurface(c: Hex, shade: Shade): Hex {
  const [L, C, H] = oklch(c);
  const dark = shade === "dark";
  const l = dark ? Math.min(L, 0.42) : Math.max(L, 0.84);
  const k = Math.min(C, dark ? 0.1 : 0.08);
  return l === L && k === C ? c : fromLch(l, k, H);
}

/** An accent as it is drawn on `surfaces`: moved only as far as 3:1 on each needs. Null where no lightness reaches it. */
export function resolveAccent(hex: Hex, shade: Shade, surfaces: readonly Hex[]): AccentFill | null {
  const fill = fixEither(hex, shade, surfaces.map((s) => [s, 3] as const));
  return fill === null ? null : { fill, on: onFill(fill), moved: fill.toUpperCase() !== hex.toUpperCase() };
}

/** A changed line's ground: the change color's hue over the panel, as quiet as Pill Default's on a panel of that tone. */
export function lineTint(panel: Hex, change: Hex, shade: Shade): Hex {
  const dark = toneOf(panel, shade) === "dark";
  const [L] = oklch(panel);
  const H = oklch(change)[2];
  for (let i = 0; i <= 160; i++) {
    const x = fromLch(L + ((dark ? 1 : -1) * i) / 400, dark ? 0.042 : 0.032, H);
    if (contrast(x, panel) >= (dark ? 1.27 : 1.17)) return x;
  }
  return panel;
}
