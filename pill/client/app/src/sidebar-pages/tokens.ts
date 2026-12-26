// The Unified UX tokens a Page is drawn with (`--u-*`), as the app pushes them into the frame. The warm monochrome
// palette of board 9c (`--pd-ink*` / `--pd-paper*`); no orange anywhere. Density follows the frame the app is drawn in
// (`desk` / `phone`) and the pointer (`fine` / `coarse`), never the width.

import { withAlpha } from "../appearance/color";
import { fontPx } from "../appearance/typeScale";
import type { AccentFill, Palette } from "../appearance/types";
import type { ThemeState } from "./types";

/** The tokens the app pushes into a frame as it is drawn (Dark / Light, frame, pointer, safe area, keyboard). */
export const PUSHED_TOKENS = [
  "--u-ground",
  "--u-panel",
  "--u-step",
  "--u-rule",
  "--u-text",
  "--u-text-2",
  "--u-fault",
  "--u-ok",
  "--u-focus",
  "--u-select",
  "--u-safe-b",
  "--u-kb",
  "--u-gutter",
  "--u-row",
  "--u-tap",
  "--u-fs",
  "--u-fs-input",
] as const;

/** Every token a Page may use (`kit: 2`, wiki `architecture/sidebar-pages` v2): the pushed ones and the kit's fixed type and radii. */
export const TOKEN_NAMES = [...PUSHED_TOKENS, "--u-sans", "--u-mono", "--u-r", "--u-r-s", "--u-r-pill"] as const;

const DARK = {
  "--u-ground": "#121311",
  "--u-panel": "#1D1E1B",
  "--u-step": "#2A2B27",
  "--u-rule": "#2A2B27",
  "--u-text": "#F4F4F1",
  "--u-text-2": "#9FA197",
  "--u-fault": "#FF5C6C",
  "--u-ok": "#2E9E5B",
  "--u-focus": "#F4F4F1",
  "--u-select": "rgba(244, 244, 241, 0.22)",
};

const LIGHT = {
  "--u-ground": "#F4F4F1",
  "--u-panel": "#E7E7E2",
  "--u-step": "#DCDCD6",
  "--u-rule": "#D6D6D0",
  "--u-text": "#121311",
  "--u-text-2": "#5A5C54",
  "--u-fault": "#B81528",
  "--u-ok": "#22894B",
  "--u-focus": "#121311",
  "--u-select": "rgba(18, 19, 17, 0.18)",
};

export const PALETTES = { dark: DARK, light: LIGHT } as const;

/**
 * A palette's own values for a Page, by the same names: `--u-ok` is its added, `--u-step` its control's tone, chosen
 * words take the accent's wash. Pill Default with no accent is the two tables above, to the letter.
 */
export function colorsFor(mode: "dark" | "light", palette?: Palette | null, accent?: AccentFill | null): Record<string, string> {
  const said: Record<string, string> = { ...(mode === "light" ? LIGHT : DARK) };
  if (palette && palette.id !== "pill") {
    const p = palette[mode];
    Object.assign(said, {
      "--u-ground": p.ground,
      "--u-panel": p.panel,
      "--u-step": p.float,
      "--u-rule": p.line,
      "--u-text": p.text,
      "--u-text-2": p.text_muted,
      "--u-fault": p.fault,
      "--u-ok": p.added,
      "--u-focus": p.text,
      "--u-select": withAlpha(p.text, mode === "dark" ? 0.22 : 0.18),
    });
  }
  if (accent) said["--u-select"] = withAlpha(accent.fill, 0.24);
  return said;
}

const px = (n: number) => `${Math.max(0, Math.round(Number.isFinite(n) ? n : 0))}px`;

/** The `--u-*` values for how the app is drawn now. */
export function tokensFor(s: ThemeState): Record<string, string> {
  const phone = s.frame === "phone";
  const coarse = s.pointer === "coarse";
  const scale = s.scale ?? 1;
  return {
    ...colorsFor(s.mode, s.palette, s.accent),
    "--u-safe-b": px(s.safeB),
    "--u-kb": px(s.kb),
    "--u-gutter": "16px",
    "--u-row": phone ? "52px" : coarse ? "44px" : "36px",
    "--u-tap": phone || coarse ? "44px" : "32px",
    "--u-fs": `${fontPx(phone ? 15 : 13, scale)}px`,
    // The frame's own size: the app's viewport never scales (index.html), so iOS never zooms into a field on focus.
    "--u-fs-input": `${fontPx(phone ? 15 : 13, scale)}px`,
  };
}

/** A token value the frame's style can take as it is: no way out of the declaration it sits in. */
export function safeValue(v: string): boolean {
  return typeof v === "string" && v.length <= 200 && !/[<>{};\\]|\/\*/.test(v);
}

/** The tokens as a `:root` block, for the page as it is first assembled. */
export function tokensCss(vars: Record<string, string>): string {
  const lines = Object.entries(vars)
    .filter(([k, v]) => /^--u-[a-z0-9-]+$/.test(k) && safeValue(v))
    .map(([k, v]) => `${k}:${v}`);
  return `:root{${lines.join(";")}}`;
}
