// A View's settings as the Customize panel holds them (wiki `architecture/sidebar-pages/customizable-and-editable-views`):
// what is drawn, the change a press makes, and the one queue each View's changes go through. No page and no engine: what
// it reads and sends is handed in, so the unit tests drive it (test/view-customize.test.mjs).
//
// A change is drawn at once and sent over the revision it was read at (`expected_rev`). One is out at a time: those made
// meanwhile wait, folded into one, for the row to say the last, since a change sent over a revision already spent would
// be refused as another device's. Refused because another's was taken first, it waits for the row to say that one, and
// what the other left alone goes again over it: a setting both changed is the other's, as a Reset is, and said. Refused
// for anything else, what it drew goes back; the ones that waited are the member's still, and go.

import { createSignal } from "solid-js";
import { chosen, takes, type Control, type Kept } from "../sidebar-pages/customize";
import { HIDDEN } from "./contracts";

export type { Control } from "../sidebar-pages/customize";

// ------------------------------------------------------------------------------------------------ words

/**
 * A View's own words as the app draws them: with no invisible or bidi character, which could hide or turn round what is
 * read beside the app's own. One left with nothing is said by `or`.
 */
export function plainLabel(words: string, or = ""): string {
  return words.replace(HIDDEN, "").replace(/\s+/g, " ").trim() || or.replace(HIDDEN, "").trim();
}

/** An option's name: the one written for its value, else (a value read from data) the value itself. */
export const optionName = (c: Control, value: string): string => plainLabel(c.options?.find(([v]) => v === value)?.[1] ?? value, value);

// ------------------------------------------------------------------------------------------------ values

/** What is kept for a View's settings, by their ids, and the revision a change of them is made from. */
export interface ViewCustom extends Kept {
  rev: number;
}

/** What a row keeps for its View's settings. Its revision goes on past a reset, which leaves no values to say it. */
export function customOf(row: { custom?: unknown; custom_rev?: unknown } | null | undefined): ViewCustom {
  const obj = (v: unknown): Record<string, unknown> | null => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : null);
  const n = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) ? v : 0);
  const kept = obj(row?.custom);
  const revs = Object.entries(obj(kept?.revs) ?? {}).map(([id, rev]) => [id, n(rev)] as const);
  return { values: obj(kept?.values) ?? {}, ...(revs.length ? { revs: Object.fromEntries(revs) } : {}), rev: Math.max(n(row?.custom_rev), n(kept?.rev)) };
}

/** The panel's groups, in its order, each with what is in it; an empty one is left out. */
export function groupsIn(controls: readonly Control[]): Array<{ at: Control["at"]; controls: Control[] }> {
  return (["show", "layout", "badge"] as const).map((at) => ({ at, controls: controls.filter((c) => c.at === at) })).filter((g) => g.controls.length > 0);
}

/** What a setting is now: what was chosen, else its default. */
export const valueOf = (c: Control, values: Readonly<Record<string, unknown>>): unknown => (Object.hasOwn(values, c.id) ? values[c.id] : c.default);

/** Two values of one setting that say the same: a `set` with no order of its own by what is in it. */
export function sameValue(c: Control, a: unknown, b: unknown): boolean {
  if (!Array.isArray(a) || !Array.isArray(b)) return a === b;
  return a.length === b.length && a.every((x, i) => (c.order ? x === b[i] : b.includes(x)));
}

/** Whether any setting is not at its default: what `Reset settings` puts back. */
export const changed = (controls: readonly Control[], values: Readonly<Record<string, unknown>>): boolean => controls.some((c) => !sameValue(c, valueOf(c, values), c.default));

/** A `set` with one of its options put in or taken out: in the order the View lists them, or at the end where the order is the member's. */
export function toggled(c: Control, now: readonly string[], value: string): string[] {
  if (now.includes(value)) return now.filter((v) => v !== value);
  const next = [...now, value];
  if (c.order || !c.options) return next;
  const listed = c.options.map(([v]) => v);
  return next.sort((a, b) => listed.indexOf(a) - listed.indexOf(b));
}

/** A list with what stands at `from` put at `to`. */
export function movedTo(list: readonly string[], from: number, to: number): string[] {
  const at = Math.max(0, Math.min(list.length - 1, to));
  if (from < 0 || from >= list.length || from === at) return [...list];
  const next = [...list];
  next.splice(at, 0, ...next.splice(from, 1));
  return next;
}

/** How far one press steps a number: a whole one, unless the View writes its bounds or its default finer. */
export function stepOf(c: Control): number {
  const places = Math.max(...[c.min, c.max, c.default].map((n) => (typeof n === "number" ? (/\.(\d+)$/.exec(String(n))?.[1]?.length ?? 0) : 0)));
  return 1 / 10 ** Math.min(places, 6);
}

/** A number held to the setting's bounds, with no more places than it steps by; null for what is no number. */
export function numberIn(c: Control, n: number): number | null {
  if (!Number.isFinite(n)) return null;
  const places = Math.max(0, Math.round(-Math.log10(stepOf(c))));
  return Math.max(c.min ?? -Infinity, Math.min(c.max ?? Infinity, Number(n.toFixed(places))));
}

// ------------------------------------------------------------------------------------------------ options read from data

/** The most options read from a View's data, and the longest of them, as the hub holds a value to. */
export const DATA_MOST = 100;
const VALUE_MOST = 80;

/** The rows an answer holds: a list, or the one list of rows an object keeps (a slot's `items`, a dataset's `rows`). */
export function rowsIn(data: unknown): Array<Record<string, unknown>> {
  const rows = (v: unknown) => (Array.isArray(v) ? v.filter((x): x is Record<string, unknown> => !!x && typeof x === "object" && !Array.isArray(x)) : null);
  const list = rows(data);
  if (list) return list;
  if (!data || typeof data !== "object") return [];
  const o = data as Record<string, unknown>;
  for (const key of ["items", "rows"]) if (Array.isArray(o[key])) return rows(o[key])!;
  return Object.values(o).map(rows).find((r) => r && r.length > 0) ?? [];
}

/** The distinct values of `field` in `rows`, in the order they come: short text alone, at most `DATA_MOST`. */
export function valuesIn(rows: ReadonlyArray<Record<string, unknown>>, field: string): string[] {
  const out = new Set<string>();
  const add = (v: unknown) => {
    if (typeof v !== "string" && typeof v !== "number") return;
    const text = String(v);
    if (text.trim() && Array.from(text).length <= VALUE_MOST && plainLabel(text)) out.add(text);
  };
  for (const row of rows) {
    const v = Object.hasOwn(row, field) ? row[field] : undefined;
    if (Array.isArray(v)) v.forEach(add);
    else add(v);
    if (out.size >= DATA_MOST) break;
  }
  return [...out].slice(0, DATA_MOST);
}

/** What a setting may be chosen from: on its way, not to be read now, or its values (none: an empty list). */
export type Choices = { state: "loading" } | { state: "unavailable" } | { state: "ready"; values: readonly string[] };

/** The options a setting shows: those there are, then what was chosen that is there no more, so it can still be let go. */
export function shownOptions(c: Control, choices: Choices, value: unknown): string[] {
  const there = c.options ? c.options.map(([v]) => v) : choices.state === "ready" ? [...choices.values] : [];
  const kept = Array.isArray(value) ? (value as string[]) : typeof value === "string" && value !== "" && c.type === "choice" ? [value] : [];
  const gone = kept.filter((v) => !there.includes(v));
  if (!c.order) return [...there, ...gone];
  // The member's own order: what is chosen first, as they have it.
  return [...kept, ...there.filter((v) => !kept.includes(v))];
}

// ------------------------------------------------------------------------------------------------ the queue

/** One setting as it was changed here: null put back to its default. */
interface Put {
  c: Control;
  value: unknown;
}
/** Every id a setting is kept under: its own, then those it had before, which go with any change of it. */
const idsOf = (c: Control): string[] => [c.id, ...(c.was ?? [])];

/** What was changed here and not heard back: every setting let go of first (`clear`), then these, by their ids. */
interface Patch {
  clear: boolean;
  set: ReadonlyMap<string, Put>;
}

/** A change as it is sent: `set` by their ids (null puts one back), `clear` every one first; `expected_rev`: what it was read at. */
export interface SettingsChange {
  set?: Record<string, unknown>;
  clear?: boolean;
  expected_rev: number;
}

/** What came of a change. `why` in the app's words, empty where it could not be sent; `conflict`: refused because another's was taken first. */
export type Sent = { ok: true } | { ok: false; why: string; conflict?: boolean };

const over = (first: Patch | null, then: Patch): Patch => (!first || then.clear ? then : { clear: first.clear, set: new Map([...first.set, ...then.set]) });

export interface SettingsDeps {
  /** What the View's row keeps now. */
  row: () => ViewCustom;
  send: (change: SettingsChange) => Promise<Sent>;
  /** Told of a change that did not go through, once what it drew is put back (`why`: as `Sent` has it). */
  refused: (why: string) => void;
  wait?: (ms: number) => Promise<void>;
}

/** One View's settings: as its row keeps them with what was changed here over it, and the ways to change them. */
export interface Settings {
  /** What is kept, the changes still on their way drawn over it. Read as it draws. */
  values(row: ViewCustom): Kept;
  /** One setting: a value it takes, or its default, which is let go of (so a later version's own default holds). */
  set(c: Control, value: unknown): void;
  /** Every setting back to its default; answers what puts them back as they were, until something else is changed here. */
  reset(controls: readonly Control[]): () => void;
  /** Whether a change is on its way or waits. */
  busy(): boolean;
}

/** How long a row is waited for: to say a change taken, or the one that was taken before it. */
const HEARD_MS = 4000;
const LOOK_MS = 40;
/** How many times a change goes again over one taken before it. */
const AGAIN_MOST = 3;

const same = (a: unknown, b: unknown): boolean => JSON.stringify(a) === JSON.stringify(b);
const at = (kept: Kept, id: string): unknown => (Object.hasOwn(kept.values, id) ? kept.values[id] : undefined);
/** The revision an id was last chosen or put back at; 0 for one the row says none of. */
const revAt = (kept: Kept, id: string): number => (kept.revs && Object.hasOwn(kept.revs, id) ? kept.revs[id]! : 0);
/** Whether a setting is, as it is read, what a change asks of it. */
const holds = (kept: Kept, { c, value }: Put): boolean => sameValue(c, valueOf(c, chosen([c], kept)), value ?? c.default);
/** Whether another's change was of this setting: a value of it is another, or was chosen or put back since. A revision let go of is neither. */
const touched = (before: Kept, now: Kept, c: Control): boolean => idsOf(c).some((id) => !same(at(before, id), at(now, id)) || revAt(now, id) > revAt(before, id));

export function makeSettings(d: SettingsDeps): Settings {
  const wait = d.wait ?? ((ms: number) => new Promise<void>((r) => setTimeout(r, ms)));
  const until = async (so: () => boolean): Promise<boolean> => {
    for (let ms = 0; ms < HEARD_MS; ms += LOOK_MS) {
      if (so()) return true;
      await wait(LOOK_MS);
    }
    return so();
  };
  const [out, setOut] = createSignal<Patch | null>(null, { ownedWrite: true });
  const [next, setNext] = createSignal<Patch | null>(null, { ownedWrite: true });
  // The two as they are now, whatever a signal has settled: the queue reads these, and what draws reads those.
  let sent: Patch | null = null;
  let queued: Patch | null = null;
  const put = (o: Patch | null, n: Patch | null) => {
    sent = o;
    queued = n;
    setOut(o);
    setNext(n);
  };

  const drawn = (kept: Kept, patches: ReadonlyArray<Patch | null>): Kept => {
    let values = new Map(Object.entries(kept.values));
    let revs = new Map(Object.entries(kept.revs ?? {}));
    for (const p of patches) {
      if (!p) continue;
      if (p.clear) [values, revs] = [new Map(), new Map()];
      for (const [id, { c, value }] of p.set) {
        // The newest there is: nothing kept under any of its ids is left to hold over it.
        for (const name of idsOf(c)) (values.delete(name), revs.delete(name));
        if (value !== null) values.set(id, value);
      }
    }
    return { values: Object.fromEntries(values), ...(revs.size ? { revs: Object.fromEntries(revs) } : {}) };
  };

  /**
   * The row says it: past the revision it was made from, or it was no change there, by the hub's own rule (`customize`,
   * record/src/reduce/sidebar_page.rs): what is kept is what was sent, and nothing it lets go of was chosen or put back
   * since. One picked again as it is kept, under an earlier name's later reset, is a change, and waited for.
   */
  const heard = (base: number, p: Patch): boolean => {
    const row = d.row();
    if (row.rev > base) return true;
    if (p.clear && !Object.keys(row.values).every((id) => p.set.has(id))) return false;
    const puts = [...p.set.values()];
    const gone = p.clear ? Object.keys(row.revs ?? {}).filter((id) => (p.set.get(id)?.value ?? null) === null) : puts.flatMap(({ c, value }) => (value === null ? idsOf(c) : (c.was ?? [])));
    const outdone = Math.max(0, ...gone.map((id) => revAt(row, id)));
    return puts.every(({ c, value }) => same(at(row, c.id), value ?? undefined) && (c.was ?? []).every((id) => !Object.hasOwn(row.values, id)) && (value === null || outdone <= revAt(row, c.id)));
  };

  /**
   * What of a change goes again over one taken before it: each setting that one left as it was. One changed again here since
   * is let be, and one that is already as it was asked to be is done, whoever did it. `lost`: any of it is the other's now.
   */
  const again = (p: Patch, before: Kept, now: Kept, later: Patch | null): { left: Patch | null; lost: boolean } => {
    if (later?.clear) return { left: null, lost: false };
    // A Reset is done where the other's left nothing kept but what this change sets itself.
    const mine = new Set([...p.set.values()].flatMap(({ c }) => idsOf(c)));
    let lost = p.clear && !Object.keys(now.values).every((id) => mine.has(id));
    const set = new Map<string, Put>();
    for (const [id, put] of p.set) {
      if (later?.set.has(id) || holds(now, put)) continue;
      if (touched(before, now, put.c)) lost = true;
      else set.set(id, put);
    }
    return { left: set.size ? { clear: false, set } : null, lost };
  };

  const go = async (first: Patch): Promise<void> => {
    let p: Patch | null = first;
    for (let tries = 0; p; tries++) {
      const now: Patch = p;
      const base = d.row();
      const set = Object.fromEntries([...now.set].map(([id, { value }]) => [id, value]));
      const change = { ...(now.set.size ? { set } : {}), ...(now.clear ? { clear: true } : {}), expected_rev: base.rev };
      const done = await d.send(change).catch((): Sent => ({ ok: false, why: "" }));
      if (done.ok) return void (await until(() => heard(base.rev, now)));
      const told = done.conflict === true && tries < AGAIN_MOST && (await until(() => d.row().rev > base.rev));
      const later = queued as Patch | null;
      const { left, lost } = told ? again(now, base, d.row(), later) : { left: null, lost: !later?.clear && (now.clear || [...now.set.keys()].some((id) => !later?.set.has(id))) };
      put(left, later);
      // Said only of what is put back: a setting changed again since is on its way still.
      if (lost) d.refused(done.why);
      p = left;
    }
  };

  let running = false;
  const pump = async () => {
    if (running) return;
    running = true;
    try {
      while (queued) {
        const p = queued;
        put(p, null);
        try {
          await go(p);
        } finally {
          put(null, queued);
        }
      }
    } finally {
      running = false;
    }
  };
  /** How many changes were made here: what Undo is for is the last one alone. */
  let made = 0;
  const change = (p: Patch) => {
    made++;
    put(sent, over(queued, p));
    void pump();
  };
  const putOf = (c: Control, value: unknown): [string, Put] => [c.id, { c, value: value === null || sameValue(c, value, c.default) ? null : value }];

  return {
    values: (row) => drawn(row, [out(), next()]),
    set(c, value) {
      if (value !== null && !takes(c, value)) return;
      change({ clear: false, set: new Map([putOf(c, value)]) });
    },
    reset(controls) {
      const kept = drawn(d.row(), [sent, queued]);
      const was = chosen(controls, kept);
      // What is kept for a setting this version has not is an earlier one's, and stays: then these alone are put back.
      const named = new Set(controls.flatMap(idsOf));
      const names = Object.keys(kept.values);
      if (names.every((id) => named.has(id))) change({ clear: true, set: new Map() });
      else change({ clear: false, set: new Map(controls.filter((c) => idsOf(c).some((id) => names.includes(id))).map((c) => putOf(c, null))) });
      const mine = made;
      const back = controls.filter((c) => Object.hasOwn(was, c.id)).map((c) => putOf(c, was[c.id]));
      return () => {
        if (made === mine && back.length) change({ clear: false, set: new Map(back) });
      };
    },
    busy: () => out() !== null || next() !== null,
  };
}

// ------------------------------------------------------------------------------------------------ the panel's room

/** From this window's width the panel stands beside the View; narrower, and on a phone, it is a sheet over its foot. */
export const SIDE_FROM = 960;
/** The panel's width beside the View until it is dragged, its least, and its most of the room the two share. */
export const PANEL_W = 400;
export const PANEL_LEAST = 360;
export const PANEL_SHARE_MOST = 0.5;
/** A View narrower than this folds its two panes into one: the sidebar goes first. */
export const VIEW_LEAST = 900;
/** The bar's `Customize` says its word from this width of bar. */
export const BAR_WORDS_FROM = 720;

/** The panel's most in a room `host` wide. */
export const panelMost = (host: number): number => Math.max(PANEL_LEAST, Math.floor(host * PANEL_SHARE_MOST));
/** The panel's width in a room `host` wide, for the one the member dragged it to (null: none yet). */
export const panelWidth = (host: number, wanted: number | null): number => Math.max(PANEL_LEAST, Math.min(panelMost(host), Math.round(wanted ?? PANEL_W)));

/**
 * Whether the sidebar folds for the panel: beside it, the View would be under `VIEW_LEAST`. Worked out from the width
 * wanted and the room the two have with the sidebar out, neither of which folding it changes: so a drag folds it once.
 */
export function foldsFor(windowW: number, sidebarTakes: number, wanted: number | null): boolean {
  const host = windowW - sidebarTakes;
  return host - panelWidth(host, wanted) < VIEW_LEAST;
}

/** The width a drag of the panel's edge to `x` makes, in a room from `left`, `host` wide. */
export const widthAt = (x: number, left: number, host: number, rtl: boolean): number => panelWidth(host, rtl ? x - left : left + host - x);

/** A key on the edge: the new width, null for a key it does not take. The arrow moves the edge the way it points. */
export function widthAfter(now: number, key: string, shift: boolean, rtl: boolean): number | null {
  const step = shift ? 48 : 16;
  if (key === "Home") return PANEL_W;
  if (key === "ArrowLeft") return now + (rtl ? -step : step);
  if (key === "ArrowRight") return now + (rtl ? step : -step);
  return null;
}

/** Kept in pixels: a part of the room would be another width as the sidebar folds and the room grows. */
export const WIDTH_KEY = "pill.view.customize.width.v1";
export function savedWidth(store: Pick<Storage, "getItem"> | null): number | null {
  try {
    const n = Number(store?.getItem(WIDTH_KEY) ?? NaN);
    return Number.isFinite(n) && n >= PANEL_LEAST ? Math.round(n) : null;
  } catch {
    return null;
  }
}
export function saveWidth(store: Pick<Storage, "setItem" | "removeItem"> | null, width: number | null): void {
  try {
    if (width === null) store?.removeItem(WIDTH_KEY);
    else store?.setItem(WIDTH_KEY, String(Math.round(width)));
  } catch {
    // Not kept (a private window): it is as wide as it was dragged while this one is open.
  }
}
