// A theme of the member's own, as its builder edits it (wiki design/appearance-and-theming/ui-and-palettes/screens,
// section 2): its colors in rows, how each reads where it is used, and the moves that make one read. Pure: no page, no
// signals. What a theme leaves out is worked out as the page draws it (`wholeCustom`), and is never written here.

import { autoFix, contrast, isHex, oklch, onFill } from "./color";
import { autoFixContrast, baseOf, contrastRows, presetOf, wholeCustom } from "./palettes";
import type { ThemeDraft } from "./importExport";
import type { CustomSyntaxPalette, CustomThemePalette, Hex, PaletteMode, Shade } from "./types";

export type CoreToken = "ground" | "panel" | "control" | "text" | "text_muted";
export type MoreToken = "float" | "line" | "button" | "on_button" | "fault";
export type SyntaxToken = keyof CustomSyntaxPalette;
export type Token = CoreToken | MoreToken | SyntaxToken;

const CORE: readonly Token[] = ["ground", "panel", "control", "text", "text_muted"];
const SYNTAX: readonly Token[] = ["key", "string", "number", "name", "added", "deleted", "modified", "renamed"];
const SURFACES: readonly Token[] = ["panel", "control", "float"];

/** The builder's rows, in its groups and order. */
export const GROUPS: ReadonlyArray<{ name: string; rows: ReadonlyArray<readonly [Token, string]> }> = [
  { name: "Surfaces", rows: [["ground", "Page"], ["panel", "Panel"], ["control", "Control"], ["float", "Menu"], ["line", "Lines"]] },
  { name: "Text", rows: [["text", "Text"], ["text_muted", "Secondary"], ["fault", "Fault"]] },
  { name: "Buttons and accent", rows: [["button", "Button"], ["on_button", "Button text"]] },
  { name: "Code and syntax", rows: [["key", "Keywords"], ["string", "Strings"], ["number", "Numbers"], ["name", "Names"], ["added", "Added"], ["deleted", "Deleted"], ["modified", "Modified"], ["renamed", "Renamed"]] },
];

/** What a color is read on, as the chip's list says it. */
const ON: Readonly<Record<string, string>> = { ground: "Page", panel: "Panel", control: "Control", float: "Menu", button: "Button", tint_added: "Added lines", tint_deleted: "Deleted lines" };

/** The least contrast every color that is read must have. */
export const NEED = 4.5;

/** Whether a theme may leave a color out, to be worked out from the others. */
export const mayBeAuto = (t: Token): boolean => !CORE.includes(t);

/** What a theme's half says of a color; undefined, it is worked out. */
export const saidIn = (c: CustomThemePalette, t: Token): Hex | undefined => (SYNTAX.includes(t) ? c.syntax?.[t as SyntaxToken] : c[t as CoreToken | MoreToken]);

/** The half with one color said, or (null) left to be worked out again. One it must say stays as it is for null. */
export function withColor(c: CustomThemePalette, t: Token, color: Hex | null): CustomThemePalette {
  if (color === null && !mayBeAuto(t)) return c;
  if (!SYNTAX.includes(t)) {
    const out = { ...c, [t]: color ?? undefined } as CustomThemePalette;
    if (color === null) delete out[t as MoreToken];
    return out;
  }
  const syntax: CustomSyntaxPalette = { ...c.syntax };
  if (color === null) delete syntax[t as SyntaxToken];
  else syntax[t as SyntaxToken] = color;
  const { syntax: _, ...rest } = c;
  return Object.keys(syntax).length ? { ...rest, syntax } : rest;
}

/** A color as it is typed: `#abc`, `abc`, `#AABBCC` or `aabbcc`, as `#AABBCC`. Anything else is null. */
export function typedHex(text: string): Hex | null {
  const m = /^#?([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(text.trim());
  if (!m) return null;
  const v = m[1]!;
  return `#${v.length === 3 ? [...v].map((x) => x + x).join("") : v}`.toUpperCase();
}

export type Level = "AAA" | "AA" | "Low" | "Flat";
export interface Chip {
  level: Level;
  /** The lowest of its pairs, cut (never rounded up) to a tenth: 4.49 is not 4.5. Null for `Flat`. */
  ratio: string | null;
  pairs: ReadonlyArray<{ on: string; ratio: string; low: boolean }>;
}
export interface ThemeRow {
  token: Token;
  name: string;
  /** The color drawn: the theme's own, or the one worked out. */
  color: Hex;
  auto: boolean;
  chip: Chip | null;
}

export const ratioWords = (r: number): string => (Math.floor(r * 10 + 1e-6) / 10).toFixed(1);
export const levelOf = (r: number): Level => (r >= 7 ? "AAA" : r >= NEED ? "AA" : "Low");

/** A half as the page works it out, but for the guard on `text`: a chip says what the theme says, not what is drawn for it. */
function whole(t: ThemeDraft, shade: Shade): PaletteMode {
  const drawn = wholeCustom(t[shade], shade, baseOf(t));
  return { ...drawn, text: isHex(t[shade].text) ? t[shade].text.toUpperCase() : drawn.text };
}

/** Whether a surface is too near the one under it to be seen as a step. */
function flat(m: PaletteMode, t: Token): boolean {
  const under = t === "panel" ? m.ground : m.panel;
  const c = m[t as "panel" | "control" | "float"];
  return contrast(c, under) < 1.05 && Math.abs(oklch(c)[0] - oklch(under)[0]) < 0.02;
}

/**
 * The rows worked out already, by the half they are of. A draft is never changed in place, and an edit makes only the half
 * it is in anew: so a color dragged works its own mode out once, however many parts of the builder ask, and the other not
 * at all.
 */
const known = new WeakMap<CustomThemePalette, { base: string | undefined; shade: Shade; rows: ReadonlyMap<Token, ThemeRow> }>();

/** Every row of one mode, keyed as the builder draws them. */
export function rowsOf(t: ThemeDraft, shade: Shade): ReadonlyMap<Token, ThemeRow> {
  const was = known.get(t[shade]);
  if (was && was.base === t.base && was.shade === shade) return was.rows;
  const rows = workedOut(t, shade);
  known.set(t[shade], { base: t.base, shade, rows });
  return rows;
}
function workedOut(t: ThemeDraft, shade: Shade): ReadonlyMap<Token, ThemeRow> {
  const m = whole(t, shade);
  const read = new Map(contrastRows(m, NEED).map((r) => [r.token, r]));
  const out = new Map<Token, ThemeRow>();
  for (const g of GROUPS)
    for (const [token, name] of g.rows) {
      const r = read.get(token);
      const chip: Chip | null = r
        ? { level: levelOf(r.least), ratio: ratioWords(r.least), pairs: r.pairs.map((p) => ({ on: ON[p.on] ?? p.on, ratio: ratioWords(p.ratio), low: p.ratio < NEED })) }
        : SURFACES.includes(token) && flat(m, token)
          ? { level: "Flat", ratio: null, pairs: [] }
          : null;
      out.set(token, { token, name, color: m[token] as Hex, auto: saidIn(t[shade], token) === undefined, chip });
    }
  return out;
}

/** How many colors of one mode are under the least contrast. */
export const lowIn = (t: ThemeDraft, shade: Shade): number => [...rowsOf(t, shade).values()].filter((r) => r.chip?.level === "Low").length;

/** Both modes with every color readable (`autoFixContrast`): surfaces, then tints, then text. */
export const fixAll = (t: ThemeDraft): ThemeDraft => ({ ...t, dark: autoFixContrast(t.dark, "dark", baseOf(t)), light: autoFixContrast(t.light, "light", baseOf(t)) });

/**
 * One color moved, in lightness alone, until it reads on everything it is used on. Where no lightness of its hue does (its
 * surfaces are too far apart, or stand in the middle), the whole mode is fixed, surfaces first.
 */
export function fixRow(t: ThemeDraft, shade: Shade, token: Token): ThemeDraft {
  const m = whole(t, shade);
  const r = contrastRows(m, NEED).find((x) => x.token === token);
  if (!r || r.least >= NEED) return t;
  const color = token === "on_button" ? onFill(m.button) : autoFix(r.color, shade, r.pairs.map((p) => [m[p.on as keyof PaletteMode] as Hex, NEED] as const));
  return color ? { ...t, [shade]: withColor(t[shade], token, color) } : { ...t, [shade]: autoFixContrast(t[shade], shade, baseOf(t)) };
}

/**
 * A preset as a theme that draws the same: its five colors, and of the rest only what would be worked out as another
 * color. So what a theme started from it leaves alone stays worked out, and follows the colors that are changed.
 */
export function startFrom(preset: string, name: string): ThemeDraft {
  const p = presetOf(preset) ?? presetOf("pill")!;
  const half = (shade: Shade): CustomThemePalette => {
    const m = p[shade];
    let out: CustomThemePalette = { ground: m.ground, panel: m.panel, control: m.control, text: m.text, text_muted: m.text_muted };
    for (const g of GROUPS)
      for (const [t] of g.rows) {
        if (!mayBeAuto(t)) continue;
        if ((wholeCustom(out, shade, p)[t] as Hex) !== m[t]) out = withColor(out, t, m[t] as Hex);
      }
    return out;
  };
  return { name, base: p.id, dark: half("dark"), light: half("light") };
}

export const sameTheme = (a: ThemeDraft, b: ThemeDraft): boolean => {
  const flatOf = (t: ThemeDraft): string => {
    const half = (c: CustomThemePalette) => GROUPS.flatMap((g) => g.rows.map(([k]) => saidIn(c, k)?.toUpperCase() ?? ""));
    return JSON.stringify([t.name, t.base ?? "", half(t.dark), half(t.light)]);
  };
  return flatOf(a) === flatOf(b);
};
