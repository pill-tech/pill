// A Terminal's sixteen colors from a palette (wiki design/appearance-and-theming/ui-and-palettes/palette-checks, section
// 1). Pill Default, True Black and High Contrast are drawn as the Terminal always was: from their own change colors, no
// orange, magenta a mix of rose and blue. The rest have six hues of their own. Pure: `terminal/theme.ts` gives them to
// xterm.js, `sheet.ts` to a job's output.

import { mix } from "./color";
import type { Hex, Palette, Shade } from "./types";

export interface Ansi {
  black: Hex;
  red: Hex;
  green: Hex;
  yellow: Hex;
  blue: Hex;
  magenta: Hex;
  cyan: Hex;
  white: Hex;
  brightBlack: Hex;
  brightRed: Hex;
  brightGreen: Hex;
  brightYellow: Hex;
  brightBlue: Hex;
  brightMagenta: Hex;
  brightCyan: Hex;
  brightWhite: Hex;
}

export function ansiFor(palette: Palette, shade: Shade): Ansi {
  const p = palette[shade];
  const dark = shade === "dark";
  const fg = p.text;
  // A bright color leans to the text's tone: lighter on Dark, deeper on Light.
  const bright = (c: Hex): Hex => mix(c, fg, dark ? 0.3 : 0.25);
  if (p.ansi) {
    const h = p.ansi;
    return {
      black: dark ? p.float : fg,
      ...h,
      // Never `key`, as below: in a hued palette it is purple, pink or red.
      white: p.text_muted,
      brightBlack: p.text_muted,
      brightRed: bright(h.red),
      brightGreen: bright(h.green),
      brightYellow: bright(h.yellow),
      brightBlue: bright(h.blue),
      brightMagenta: bright(h.magenta),
      brightCyan: bright(h.cyan),
      brightWhite: fg,
    };
  }
  const magenta = mix(p.deleted, p.modified, 0.5);
  // Light's green, deepened a tenth toward the ink: as the palette has it, 4.3:1 on Paper 2.
  const green = dark ? p.added : mix(p.added, fg, 0.1);
  return {
    // Black and white are the grounds' neighbours: Dark's black a step above its ground, Light's white a step below its
    // text, so a program's "black on default" or "white on default" still reads.
    black: palette.id === "pill" ? "#2A2B27" : dark ? p.float : fg,
    red: p.deleted,
    green,
    yellow: p.renamed,
    blue: p.modified,
    magenta,
    cyan: p.name,
    white: dark ? p.key : p.text_muted,
    brightBlack: p.text_muted,
    brightRed: bright(p.deleted),
    brightGreen: dark ? p.string : bright(green),
    brightYellow: bright(p.renamed),
    brightBlue: dark ? p.number : bright(p.modified),
    brightMagenta: bright(magenta),
    brightCyan: bright(p.name),
    brightWhite: dark ? fg : p.key,
  };
}
