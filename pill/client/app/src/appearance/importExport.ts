// A theme as a file, out and in (wiki design/appearance-and-theming/ui-and-palettes/screens, section 3): Pill's own theme
// JSON, and a VS Code color theme. What is read is data, never run: JSON with comments is parsed here, and every color
// is `#RRGGBB` (or an exact form of it that becomes one) before it leaves this file, so nothing a file says can reach a
// style as anything but a color. Nothing is fetched: a theme that names another file is told so.

import { contrast, isHex, mix, oklch } from "./color";
import { autoFixContrast, baseOf, movedColors, presetOf, PILL } from "./palettes";
import { NAME_MOST, themeName } from "./prefs";
import type { CustomSyntaxPalette, CustomTheme, CustomThemePalette, Hex, Shade } from "./types";

/** The most text a theme file may be. */
export const IMPORT_MOST = 1024 * 1024;
const VERSION = 1;

const CORE = ["ground", "panel", "control", "text", "text_muted"] as const;
const MORE = ["float", "line", "button", "on_button", "fault"] as const;
const SYNTAX = ["key", "string", "number", "name", "added", "deleted", "modified", "renamed"] as const;

/** A theme before it has an id and is kept. */
export type ThemeDraft = Omit<CustomTheme, "id">;

/** Why a file was not taken, as the import says it. */
export type Refusal = "Not a theme file" | "Too large, 1 MB at most" | "Made by a newer Pill" | "Needs its base theme";

export interface Imported {
  ok: true;
  from: "pill" | "vscode";
  /** As the file has it. */
  original: ThemeDraft;
  /** The same with every pair readable: what is added unless the member asks for the original colors. */
  fixed: ThemeDraft;
  /** How many colors the file said, and how many of them `fixed` moved. */
  colors: number;
  adjusted: number;
  /** A VS Code file has one mode; the other half came from Pill Default. Null: both are the file's. */
  filled: Shade | null;
}
export type ImportResult = Imported | { ok: false; why: Refusal };

const refuse = (why: Refusal): ImportResult => ({ ok: false, why });

/**
 * JSON with comments and trailing commas, as VS Code's theme files are written, to plain JSON. A scanner, not a pattern:
 * what stands in a string is a string's, whatever it looks like.
 */
export function plainJson(text: string): string {
  const out: string[] = [];
  /** The last piece that is not space, by its place in `out`: what a bracket looks back at, in one step. */
  let last = -1;
  let i = text.charCodeAt(0) === 0xfeff ? 1 : 0;
  const n = text.length;
  while (i < n) {
    const c = text[i]!;
    if (c === '"') {
      const from = i++;
      while (i < n && text[i] !== '"') i += text[i] === "\\" ? 2 : 1;
      last = out.push(text.slice(from, ++i)) - 1;
    } else if (c === "/" && text[i + 1] === "/") {
      while (i < n && text[i] !== "\n") i++;
    } else if (c === "/" && text[i + 1] === "*") {
      const end = text.indexOf("*/", i + 2);
      i = end < 0 ? n : end + 2;
      out.push(" ");
    } else {
      // A comma with nothing after it but space: taken out.
      if ((c === "}" || c === "]") && out[last] === ",") out.length = last;
      out.push(c);
      if (!/\s/.test(c)) last = out.length - 1;
      i++;
    }
  }
  return out.join("");
}

const record = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const own = (o: Record<string, unknown>, k: string): unknown => (Object.hasOwn(o, k) ? o[k] : undefined);

/** `Nord copy`, then `Nord copy 2`: a name no theme of the member's has yet. */
export function copyName(name: string, taken: readonly string[]): string {
  const base = themeName(`${[...name].slice(0, NAME_MOST - 8).join("").trimEnd()} copy`);
  if (!taken.includes(base)) return base;
  for (let i = 2; ; i++) if (!taken.includes(`${base} ${i}`)) return `${base} ${i}`;
}

/** An id for a new theme, one the hub takes (`[a-z0-9_-]{1,32}`), made from its name. */
export function themeId(name: string, taken: readonly string[]): string {
  const base = name.normalize("NFKD").toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "").slice(0, 26).replace(/-+$/, "") || "theme";
  if (!taken.includes(base)) return base;
  for (let i = 2; ; i++) if (!taken.includes(`${base}-${i}`)) return `${base}-${i}`;
}

// ------------------------------------------------------------------------------------------------ Pill's own

/** A theme as Pill's file, `<name>.pill-theme.json`: only what it says, never what is worked out. */
export function exportTheme(t: ThemeDraft): string {
  const half = (p: CustomThemePalette): Record<string, unknown> => {
    const out: Record<string, unknown> = {};
    for (const k of [...CORE, ...MORE]) if (isHex(p[k])) out[k] = p[k]!.toUpperCase();
    const syntax: Record<string, string> = {};
    for (const k of SYNTAX) if (isHex(p.syntax?.[k])) syntax[k] = p.syntax![k]!.toUpperCase();
    if (Object.keys(syntax).length) out.syntax = syntax;
    return out;
  };
  return `${JSON.stringify({ format: "pill-theme", version: VERSION, name: themeName(t.name), ...(t.base ? { base: t.base } : {}), dark: half(t.dark), light: half(t.light) }, null, 2)}\n`;
}

/** The file's name for a download. */
export const exportName = (name: string): string => `${themeName(name).replace(/[\\/:*?"<>|]+/g, "-").replace(/^\.+/, "") || "theme"}.pill-theme.json`;

/** One mode of a Pill file, or null when a color it must say is missing or any color it says is no `#RRGGBB`. */
function pillHalf(v: unknown): CustomThemePalette | null {
  if (!record(v)) return null;
  const out: Record<string, unknown> = {};
  for (const k of CORE) {
    const c = own(v, k);
    if (!isHex(c)) return null;
    out[k] = c.toUpperCase();
  }
  for (const k of MORE) {
    const c = own(v, k);
    if (c === undefined || c === null) continue;
    if (!isHex(c)) return null;
    out[k] = c.toUpperCase();
  }
  const said = own(v, "syntax");
  if (said !== undefined && said !== null) {
    if (!record(said)) return null;
    const syntax: CustomSyntaxPalette = {};
    for (const k of SYNTAX) {
      const c = own(said, k);
      if (c === undefined || c === null) continue;
      if (!isHex(c)) return null;
      syntax[k] = c.toUpperCase();
    }
    if (Object.keys(syntax).length) out.syntax = syntax;
  }
  return out as unknown as CustomThemePalette;
}

/** The widest step between two surfaces: Pill Default's are 1.1 to 1.2. */
const STEP_MOST = 2;

const countOf = (p: CustomThemePalette): number => [...CORE, ...MORE].filter((k) => p[k]).length + Object.keys(p.syntax ?? {}).length;

function readPill(v: Record<string, unknown>): ImportResult {
  const version = own(v, "version");
  if (typeof version !== "number" || !Number.isInteger(version) || version < 1) return refuse("Not a theme file");
  if (version > VERSION) return refuse("Made by a newer Pill");
  const dark = pillHalf(own(v, "dark"));
  const light = pillHalf(own(v, "light"));
  if (!dark || !light) return refuse("Not a theme file");
  const base = own(v, "base");
  const original: ThemeDraft = { name: themeName(own(v, "name")), ...(typeof base === "string" && presetOf(base) ? { base } : {}), dark, light };
  const fixed: ThemeDraft = { ...original, dark: autoFixContrast(dark, "dark", baseOf(original)), light: autoFixContrast(light, "light", baseOf(original)) };
  return { ok: true, from: "pill", original, fixed, colors: countOf(dark) + countOf(light), adjusted: movedColors(dark, fixed.dark) + movedColors(light, fixed.light), filled: null };
}

// ------------------------------------------------------------------------------------------------ VS Code's

/** A VS Code color as `#RRGGBB`: `#RGB` and `#RGBA` spelled out, an alpha laid over `under`. Anything else: null. */
export function flatHex(v: unknown, under: Hex | null): Hex | null {
  if (typeof v !== "string" || v.length > 9 || !/^#(?:[0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.test(v)) return null;
  const long = v.length <= 5 ? `#${[...v.slice(1)].map((c) => c + c).join("")}` : v;
  const solid = long.slice(0, 7).toUpperCase();
  if (long.length === 7) return solid;
  const a = parseInt(long.slice(7), 16) / 255;
  return a >= 1 ? solid : under ? mix(under, solid, a) : null;
}

/** The color a scope takes: an exact match, then the longest prefix; among equals the last rule wins, as in VS Code. */
function scopeColor(rules: ReadonlyArray<{ scope: string; color: string }>, asked: readonly string[], under: Hex): Hex | undefined {
  for (const want of asked) {
    let best: { long: number; color: Hex } | null = null;
    for (const r of rules) {
      if (want !== r.scope && !want.startsWith(`${r.scope}.`)) continue;
      const c = flatHex(r.color, under);
      if (c && (!best || r.scope.length >= best.long)) best = { long: r.scope.length, color: c };
    }
    if (best) return best.color;
  }
  return undefined;
}

function rulesOf(v: unknown): Array<{ scope: string; color: string }> {
  const out: Array<{ scope: string; color: string }> = [];
  if (!Array.isArray(v)) return out;
  for (const r of v.slice(0, 5000)) {
    if (!record(r)) continue;
    const settings = own(r, "settings");
    const color = record(settings) ? own(settings, "foreground") : undefined;
    if (typeof color !== "string") continue;
    const said = own(r, "scope");
    const scopes = typeof said === "string" ? said.split(",") : Array.isArray(said) ? said.filter((s): s is string => typeof s === "string") : [];
    // A descendant scope (`source.js keyword`) says a color for one language alone: only a plain scope is read.
    for (const s of scopes) {
      const scope = s.trim();
      if (scope && !/\s/.test(scope)) out.push({ scope, color });
    }
  }
  return out;
}

function readCode(v: Record<string, unknown>): ImportResult {
  const colors = own(v, "colors");
  const said = record(colors) ? colors : {};
  const rules = rulesOf(own(v, "tokenColors"));
  const first = (keys: readonly string[], under: Hex | null): Hex | undefined => {
    for (const k of keys) {
      const c = flatHex(own(said, k), under);
      if (c) return c;
    }
    return undefined;
  };
  const ground = first(["editor.background"], null);
  if (!ground) return refuse(typeof own(v, "include") === "string" ? "Needs its base theme" : "Not a theme file");
  const type = own(v, "type");
  const shade: Shade = type === "light" || type === "hcLight" || type === "hc-light" ? "light" : type === "dark" || type === "hc" || type === "hcDark" || type === "hc-black" ? "dark" : oklch(ground)[0] < 0.6 ? "dark" : "light";
  const from = PILL[shade];
  /**
   * A surface the file says, if it is a clear step from `under` the right way: lighter on Dark, deeper on Light. And no
   * more than a step: some themes mark the chosen row in their accent (Nord's is a bright blue), which is no surface.
   */
  const step = (keys: readonly string[], under: Hex, least: number): Hex | undefined => {
    for (const k of keys) {
      const c = flatHex(own(said, k), ground);
      if (!c || contrast(c, under) < least || contrast(c, under) > STEP_MOST) continue;
      if (oklch(c)[0] > oklch(under)[0] === (shade === "dark")) return c;
    }
    return undefined;
  };
  const toward = (under: Hex, least: number): Hex => {
    for (let i = 1; i <= 60; i++) {
      const x = mix(under, shade === "dark" ? "#FFFFFF" : "#000000", i / 100);
      if (contrast(x, under) >= least) return x;
    }
    return under;
  };
  const panel = step(["editorWidget.background", "sideBar.background"], ground, 1.09) ?? toward(ground, 1.12);
  const float = step(["list.activeSelectionBackground", "dropdown.background"], panel, 1.08) ?? toward(panel, 1.12);
  const text = first(["editor.foreground", "foreground"], ground) ?? from.text;
  const syntax: CustomSyntaxPalette = {};
  const put = (k: keyof CustomSyntaxPalette, c: Hex | undefined): void => void (c && (syntax[k] = c));
  put("key", scopeColor(rules, ["keyword", "keyword.control", "storage.type"], ground));
  put("string", scopeColor(rules, ["string"], ground));
  put("number", scopeColor(rules, ["constant.numeric", "constant.language"], ground));
  put("name", scopeColor(rules, ["entity.name.function", "support.function"], ground));
  put("added", first(["gitDecoration.addedResourceForeground", "terminal.ansiGreen"], ground) ?? scopeColor(rules, ["markup.inserted"], ground));
  put("deleted", first(["gitDecoration.deletedResourceForeground", "terminal.ansiRed"], ground) ?? scopeColor(rules, ["markup.deleted"], ground));
  put("modified", first(["gitDecoration.modifiedResourceForeground", "terminal.ansiBlue"], ground) ?? scopeColor(rules, ["markup.changed"], ground));
  put("renamed", first(["gitDecoration.renamedResourceForeground", "terminal.ansiYellow"], ground));
  const muted = first(["descriptionForeground"], ground) ?? scopeColor(rules, ["comment"], ground) ?? mix(text, ground, 0.35);
  const line = first(["panel.border", "editorGroup.border"], ground);
  const fault = first(["editorError.foreground", "errorForeground", "terminal.ansiRed"], ground);
  const half: CustomThemePalette = {
    ground,
    panel,
    // As the presets': Dark's control is its float; Light's its own paper.
    control: shade === "dark" ? float : ground,
    text,
    text_muted: muted,
    float,
    ...(line ? { line } : {}),
    ...(fault ? { fault } : {}),
    ...(Object.keys(syntax).length ? { syntax } : {}),
  };
  const other: Shade = shade === "dark" ? "light" : "dark";
  const rest = pillAsCustom(other);
  const make = (h: CustomThemePalette): ThemeDraft => ({ name: themeName(own(v, "name")), dark: shade === "dark" ? h : rest, light: shade === "dark" ? rest : h });
  const fixed = autoFixContrast(half, shade, PILL);
  return { ok: true, from: "vscode", original: make(half), fixed: make(fixed), colors: countOf(half), adjusted: movedColors(half, fixed), filled: other };
}

/** A preset's mode said as a theme's: what the builder starts from, and what fills the mode a file does not have. */
export function presetAsCustom(id: string, shade: Shade): CustomThemePalette {
  const p = (presetOf(id) ?? PILL)[shade];
  const syntax: CustomSyntaxPalette = {};
  for (const k of SYNTAX) syntax[k] = p[k];
  return { ground: p.ground, panel: p.panel, control: p.control, text: p.text, text_muted: p.text_muted, float: p.float, line: p.line, fault: p.fault, syntax };
}
const pillAsCustom = (shade: Shade): CustomThemePalette => presetAsCustom("pill", shade);

/** Reads a theme file's text: Pill's own or a VS Code color theme. */
export function importTheme(text: string): ImportResult {
  if (typeof text !== "string" || text.length > IMPORT_MOST || new TextEncoder().encode(text).length > IMPORT_MOST) return refuse("Too large, 1 MB at most");
  let v: unknown;
  try {
    v = JSON.parse(plainJson(text));
  } catch {
    return refuse("Not a theme file");
  }
  if (!record(v)) return refuse("Not a theme file");
  if (own(v, "format") === "pill-theme") return readPill(v);
  if (record(own(v, "colors")) || Array.isArray(own(v, "tokenColors")) || typeof own(v, "include") === "string") return readCode(v);
  return refuse("Not a theme file");
}

/** A second VS Code file taken into a theme whose other mode was Pill Default's (`Add Light`, `Add Dark`). */
export function addHalf(into: ThemeDraft, got: Imported, original = false): ThemeDraft | null {
  if (!got.filled) return null;
  const shade: Shade = got.filled === "dark" ? "light" : "dark";
  const half = got.original[shade];
  // Read against the theme it goes into, whose own base may work out what the file does not say.
  return { ...into, [shade]: original ? half : autoFixContrast(half, shade, baseOf(into)) };
}

/** How a theme reads as it stands, before anything is fixed: how many colors are under 4.5:1, Dark and Light. */
export function lowColors(t: ThemeDraft): Record<Shade, number> {
  const low = (shade: Shade): number => movedColors(t[shade], autoFixContrast(t[shade], shade, baseOf(t)));
  return { dark: low("dark"), light: low("light") };
}
