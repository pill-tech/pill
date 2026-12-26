// The unified model picker's logic (spec 5.4): what a value stands on, what the list shows, what an effort is said
// as, and the words a screen reader hears. Pure, so the node tests read it with no page (test/kit-words.test.mjs);
// `ModelPicker.tsx` draws it.

import { prettyModel } from "../thread/modelWords";

/** One row of the catalogue: one model under one harness. */
export interface PickRow {
  /** The harness's id. */
  harness: string;
  /** The harness as a person reads it ("Claude Code"); its id when left out. */
  harnessName?: string;
  /** The model's id: what is saved. */
  model: string;
  /** What the row says; the id when left out. */
  name?: string;
  /** Said quietly after the name, on OpenCode and Pi rows. */
  provider?: string;
  /** The source it runs on, where its harness runs on several at once: `account`, `pill_router`, `api:<provider>`. */
  source?: string;
  /** Another source of its harness runs the same model: the chip names the source too. */
  doubled?: boolean;
  /** The model's own efforts, low to high. */
  efforts?: readonly string[];
  /**
   * The speeds (service tiers) it is offered at, canonical and slowest first (`Model.speeds`): empty or left out where
   * they are not known, which offers nothing but Standard.
   */
  speeds?: readonly string[];
  /** "Down", "Sign in again" (fault colour) or "Limited" (second colour). */
  state?: string;
}

/** The choice: three fields, each of which may be empty, and the speed where the screen offers one. */
export interface PickValue {
  model: string | null;
  harness: string | null;
  effort: string | null;
  /** The speed (service tier), canonical: `fast`, `ultrafast`. None (`null`, or left out) is Standard. */
  speed?: string | null;
  /** The source, for a harness on several at once. None: the first of them that runs the model. */
  source?: string | null;
}

/** Every string the picker has (spec 5.4, "Words"). */
export const PICK_WORDS = {
  title: "Model",
  find: "Search models",
  show: "Show",
  favs: "Favourites",
  fav: "Favourite",
  add: "Add models",
  models: "Models",
  none: "Choose a model",
  harness: "Harness",
  chosen: "chosen",
  notSet: "Not set",
  noFavs: "No favourites yet. Star a model to keep it here.",
  noModel: "No model to run",
  close: "Close",
} as const;
export const noneCalled = (text: string) => `No model called ${text}`;
export const effortFor = (name: string) => `Effort for ${name}`;
export const speedFor = (name: string) => `Speed for ${name}`;

/** Where the plus goes unless the screen names another place. */
export const ADD_MODELS = "#/settings/models";

/** The favourites view's id in the strip: no harness is named this. */
export const FAVS = "\u0002fav";

/**
 * A value with every field read: an empty string is no value, and Standard (by any of its names) is no speed. A speed
 * is there only where one faster (or slower) than Standard is picked.
 */
export function readValue(v: Partial<PickValue> | null | undefined): PickValue {
  const out: PickValue = { model: v?.model || null, harness: v?.harness || null, effort: v?.effort || null };
  const speed = pickedSpeed(v?.speed);
  if (speed) out.speed = speed;
  if (v?.source) out.source = v.source;
  return out;
}

/** Two values choose the same thing (an effort in any case; a speed by its canonical name, Standard as none). */
export const sameValue = (a: PickValue, b: PickValue) => a.model === b.model && a.harness === b.harness && (a.effort ?? "").toLowerCase() === (b.effort ?? "").toLowerCase() && pickedSpeed(a.speed) === pickedSpeed(b.speed) && (a.source || null) === (b.source || null);

// ---- speeds (service tiers) -----------------------------------------------------------------------------------------

/** Every speed by rank, slowest first: as `pill_proto::catalog::SPEED_ORDER`. */
export const SPEED_ORDER: readonly string[] = ["flex", "standard", "fast", "ultrafast"];
/** The speed every model runs at when none is chosen (`catalog::STANDARD_SPEED`). */
export const STANDARD = "standard";
/** The speeds the picker shows, in order: `flex` is kept by the hub but never offered here. */
export const SHOWN_SPEEDS: readonly string[] = ["standard", "fast", "ultrafast"];
/** A speed as it is said. */
export const SPEED_LABELS: Readonly<Record<string, string>> = { standard: "Standard", fast: "Fast", ultrafast: "Ultra Fast" };

/** A speed by its canonical name, from any name the hub reads (`catalog::normalize_speed`); null for no known speed. */
export function normalizeSpeed(raw: string | null | undefined): string | null {
  switch (String(raw ?? "").trim().toLowerCase()) {
    case "default":
    case "standard":
      return "standard";
    case "priority":
    case "fast":
      return "fast";
    case "ultrafast":
      return "ultrafast";
    case "flex":
      return "flex";
    default:
      return null;
  }
}

/** A speed as a pick holds it: canonical, and none for Standard, for none and for a word of no known speed. */
export function pickedSpeed(raw: string | null | undefined): string | null {
  const s = normalizeSpeed(raw);
  return s === STANDARD ? null : s;
}

/**
 * The speeds a model's picker offers, in order: Standard, Fast, Ultra Fast, those the model is offered at (Standard
 * always, as every model runs at it). None, and no speed control, where fewer than two would show: a model whose
 * speeds are not known, one offered at Standard alone, or at `flex` and Standard.
 */
export function visibleSpeeds(offered?: readonly string[] | null): string[] {
  const have = new Set<string>([STANDARD]);
  for (const s of offered ?? []) {
    const n = normalizeSpeed(s);
    if (n) have.add(n);
  }
  const out = SHOWN_SPEEDS.filter((s) => have.has(s));
  return out.length < 2 ? [] : out;
}

/**
 * The speed a pick of `want` asks of a model offered at `offered` (`pill_proto::api::clamp_speed`): none (Standard) for
 * none, Standard, a word of no known speed, and on a model whose speeds are not known; else the fastest offered at or
 * below `want` and above Standard, or `flex` itself where both asked and offered. Never faster than picked.
 */
export function clampSpeed(want: string | null | undefined, offered?: readonly string[] | null): string | null {
  const w = normalizeSpeed(want);
  if (!w || w === STANDARD) return null;
  const rank = SPEED_ORDER.indexOf(w);
  const standard = SPEED_ORDER.indexOf(STANDARD);
  const ranks = (offered ?? []).map(normalizeSpeed).filter((s): s is string => !!s).map((s) => SPEED_ORDER.indexOf(s));
  if (rank < standard) return ranks.includes(rank) ? w : null;
  const best = Math.max(-1, ...ranks.filter((r) => r > standard && r <= rank));
  return best < 0 ? null : SPEED_ORDER[best]!;
}

/** A speed as the chip and the dock say it: "Fast", "Ultra Fast"; nothing for Standard, none or one never shown. */
export function speedWord(s: string | null | undefined): string {
  const p = pickedSpeed(s);
  return p && p !== "flex" ? (SPEED_LABELS[p] ?? "") : "";
}

/**
 * The speeds a harness can run a model at, of those it is offered at (`visibleSpeeds`), as the hub sends a speed
 * (`runner/context.rs` `speed_option`, by `api::harness_id`): Codex and Codex Security every one (their service tier),
 * Claude Code Fast alone (its fast mode), and every other harness none (OpenCode's driver and Pi's RPC take no speed).
 * None, and no control, where fewer than two remain.
 */
export function harnessSpeeds(harness: string | null | undefined, offered?: readonly string[] | null): string[] {
  const id = String(harness ?? "").trim().split("@")[0]!.toLowerCase().replace(/[^a-z0-9]/g, "");
  const shown = visibleSpeeds(offered);
  if (id === "codex" || id === "codexcli" || id === "codexsecurity") return shown;
  if (id === "claude" || id === "claudecode") {
    const out = shown.filter((s) => s !== "ultrafast");
    return out.length < 2 ? [] : out;
  }
  return [];
}

/**
 * The speed a harness actually sends for a turn's speed (`speed_option`): any but Standard on Codex and Codex Security,
 * Fast alone on Claude Code, none elsewhere. What a thread's next turn runs at is this of `turn_speed`'s pick.
 */
export function harnessApplies(harness: string | null | undefined, speed: string | null | undefined): string | null {
  const s = pickedSpeed(speed);
  if (!s) return null;
  const id = String(harness ?? "").trim().split("@")[0]!.toLowerCase().replace(/[^a-z0-9]/g, "");
  if (id === "codex" || id === "codexcli" || id === "codexsecurity") return s;
  if ((id === "claude" || id === "claudecode") && s === "fast") return s;
  return null;
}

/**
 * The speed a value saved on row `r` runs at, worked out as its turn does (`turn_speed`, then `speed_option`): clamped
 * to what the model is offered at, then as the harness sends it. A saved Ultra Fast is Fast on a model offered at Fast
 * at most, and Standard under Claude Code where the model is offered at Ultra Fast too. What the chip, the dock and
 * every edit made on the row read, so none says (or sends again) a speed the turn does not run at.
 */
export const runsAt = (r: PickRow, speed: string | null | undefined): string | null => harnessApplies(r.harness, clampSpeed(speed, r.speeds));

/**
 * What a press on a segment of the speed control picks: its speed (none for Standard), or `undefined` where nothing
 * changes. `shown`: the speed lit (`runsAt`); `saved`: the one the value holds. Standard lit over a saved speed the row
 * does not run (an Ultra Fast under Claude Code) is still a pick: it clears that speed, so it never comes back unseen
 * when the model or the harness changes.
 */
export function pressedSpeed(segment: string, shown: string | null | undefined, saved: string | null | undefined): string | null | undefined {
  const next = pickedSpeed(segment);
  if (next !== pickedSpeed(shown)) return next;
  return next === null && pickedSpeed(saved) !== null ? null : undefined;
}

/** How many bolts a speed is drawn with: none for Standard, one for Fast, two for Ultra Fast. */
export const speedBolts = (s: string | null | undefined): 0 | 1 | 2 => {
  const p = pickedSpeed(s);
  return p === "ultrafast" ? 2 : p === "fast" ? 1 : 0;
};

/** An effort as it is said: the model's own word with a capital first letter; `xhigh` reads "Extra high". */
export function effortWord(e: string | null | undefined): string {
  const s = String(e ?? "").trim();
  if (!s) return "";
  return s.toLowerCase() === "xhigh" ? "Extra high" : s[0]!.toUpperCase() + s.slice(1);
}

/** The effort chosen now, in the model's own spelling, where that model offers it (the app's `keptEffort`). */
export function keptEffort(e: string | null | undefined, offered: readonly string[] = []): string | null {
  if (e == null || e === "") return null;
  const low = e.toLowerCase();
  return offered.find((x) => x.toLowerCase() === low) ?? null;
}

/** A favourite's key: the harness and the model together (the sync package's `favoriteModelKey`). */
export const favKey = (harness: string, model: string) => `${harness}\u0001${model}`;
/** A row's own key in the list: its favourite's, and its source where its harness runs on several (a star is the model's). */
export const pickKey = (r: Pick<PickRow, "harness" | "model" | "source">) => (r.source ? `${favKey(r.harness, r.model)}\u0001${r.source}` : favKey(r.harness, r.model));

/**
 * What a row says: its name in words. A model listed by its slug alone (pill-router names each by its id) reads as the
 * reply's own head says it: `claude-opus-5-6` is Claude Opus 5.6.
 */
export const rowName = (r: PickRow) => {
  const name = r.name || r.model;
  return /\s/.test(name) || !/[-_/]/.test(name) ? name : prettyModel(name);
};
export const harnessName = (r: PickRow) => r.harnessName || r.harness;

/**
 * The row a value stands on: its harness's, on its source; a value saved with no harness stands on the first row of its
 * model, and one with no source, or a source that no longer runs the model, on the first that does, as its turn runs.
 */
export function rowOf(rows: readonly PickRow[], v: PickValue | null | undefined): PickRow | null {
  if (!v?.model) return null;
  const on = (r: PickRow) => r.model === v.model && (!v.harness || r.harness === v.harness);
  return (v.source ? rows.find((r) => on(r) && r.source === v.source) : undefined) ?? rows.find(on) ?? null;
}

/** The rows of a screen that takes no source: one a model and harness, the source its turn would run on. */
export function oneSource(rows: readonly PickRow[]): readonly PickRow[] {
  if (!rows.some((r) => r.doubled)) return rows;
  const seen = new Set<string>();
  return rows.filter((r) => {
    const k = favKey(r.harness, r.model);
    return !r.doubled || (!seen.has(k) && !!seen.add(k));
  });
}

/** The harnesses in the catalogue's order, once each. */
export function harnessesOf(rows: readonly PickRow[]): Array<{ id: string; name: string; row: PickRow }> {
  const out: Array<{ id: string; name: string; row: PickRow }> = [];
  const seen = new Set<string>();
  for (const r of rows) {
    if (seen.has(r.harness)) continue;
    seen.add(r.harness);
    out.push({ id: r.harness, name: harnessName(r), row: r });
  }
  return out;
}

/** The rows that run the same model, one for each harness that runs it: of a harness on several sources, `cur` or its first. */
export function twinsOf(rows: readonly PickRow[], model: string, cur?: PickRow | null): PickRow[] {
  const by = new Map<string, PickRow>();
  for (const r of rows) if (r.model === model && (!by.has(r.harness) || r === cur)) by.set(r.harness, r);
  return [...by.values()];
}

/** The view the picker opens on: the chosen row's harness; with none, Favourites when there are any, else the first harness. */
export function openingView(rows: readonly PickRow[], v: PickValue, isFav: (key: string) => boolean): string {
  const cur = rowOf(rows, v);
  if (cur) return cur.harness;
  if (rows.some((r) => isFav(favKey(r.harness, r.model)))) return FAVS;
  return rows[0]?.harness ?? FAVS;
}

/**
 * The rows a view shows; while there is text, the search looks at the name only, in any case, across every harness: the
 * name as the row says it, or as its harness writes it (`opus 5.6` and `opus-5-6` both find Claude Opus 5.6).
 */
export function shownRows(rows: readonly PickRow[], view: string, text: string, isFav: (key: string) => boolean): PickRow[] {
  const q = text.trim().toLowerCase();
  if (q) return rows.filter((r) => [rowName(r), r.name || r.model].some((n) => n.toLowerCase().includes(q)));
  return view === FAVS ? rows.filter((r) => isFav(favKey(r.harness, r.model))) : rows.filter((r) => r.harness === view);
}

/** The words where the rows start when no row shows. */
export function emptyWords(rows: readonly PickRow[], view: string, text: string): string {
  if (!rows.length) return PICK_WORDS.noModel;
  if (text.trim()) return noneCalled(text.trim());
  return view === FAVS ? PICK_WORDS.noFavs : PICK_WORDS.noModel;
}

/** The longest view in rows, at least three, and one more for a first row that picks no model: the box's height. */
export function mostRows(rows: readonly PickRow[], favs: number, clear: boolean): number {
  // One pass: a count per harness, not a filter of every row per harness.
  const per = new Map<string, number>();
  for (const r of rows) per.set(r.harness, (per.get(r.harness) ?? 0) + 1);
  return Math.max(3, favs, ...per.values()) + (clear ? 1 : 0);
}

/**
 * The rows a view holds before any search, at least one (where its empty words go), and one more for a first row that
 * picks no model: the box's height while that view shows. A search keeps it (its results scroll), so nothing jumps
 * while typing; a one-model harness is a short box, never the longest harness's height with a void under its row.
 */
export function viewRows(rows: readonly PickRow[], view: string, favs: number, clear: boolean): number {
  let n = 0;
  if (view === FAVS) n = favs;
  else for (const r of rows) if (r.harness === view) n++;
  return Math.max(1, n) + (clear ? 1 : 0);
}

/**
 * Where the list opens, so the chosen row is in sight: at its top while that row is whole there (`top` and `height`,
 * its box in the list; `room`, the list's own height), else with whole rows over it, the chosen one about the middle of
 * those that show (the first of two). Where that is past `end` (the furthest the list scrolls), it stops at the last
 * whole row before it, so the row cut is the one at the foot, never the first; only the list's last row, which shows
 * nowhere else, is brought to the end itself.
 */
export function openScroll(top: number, height: number, room: number, end = Infinity): number {
  if (!(height > 0) || top + height <= room) return 0;
  const at = Math.max(0, top - Math.max(0, Math.floor((room / height - 1) / 2)) * height);
  if (at <= end) return at;
  const up = top - Math.ceil((top - end) / height) * height;
  return up >= 0 && top + height - up <= room ? up : end;
}

/**
 * The speeds a row's dock offers: those its model is offered at that its harness can send (`harnessSpeeds`); none
 * where the screen offers no speed (`speeds` false).
 */
export const rowSpeeds = (r: PickRow | null | undefined, speeds = true): string[] => (speeds && r ? harnessSpeeds(r.harness, r.speeds) : []);

/**
 * The dock can show for some row: a model with efforts, one offered at more than one speed (where the screen offers a
 * speed), or one that more than one harness runs. One pass, no twin search per row.
 */
export function anyDock(rows: readonly PickRow[], speeds = true): boolean {
  const seen = new Map<string, string>();
  for (const r of rows) {
    if ((r.efforts?.length ?? 0) > 0 || rowSpeeds(r, speeds).length > 0 || (seen.get(r.model) ?? r.harness) !== r.harness) return true;
    seen.set(r.model, r.harness);
  }
  return false;
}

/** The dock shows for the chosen row. */
export const showsDock = (rows: readonly PickRow[], cur: PickRow | null, speeds = true) => !!cur && ((cur.efforts?.length ?? 0) > 0 || rowSpeeds(cur, speeds).length > 0 || twinsOf(rows, cur.model).length > 1);

/**
 * What the dock holds for the chosen row, and so the room the box keeps for it: `none` (no dock), `base` (the head and
 * the effort slider: today's room), `speed` (the slider and the speed control under it), `speedOnly` (the head and the
 * speed control, no slider).
 */
export type DockKind = "none" | "base" | "speed" | "speedOnly";

export function dockKind(rows: readonly PickRow[], cur: PickRow | null, speeds = true): DockKind {
  if (!showsDock(rows, cur, speeds)) return "none";
  if (!rowSpeeds(cur, speeds).length) return "base";
  return (cur!.efforts?.length ?? 0) > 0 ? "speed" : "speedOnly";
}

/**
 * The box's `--u-mp-dock` for a dock kind, null for the stylesheet's own (`2 * tap + 33`: padding 14, rule 1, head,
 * slider, names 18). The speed control adds its row (one tap) and its gap of 8; with no slider the names go too. Under
 * a finger the control's track grows 4px round its 44px choices (`--u-mp-spd-extra`, model-picker.css).
 */
export const DOCK_ROOM: Readonly<Record<DockKind, string | null>> = {
  none: "0px",
  base: null,
  speed: "calc(var(--u-tap) * 3 + 41px + var(--u-mp-spd-extra, 0px))",
  speedOnly: "calc(var(--u-tap) * 2 + 23px + var(--u-mp-spd-extra, 0px))",
};

/** A bar's height: rising from 6px to 14px whatever their number. */
export const barHeight = (i: number, n: number) => (n < 2 ? 10 : Math.round(6 + (8 * i) / (n - 1)));

/** The slider's fill: the text's own ink at 12% on the first stop and 6% more with every stop; 8% on a stop that clears. */
export const fillShare = (stop: string | null, efforts: readonly string[]) => (stop == null ? 8 : 12 + 6 * Math.max(0, efforts.indexOf(stop)));

/** "Down" and "Sign in again" wait on the member: the fault colour. "Limited" passes by itself (ruling 46). */
export const stateIsFault = (state: string | undefined) => !!state && !/^limited/i.test(state);

/** A row's name for a screen reader: `<name>, <harness>, <provider>, <state>, chosen`, each part only when it has it. */
export const rowLabel = (r: PickRow, chosen: boolean) => [rowName(r), harnessName(r), r.provider, r.state, chosen ? PICK_WORDS.chosen : null].filter(Boolean).join(", ");

/** What the shut chip shows: its row, the name, the effort's word, and the speed's word (Standard: none). */
export interface ChipFace {
  row: PickRow | null;
  name: string;
  effort: string;
  speed: string;
  /** The source, where another of its harness's runs the same model; else nothing. */
  source: string;
  /** The bolts the speed is drawn with: 0 Standard (or none said), 1 Fast, 2 Ultra Fast; of the very speed said. */
  bolts: 0 | 1 | 2;
  label: string;
}

/** The chip's words with no model, its name, its effort word and its speed word. */
export function chipFace(rows: readonly PickRow[], v: PickValue, none?: string, label?: string | ((v: PickValue, row: PickRow | null) => string), allowSpeed = true): ChipFace {
  return chipFaceOf(rowOf(rows, v), v, none, label, allowSpeed);
}

/**
 * Lookups over a catalogue, built once per catalogue (`indexRows`): the row a value stands on without a walk of every
 * row, so a dozen shut chips on one screen cost a map read each.
 */
export interface RowIndex {
  /** By `favKey(harness, model)`. */
  byKey: ReadonlyMap<string, PickRow>;
  /** A model's first row: the one a value saved with no harness stands on. */
  byModel: ReadonlyMap<string, PickRow>;
  /** By `pickKey`, the rows of harnesses on several sources alone. */
  bySource: ReadonlyMap<string, PickRow>;
}

/** The catalogue's lookups (`RowIndex`). */
export function indexRows(rows: readonly PickRow[]): RowIndex {
  const byKey = new Map<string, PickRow>();
  const byModel = new Map<string, PickRow>();
  const bySource = new Map<string, PickRow>();
  for (const r of rows) {
    if (r.source) bySource.set(pickKey(r), r);
    const k = favKey(r.harness, r.model);
    if (!byKey.has(k)) byKey.set(k, r);
    if (!byModel.has(r.model)) byModel.set(r.model, r);
  }
  return { byKey, byModel, bySource };
}

/** `rowOf` through the lookups: the same row, with no walk. */
export function rowIn(index: RowIndex, v: PickValue | null | undefined): PickRow | null {
  if (!v?.model) return null;
  const own = v.harness && v.source ? index.bySource.get(pickKey({ harness: v.harness, model: v.model, source: v.source })) : undefined;
  return own ?? (v.harness ? index.byKey.get(favKey(v.harness, v.model)) : index.byModel.get(v.model)) ?? null;
}

/** The harness a value is shown under: its own, else its row's (`rowIn`); none where the model has no row. */
export const shownHarness = (index: RowIndex, v: PickValue | null | undefined): string | null => v?.harness || (rowIn(index, v)?.harness ?? null);

/**
 * The speed a chip says for a value on its row: the one it runs at there (`runsAt`; its saved one where the row is not
 * known), none with no model or on a screen that takes none.
 */
export function chipTier(row: PickRow | null, v: PickValue, allowSpeed = true): string | null {
  if (!v.model || !allowSpeed) return null;
  return row ? runsAt(row, v.speed) : pickedSpeed(v.speed);
}

/** The speed's word a chip says for a value on its row (`chipTier`): for a screen's own name of the chip. */
export const chipSpeedWord = (row: PickRow | null, v: PickValue, allowSpeed = true): string => speedWord(chipTier(row, v, allowSpeed));

/**
 * The chip's face for the row a value stands on (`rowOf` or `rowIn`), or none. Standard adds nothing to it; a speed is
 * said only as far as the row's model and harness still offer it (a saved `fast` on a model now offered at Standard
 * alone shows none), and never on a screen that takes none (`allowSpeed` false).
 */
export function chipFaceOf(row: PickRow | null, v: PickValue, none?: string, label?: string | ((v: PickValue, row: PickRow | null) => string), allowSpeed = true, allowSource = true): ChipFace {
  // A saved model that left the catalogue shows by its saved id, in words.
  const name = row ? rowName(row) : v.model ? rowName({ harness: "", model: v.model }) : (none ?? PICK_WORDS.none);
  const effort = v.model ? effortWord(v.effort) : "";
  const tier = chipTier(row, v, allowSpeed);
  const speed = speedWord(tier);
  const bolts = speed ? speedBolts(tier) : 0;
  const given = typeof label === "function" ? label(v, row) : label;
  const source = allowSource && row?.doubled ? (row.provider ?? "") : "";
  // A screen's own name for the chip says nothing of the source: it is added, so two sources never sound alike.
  const said = given ? [given, source] : [`${PICK_WORDS.title}: ${name}`, source, effort, speed];
  return { row, name, effort, speed, source, bolts, label: said.filter(Boolean).join(", ") };
}

/** The speed a choice carried from another row (as it ran there, `runsAt`) keeps on row `r`: clamped down to what its model and harness offer, never up; none on a screen with no speed. */
export const speedOn = (r: PickRow, speed: string | null | undefined, speeds = true): string | null => (speeds ? clampSpeed(speed, rowSpeeds(r)) : null);

/**
 * A press on a row: its model under its harness, the effort kept where the new model offers it. A speed goes with the
 * model it was picked for (the hub's `run.rs`/`setup.rs` rule): another model starts at Standard, never carrying a
 * speed (own or inherited) to it; the same model (`was` on it) keeps its speed as far as this row offers it
 * (`speedOn`). With `speeds` false (a screen that offers no speed) the value names none.
 */
export function pickRow(r: PickRow, effort: string | null, was: PickValue | null = null, speeds = true): PickValue {
  const out: PickValue = { model: r.model, harness: r.harness, effort: keptEffort(effort, r.efforts ?? []) };
  const kept = was && was.model === r.model ? speedOn(r, was.speed, speeds) : null;
  if (kept) out.speed = kept;
  if (r.source) out.source = r.source;
  return out;
}

/**
 * The harness switch: the same model under another harness, the effort kept where that row offers it, the speed
 * clamped down to what that harness can send for it (`speedOn`), never up.
 */
export function swapHarness(r: PickRow, effort: string | null, speed: string | null = null, speeds = true): PickValue {
  const out: PickValue = { model: r.model, harness: r.harness, effort: keptEffort(effort, r.efforts ?? []) };
  const kept = speedOn(r, speed, speeds);
  if (kept) out.speed = kept;
  if (r.source) out.source = r.source;
  return out;
}

/** The slider's stops: the model's efforts low to high; with `unset`, a first stop that clears the effort. */
export const stopsOf = (efforts: readonly string[], unset?: string) => (unset ? [null, ...efforts] : [...efforts]);

/** The stop that is on: -1 when no effort is set and no stop clears it (no thumb, no fill, no name lit). */
export function stopIndex(stops: ReadonlyArray<string | null>, efforts: readonly string[], effort: string | null): number {
  const e = keptEffort(effort, efforts);
  if (e == null) return stops[0] === null ? 0 : -1;
  return stops.indexOf(e);
}

/** The stop a key moves to, or null for a key the slider does not take. */
export function stopKey(key: string, at: number, last: number): number | null {
  if (key === "ArrowRight" || key === "ArrowUp") return Math.min(last, Math.max(0, at + 1));
  if (key === "ArrowLeft" || key === "ArrowDown") return Math.max(0, at - 1);
  if (key === "Home") return 0;
  if (key === "End") return last;
  return null;
}

/** A radio group's next item for a key (the strip, the harness switch): the ends wrap. Null for another key. */
export function cycleKey(key: string, at: number, n: number): number | null {
  if (n <= 0) return null;
  const to = key === "ArrowRight" || key === "ArrowDown" ? at + 1 : key === "ArrowLeft" || key === "ArrowUp" ? at - 1 : key === "Home" ? 0 : key === "End" ? n - 1 : null;
  return to === null ? null : (to + n) % n;
}

/**
 * The list's one tab stop: the row last focused while it is still shown (the first row that picks none counts while
 * nothing is typed), else the chosen row where it shows, else that first row, else the first row shown. `keys` is the
 * shown rows' keys as a set, worked out once per list: the stop is read by every row, so it walks nothing.
 */
export function tabStopOf(keys: ReadonlySet<string>, first: string | null, stop: string | null, cur: string | null, clearable: boolean): string | null {
  if (stop !== null && (keys.has(stop) || (stop === "" && clearable))) return stop;
  if (cur !== null && keys.has(cur)) return cur;
  if (clearable) return "";
  return first;
}

/**
 * What a request to open or shut does, from the state the picker is in: "open", "close" (the screen's `onClose` is told,
 * once), or nothing for a request that changes nothing (a second shut, as Escape and a press outside can both send, or an
 * open while open). Unmounting is no request: a picker that goes while open says no close.
 */
export function openChange(open: boolean, want: boolean): "open" | "close" | null {
  if (open === want) return null;
  return want ? "open" : "close";
}

/**
 * Which stops' names show under the slider (#37209). A name is centred under its dot (`centres`, from the names'
 * start) and moved in only as far as the track's ends (`width`); where two would come closer than `gap`, the one that
 * matters less yields: the chosen stop first, then the two ends, then the rest from the low end. A crowded ladder
 * (seven or eight stops in 344px, or a phone) so names the chosen stop and its ends, and every name with room; a
 * ladder with room names every stop, as before.
 */
export function stopNamesShown(widths: readonly number[], centres: readonly number[], width: number, on: number, gap = 8): boolean[] {
  const n = widths.length;
  const shown = new Array<boolean>(n).fill(false);
  const box = (k: number): [number, number] => {
    const w = widths[k] ?? 0;
    const left = Math.max(0, Math.min(Math.max(0, width - w), (centres[k] ?? 0) - w / 2));
    return [left, left + w];
  };
  const order: number[] = [];
  const put = (k: number) => {
    if (k >= 0 && k < n && !order.includes(k)) order.push(k);
  };
  put(on);
  put(0);
  put(n - 1);
  for (let k = 1; k < n - 1; k++) put(k);
  const taken: Array<[number, number]> = [];
  for (const k of order) {
    const [a, b] = box(k);
    if (taken.some(([x, y]) => a < y + gap && x < b + gap)) continue;
    taken.push([a, b]);
    shown[k] = true;
  }
  return shown;
}
