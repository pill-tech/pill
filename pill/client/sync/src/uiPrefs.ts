// A member's own UI preferences, as the hub keeps them on his member row
// (`ui_prefs`, changed with `member.set_ui_prefs`) and every device of his
// reads them: Search's category order and folding, the sidebar's section
// order and folding, the models he starred, which Settled sections the
// sidebar hides (Search always finds them), which of the sidebar's thread
// sections (Working, Waiting, Snoozed) it shows, whether his threads are read
// as their answers only, and how the app looks to him (theme, accent, fonts,
// code and his own themes). Beside them, the shapes of `threads.search`,
// Search's opt-in look through what was said in threads.

import type { Row } from "./frames.js";

/** A category of Search's results. */
export type SearchCategory = "discussions" | "threads" | "tasks" | "outcomes";
/** A section of a project's sidebar. */
export type SidebarSection = "outcomes" | "discussions";

/** A model starred in the model picker: its harness and its model, kept apart (a model may hold `:` or `/`). */
export interface FavoriteModel {
  harness: string;
  model: string;
}

/** The most models a member may star (the hub refuses more). */
export const FAVORITE_MODELS_MAX = 100;

/** Search's categories when the member set no order. */
export const DEFAULT_SEARCH_ORDER: readonly SearchCategory[] = Object.freeze(["discussions", "threads", "tasks", "outcomes"] as SearchCategory[]);
/** The sidebar's sections when the member set no order: Outcomes on top. */
export const DEFAULT_SIDEBAR_ORDER: readonly SidebarSection[] = Object.freeze(["outcomes", "discussions"] as SidebarSection[]);

// ---- How the app looks (`ui_prefs.appearance`) ----------------------------------------------------------------------
// Sent only to a hub that says `feat:appearance_customization`; one from before leaves it out of what it keeps.

/** The theme that is no choice at all: Pill's own. */
export const DEFAULT_THEME = "pill";
/** The accent that is no choice at all: the theme's own. */
export const DEFAULT_ACCENT = "default";
/** What a `theme` naming one of the member's own themes starts with, its id after it. */
export const CUSTOM_THEME_PREFIX = "custom:";
/** The most themes of his own a member keeps (the hub refuses more). */
export const CUSTOM_THEMES_MAX = 16;
/** The longest name of a member's own theme, in characters. */
export const CUSTOM_THEME_NAME_MAX = 48;

/** The fonts the app's own words, what is read, and code may take: each list's first is its default. */
export const UI_FONTS = ["instrument_sans", "system", "inter", "atkinson"] as const;
export const READING_FONTS = ["same", "instrument_sans", "system", "inter", "newsreader", "atkinson"] as const;
export const CODE_FONTS = ["jetbrains_mono", "system_mono", "ibm_plex_mono", "fira_code"] as const;
export type UiFont = (typeof UI_FONTS)[number];
export type ReadingFont = (typeof READING_FONTS)[number];
export type CodeFont = (typeof CODE_FONTS)[number];

/** Colors of code and changes, each `#RRGGBB`; one left out follows from the theme's others. */
export interface CustomSyntaxPalette {
  key?: string;
  string?: string;
  number?: string;
  name?: string;
  added?: string;
  deleted?: string;
  modified?: string;
  renamed?: string;
}

/** A theme's colors, each `#RRGGBB`; one left out follows from the others. */
export interface CustomThemePalette {
  ground: string;
  panel: string;
  control: string;
  text: string;
  text_muted: string;
  float?: string;
  line?: string;
  button?: string;
  on_button?: string;
  fault?: string;
  syntax?: CustomSyntaxPalette;
}

/** A theme a member made. */
export interface CustomTheme {
  /** 1 to 32 of a-z, 0-9, `_` and `-`; no two alike. */
  id: string;
  /** At most `CUSTOM_THEME_NAME_MAX` characters. */
  name: string;
  /** The preset it was made from. */
  base?: string;
  dark: CustomThemePalette;
  light: CustomThemePalette;
}

/** How the app looks to a member, as the hub keeps it: a field left out is its default, and a default is never kept. */
export interface AppearancePrefs {
  /** A preset's id, or `custom:<id>` of one of `custom_themes`. Left out: `DEFAULT_THEME`. */
  theme?: string;
  /** An accent's name, or `#RRGGBB`. Left out: the theme's own. */
  accent?: string;
  ui_font?: UiFont;
  reading_font?: ReadingFont;
  code_font?: CodeFont;
  /** Long lines of code wrap. Only `true` is kept. */
  code_wrap?: boolean;
  /** The terminal and code take the theme's colors. On when left out: only `false` is kept. */
  terminal_sync?: boolean;
  custom_themes?: CustomTheme[];
}

/**
 * A change to `AppearancePrefs`. A field left out stays as it was; `null`, or the default said by name (`pill`,
 * `default`, a list's first font, `code_wrap: false`, `terminal_sync: true`, `custom_themes: []`), goes back to the default.
 * `custom_themes` is the whole list; dropping the theme in use goes back to `DEFAULT_THEME`.
 */
export interface AppearancePrefsPatch {
  theme?: string | null;
  accent?: string | null;
  ui_font?: UiFont | null;
  reading_font?: ReadingFont | null;
  code_font?: CodeFont | null;
  code_wrap?: boolean | null;
  terminal_sync?: boolean | null;
  custom_themes?: CustomTheme[] | null;
}

/** `ui_prefs` as the member row carries it: every field may be left out. */
export interface MemberUiPrefsWire {
  search_order?: SearchCategory[];
  search_collapsed?: Partial<Record<SearchCategory, boolean>>;
  sidebar_order?: SidebarSection[];
  sidebar_collapsed?: Partial<Record<SidebarSection, boolean>>;
  favorite_models?: FavoriteModel[];
  /** Only `true` is kept; left out is off. */
  hide_settled_outcomes?: boolean;
  hide_settled_threads?: boolean;
  hide_settled_discussions?: boolean;
  show_waiting_section?: boolean;
  hide_working_section?: boolean;
  hide_snoozed_threads?: boolean;
  answers_only?: boolean;
  appearance?: AppearancePrefs;
}

/** The preferences resolved: every order whole, every fold said, the starred models listed. */
export interface MemberUiPrefs {
  searchOrder: SearchCategory[];
  searchCollapsed: Record<SearchCategory, boolean>;
  sidebarOrder: SidebarSection[];
  sidebarCollapsed: Record<SidebarSection, boolean>;
  favoriteModels: FavoriteModel[];
  /** The sidebar hides a project's Settled outcomes (Search still finds them). */
  hideSettledOutcomes: boolean;
  /** The sidebar hides Home's Settled threads (Search still finds them). */
  hideSettledThreads: boolean;
  /** The sidebar hides a project's Settled discussions (Search still finds them). */
  hideSettledDiscussions: boolean;
  /** The sidebar folds threads waiting in the background (on a thread, a tool or a task) into Waiting. Off by default. */
  showWaitingSection: boolean;
  /** The sidebar leaves running threads in its main list, with no Working section. Off by default: Working shows. */
  hideWorkingSection: boolean;
  /** The sidebar hides its Snoozed section (Search still finds snoozed threads). */
  hideSnoozedThreads: boolean;
  /** A thread's finished replies are read as their answers, the work of each folded to one line. Off by default. */
  answersOnly: boolean;
  /** How the app looks to him, as the hub keeps it: `{}` when all is as Pill comes. */
  appearance: AppearancePrefs;
}

/**
 * What `member.set_ui_prefs` takes: a patch. A field left out stays as it was; folding merges by key (`false`
 * unfolds); an order names each entry once, the rest following in the default order; `favorite_models` is the whole
 * list (`[]` clears it); a switch (`hide_settled_*`, `show_waiting_section`, `hide_working_section`,
 * `hide_snoozed_threads`, `answers_only`) is `true` or `false`; `appearance` is a patch of its own.
 */
export interface MemberUiPrefsPatch {
  search_order?: SearchCategory[];
  search_collapsed?: Partial<Record<SearchCategory, boolean>>;
  sidebar_order?: SidebarSection[];
  sidebar_collapsed?: Partial<Record<SidebarSection, boolean>>;
  favorite_models?: FavoriteModel[];
  hide_settled_outcomes?: boolean;
  hide_settled_threads?: boolean;
  hide_settled_discussions?: boolean;
  show_waiting_section?: boolean;
  hide_working_section?: boolean;
  hide_snoozed_threads?: boolean;
  answers_only?: boolean;
  appearance?: AppearancePrefsPatch;
}

/**
 * Every default: Search's and the sidebar's default order, nothing folded, nothing starred, no Settled section hidden,
 * Working and Snoozed shown, Waiting not, a thread drawn with all of its work, the app as Pill comes.
 */
export const DEFAULT_MEMBER_UI_PREFS: Readonly<MemberUiPrefs> = Object.freeze({
  searchOrder: [...DEFAULT_SEARCH_ORDER],
  searchCollapsed: { discussions: false, threads: false, tasks: false, outcomes: false },
  sidebarOrder: [...DEFAULT_SIDEBAR_ORDER],
  sidebarCollapsed: { outcomes: false, discussions: false },
  favoriteModels: [],
  hideSettledOutcomes: false,
  hideSettledThreads: false,
  hideSettledDiscussions: false,
  showWaitingSection: false,
  hideWorkingSection: false,
  hideSnoozedThreads: false,
  answersOnly: false,
  appearance: {},
});

/** Which threads `threads.search` looks in: a project's discussions as the app lists them, or every other thread. */
export type ThreadSearchKind = "discussions" | "threads";

/** The arguments of `threads.search`. */
export interface ThreadsSearchArgs {
  /** The words to find (at most 500 characters). */
  query: string;
  /** Only this project's threads (Home left out). */
  project?: string | null;
  kind?: ThreadSearchKind | null;
  /** Hits per page: 20 when left out, at most 50. */
  limit?: number | null;
  /** The `next_cursor` of the page before. */
  cursor?: string | null;
}

/** One thing said that `threads.search` found. */
export interface ThreadSearchHit {
  thread_id: string;
  title: string;
  project: string | null;
  project_name: string | null;
  kind: ThreadSearchKind;
  seq: number;
  last_seq: number;
  at: number;
  /** The words found in context, each `[marked]`. */
  snippet: string;
  excerpt: string;
  speaker: string;
  /**
   * `message` (from a member, a contact, another thread or the system), `text` (the agent's words), `consult` (a
   * second opinion asked of a model), `peer_ask` or `peer_answer` (a question between threads and its answer).
   */
  message_kind: "message" | "text" | "consult" | "peer_ask" | "peer_answer" | (string & {});
}

/** What `threads.search` answers: hits newest first. */
export interface ThreadsSearchResult {
  query: string;
  hits: ThreadSearchHit[];
  has_more: boolean;
  next_cursor: string | null;
}

const SEARCH_CATEGORIES = new Set<string>(DEFAULT_SEARCH_ORDER);
const SIDEBAR_SECTIONS = new Set<string>(DEFAULT_SIDEBAR_ORDER);

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);

/** An order as it is shown: what is known of `given`, each once, the rest of `canonical` after it. */
function orderOf<T extends string>(given: unknown, canonical: readonly T[], known: Set<string>): T[] {
  const out: T[] = [];
  if (Array.isArray(given)) for (const item of given) if (typeof item === "string" && known.has(item) && !out.includes(item as T)) out.push(item as T);
  for (const item of canonical) if (!out.includes(item)) out.push(item);
  return out;
}

function foldedOf<T extends string>(given: unknown, canonical: readonly T[]): Record<T, boolean> {
  const out = {} as Record<T, boolean>;
  for (const key of canonical) out[key] = isObject(given) && given[key] === true;
  return out;
}

function favoritesOf(given: unknown): FavoriteModel[] {
  const out: FavoriteModel[] = [];
  if (!Array.isArray(given)) return out;
  for (const fav of given) {
    if (!isObject(fav) || typeof fav.harness !== "string" || typeof fav.model !== "string") continue;
    const next = { harness: fav.harness, model: fav.model };
    if (!out.some((had) => favoriteModelKey(had) === favoriteModelKey(next))) out.push(next);
  }
  return out;
}

/**
 * The preferences resolved from a member row (its `ui_prefs`) or from `ui_prefs` itself: every default filled in,
 * anything unknown or repeated dropped.
 */
export function resolveMemberUiPrefs(memberOrPrefs?: Row | MemberUiPrefsWire | null): MemberUiPrefs {
  const source = memberOrPrefs as Record<string, unknown> | null | undefined;
  // A member row (it has an `id`, and `ui_prefs` when any is set), or the prefs themselves.
  const row = isObject(source) && ("ui_prefs" in source || "id" in source);
  const wire: Record<string, unknown> = row ? (isObject(source.ui_prefs) ? source.ui_prefs : {}) : isObject(source) ? source : {};
  return {
    searchOrder: orderOf(wire.search_order, DEFAULT_SEARCH_ORDER, SEARCH_CATEGORIES),
    searchCollapsed: foldedOf(wire.search_collapsed, DEFAULT_SEARCH_ORDER),
    sidebarOrder: orderOf(wire.sidebar_order, DEFAULT_SIDEBAR_ORDER, SIDEBAR_SECTIONS),
    sidebarCollapsed: foldedOf(wire.sidebar_collapsed, DEFAULT_SIDEBAR_ORDER),
    favoriteModels: favoritesOf(wire.favorite_models),
    hideSettledOutcomes: wire.hide_settled_outcomes === true,
    hideSettledThreads: wire.hide_settled_threads === true,
    hideSettledDiscussions: wire.hide_settled_discussions === true,
    showWaitingSection: wire.show_waiting_section === true,
    hideWorkingSection: wire.hide_working_section === true,
    hideSnoozedThreads: wire.hide_snoozed_threads === true,
    answersOnly: wire.answers_only === true,
    appearance: heldAppearance(wire.appearance) ?? {},
  };
}

/**
 * `patch` applied to `current` as the hub applies a patch it takes, for drawing it at once before the hub confirms
 * it. An empty order, or an appearance the hub would refuse, is left out here; a screen rolls back any patch the hub
 * refuses.
 */
export function mergeMemberUiPrefs(current: MemberUiPrefs, patch: MemberUiPrefsPatch): MemberUiPrefs {
  const searchCollapsed = { ...current.searchCollapsed };
  for (const [key, folded] of Object.entries(patch.search_collapsed ?? {})) if (SEARCH_CATEGORIES.has(key)) searchCollapsed[key as SearchCategory] = folded === true;
  const sidebarCollapsed = { ...current.sidebarCollapsed };
  for (const [key, folded] of Object.entries(patch.sidebar_collapsed ?? {})) if (SIDEBAR_SECTIONS.has(key)) sidebarCollapsed[key as SidebarSection] = folded === true;
  const looks = patch.appearance ? keptAppearance(current.appearance, patch.appearance) : REFUSED;
  const trimmed = patch.favorite_models?.map((fav) => ({ harness: fav.harness.trim(), model: fav.model.trim() }));
  return {
    searchOrder: patch.search_order?.length ? orderOf(patch.search_order, DEFAULT_SEARCH_ORDER, SEARCH_CATEGORIES) : [...current.searchOrder],
    searchCollapsed,
    sidebarOrder: patch.sidebar_order?.length ? orderOf(patch.sidebar_order, DEFAULT_SIDEBAR_ORDER, SIDEBAR_SECTIONS) : [...current.sidebarOrder],
    sidebarCollapsed,
    favoriteModels: trimmed ? favoritesOf(trimmed) : current.favoriteModels.map((fav) => ({ ...fav })),
    hideSettledOutcomes: switchOf(patch.hide_settled_outcomes, current.hideSettledOutcomes),
    hideSettledThreads: switchOf(patch.hide_settled_threads, current.hideSettledThreads),
    hideSettledDiscussions: switchOf(patch.hide_settled_discussions, current.hideSettledDiscussions),
    showWaitingSection: switchOf(patch.show_waiting_section, current.showWaitingSection),
    hideWorkingSection: switchOf(patch.hide_working_section, current.hideWorkingSection),
    hideSnoozedThreads: switchOf(patch.hide_snoozed_threads, current.hideSnoozedThreads),
    answersOnly: switchOf(patch.answers_only, current.answersOnly),
    appearance: looks === REFUSED ? current.appearance : (looks ?? {}),
  };
}

/** A switch as a patch leaves it: a boolean given wins, anything else (left out) keeps what was. */
function switchOf(given: unknown, current: boolean): boolean {
  return typeof given === "boolean" ? given : current;
}

/** The longest harness and model a starred model holds, in characters (the hub refuses longer). */
const FAVORITE_HARNESS_MAX = 64;
const FAVORITE_MODEL_MAX = 200;
/** The switches, in the order the hub writes them (`MemberUiPrefs`'s fields). */
const SWITCHES = ["hide_settled_outcomes", "hide_settled_threads", "hide_settled_discussions", "show_waiting_section", "hide_working_section", "hide_snoozed_threads", "answers_only"] as const;
const REFUSED = Symbol("refused");
type Refused = typeof REFUSED;

/** A kept order as the hub reads it back: what it knows, each once; none left, none (`tolerant_order`). */
function heldOrder(given: unknown, known: Set<string>): string[] | undefined {
  if (!Array.isArray(given)) return undefined;
  const out: string[] = [];
  for (const item of given) if (typeof item === "string" && known.has(item) && !out.includes(item)) out.push(item);
  return out.length ? out : undefined;
}

/** Kept folds as the hub reads them back: known keys that are `true`, in the hub's key order; none, none (`tolerant_folded`). */
function heldFolds(given: unknown, canonical: readonly string[]): Record<string, true> | undefined {
  if (!isObject(given)) return undefined;
  const out: Record<string, true> = {};
  for (const key of canonical) if (given[key] === true) out[key] = true;
  return Object.keys(out).length ? out : undefined;
}

// The appearance, as `pill_proto::ui_prefs` reads it back (`AppearancePrefs::kept`: what it does not know dropped alone)
// and takes a patch of it (`apply_appearance_patch`: refused whole). Every object is built in the hub's field order.

const PRESET_ID = /^[a-z0-9-]{1,32}$/;
const CUSTOM_ID = /^[a-z0-9_-]{1,32}$/;
const ACCENT_NAME = /^[a-z0-9-]{1,24}$/;
const HEX_COLOR = /^#[0-9a-fA-F]{6}$/;
const CORE_COLORS = ["ground", "panel", "control", "text", "text_muted"] as const;
const MORE_COLORS = ["float", "line", "button", "on_button", "fault"] as const;
const SYNTAX_COLORS = ["key", "string", "number", "name", "added", "deleted", "modified", "renamed"] as const;
const FONTS = [["ui_font", UI_FONTS], ["reading_font", READING_FONTS], ["code_font", CODE_FONTS]] as const;

const absent = (v: unknown): v is null | undefined => v === undefined || v === null;

/** A color as it is kept: `#RRGGBB` in upper case, or refused. */
function hexColor(given: unknown): string | Refused {
  return typeof given === "string" && HEX_COLOR.test(given) ? given.toUpperCase() : REFUSED;
}

/** A theme as it is kept: none for Pill's own. */
function themeOf(given: unknown): string | undefined | Refused {
  if (typeof given !== "string") return REFUSED;
  const known = given.startsWith(CUSTOM_THEME_PREFIX) ? CUSTOM_ID.test(given.slice(CUSTOM_THEME_PREFIX.length)) : PRESET_ID.test(given);
  if (!known) return REFUSED;
  return given === DEFAULT_THEME ? undefined : given;
}

/** An accent as it is kept: none for the theme's own (`default`, or empty). */
function accentOf(given: unknown): string | undefined | Refused {
  if (given === "" || given === DEFAULT_ACCENT) return undefined;
  return typeof given === "string" && ACCENT_NAME.test(given) ? given : hexColor(given);
}

/** A font as it is kept: one of `fonts`, none for the first. */
function fontOf(given: unknown, fonts: readonly string[]): string | undefined | Refused {
  if (typeof given !== "string" || !fonts.includes(given)) return REFUSED;
  return given === fonts[0] ? undefined : given;
}

/** A palette as it is kept. `strict` refuses a bad optional color, which else is dropped alone; a core color is always needed. */
function paletteOf(given: unknown, strict: boolean): CustomThemePalette | Refused {
  if (!isObject(given)) return REFUSED;
  const out: Record<string, unknown> = {};
  /** The optional colors of `from` put in `to`; false when one is refused. */
  const more = (from: Record<string, unknown>, keys: readonly string[], to: Record<string, unknown>): boolean => {
    for (const key of keys) {
      if (absent(from[key])) continue;
      const color = hexColor(from[key]);
      if (color !== REFUSED) to[key] = color;
      else if (strict) return false;
    }
    return true;
  };
  for (const key of CORE_COLORS) {
    const color = hexColor(given[key]);
    if (color === REFUSED) return REFUSED;
    out[key] = color;
  }
  if (!more(given, MORE_COLORS, out)) return REFUSED;
  if (isObject(given.syntax)) {
    const syntax: Record<string, unknown> = {};
    if (!more(given.syntax, SYNTAX_COLORS, syntax)) return REFUSED;
    if (Object.keys(syntax).length) out.syntax = syntax;
  } else if (strict && !absent(given.syntax)) return REFUSED;
  return out as unknown as CustomThemePalette;
}

/** A member's own theme as it is kept; `strict` as for `paletteOf`. */
function customThemeOf(given: unknown, strict: boolean): CustomTheme | Refused {
  if (!isObject(given) || typeof given.id !== "string" || !CUSTOM_ID.test(given.id)) return REFUSED;
  const name = keptName(given.name, CUSTOM_THEME_NAME_MAX);
  if (name === REFUSED) return REFUSED;
  const based = typeof given.base === "string" && PRESET_ID.test(given.base);
  if (strict && !based && !absent(given.base)) return REFUSED;
  const dark = paletteOf(given.dark, strict);
  if (dark === REFUSED) return REFUSED;
  const light = paletteOf(given.light, strict);
  if (light === REFUSED) return REFUSED;
  return { id: given.id, name, ...(based ? { base: given.base as string } : {}), dark, light };
}

/** The fields given, in the hub's order, each default left out; none left, none. */
function canonicalAppearance(fields: Record<string, unknown>): AppearancePrefs | undefined {
  const out: Record<string, unknown> = {};
  for (const key of ["theme", "accent", "ui_font", "reading_font", "code_font", "code_wrap", "terminal_sync", "custom_themes"]) if (fields[key] !== undefined) out[key] = fields[key];
  return Object.keys(out).length ? (out as AppearancePrefs) : undefined;
}

/** A kept appearance as the hub reads it back: what this build knows of it, none when that is nothing. */
function heldAppearance(held: unknown): AppearancePrefs | undefined {
  if (!isObject(held)) return undefined;
  const known = <T>(value: T | Refused): T | undefined => (value === REFUSED ? undefined : (value as T));
  const themes: CustomTheme[] = [];
  for (const given of Array.isArray(held.custom_themes) ? held.custom_themes : []) {
    const theme = customThemeOf(given, false);
    if (theme !== REFUSED && !themes.some((had) => had.id === theme.id)) themes.push(theme);
  }
  const out: Record<string, unknown> = {
    theme: known(themeOf(held.theme)),
    accent: known(accentOf(held.accent)),
    code_wrap: held.code_wrap === true || undefined,
    terminal_sync: held.terminal_sync === false ? false : undefined,
    custom_themes: themes.length ? themes : undefined,
  };
  for (const [key, fonts] of FONTS) out[key] = known(fontOf(held[key], fonts));
  return canonicalAppearance(out);
}

/** `patch` applied to a kept appearance as the hub applies it: what is kept after it (none when all is default), or refused. */
function keptAppearance(held: unknown, patch: unknown): AppearancePrefs | undefined | Refused {
  if (!isObject(patch)) return REFUSED;
  const before = heldAppearance(held);
  // Nothing given: nothing touched.
  if (["theme", "accent", "code_wrap", "terminal_sync", "custom_themes", ...FONTS.map(([key]) => key)].every((key) => patch[key] === undefined)) return before;
  const out: Record<string, unknown> = { ...before };
  if (patch.custom_themes !== undefined) {
    const list = patch.custom_themes ?? [];
    if (!Array.isArray(list) || list.length > CUSTOM_THEMES_MAX) return REFUSED;
    const themes: CustomTheme[] = [];
    for (const given of list) {
      const theme = customThemeOf(given, true);
      if (theme === REFUSED || themes.some((had) => had.id === theme.id)) return REFUSED;
      themes.push(theme);
    }
    out.custom_themes = themes.length ? themes : undefined;
  }
  if (patch.theme !== undefined) {
    const theme = patch.theme === null ? undefined : themeOf(patch.theme);
    if (theme === REFUSED) return REFUSED;
    out.theme = theme;
  }
  // Never a theme that is not there: one the patch names is refused, one kept from before goes back to Pill's own.
  const named = out.theme as string | undefined;
  if (named?.startsWith(CUSTOM_THEME_PREFIX) && !(out.custom_themes as CustomTheme[] | undefined)?.some((had) => CUSTOM_THEME_PREFIX + had.id === named)) {
    if (patch.theme !== undefined) return REFUSED;
    out.theme = undefined;
  }
  if (patch.accent !== undefined) {
    const accent = patch.accent === null ? undefined : accentOf(patch.accent);
    if (accent === REFUSED) return REFUSED;
    out.accent = accent;
  }
  for (const [key, fonts] of FONTS) {
    if (patch[key] === undefined) continue;
    const font = patch[key] === null ? undefined : fontOf(patch[key], fonts);
    if (font === REFUSED) return REFUSED;
    out[key] = font;
  }
  for (const key of ["code_wrap", "terminal_sync"] as const) if (!absent(patch[key]) && typeof patch[key] !== "boolean") return REFUSED;
  if (patch.code_wrap !== undefined) out.code_wrap = patch.code_wrap === true ? true : undefined;
  if (patch.terminal_sync !== undefined) out.terminal_sync = patch.terminal_sync === false ? false : undefined;
  return canonicalAppearance(out);
}

/**
 * A member row's `ui_prefs` as the hub reads it back (`MemberUiPrefs`): what this build knows, what a later release
 * added dropped, every field in the order the hub writes them. `null` when the row holds none.
 */
function heldPrefs(held: unknown): Record<string, unknown> | null {
  if (!isObject(held)) return null;
  const favs = Array.isArray(held.favorite_models)
    ? held.favorite_models.filter((f): f is { harness: string; model: string } => isObject(f) && typeof f.harness === "string" && typeof f.model === "string").map((f) => ({ harness: f.harness, model: f.model }))
    : undefined;
  return canonical({
    search_order: heldOrder(held.search_order, SEARCH_CATEGORIES),
    search_collapsed: heldFolds(held.search_collapsed, DEFAULT_SEARCH_ORDER),
    sidebar_order: heldOrder(held.sidebar_order, SIDEBAR_SECTIONS),
    sidebar_collapsed: heldFolds(held.sidebar_collapsed, DEFAULT_SIDEBAR_ORDER),
    favorite_models: favs,
    hide_settled_outcomes: held.hide_settled_outcomes === true || undefined,
    hide_settled_threads: held.hide_settled_threads === true || undefined,
    hide_settled_discussions: held.hide_settled_discussions === true || undefined,
    show_waiting_section: held.show_waiting_section === true || undefined,
    hide_working_section: held.hide_working_section === true || undefined,
    hide_snoozed_threads: held.hide_snoozed_threads === true || undefined,
    answers_only: held.answers_only === true || undefined,
    appearance: heldAppearance(held.appearance),
  });
}

/** The fields the hub writes, in its order, each left out when unset (`false` switches too). */
const FIELDS = ["search_order", "search_collapsed", "sidebar_order", "sidebar_collapsed", "favorite_models", ...SWITCHES, "appearance"] as const;
function canonical(fields: Record<string, unknown>): Record<string, unknown> {
  const out: Record<string, unknown> = {};
  for (const key of FIELDS) if (fields[key] !== undefined) out[key] = fields[key];
  return out;
}

/** A given order as the hub keeps it: each once, known, the rest of `canonical` after it; refused when empty, repeated or unknown. */
function keptOrder(given: unknown, canonicalOrder: readonly string[], known: Set<string>): string[] | Refused {
  if (!Array.isArray(given) || given.length === 0) return REFUSED;
  const out: string[] = [];
  for (const item of given) {
    if (typeof item !== "string" || !known.has(item) || out.includes(item)) return REFUSED;
    out.push(item);
  }
  for (const item of canonicalOrder) if (!out.includes(item)) out.push(item);
  return out;
}

/** Folds as the hub keeps them: `patch` merged over what is kept, every `false` dropped; refused on an unknown key or a non-boolean. */
function keptFolds(held: unknown, patch: unknown, canonicalOrder: readonly string[], known: Set<string>): Record<string, true> | undefined | Refused {
  if (!isObject(patch)) return REFUSED;
  const merged: Record<string, boolean> = { ...(heldFolds(held, canonicalOrder) ?? {}) };
  for (const [key, folded] of Object.entries(patch)) {
    if (!known.has(key) || typeof folded !== "boolean") return REFUSED;
    merged[key] = folded;
  }
  return heldFolds(merged, canonicalOrder);
}

/** A starred model's name as the hub keeps it: trimmed, never empty, too long nor holding a control character. */
function keptName(given: unknown, most: number): string | Refused {
  if (typeof given !== "string") return REFUSED;
  const text = given.trim();
  // `char::is_control`: the C0 and C1 controls and DEL.
  if (!text || [...text].length > most || /[\u0000-\u001f\u007f-\u009f]/.test(text)) return REFUSED;
  return text;
}

/** What `applyMemberUiPrefsPatch` says the hub does with a patch. */
export type KeptUiPrefs = { refused: true } | { refused: false; prefs: MemberUiPrefsWire | null };

/**
 * `patch` (what `member.set_ui_prefs` takes) applied to `held` (a member row's `ui_prefs`) as the hub's `apply_patch`
 * applies it, for the patches the app sends: the `ui_prefs` it keeps after it (`prefs`, `null` when none is left), or
 * `refused` where the hub refuses the patch. What a screen draws a change with before the hub answers
 * (`PREDICT["member.set_ui_prefs"]`); the row the hub sends has the last word. Not a byte-for-byte twin of serde's
 * reading: JS `trim()` and Rust `str::trim` part on a few characters (U+0085, U+FEFF), and serde also reads a struct
 * given as an array. Neither is anything the app sends.
 */
export function applyMemberUiPrefsPatch(held: unknown, patch: unknown): KeptUiPrefs {
  const kept = applied(held, patch);
  return kept === REFUSED ? { refused: true } : { refused: false, prefs: kept };
}

/** `ui_prefs` as the hub reads a member row's back: `null` when it holds none. Exported for the predictor's no-op check. */
export function heldMemberUiPrefs(held: unknown): MemberUiPrefsWire | null {
  return heldPrefs(held) as MemberUiPrefsWire | null;
}

function applied(held: unknown, patch: unknown): MemberUiPrefsWire | null | Refused {
  if (!isObject(patch)) return REFUSED;
  const out: Record<string, unknown> = heldPrefs(held) ?? {};
  // `null` is left out, as serde reads an `Option` field.
  const given = (key: string) => patch[key] !== undefined && patch[key] !== null;
  if (given("search_order")) {
    const order = keptOrder(patch.search_order, DEFAULT_SEARCH_ORDER, SEARCH_CATEGORIES);
    if (order === REFUSED) return REFUSED;
    out.search_order = order;
  }
  if (given("search_collapsed")) {
    const folds = keptFolds(out.search_collapsed, patch.search_collapsed, DEFAULT_SEARCH_ORDER, SEARCH_CATEGORIES);
    if (folds === REFUSED) return REFUSED;
    out.search_collapsed = folds;
  }
  if (given("sidebar_order")) {
    const order = keptOrder(patch.sidebar_order, DEFAULT_SIDEBAR_ORDER, SIDEBAR_SECTIONS);
    if (order === REFUSED) return REFUSED;
    out.sidebar_order = order;
  }
  if (given("sidebar_collapsed")) {
    const folds = keptFolds(out.sidebar_collapsed, patch.sidebar_collapsed, DEFAULT_SIDEBAR_ORDER, SIDEBAR_SECTIONS);
    if (folds === REFUSED) return REFUSED;
    out.sidebar_collapsed = folds;
  }
  if (given("favorite_models")) {
    const list = patch.favorite_models;
    if (!Array.isArray(list) || list.length > FAVORITE_MODELS_MAX) return REFUSED;
    const kept: FavoriteModel[] = [];
    for (const fav of list) {
      if (!isObject(fav)) return REFUSED;
      const harness = keptName(fav.harness, FAVORITE_HARNESS_MAX);
      if (harness === REFUSED) return REFUSED;
      const model = keptName(fav.model, FAVORITE_MODEL_MAX);
      if (model === REFUSED) return REFUSED;
      const next = { harness, model };
      if (!kept.some((had) => favoriteModelKey(had) === favoriteModelKey(next))) kept.push(next);
    }
    out.favorite_models = kept;
  }
  for (const key of SWITCHES) {
    if (!given(key)) continue;
    if (typeof patch[key] !== "boolean") return REFUSED;
    // Only `true` is kept: off is left out.
    out[key] = patch[key] === true ? true : undefined;
  }
  if (given("appearance")) {
    const looks = keptAppearance(out.appearance, patch.appearance);
    if (looks === REFUSED) return REFUSED;
    out.appearance = looks;
  }
  const kept = canonical(out);
  return Object.keys(kept).length ? (kept as MemberUiPrefsWire) : null;
}

/** One key for a starred model: its harness and model, kept apart by a character neither holds. */
export function favoriteModelKey(fav: FavoriteModel): string {
  return `${fav.harness}\u0001${fav.model}`;
}

/** Whether the member starred this harness's model. */
export function isFavoriteModel(prefs: MemberUiPrefs, harness: string, model: string): boolean {
  const key = favoriteModelKey({ harness, model });
  return prefs.favoriteModels.some((fav) => favoriteModelKey(fav) === key);
}

/**
 * The starred models with `fav` starred (at the end) or unstarred: the whole list `favorite_models` takes. A blank
 * harness or model is never starred, nor one past `FAVORITE_MODELS_MAX`: the list comes back as it was.
 */
export function toggleFavoriteModel(prefs: MemberUiPrefs, fav: FavoriteModel): FavoriteModel[] {
  const wanted = { harness: fav.harness.trim(), model: fav.model.trim() };
  const key = favoriteModelKey(wanted);
  const kept = prefs.favoriteModels.filter((had) => favoriteModelKey(had) !== key).map((had) => ({ ...had }));
  if (kept.length < prefs.favoriteModels.length) return kept;
  if (!wanted.harness || !wanted.model || kept.length >= FAVORITE_MODELS_MAX) return kept;
  return [...kept, wanted];
}
