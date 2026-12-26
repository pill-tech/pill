// The curated palettes and the quiet accents (wiki design/appearance-and-theming/ui-and-palettes, sections 3, 4 and 6;
// the diff tints and Terminal hues from its palette-checks page, section 1), and a member's own theme made whole. Every
// hex is the wiki's, checked pair by pair (`appearance-palettes.test.mjs` runs its gates over this table): change one
// there first. Pill Default is what `design/unified.css` says, to the letter: with it nothing is written over the page.

import { autoFix, clampSurface, contrast, isHex, lineTint, mix, oklch, onFill, readable, resolveAccent } from "./color";
import type { AccentFill, AnsiHues, AppearancePrefs, CustomTheme, CustomThemePalette, Hex, Palette, PaletteMode, Shade, SyntaxStyle } from "./types";

/** A preset's mode as its table says it: what follows by rule is worked out below (`whole`). */
type Said = Omit<PaletteMode, "control" | "control_g" | "float_step" | "button" | "on_button">;
interface Preset {
  id: string;
  name: string;
  variants: { dark: string; light: string };
  style: SyntaxStyle;
  strongRule?: boolean;
  dark: Said;
  light: Said;
}

// prettier-ignore
const TABLE: readonly Preset[] = [
  {
    id: "pill",
    name: "Pill Default",
    variants: { dark: "Dark", light: "Light" },
    style: "quiet",
    dark: {
      ground: "#121311", panel: "#1D1E1B", float: "#2A2B27", line: "#2A2B27", text: "#F4F4F1", text_muted: "#9FA197", fault: "#FF5C6C", shade: "#121311", switch_mix: 18,
      key: "#D6D8CF", string: "#8FCB9E", number: "#9CC0E4", name: "#86C7C0", added: "#3DB06C", deleted: "#EB5A78", modified: "#7FAEDB", renamed: "#D9C77A",
      tint_added: null, tint_deleted: null,
      ansi: null,
    },
    light: {
      ground: "#F4F4F1", panel: "#E7E7E2", float: "#DEDED9", line: "#D6D6D0", text: "#121311", text_muted: "#5A5C54", fault: "#C0182A", shade: "#121311", switch_mix: 20,
      key: "#33352F", string: "#285E37", number: "#2B5986", name: "#185D58", added: "#1A6B3A", deleted: "#B42D4B", modified: "#2B5986", renamed: "#7A6512",
      tint_added: null, tint_deleted: null,
      ansi: null,
    },
  },
  {
    id: "catppuccin",
    name: "Catppuccin",
    variants: { dark: "Mocha", light: "Latte" },
    style: "hued",
    dark: {
      ground: "#1E1E2E", panel: "#272839", float: "#313244", line: "#313244", text: "#CDD6F4", text_muted: "#A6ADC8", fault: "#F38BA8", shade: "#070613", switch_mix: 20,
      key: "#CBA6F7", string: "#A6E3A1", number: "#FAB387", name: "#89B4FA", added: "#A6E3A1", deleted: "#F38BA8", modified: "#89B4FA", renamed: "#F9E2AF",
      tint_added: "#2C3F2A", tint_deleted: "#4F333A",
      ansi: { red: "#F38BA8", green: "#A6E3A1", yellow: "#F9E2AF", blue: "#89B4FA", magenta: "#F5C2E7", cyan: "#94E2D5" },
    },
    light: {
      ground: "#EFF1F5", panel: "#E3E6EC", float: "#D8DCE6", line: "#D0D4DE", text: "#40435C", text_muted: "#595B73", fault: "#C20032", shade: "#101125", switch_mix: 26,
      key: "#7B25DF", string: "#1A6B00", number: "#A23B00", name: "#034FDD", added: "#1D7700", deleted: "#CD0135", modified: "#115AE9", renamed: "#925900",
      tint_added: "#C9DAC6", tint_deleted: "#EBCFCE",
      ansi: { red: "#CD0135", green: "#1D7700", yellow: "#925900", blue: "#115AE9", magenta: "#A93A8F", cyan: "#007278" },
    },
  },
  {
    id: "tokyo-night",
    name: "Tokyo Night",
    variants: { dark: "Night", light: "Day" },
    style: "hued",
    dark: {
      ground: "#1A1B26", panel: "#202437", float: "#292E42", line: "#292E42", text: "#C0CAF5", text_muted: "#989EBC", fault: "#F7768E", shade: "#05060E", switch_mix: 21,
      key: "#BB9AF7", string: "#9ECE6A", number: "#FF9E64", name: "#7AA2F7", added: "#9ECE6A", deleted: "#F7768E", modified: "#7AA2F7", renamed: "#E0AF68",
      tint_added: "#2E3A23", tint_deleted: "#4B2F33",
      ansi: { red: "#F7768E", green: "#9ECE6A", yellow: "#E0AF68", blue: "#7AA2F7", magenta: "#BB9AF7", cyan: "#7DCFFF" },
    },
    light: {
      ground: "#E1E2E7", panel: "#D1D6E4", float: "#C8CCDF", line: "#C1C5D7", text: "#313855", text_muted: "#495075", fault: "#A62229", shade: "#0E1226", switch_mix: 26,
      key: "#7121C2", string: "#3F5A1E", number: "#814100", name: "#004FAB", added: "#486428", deleted: "#B90045", modified: "#0059BE", renamed: "#765729",
      tint_added: "#BECAB4", tint_deleted: "#DBBFC1",
      ansi: { red: "#B90045", green: "#486428", yellow: "#765729", blue: "#0059BE", magenta: "#7B30CE", cyan: "#006486" },
    },
  },
  {
    id: "gruvbox",
    name: "Gruvbox",
    variants: { dark: "Dark", light: "Light" },
    style: "hued",
    dark: {
      ground: "#282828", panel: "#353332", float: "#423E3C", line: "#423E3C", text: "#EBDBB2", text_muted: "#BCAD98", fault: "#FF8A77", shade: "#0C0C0C", switch_mix: 21,
      key: "#FF917F", string: "#B8BB26", number: "#E899AE", name: "#8EC07C", added: "#B8BB26", deleted: "#FF6E59", modified: "#83A598", renamed: "#FABD2F",
      tint_added: "#43452A", tint_deleted: "#593C37",
      ansi: { red: "#FF6E59", green: "#B8BB26", yellow: "#FABD2F", blue: "#83A598", magenta: "#D3869B", cyan: "#8EC07C" },
    },
    light: {
      ground: "#FBF1C7", panel: "#F2E5BC", float: "#EBDBB2", line: "#E2D2A9", text: "#3C3836", text_muted: "#665A4F", fault: "#9D0006", shade: "#161311", switch_mix: 25,
      key: "#9D0006", string: "#635E00", number: "#8F3F71", name: "#2E6745", added: "#6D6800", deleted: "#9D0006", modified: "#076678", renamed: "#8F5A00",
      tint_added: "#D6D6BE", tint_deleted: "#EACECA",
      ansi: { red: "#9D0006", green: "#6D6800", yellow: "#8F5A00", blue: "#076678", magenta: "#8F3F71", cyan: "#38714F" },
    },
  },
  {
    id: "nord",
    name: "Nord",
    variants: { dark: "Polar Night", light: "Snow Storm" },
    style: "hued",
    dark: {
      ground: "#2E3440", panel: "#3B4252", float: "#454E60", line: "#454E60", text: "#E6ECF7", text_muted: "#BEC5D3", fault: "#FFA8AE", shade: "#080D17", switch_mix: 21,
      key: "#A7C8E9", string: "#B2CD9B", number: "#E1B9D9", name: "#95CEDE", added: "#A3BE8C", deleted: "#F6929A", modified: "#92B2D3", renamed: "#EBCB8B",
      tint_added: "#49563E", tint_deleted: "#684A4B",
      ansi: { red: "#F6929A", green: "#A3BE8C", yellow: "#EBCB8B", blue: "#92B2D3", magenta: "#CAA3C2", cyan: "#88C0D0" },
    },
    light: {
      ground: "#ECEFF4", panel: "#E0E4EB", float: "#D4DAE5", line: "#CDD3DE", text: "#2E3440", text_muted: "#4C566A", fault: "#9B414C", shade: "#0F141E", switch_mix: 24,
      key: "#3C5D86", string: "#4B6234", number: "#73506D", name: "#2A6270", added: "#546C3E", deleted: "#A34852", modified: "#456791", renamed: "#7E6120",
      tint_added: "#CBD7C2", tint_deleted: "#E9CCCD",
      ansi: { red: "#A34852", green: "#546C3E", yellow: "#7E6120", blue: "#456791", magenta: "#7D5A77", cyan: "#356C7B" },
    },
  },
  {
    id: "rose-pine",
    name: "Rosé Pine",
    variants: { dark: "Main", light: "Dawn" },
    style: "hued",
    dark: {
      ground: "#191724", panel: "#26233A", float: "#312D4A", line: "#312D4A", text: "#E0DEF4", text_muted: "#A19DBB", fault: "#EC7093", shade: "#05040E", switch_mix: 19,
      key: "#67A9C5", string: "#F6C177", number: "#C4A7E7", name: "#EBBCBA", added: "#85C78E", deleted: "#EB6F92", modified: "#9CCFD8", renamed: "#F6C177",
      tint_added: "#263C29", tint_deleted: "#4C3036",
      ansi: { red: "#EB6F92", green: "#85C78E", yellow: "#F6C177", blue: "#9CCFD8", magenta: "#C4A7E7", cyan: "#EBBCBA" },
    },
    light: {
      ground: "#FAF4ED", panel: "#F2E9E1", float: "#E9E0D8", line: "#E1D8D0", text: "#464261", text_muted: "#5F5B78", fault: "#994B62", shade: "#141024", switch_mix: 26,
      key: "#256680", string: "#875400", number: "#6B5682", name: "#964746", added: "#377642", deleted: "#9F5067", modified: "#34727D", renamed: "#955D00",
      tint_added: "#CBDECC", tint_deleted: "#EED2D8",
      ansi: { red: "#9F5067", green: "#377642", yellow: "#955D00", blue: "#34727D", magenta: "#75608D", cyan: "#A1524F" },
    },
  },
  {
    id: "dracula",
    name: "Dracula",
    variants: { dark: "Classic", light: "Alucard" },
    style: "hued",
    dark: {
      ground: "#282A36", panel: "#343746", float: "#424450", line: "#424450", text: "#F8F8F2", text_muted: "#ABB5DE", fault: "#FF958E", shade: "#0B0C16", switch_mix: 19,
      key: "#FF93CE", string: "#F1FA8C", number: "#C9A5FF", name: "#50FA7B", added: "#50FA7B", deleted: "#FF7872", modified: "#8BE9FD", renamed: "#FFB86C",
      tint_added: "#374D3A", tint_deleted: "#5D403D",
      ansi: { red: "#FF7872", green: "#50FA7B", yellow: "#F1FA8C", blue: "#BD93F9", magenta: "#FF79C6", cyan: "#8BE9FD" },
    },
    light: {
      ground: "#FFFBEB", panel: "#EFEDDC", float: "#E2DECA", line: "#DCD8C4", text: "#1F1F1F", text_muted: "#666046", fault: "#BA281A", shade: "#141414", switch_mix: 21,
      key: "#A3144D", string: "#735E00", number: "#644AC9", name: "#137008", added: "#14710A", deleted: "#C53424", modified: "#036A96", renamed: "#A34D14",
      tint_added: "#CFE0CC", tint_deleted: "#F1D5D0",
      ansi: { red: "#C53424", green: "#14710A", yellow: "#7E680A", blue: "#644AC9", magenta: "#A3144D", cyan: "#036A96" },
    },
  },
  {
    id: "solarized",
    name: "Solarized",
    variants: { dark: "Dark", light: "Light" },
    style: "hued",
    dark: {
      ground: "#002B36", panel: "#073642", float: "#15414E", line: "#15414E", text: "#C4D3D3", text_muted: "#A2B0B0", fault: "#FF8175", shade: "#000D12", switch_mix: 23,
      key: "#A2B738", string: "#4EBEB4", number: "#FF86B7", name: "#56B4FE", added: "#8FA31B", deleted: "#FF695D", modified: "#40A0E9", renamed: "#BF931B",
      tint_added: "#3E442A", tint_deleted: "#573A36",
      ansi: { red: "#FF695D", green: "#8FA31B", yellow: "#BF931B", blue: "#40A0E9", magenta: "#FD5FA6", cyan: "#36AAA0" },
    },
    light: {
      ground: "#FDF6E3", panel: "#EEE8D5", float: "#E5DEC9", line: "#DDD6C1", text: "#344950", text_muted: "#4C6168", fault: "#C40D18", shade: "#04171D", switch_mix: 26,
      key: "#566400", string: "#006A63", number: "#B50C69", name: "#00629C", added: "#606E00", deleted: "#CC1D20", modified: "#006CAC", renamed: "#846300",
      tint_added: "#D4DAC3", tint_deleted: "#EDD1CD",
      ansi: { red: "#CC1D20", green: "#606E00", yellow: "#846300", blue: "#006CAC", magenta: "#C12173", cyan: "#00746D" },
    },
  },
  {
    id: "github",
    name: "GitHub",
    variants: { dark: "Dark", light: "Light" },
    style: "hued",
    dark: {
      ground: "#0D1117", panel: "#151B23", float: "#212830", line: "#212830", text: "#F0F6FC", text_muted: "#9198A1", fault: "#FB544B", shade: "#020306", switch_mix: 18,
      key: "#FF7B72", string: "#A5D6FF", number: "#79C0FF", name: "#D2A8FF", added: "#3FB950", deleted: "#F85149", modified: "#4493F8", renamed: "#D29922",
      tint_added: "#1F3320", tint_deleted: "#422723",
      ansi: { red: "#F85149", green: "#3FB950", yellow: "#D29922", blue: "#4493F8", magenta: "#AB7DF8", cyan: "#39C5CF" },
    },
    light: {
      ground: "#FFFFFF", panel: "#EFF2F5", float: "#E4E8ED", line: "#DDE1E6", text: "#1F2328", text_muted: "#59636E", fault: "#CB1B2A", shade: "#101419", switch_mix: 21,
      key: "#C61326", string: "#0A3069", number: "#0550AE", name: "#6639BA", added: "#197E36", deleted: "#D1242F", modified: "#0969DA", renamed: "#956400",
      tint_added: "#D1E5D3", tint_deleted: "#F6DAD7",
      ansi: { red: "#D1242F", green: "#197E36", yellow: "#956400", blue: "#0969DA", magenta: "#814FDE", cyan: "#167980" },
    },
  },
  {
    id: "one",
    name: "One",
    variants: { dark: "Dark Pro", light: "Light" },
    style: "hued",
    dark: {
      ground: "#282C34", panel: "#323740", float: "#3D4350", line: "#3D4350", text: "#D7DAE0", text_muted: "#ACB5C4", fault: "#FF9096", shade: "#0A0D14", switch_mix: 22,
      key: "#E697FE", string: "#98C379", number: "#E2AA75", name: "#6DBBFC", added: "#98C379", deleted: "#F27C84", modified: "#61AFEF", renamed: "#E5C07B",
      tint_added: "#3D4B34", tint_deleted: "#5D3F40",
      ansi: { red: "#F27C84", green: "#98C379", yellow: "#E5C07B", blue: "#61AFEF", magenta: "#D182E8", cyan: "#56B6C2" },
    },
    light: {
      ground: "#FAFAFA", panel: "#EAEAEB", float: "#E0E0E1", line: "#D9D9DA", text: "#383A42", text_muted: "#5C5F6A", fault: "#BA2D25", shade: "#12131A", switch_mix: 24,
      key: "#A322A1", string: "#166E1B", number: "#805700", name: "#2256CD", added: "#247827", deleted: "#C1352C", modified: "#2B61D9", renamed: "#8E6000",
      tint_added: "#CCDECB", tint_deleted: "#EFD3CF",
      ansi: { red: "#C1352C", green: "#247827", yellow: "#8E6000", blue: "#2B61D9", magenta: "#A626A4", cyan: "#0070A0" },
    },
  },
  {
    id: "true-black",
    name: "True Black",
    variants: { dark: "Dark", light: "Light" },
    style: "quiet",
    dark: {
      ground: "#000000", panel: "#121311", float: "#1D1E1B", line: "#1D1E1B", text: "#F4F4F1", text_muted: "#9FA197", fault: "#FF5C6C", shade: "#000000", switch_mix: 21,
      key: "#D6D8CF", string: "#8FCB9E", number: "#9CC0E4", name: "#86C7C0", added: "#3DB06C", deleted: "#EB5A78", modified: "#7FAEDB", renamed: "#D9C77A",
      tint_added: "#162E1E", tint_deleted: "#3C2125",
      ansi: null,
    },
    light: {
      ground: "#FFFFFF", panel: "#F1F1EE", float: "#E7E7E2", line: "#DEDED9", text: "#121311", text_muted: "#5A5C54", fault: "#C0182A", shade: "#000000", switch_mix: 20,
      key: "#33352F", string: "#285E37", number: "#2B5986", name: "#185D58", added: "#1A6B3A", deleted: "#B42D4B", modified: "#2B5986", renamed: "#7A6512",
      tint_added: "#D0E5D5", tint_deleted: "#F5D8DA",
      ansi: null,
    },
  },
  {
    id: "high-contrast",
    name: "High Contrast",
    variants: { dark: "Dark", light: "Light" },
    style: "quiet",
    strongRule: true,
    dark: {
      ground: "#000000", panel: "#1C1C1C", float: "#303030", line: "#8A8A8A", text: "#FFFFFF", text_muted: "#D0D0D0", fault: "#FFA6AF", shade: "#000000", switch_mix: 20,
      key: "#E8E8E8", string: "#A6EBB6", number: "#AED3FA", name: "#98E6DC", added: "#6BE39A", deleted: "#FFA0B0", modified: "#A3CEFA", renamed: "#F2DE8A",
      tint_added: "#1C3424", tint_deleted: "#43282C",
      ansi: null,
    },
    light: {
      ground: "#FFFFFF", panel: "#EBEBEB", float: "#DCDCDC", line: "#6E6E6E", text: "#000000", text_muted: "#363636", fault: "#8C071A", shade: "#000000", switch_mix: 18,
      key: "#262626", string: "#0F4420", number: "#173F68", name: "#0B4541", added: "#0B4A22", deleted: "#7D1330", modified: "#173F68", renamed: "#544403",
      tint_added: "#CADFCE", tint_deleted: "#F0D3D6",
      ansi: null,
    },
  },
];

/** The tones that follow by rule in every preset: a control, the menu's cursor, the primary button. */
const whole = (p: Said, shade: Shade): PaletteMode => ({
  ...p,
  control: shade === "dark" ? p.float : p.ground,
  control_g: p.panel,
  float_step: shade === "dark" ? p.panel : p.ground,
  button: p.text,
  on_button: p.ground,
});

export const DEFAULT_THEME = "pill";

export const PALETTES: readonly Palette[] = TABLE.map((p) => ({ id: p.id, name: p.name, variants: p.variants, style: p.style, strongRule: p.strongRule === true, dark: whole(p.dark, "dark"), light: whole(p.light, "light") }));

export const PILL: Palette = PALETTES[0]!;

export const presetOf = (id: string | null | undefined): Palette | null => PALETTES.find((p) => p.id === id) ?? null;

export interface Accent {
  id: string;
  name: string;
  dark: { fill: Hex; on: Hex };
  light: { fill: Hex; on: Hex };
}

/** The quiet accents. Default, the monochrome button, is no accent at all and is not listed. */
// prettier-ignore
export const ACCENTS: readonly Accent[] = [
  { id: "indigo", name: "Indigo", dark: { fill: "#8C9CE2", on: "#121311" }, light: { fill: "#5B68AA", on: "#FFFFFF" } },
  { id: "teal", name: "Teal", dark: { fill: "#64B0AF", on: "#121311" }, light: { fill: "#2D7B7B", on: "#FFFFFF" } },
  { id: "emerald", name: "Emerald", dark: { fill: "#6BB38A", on: "#121311" }, light: { fill: "#357E58", on: "#FFFFFF" } },
  { id: "amber", name: "Amber", dark: { fill: "#BB9C58", on: "#121311" }, light: { fill: "#866921", on: "#FFFFFF" } },
  { id: "rose", name: "Rose", dark: { fill: "#D98494", on: "#121311" }, light: { fill: "#A05162", on: "#FFFFFF" } },
  { id: "slate", name: "Slate", dark: { fill: "#94A2B4", on: "#121311" }, light: { fill: "#626F7F", on: "#FFFFFF" } },
];

/** An accent as drawn on `p`: a named one's own fill, a member's color moved until it is seen. Null: the monochrome button. */
export function accentOn(accent: string | null | undefined, p: PaletteMode, shade: Shade): AccentFill | null {
  if (!accent) return null;
  const named = ACCENTS.find((a) => a.id === accent);
  const surfaces = [p.ground, p.panel, p.float];
  if (named) {
    const { fill, on } = named[shade];
    // Every named fill clears 3:1 on the curated palettes; a member's own surfaces may stand anywhere.
    if (surfaces.every((s) => contrast(fill, s) >= 3)) return { fill, on, moved: false };
    return resolveAccent(fill, shade, surfaces);
  }
  return isHex(accent) ? resolveAccent(accent.toUpperCase(), shade, surfaces) : null;
}

// ------------------------------------------------------------------------------------------- a member's own theme

const hueIn = (c: Hex, from: number, to: number): boolean => {
  const [, C, H] = oklch(c);
  return C > 0.02 && H >= from && H <= to;
};

/** The Terminal's six hues of a theme that names none: its change colors, and its two code colors where they are the hue. */
export function ansiOf(p: Pick<PaletteMode, "panel" | "key" | "name" | "added" | "deleted" | "modified" | "renamed">, shade: Shade): AnsiHues {
  const read = (c: Hex): Hex => autoFix(c, shade, [[p.panel, 4.5]]) ?? c;
  return {
    red: read(p.deleted),
    green: read(p.added),
    yellow: read(p.renamed),
    blue: read(p.modified),
    magenta: read(hueIn(p.key, 280, 360) ? p.key : mix(p.deleted, p.modified, 0.5)),
    cyan: read(hueIn(p.name, 160, 230) ? p.name : mix(p.added, p.modified, 0.5)),
  };
}

const up = (c: Hex | undefined): Hex | undefined => (isHex(c) ? c.toUpperCase() : undefined);

/**
 * A step from `from` as Pill Default's own: lighter on Dark, deeper on Light, by at least `least` in contrast. What a
 * theme leaves out (`float`, `line`) is worked out from the surface under it.
 */
function stepFrom(from: Hex, shade: Shade, least: number): Hex {
  const toward = shade === "dark" ? "#FFFFFF" : "#000000";
  for (let i = 1; i <= 60; i++) {
    const x = mix(from, toward, i / 100);
    if (contrast(x, from) >= least) return x;
  }
  return from;
}

/**
 * One mode of a member's theme made whole. What it says is drawn as said, with one guard: `text` under 3:1 on the ground
 * or the panel is moved as it is drawn, lighter or deeper, until it reads on both (`readable`), so a theme can never
 * lock anyone out (what is kept is not changed). What it leaves out comes from the preset it was started from when that
 * still stands on its surfaces, else from its own colors.
 */
export function wholeCustom(c: CustomThemePalette, shade: Shade, base: Palette = PILL): PaletteMode {
  const b = base[shade];
  const ground = up(c.ground) ?? b.ground;
  const panel = up(c.panel) ?? b.panel;
  const control = up(c.control) ?? b.control;
  // As a preset's: Dark's control is its float; Light's control is its paper, and its float a step past the panel.
  const float = up(c.float) ?? (shade === "dark" && control !== ground ? control : stepFrom(panel, shade, 1.08));
  const surfaces: Hex[] = [ground, panel, control, float];
  const text = readable(up(c.text) ?? b.text, shade, [ground, panel], 3);
  const muted = up(c.text_muted) ?? b.text_muted;
  const s = c.syntax ?? {};
  // A color the theme does not say: the preset's, moved until it reads here.
  const code = (own: Hex | undefined, from: Hex): Hex => up(own) ?? autoFix(from, shade, [[panel, 4.5]]) ?? text;
  const change = (own: Hex | undefined, from: Hex): Hex => up(own) ?? autoFix(from, shade, [[panel, 4.5], [ground, 4.5]]) ?? text;
  const added = change(s.added, b.added);
  const deleted = change(s.deleted, b.deleted);
  const button = up(c.button) ?? text;
  const mode = {
    ground,
    panel,
    control,
    control_g: panel,
    float,
    float_step: shade === "dark" ? panel : ground,
    line: up(c.line) ?? (shade === "dark" ? float : stepFrom(panel, shade, 1.17)),
    text,
    text_muted: muted,
    button,
    on_button: up(c.on_button) ?? (up(c.button) || contrast(ground, button) < 4.5 ? onFill(button) : ground),
    fault: up(c.fault) ?? autoFix(b.fault, shade, surfaces.map((x) => [x, 4.5] as const)) ?? text,
    shade: shade === "dark" ? mix(ground, "#000000", 0.6) : mix(text, "#000000", 0.6),
    switch_mix: b.switch_mix,
    key: code(s.key, b.key),
    string: code(s.string, b.string),
    number: code(s.number, b.number),
    name: code(s.name, b.name),
    added,
    deleted,
    modified: change(s.modified, b.modified),
    renamed: change(s.renamed, b.renamed),
    tint_added: lineTint(panel, added, shade),
    tint_deleted: lineTint(panel, deleted, shade),
  };
  return { ...mode, ansi: ansiOf(mode, shade) };
}

/** The preset a theme was started from: what it does not say comes from it. Pill Default with none, or one gone. */
export const baseOf = (t: Pick<CustomTheme, "base">): Palette => presetOf(t.base) ?? PILL;

/** A member's own theme as a palette. A theme with no `base` (a VS Code import) is `hued`. */
export function paletteOfCustom(t: CustomTheme): Palette {
  const base = presetOf(t.base);
  return {
    id: `custom:${t.id}`,
    name: t.name,
    variants: { dark: "Dark", light: "Light" },
    style: base ? base.style : "hued",
    strongRule: base?.strongRule ?? false,
    dark: wholeCustom(t.dark, "dark", baseOf(t)),
    light: wholeCustom(t.light, "light", baseOf(t)),
  };
}

/** The palette the prefs name. A preset this app does not know, or a theme deleted elsewhere, is Pill Default. */
export function paletteFor(prefs: Pick<AppearancePrefs, "theme" | "custom_themes"> | null | undefined): Palette {
  const id = prefs?.theme;
  if (!id) return PILL;
  if (!id.startsWith("custom:")) return presetOf(id) ?? PILL;
  const own = prefs.custom_themes?.find((t) => t.id === id.slice(7));
  return own ? paletteOfCustom(own) : PILL;
}

// ------------------------------------------------------------------------------------------- Fix all

/** What each color of a theme must clear, by the least contrast: `on` names the grounds it is read on. */
export interface ContrastRow {
  token: string;
  color: Hex;
  /** The lowest ratio among its pairs. */
  least: number;
  need: number;
  pairs: ReadonlyArray<{ on: string; ratio: number }>;
}

const SYNTAX = ["key", "string", "number", "name"] as const;
const CHANGES = ["added", "deleted", "modified", "renamed"] as const;

/** Every color of a mode and how it reads: the builder's chips, the import's `N adjusted`, the tests' gates. */
export function contrastRows(p: PaletteMode, need = 4.5): ContrastRow[] {
  const at = (names: ReadonlyArray<keyof PaletteMode>): Array<[string, Hex]> => names.map((n) => [n, p[n] as Hex]);
  const surfaces = at(["ground", "panel", "control", "float"]);
  const tints = ([["tint_added", p.tint_added], ["tint_deleted", p.tint_deleted]] as Array<[string, Hex | null]>).filter((t): t is [string, Hex] => t[1] !== null);
  const row = (token: string, color: Hex, on: Array<[string, Hex]>, min = need): ContrastRow => {
    const pairs = on.map(([name, bg]) => ({ on: name, ratio: contrast(color, bg) }));
    return { token, color, need: min, pairs, least: Math.min(...pairs.map((x) => x.ratio)) };
  };
  return [
    row("text", p.text, [...surfaces, ...tints]),
    row("text_muted", p.text_muted, [...surfaces, ...tints]),
    row("fault", p.fault, at(["ground", "panel", "float"])),
    row("on_button", p.on_button, at(["button"])),
    ...SYNTAX.map((t) => row(t, p[t], [["panel", p.panel], ...tints])),
    ...CHANGES.map((t) => row(t, p[t], at(["panel", "ground"]))),
  ];
}

/**
 * A theme's mode with every pair readable (Fix all, and an import's adjusted colors): its surfaces held to where text can
 * read, then the changed lines' grounds, then every color that is written on them, each moved in lightness alone. Never
 * fails: text on a held surface always has a color that reads. A theme that reads as it is comes back as it is, so what
 * was fixed once is never moved again. `base` is the theme's own (`baseOf`), as the page works out from it what the theme
 * does not say.
 */
export function autoFixContrast(c: CustomThemePalette, shade: Shade, base: Palette): CustomThemePalette {
  const need = 4.5;
  const whole = (x: CustomThemePalette): PaletteMode => wholeCustom(x, shade, base);
  const from = whole(c);
  if (contrastRows({ ...from, text: up(c.text) ?? from.text }).every((r) => r.least >= need)) return c;
  const ground = clampSurface(from.ground, shade);
  const panel = clampSurface(from.panel, shade);
  const control = clampSurface(from.control, shade);
  const float = clampSurface(from.float, shade);
  const surfaces = [ground, panel, control, float];
  const end = shade === "dark" ? "#FFFFFF" : "#000000";
  const to = (color: Hex, on: readonly Hex[]): Hex => autoFix(color, shade, on.map((bg) => [bg, need] as const)) ?? end;
  const s = c.syntax ?? {};
  const change = (own: Hex | undefined, worked: Hex): Hex => to(up(own) ?? worked, [panel, ground]);
  const added = change(s.added, from.added);
  const deleted = change(s.deleted, from.deleted);
  const tints = [lineTint(panel, added, shade), lineTint(panel, deleted, shade)];
  const words = [...surfaces, ...tints];
  const code = (own: Hex | undefined, worked: Hex): Hex => to(up(own) ?? worked, [panel, ...tints]);
  const text = to(up(c.text) ?? from.text, words);
  const syntax: Record<string, Hex> = {};
  for (const k of SYNTAX) syntax[k] = code(s[k], from[k]);
  Object.assign(syntax, { added, deleted, modified: change(s.modified, from.modified), renamed: change(s.renamed, from.renamed) });
  const out: CustomThemePalette = { ground, panel, control, text, text_muted: to(up(c.text_muted) ?? from.text_muted, words) };
  // What the theme leaves to be worked out stays so, unless what is worked out would not read here.
  const again = { ...out, ...(c.float ? { float } : {}), ...(c.line ? { line: up(c.line)! } : {}), ...(c.button ? { button: up(c.button)! } : {}) };
  if (c.on_button && c.button) again.on_button = contrast(up(c.on_button)!, again.button!) >= need ? up(c.on_button)! : onFill(again.button!);
  else if (c.on_button) again.on_button = contrast(up(c.on_button)!, text) >= need ? up(c.on_button)! : onFill(text);
  if (!c.float && float !== whole(again).float) again.float = float;
  again.fault = to(up(c.fault) ?? from.fault, surfaces);
  if (!c.fault && again.fault === whole({ ...again, fault: undefined }).fault) delete again.fault;
  const kept: Record<string, Hex> = {};
  const worked = whole(again) as unknown as Record<string, Hex>;
  for (const [k, v] of Object.entries(syntax)) if (up(s[k as keyof typeof s]) || worked[k] !== v) kept[k] = v;
  if (Object.keys(kept).length) again.syntax = kept;
  return again;
}

/** How many of a mode's colors `autoFixContrast` moved. */
export function movedColors(from: CustomThemePalette, to: CustomThemePalette): number {
  const flat = (p: CustomThemePalette): Record<string, string | undefined> => {
    const { syntax, ...core } = p;
    return { ...(core as Record<string, string | undefined>), ...syntax };
  };
  const [a, b] = [flat(from), flat(to)];
  return Object.keys(b).filter((k) => a[k] !== undefined && a[k]!.toUpperCase() !== b[k]!.toUpperCase()).length;
}
