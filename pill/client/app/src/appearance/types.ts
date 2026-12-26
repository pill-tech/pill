// The Appearance choices, as the engine reads them (wiki design/appearance-and-theming, section 3). Two halves: what the
// hub keeps for the member and every device follows (`AppearancePrefs`, the record's own names, snake case as on the
// wire), and what this device alone keeps (`DevicePrefs`). Types alone: nothing here runs.

/** The drawn mode's word in this engine: the preset tables' and a theme file's own, never the page's `ink` / `paper`. */
export type Shade = "dark" | "light";

export type UiFont = "instrument_sans" | "system" | "inter" | "atkinson";
export type ReadingFont = "same" | "instrument_sans" | "system" | "inter" | "newsreader" | "atkinson";
export type CodeFont = "jetbrains_mono" | "system_mono" | "ibm_plex_mono" | "fira_code";

/** `#RRGGBB`, uppercase wherever the engine made it. */
export type Hex = string;

export interface CustomSyntaxPalette {
  key?: Hex;
  string?: Hex;
  number?: Hex;
  name?: Hex;
  added?: Hex;
  deleted?: Hex;
  modified?: Hex;
  renamed?: Hex;
}

/** One mode of a member's own theme: five colors said, the rest worked out when left out. */
export interface CustomThemePalette {
  ground: Hex;
  panel: Hex;
  control: Hex;
  text: Hex;
  text_muted: Hex;
  float?: Hex;
  line?: Hex;
  button?: Hex;
  on_button?: Hex;
  fault?: Hex;
  syntax?: CustomSyntaxPalette;
}

export interface CustomTheme {
  id: string;
  name: string;
  /** The preset it was started from: its syntax style is that preset's. Left out: `hued`. */
  base?: string;
  dark: CustomThemePalette;
  light: CustomThemePalette;
}

/** What the hub keeps for the member: every field left out is its default. */
export interface AppearancePrefs {
  /** A preset's id, or `custom:<id>`. */
  theme?: string;
  /** A named accent, or `#RRGGBB`. */
  accent?: string;
  ui_font?: UiFont;
  reading_font?: ReadingFont;
  code_font?: CodeFont;
  code_wrap?: boolean;
  /** Only `false` is kept: the Terminal follows the theme unless told not to. */
  terminal_sync?: boolean;
  custom_themes?: CustomTheme[];
}

/** A change to it: what is left out stays, `null` puts a field back to its default. */
export type AppearancePatch = { [K in keyof AppearancePrefs]?: AppearancePrefs[K] | null };

export type Density = "compact" | "default" | "comfortable";
export type ReadingWidth = "narrow" | "default" | "wide" | "full";
export type MotionChoice = "system" | "full" | "reduced";

/** What this device alone keeps. Sizes are percent; `null`, the same as the text size. */
export interface DevicePrefs {
  fontScale: number;
  readingScale: number | null;
  codeScale: number | null;
  density: Density;
  readingWidth: ReadingWidth;
  motion: MotionChoice;
}

/** How a palette draws code: `quiet` keywords are the text, bold; `hued` ones take the `key` color. */
export type SyntaxStyle = "quiet" | "hued";

/** The six hues a Terminal's colors come from; left out, they are worked out from the palette's own. */
export interface AnsiHues {
  red: Hex;
  green: Hex;
  yellow: Hex;
  blue: Hex;
  magenta: Hex;
  cyan: Hex;
}

/** A palette's one mode, whole: nothing left to work out. */
export interface PaletteMode {
  ground: Hex;
  panel: Hex;
  /** A control on a panel. */
  control: Hex;
  /** A control on the ground. */
  control_g: Hex;
  float: Hex;
  float_step: Hex;
  line: Hex;
  text: Hex;
  text_muted: Hex;
  button: Hex;
  on_button: Hex;
  fault: Hex;
  shade: Hex;
  /** An off switch's track: this much of the text over what it sits on, percent. */
  switch_mix: number;
  key: Hex;
  string: Hex;
  number: Hex;
  name: Hex;
  added: Hex;
  deleted: Hex;
  modified: Hex;
  renamed: Hex;
  /** A changed line's ground. Null: the library's own mix, which is Pill Default's. */
  tint_added: Hex | null;
  tint_deleted: Hex | null;
  /** Null: the Terminal's own derivation from this palette's colors (`terminal/theme.ts`). */
  ansi: AnsiHues | null;
}

export interface Palette {
  /** A preset's id, or `custom:<id>`. */
  id: string;
  name: string;
  /** What each mode is called upstream, for a name read aloud. */
  variants: { dark: string; light: string };
  style: SyntaxStyle;
  /** The one hairline is drawn with `line` itself, not a tenth of the text (High Contrast). */
  strongRule: boolean;
  dark: PaletteMode;
  light: PaletteMode;
}

/** An accent as drawn: its fill and what is written on it, and whether the fill had to move to be seen. */
export interface AccentFill {
  fill: Hex;
  on: Hex;
  moved: boolean;
}
