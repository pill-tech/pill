// A palette and an accent as the one stylesheet they are drawn by. Every rule of the app reads its colors from the role
// tokens (`--u-*`, design/unified.css), and the boards' older names follow those (`appearance.css`), so a palette is the
// roles said again, for Dark and for Light, over the page's own: on the root, and on the app's frame (`.pd`) where it
// says a mode itself. Pill Default with no accent is no stylesheet at all. Pure: `apply.ts` puts it on the page, and
// keeps the same values for `public/boot-guard.js` to put there before the first paint of the next start.
//
// Every value written here is a color the engine made or `isHex` passed: a name or a color of a member's theme never
// reaches the sheet as text.

import { fillWash, fixEither, isHex, mix, toneOf, withAlpha } from "./color";
import { accentOn } from "./palettes";
import { ansiFor } from "./terminalColors";
import type { Hex, Palette, PaletteMode, Shade } from "./types";

/** The style element's id, on the page and in the boot guard. */
export const SHEET_ID = "pill-appearance";

/** Where each mode's values are said. The doubled attribute outweighs every rule that sets a role for a whole frame. */
export const WHERE: Readonly<Record<Shade, string>> = {
  dark: 'html[data-u-look][data-u-look]:not([data-mode="paper"]),html[data-u-look][data-u-look] .pd[data-mode="ink"]',
  light: 'html[data-u-look][data-u-look][data-mode="paper"],html[data-u-look][data-u-look] .pd[data-mode="paper"]',
};

/** The ten hues a name on the agent board is written in (design/app.css), as they are on Pill Default. */
export const NAME_HUES: Readonly<Record<Shade, readonly string[]>> = {
  dark: ["#E78F9A", "#B7AA20", "#97B249", "#5FBC76", "#13BC98", "#00BBBB", "#00B6D6", "#49B2F3", "#DE8DD6", "#F088B2"],
  light: ["#A63746", "#676012", "#516600", "#0C6D32", "#006C4F", "#006A6C", "#006782", "#00639B", "#894684", "#974067"],
};

/** What a primary's fill takes under the pointer (`fillWash`). */
const washPri = (fill: Hex, on: Hex): string => {
  const w = fillWash(fill, on);
  return withAlpha(w.color, w.alpha);
};

/** The roles of one mode of a palette, by their tokens. */
export function paletteVars(p: Palette, shade: Shade): Record<string, string> {
  const m: PaletteMode = p[shade];
  // How strong a shadow is, and which hues read, go by the ground itself: a member's Light may have a dark one.
  const tone = toneOf(m.ground, shade);
  const dark = tone === "dark";
  const a = ansiFor(p, shade);
  const out: Record<string, string> = {
    "--u-ground": m.ground,
    "--u-panel": m.panel,
    "--u-control": m.control,
    "--u-control-g": m.control_g,
    "--u-float": m.float,
    "--u-float-step": m.float_step,
    "--u-text": m.text,
    "--u-text-2": m.text_muted,
    "--u-line": m.line,
    "--u-button": m.button,
    "--u-on-button": m.on_button,
    "--u-fault": m.fault,
    "--u-shade": withAlpha(m.shade, dark ? 0.4 : 0.1),
    "--u-scrim": withAlpha(m.shade, dark ? 0.56 : 0.32),
    "--u-switch-mix": `${m.switch_mix}%`,
    "--u-switch-mix-hover": `${m.switch_mix + 6}%`,
    "--u-key": m.key,
    "--u-string": m.string,
    "--u-number": m.number,
    "--u-name": m.name,
    "--u-added": m.added,
    "--u-deleted": m.deleted,
    "--u-modified": m.modified,
    "--u-renamed": m.renamed,
  };
  // The page's own already where it is the words' color, as in every preset; a member's own button may need the other.
  if (fillWash(m.button, m.on_button).color !== m.on_button) out["--u-wash-pri"] = washPri(m.button, m.on_button);
  if (p.strongRule) out["--u-rule"] = m.line;
  if (m.tint_added) out["--u-tint-added"] = m.tint_added;
  if (m.tint_deleted) out["--u-tint-deleted"] = m.tint_deleted;
  // Each name's hue kept, moved in lightness until it reads on every surface a name sits on.
  const least = p.id === "high-contrast" ? 7 : 4.5;
  NAME_HUES[tone].forEach((c, i) => (out[`--u${i}`] = fixEither(c, tone, [m.ground, m.panel, m.float].map((bg) => [bg, least] as const)) ?? m.text));
  // A job's output, by its sixteen names (design/canvas.css).
  const ansi = [a.black, a.red, a.green, a.yellow, a.blue, a.magenta, a.cyan, a.white, a.brightBlack, a.brightRed, a.brightGreen, a.brightYellow, a.brightBlue, a.brightMagenta, a.brightCyan, a.brightWhite];
  ansi.forEach((c, i) => (out[`--a${i}`] = i === 0 && dark ? m.text_muted : c));
  return out;
}

/** What an accent takes: the primary fill, a switch that is on, the caret, selected words, the sidebar's open row. */
export function accentVars(accent: string | null | undefined, p: Palette, shade: Shade): Record<string, string> {
  const m = p[shade];
  const got = accentOn(accent, m, shade);
  if (!got) return {};
  return { "--u-button": got.fill, "--u-on-button": got.on, "--u-wash-pri": washPri(got.fill, got.on), "--u-caret": got.fill, "--u-select": withAlpha(got.fill, 0.24), "--u-current": mix(m.panel, got.fill, 0.1) };
}

/** Both modes' values, or null where the page's own are the ones to draw: Pill Default and no accent. */
export function lookOf(p: Palette, accent: string | null | undefined): Record<Shade, Record<string, string>> | null {
  const of = (shade: Shade) => ({ ...(p.id === "pill" ? {} : paletteVars(p, shade)), ...accentVars(accent, p, shade) });
  const look = { dark: of("dark"), light: of("light") };
  return Object.keys(look.dark).length || Object.keys(look.light).length ? look : null;
}

/** A value a sheet may hold: a color, a color with an alpha, a percent. The boot guard holds the same rule. */
export const safeVar = (name: string, value: string): boolean => /^--(?:u-[a-z0-9-]+|u\d|a\d{1,2})$/.test(name) && (isHex(value) || /^rgb\(\d{1,3} \d{1,3} \d{1,3} \/ [\d.]{1,5}\)$/.test(value) || /^\d{1,3}%$/.test(value));

export function sheetCss(look: Record<Shade, Record<string, string>> | null): string {
  if (!look) return "";
  const block = (shade: Shade): string => `${WHERE[shade]}{${Object.entries(look[shade]).filter(([k, v]) => safeVar(k, v)).map(([k, v]) => `${k}:${v}`).join(";")}}`;
  return block("dark") + block("light");
}
