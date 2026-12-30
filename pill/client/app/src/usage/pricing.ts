// What the Usage settings price: the models the hub found no price for
// (`unpricedModels` of the usage read), and every model's price as the
// `usage_settings` reply gives it (bundled, or the member's own), edited as a
// draft and written back as one `{op: "price"}` change in the hub's snake_case
// shape (R4A): base rates, context-length tiers and peak windows.

import type { ContextTier, ContextTierView, ModelRates, PeakWindow, PeakWindowView, PriceRulesView, PriceView, UsageChange, UsageSettings, WeekDay } from "@pill/sync";
import { plainWords } from "../shell/refusals";
import "../i18n/catalogs/en/usage";
import { t } from "../i18n/t";
import { localeNow } from "../i18n/current";

/** One model of `modelPricing`, as the usage read gives it (camelCase). */
export interface ModelPricing {
  model: number;
  name: string;
  priceDetected: boolean;
  priceSource: "own" | "bundled" | null;
  estimatedAs: string | null;
}

/** One plan of the hub's built-in catalog (`planCatalog`). */
export interface CatalogPlan {
  id: string;
  name: string;
  harness: string;
  harnesses: string[];
  provider: string;
  usdMonth: number;
  kind: string;
}

/** The pricing parts of the usage read. */
export interface PricingRead {
  unpricedModels?: string[];
  modelPricing?: ModelPricing[];
}

/**
 * A model to ask a price for, keyed by its name: the one thing every read gives it. The usage read's own id would change
 * the key as that read lands or fails, and remake the row with what is typed in its open editor.
 */
export interface Unpriced {
  key: string;
  name: string;
}

/**
 * The models with no price detected, each once, in the hub's order (by name): none when every used model has a price.
 * `fallback`, the settings reply's own list, stands in until the usage read is in.
 */
export function unpricedOf(read: PricingRead | null | undefined, fallback: string[] = []): Unpriced[] {
  const names = Array.isArray(read?.unpricedModels) ? read.unpricedModels : fallback;
  return [...new Set(names.filter(Boolean))].map((name) => ({ key: name, name }));
}

// ------------------------------------------------------------ bounds (R4A `check_price`)

export const MAX_RATE = 100_000;
export const MAX_TIERS = 7;
export const MAX_WINDOWS = 3;
export const MAX_ABOVE = 100_000_000;
export const MAX_MULTIPLIER = 100;
/** An own price for a model with none counts for all of its usage: from a day before any turn was kept. */
export const SINCE = "2020-01-01";
export const DAYS = (): ReadonlyArray<readonly [WeekDay, string, string]> => [
  ["mon", t("usage.pricing.mo"), t("usage.pricing.monday")],
  ["tue", t("usage.pricing.tu"), t("usage.pricing.tuesday")],
  ["wed", t("usage.pricing.we"), t("usage.pricing.wednesday")],
  ["thu", t("usage.pricing.th"), t("usage.pricing.thursday")],
  ["fri", t("usage.pricing.fr"), t("usage.pricing.friday")],
  ["sat", t("usage.pricing.sa"), t("usage.pricing.saturday")],
  ["sun", t("usage.pricing.su"), t("usage.pricing.sunday")],
];

// ------------------------------------------------------------ the list

/** A price row of the settings reply, whichever shape an older hub sent (`[in, out, read]` or the five rates). */
export interface PriceRow {
  id: string;
  name: string;
  provider: string;
  rates: [number, number, number | null, number | null, number | null] | null;
  rules: PriceRulesView;
  /** The member's own price in force today, standard tier. */
  own: PriceView | null;
  /** Every own standard price of the model, earliest first: the one in force, older ones and any not started yet. */
  owns: PriceView[];
}

const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);
const NO_RULES: PriceRulesView = { contextTiers: [], peakWindows: [] };

/** Today as the prices write a day. */
export const todayOf = () => new Date().toISOString().slice(0, 10);

/** A model's own standard prices, earliest first. */
export function ownPrices(prices: PriceView[] | undefined, model: string): PriceView[] {
  return (prices ?? []).filter((p) => p.model === model && (p.tier ?? 0) === 0).sort((a, b) => a.from.localeCompare(b.from));
}

/** Whether a model has an own price that starts after today. */
export const scheduled = (r: Pick<PriceRow, "owns">, today = todayOf()) => r.owns.some((p) => p.from > today);

/** The member's own standard price for a model: the latest `from` on or before today. */
export function ownPrice(prices: PriceView[] | undefined, model: string, today = new Date().toISOString().slice(0, 10)): PriceView | null {
  const mine = (prices ?? []).filter((p) => p.model === model && (p.tier ?? 0) === 0);
  if (!mine.length) return null;
  const due = mine.filter((p) => p.from <= today);
  const pick = (list: PriceView[]) => list.reduce((a, b) => (b.from > a.from ? b : a));
  return pick(due.length ? due : mine);
}

/** Every model the reply prices, its own prices first among equals, then the own prices of models the list lacks. */
export function priceRows(s: Pick<UsageSettings, "models" | "prices"> | null | undefined): PriceRow[] {
  if (!s) return [];
  const rows: PriceRow[] = [];
  const seen = new Set<string>();
  for (const m of (s.models ?? []) as unknown[]) {
    if (!Array.isArray(m)) continue;
    const id = String(m[0] ?? "");
    if (!id || seen.has(id)) continue;
    seen.add(id);
    const r = Array.isArray(m[3]) ? (m[3] as unknown[]) : null;
    const rules = (m[4] && typeof m[4] === "object" ? (m[4] as Partial<PriceRulesView>) : null) ?? NO_RULES;
    rows.push({
      id,
      name: String(m[1] ?? "") || id,
      provider: String(m[2] ?? ""),
      rates: r && num(r[0]) !== null && num(r[1]) !== null ? [num(r[0])!, num(r[1])!, num(r[2]), num(r[3]), num(r[4])] : null,
      rules: { contextTiers: Array.isArray(rules.contextTiers) ? rules.contextTiers : [], peakWindows: Array.isArray(rules.peakWindows) ? rules.peakWindows : [] },
      own: ownPrice(s.prices, id),
      owns: ownPrices(s.prices, id),
    });
  }
  for (const p of s.prices ?? []) {
    if ((p.tier ?? 0) !== 0 || seen.has(p.model)) continue;
    seen.add(p.model);
    const own = ownPrice(s.prices, p.model);
    if (!own) continue;
    rows.push({
      id: p.model,
      name: p.model,
      provider: "",
      rates: [own.usdIn, own.usdOut, own.usdCacheRead, own.usdWriteShort, own.usdWriteLong],
      rules: { contextTiers: own.contextTiers ?? [], peakWindows: own.peakWindows ?? [] },
      own,
      owns: ownPrices(s.prices, p.model),
    });
  }
  return rows.sort((a, b) => Number(!!b.own) - Number(!!a.own) || a.name.localeCompare(b.name));
}

/** Rows whose name, id or provider holds every word of `q`. */
export function searchRows(rows: PriceRow[], q: string): PriceRow[] {
  const words = q.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return rows;
  return rows.filter((r) => {
    const hay = `${r.name} ${r.id} ${r.provider}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

// ------------------------------------------------------------ the open row

/**
 * Whether Solid's `<For>` (2.0.6, `reconcileArrays`) takes the row `k` out and puts it back in turning the rows `a` into `b`
 * where a browser has no `moveBefore`: its own steps, on keys. Not only rows that change order are taken out: one that
 * stays is swapped for a row arriving above it when the run it is in is shorter than the arrivals. `usage.test.mjs` holds
 * this against the one in `node_modules`.
 */
function takesOut(a: readonly string[], b: readonly string[], k: string): boolean {
  let [i, j, aEnd, bEnd] = [0, 0, a.length, b.length];
  const at = new Map(b.map((x, n) => [x, n]));
  const live = new Set(a);
  let stamped = false;
  while (i < aEnd || j < bEnd) {
    if (a[i] === b[j]) {
      i++, j++;
      continue;
    }
    while (aEnd > i && bEnd > j && a[aEnd - 1] === b[bEnd - 1]) aEnd--, bEnd--;
    if (aEnd === i) return b.slice(j, bEnd).includes(k);
    const row = a[i]!;
    const next = b[j]!;
    const last = a[aEnd - 1]!;
    if (!live.has(row)) i++;
    else if (j < bEnd && next === last && (row === b[bEnd - 1] || (!stamped && row === b[j + 1] && a[i + 1] === b[j + 2]))) {
      do {
        if (a[--aEnd] === k) return true;
        j++;
      } while (i < aEnd - 1 && j < bEnd && row === b[bEnd - 1] && b[j] === a[aEnd - 1]);
    } else if (j < bEnd && row === b[bEnd - 1] && a[i + 1] !== b[bEnd - 2] && live.has(next) && live.has(last)) {
      if (row === k) return true;
      i++, bEnd--;
    } else {
      stamped = true;
      const to = at.get(row) ?? -1;
      if (to < 0) live.delete(row), i++;
      else if (to <= j || to >= bEnd) i++;
      else {
        let run = 1;
        while (i + run < aEnd && i + run < bEnd && a[i + run] === b[to + run]) run++;
        // A run longer than what arrives before it stays, and they go in above it; else the first of them takes its place.
        const stay = run > to - j;
        const put = b.slice(j, stay ? to : j + 1);
        if (put.includes(k) || (!stay && row === k)) return true;
        for (const x of put) live.add(x);
        j += put.length;
        if (!stay) live.delete(row), i++;
      }
    }
  }
  return false;
}

/** The places in `at` (old places, -1: new) of a longest run of rows still in their old order. */
function inOrder(at: readonly number[]): number[] {
  const best: number[] = [];
  const from: number[] = [];
  let end = -1;
  at.forEach((was, i) => {
    best[i] = was < 0 ? 0 : 1;
    from[i] = -1;
    if (was < 0) return;
    for (let j = 0; j < i; j++) if (at[j]! >= 0 && at[j]! < was && best[j]! + 1 > best[i]!) (best[i] = best[j]! + 1), (from[i] = j);
    if (end < 0 || best[i]! > best[end]!) end = i;
  });
  const run: number[] = [];
  for (let i = end; i >= 0; i = from[i]!) run.unshift(i);
  return run;
}

/**
 * `list` with the open `row` kept where it was in `last`, the rows shown before (at the end if it was not in them). A
 * browser without `moveBefore` (WebKit) moves a row by taking it out and putting it back, and the focus in it is lost; so
 * the row goes after the nearest row that was before it and has not itself moved. Where Solid would take it out even there
 * (`takesOut`), it goes to the nearest place it would not. Many rows moved at once can leave no such place: then the rows
 * before it stay as they were, less those gone, and the others follow it, which never takes it out.
 */
export function keptAt<T>(list: readonly T[], row: T, last: readonly T[], key: (x: T) => string): T[] {
  const k = key(row);
  const rest = list.filter((x) => key(x) !== k);
  const old = last.map(key);
  const was = old.indexOf(k);
  if (was < 0) return [...rest, row];
  const keys = rest.map(key);
  const place = new Map(old.map((x, i) => [x, i]));
  const at = keys.map((x) => place.get(x) ?? -1);
  const near = inOrder(at).reduce((to, i) => (at[i]! < was ? i + 1 : to), 0);
  const stays = (i: number) => i >= 0 && i <= keys.length && !takesOut(old, [...keys.slice(0, i), k, ...keys.slice(i)], k);
  for (let d = 0; d <= keys.length; d++) {
    const i = [near - d, near + d].find(stays);
    if (i !== undefined) return [...rest.slice(0, i), row, ...rest.slice(i)];
  }
  const before = rest.filter((_, i) => at[i]! >= 0 && at[i]! < was).sort((x, y) => place.get(key(x))! - place.get(key(y))!);
  return [...before, row, ...rest.filter((x) => !before.includes(x))];
}

// ------------------------------------------------------------ words

const usd = new Intl.NumberFormat("en-US", { maximumFractionDigits: 4 });
export const rateWords = (v: number) => `$${usd.format(v)}`;

/** `200K`, `1M`, `1.5M`: a token count as a threshold is written. */
export function tokensWords(n: number): string {
  if (n >= 1e6 && n % 1e5 === 0) return `${n / 1e6}M`;
  if (n >= 1e3 && n % 100 === 0) return `${n / 1e3}K`;
  return String(n);
}

/**
 * The decimal separator of a locale (the device's when left out), as `Intl` writes 1.5: `.` in en, `,` in de or fr,
 * `٫` in ar. Anything odd falls back to `.`.
 */
export function localeDecimal(locale?: string): string {
  try {
    const sep = new Intl.NumberFormat(locale).formatToParts(1.5).find((p) => p.type === "decimal")?.value ?? ".";
    return sep.length === 1 && !/[\d\s+-]/.test(sep) ? sep : ".";
  } catch {
    return ".";
  }
}
let device: string | undefined;
/** The device's decimal separator, read once. */
export const deviceDecimal = () => (device ??= localeDecimal());

/** Arabic-Indic and Extended Arabic-Indic digits as ASCII (NFKC leaves them as they are). */
const asciiDigits = (t: string) => t.replace(/[\u0660-\u0669\u06f0-\u06f9]/g, (c) => String((c.charCodeAt(0) & 0xf) % 10));

/**
 * A rate or multiplier as typed: `""` is not given (null); plain decimals (`0.05`, `.5`, `2.`, `-1`) are their number;
 * anything else (`.`, `1.2.3`, `1e5`, `abc`) is NaN, so the checks refuse it rather than drop it as not given. Full-width
 * and Arabic-Indic digits count as digits. `.` is a decimal point anywhere; the locale's own separator (`decimal`, the
 * device's by default) is one too, so `0,05` is 0.05 where `,` is the decimal separator, and refused where it groups
 * thousands (`1,000` in en). Too many digits for a number is Infinity: out of range, not "not a number".
 */
export function parseDecimal(raw: string, decimal: string = deviceDecimal()): number | null {
  let t = asciiDigits(raw.normalize("NFKC")).trim();
  if (t === "") return null;
  if (decimal !== "." && t.includes(decimal)) {
    if (t.includes(".")) return Number.NaN;
    t = t.replace(decimal, ".");
  }
  if (!/^-?(?:\d+(?:\.\d*)?|\.\d+)$/.test(t)) return Number.NaN;
  return Number(t);
}

/** A rate as an input shows it: empty for none (or NaN), and never in exponent form (`1e-7` is `0.0000001`). */
export function decimalText(v: number | null): string {
  if (v === null || !Number.isFinite(v)) return "";
  const s = String(v);
  const m = /^(-?)(\d)(?:\.(\d+))?e([+-]\d+)$/.exec(s);
  if (!m) return s;
  const [, sign, lead, frac = "", e] = m;
  const exp = Number(e);
  const digits = lead! + frac;
  if (exp < 0) return `${sign}0.${"0".repeat(-exp - 1)}${digits}`;
  return exp >= frac.length ? `${sign}${digits}${"0".repeat(exp - frac.length)}` : `${sign}${digits.slice(0, exp + 1)}.${digits.slice(exp + 1)}`;
}

/** Whether two typed values are the same: both not given, both not a number, or equal. */
export const sameDecimal = (a: number | null, b: number | null) => a === b || (a !== null && b !== null && Number.isNaN(a) && Number.isNaN(b));

/** A threshold typed as `200K`, `1.5M`, `200,000` or `200000`: whole tokens, or null. */
export function parseTokens(text: string): number | null {
  const t = text.trim().replace(/[,_\s]/g, "").toLowerCase();
  const m = /^(\d+(?:\.\d+)?)([km]?)$/.exec(t);
  if (!m) return null;
  const n = Number(m[1]) * (m[2] === "k" ? 1e3 : m[2] === "m" ? 1e6 : 1);
  return Number.isFinite(n) && Number.isInteger(Math.round(n)) ? Math.round(n) : null;
}

/** `09:30` of 570; the end of the day (1440) is `00:00`. */
export function timeOf(minute: number): string {
  const m = ((Math.round(minute) % 1440) + 1440) % 1440;
  return `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
}

/** Minutes past midnight of `HH:MM`; an end of `00:00` is the end of the day. */
export function minuteOf(time: string, end = false): number | null {
  const m = /^(\d{1,2}):(\d{2})$/.exec(time.trim());
  if (!m) return null;
  const v = Number(m[1]) * 60 + Number(m[2]);
  if (Number(m[1]) > 23 || Number(m[2]) > 59) return null;
  return end && v === 0 ? 1440 : v;
}

/** The days a window runs on, in words: `Every day`, `Weekdays`, `Weekends`, or `Mon, Wed`. */
export function daysWords(days: WeekDay[] | undefined): string {
  const set = new Set(days ?? []);
  if (!set.size || set.size === 7) return t("usage.pricing.everyDay");
  const key = DAYS().filter(([d]) => set.has(d)).map(([d]) => d).join(",");
  if (key === "mon,tue,wed,thu,fri") return t("usage.pricing.weekdays");
  if (key === "sat,sun") return t("usage.pricing.weekends");
  return DAYS().filter(([d]) => set.has(d)).map(([d, , long]) => (localeNow() === "en" ? d[0]!.toUpperCase() + d.slice(1) : long)).join(localeNow() === "en" ? ", " : "、");
}

/** What a price's list row says beside its name: its base rates in and out. */
export function rowSummary(r: PriceRow): string {
  if (!r.rates) return t("usage.pricing.noPrice");
  return t("usage.usageSettings.out", { rateWords: rateWords(r.rates[0]), rateWords2: rateWords(r.rates[1]) });
}

// ------------------------------------------------------------ the draft

/** Rates per 1M tokens as typed: `null` is not given. */
export interface RateSet {
  in: number | null;
  out: number | null;
  read: number | null;
  write5m: number | null;
  write1h: number | null;
}
export interface TierDraft {
  key: string;
  above: string;
  rates: RateSet;
}
export interface WindowDraft {
  key: string;
  label: string;
  days: WeekDay[];
  start: string;
  end: string;
  tz: string;
  mode: "multiplier" | "rates";
  multiplier: number | null;
  rates: RateSet;
}
export interface PriceDraft {
  model: string;
  from: string;
  base: RateSet;
  /** Separate 5-minute and 1-hour cache write rates. */
  split: boolean;
  tiers: TierDraft[];
  windows: WindowDraft[];
  /** The member's own price this edits, if any: dropped when its start moves. */
  own: { from: string } | null;
  /** Every own standard price of the model, by the day it starts: what "Reset to default" drops. */
  owns: string[];
}

let keys = 0;
const key = (p: string) => `${p}${++keys}`;
const EMPTY: RateSet = { in: null, out: null, read: null, write5m: null, write1h: null };

const tierRates = (t: ContextTierView): RateSet => ({ in: num(t.usdIn), out: num(t.usdOut), read: num(t.usdCacheRead), write5m: num(t.usdWriteShort), write1h: num(t.usdWriteLong) });
const windowRates = (w: PeakWindowView): RateSet => ({ in: num(w.usdIn), out: num(w.usdOut), read: num(w.usdCacheRead), write5m: num(w.usdWriteShort), write1h: num(w.usdWriteLong) });
/** Apart when only one lifetime has a rate, or the two differ: one rate for both would lose or change one. */
export const splitOf = (r: RateSet) => (r.write5m !== null) !== (r.write1h !== null) || (r.write5m !== null && r.write1h !== null && r.write5m !== r.write1h);

export function newTier(above = ""): TierDraft {
  return { key: key("t"), above, rates: { ...EMPTY } };
}
export function newWindow(tz = "UTC"): WindowDraft {
  return { key: key("w"), label: "", days: ["mon", "tue", "wed", "thu", "fri"], start: "09:00", end: "17:00", tz, mode: "multiplier", multiplier: 1.5, rates: { ...EMPTY } };
}

/**
 * The draft a model's editor opens on: its own price where it has one, else its bundled rates and rules, else blank.
 * `at`: one of its own prices by the day it starts, or `"new"` for another from today on (the rates in force now).
 */
export function draftOf(model: string, row: PriceRow | null | undefined, at?: string | null): PriceDraft {
  const owns = row?.owns ?? [];
  const picked = at && at !== "new" ? (owns.find((p) => p.from === at) ?? null) : null;
  const own = at === "new" ? null : (picked ?? row?.own ?? null);
  const like = at === "new" ? (row?.own ?? null) : own;
  const r = row?.rates ?? null;
  const base: RateSet = like
    ? { in: like.usdIn, out: like.usdOut, read: num(like.usdCacheRead), write5m: num(like.usdWriteShort), write1h: num(like.usdWriteLong) }
    : r
      ? { in: r[0], out: r[1], read: r[2], write5m: r[3], write1h: r[4] }
      : { ...EMPTY };
  const rules = like ? { contextTiers: like.contextTiers ?? [], peakWindows: like.peakWindows ?? [] } : (row?.rules ?? NO_RULES);
  const tiers = rules.contextTiers.map((t) => ({ key: key("t"), above: tokensWords(t.aboveTokens), rates: tierRates(t) }));
  const windows = rules.peakWindows.map(
    (w): WindowDraft => ({
      key: key("w"),
      label: w.label ?? "",
      days: [...(w.days ?? [])],
      start: timeOf(w.startMinute),
      end: timeOf(w.endMinute),
      tz: w.tz || "UTC",
      mode: num(w.multiplier) !== null ? "multiplier" : "rates",
      multiplier: num(w.multiplier),
      rates: windowRates(w),
    }),
  );
  return {
    model: row?.id ?? model,
    from: own?.from ?? (at === "new" ? todayOf() : SINCE),
    base,
    split: splitOf(base) || tiers.some((t) => splitOf(t.rates)) || windows.some((w) => splitOf(w.rates)),
    tiers,
    windows,
    own: own ? { from: own.from } : null,
    owns: owns.map((p) => p.from),
  };
}

/** A value a field can show: null for one it shows empty (NaN, or a number too long to be one). */
const shown = (v: number | null) => (v !== null && Number.isFinite(v) ? v : null);

/**
 * The draft with its cache writes split or joined. Split on, a 1-hour rate that is not a number, or too long to be one
 * (typed while the one "Cache write" field stood for both), is cleared: the new field opens empty, and only the field
 * shown says what's wrong.
 */
export function splitDraft(d: PriceDraft, on: boolean): PriceDraft {
  if (!on) return { ...d, split: false };
  const clean = (r: RateSet): RateSet => ({ ...r, write1h: shown(r.write1h) });
  return {
    ...d,
    split: true,
    base: clean(d.base),
    tiers: d.tiers.map((t) => ({ ...t, rates: clean(t.rates) })),
    windows: d.windows.map((w) => ({ ...w, rates: clean(w.rates) })),
  };
}

/**
 * A window switched between a multiplier and its own rates. The fields it shows are made anew, empty for a value
 * that is not a number, so such a value is cleared rather than kept hidden under an empty field.
 */
export function windowMode(w: WindowDraft, mode: WindowDraft["mode"]): WindowDraft {
  const r = w.rates;
  return { ...w, mode, multiplier: shown(w.multiplier), rates: { in: shown(r.in), out: shown(r.out), read: shown(r.read), write5m: shown(r.write5m), write1h: shown(r.write1h) } };
}

/** Where a draft's problem is: the base rates, a tier or a window (by key), or the effective date. */
export interface DraftProblem {
  at: "base" | "from" | "tiers" | "windows" | string;
  words: string;
}

/** The rates a set sends: the 1-hour cache write only when split (else the 5-minute rate goes for both). */
const sent = (r: RateSet, split: boolean) => [r.in, r.out, r.read, r.write5m, ...(split ? [r.write1h] : [])];
const RATES_WORDS = () => t("usage.pricing.rates0PerMillion", { format: usd.format(MAX_RATE) });
const NUMBER_WORDS = () => t("usage.pricing.writeEachRateNumberLike");
/** What is wrong with a set's rates, in words, or "". Text that is not a number is said apart from a rate out of range. */
function ratesBad(r: RateSet, split: boolean): string {
  const vs = sent(r, split).filter((v): v is number => v !== null);
  if (vs.some((v) => Number.isNaN(v))) return NUMBER_WORDS();
  return vs.some((v) => !Number.isFinite(v) || v < 0 || v > MAX_RATE) ? RATES_WORDS() : "";
}

/**
 * The first problem with a draft, checked as the hub checks it (R4A `check_price`), or null. `taken`: the days the
 * model's own prices start (the draft's `owns` unless the live list is given). A start on another of them would
 * replace that price, so it is refused; the price being edited keeps its own day.
 */
export function checkDraft(d: PriceDraft, taken: readonly string[] = d.owns): DraftProblem | null {
  if (d.base.in === null || d.base.out === null) return { at: "base", words: t("usage.pricing.giveInputOutputRate") };
  const baseBad = ratesBad(d.base, d.split);
  if (baseBad) return { at: "base", words: baseBad };
  if (!/^\d{4}-\d{2}-\d{2}$/.test(d.from) || Number.isNaN(Date.parse(`${d.from}T00:00:00Z`))) return { at: "from", words: t("usage.pricing.pickDayStarts") };
  if (d.from !== d.own?.from && taken.includes(d.from)) return { at: "from", words: t("usage.pricing.anotherPriceStartsDay") };
  if (d.tiers.length > MAX_TIERS) return { at: "tiers", words: t("usage.pricing.upContextTiers", { maxTiers: MAX_TIERS }) };
  const seen = new Set<number>();
  for (const one of d.tiers) {
    const above = parseTokens(one.above);
    if (above === null || above < 1 || above > MAX_ABOVE) return { at: one.key, words: t("usage.pricing.writeThresholdTokensLike200k") };
    if (seen.has(above)) return { at: one.key, words: t("usage.pricing.eachThresholdOnce") };
    seen.add(above);
    if (one.rates.in === null || one.rates.out === null) return { at: one.key, words: t("usage.pricing.giveTierInputOutputRate") };
    const bad = ratesBad(one.rates, d.split);
    if (bad) return { at: one.key, words: bad };
  }
  if (d.windows.length > MAX_WINDOWS) return { at: "windows", words: t("usage.pricing.upPeakWindows", { maxWindows: MAX_WINDOWS }) };
  for (const w of d.windows) {
    const start = minuteOf(w.start);
    const end = minuteOf(w.end, true);
    if (start === null || end === null) return { at: w.key, words: t("usage.pricing.giveStartEndTime") };
    if (start === end) return { at: w.key, words: t("usage.pricing.startEndDifferentTimes") };
    if (w.label.length > 64) return { at: w.key, words: t("usage.pricing.n64CharactersMost") };
    if (w.mode === "multiplier") {
      if (w.multiplier !== null && Number.isNaN(w.multiplier)) return { at: w.key, words: t("usage.pricing.writeMultiplierNumberLike1") };
      if (w.multiplier === null || !Number.isFinite(w.multiplier) || w.multiplier < 0 || w.multiplier > MAX_MULTIPLIER) return { at: w.key, words: t("usage.pricing.pickMultiplier0", { maxMultiplier: MAX_MULTIPLIER }) };
    } else {
      if (sent(w.rates, d.split).every((v) => v === null)) return { at: w.key, words: t("usage.pricing.giveLeastOneRate") };
      const bad = ratesBad(w.rates, d.split);
      if (bad) return { at: w.key, words: bad };
    }
  }
  return null;
}

/** Cache write rates as sent: one rate for both lifetimes unless split. */
function writes(r: RateSet, split: boolean): { usd_write_short?: number; usd_write_long?: number } {
  const short = r.write5m;
  const long = split ? r.write1h : r.write5m;
  return { ...(short !== null ? { usd_write_short: short } : {}), ...(long !== null ? { usd_write_long: long } : {}) };
}

/** The `{op: "price"}` change a checked draft writes, in R4A's snake_case. Empty tiers and windows are left out. */
export function changeOf(d: PriceDraft): Extract<UsageChange, { op: "price" }> {
  const tiers: ContextTier[] = d.tiers
    .map((t) => ({
      above_tokens: parseTokens(t.above) ?? 0,
      usd_in: t.rates.in ?? 0,
      usd_out: t.rates.out ?? 0,
      ...(t.rates.read !== null ? { usd_cache_read: t.rates.read } : {}),
      ...writes(t.rates, d.split),
    }))
    .sort((a, b) => a.above_tokens - b.above_tokens);
  const windows: PeakWindow[] = d.windows.map((w) => {
    const out: PeakWindow = {
      ...(w.label.trim() ? { label: w.label.trim() } : {}),
      days: DAYS().map(([day]) => day).filter((day) => w.days.includes(day)),
      start_minute: minuteOf(w.start) ?? 0,
      end_minute: minuteOf(w.end, true) ?? 1440,
      tz: w.tz || "UTC",
    };
    if (w.mode === "multiplier") out.multiplier = w.multiplier ?? 1;
    else {
      if (w.rates.in !== null) out.usd_in = w.rates.in;
      if (w.rates.out !== null) out.usd_out = w.rates.out;
      if (w.rates.read !== null) out.usd_cache_read = w.rates.read;
      Object.assign(out, writes(w.rates, d.split));
    }
    return out;
  });
  return {
    op: "price",
    model: d.model,
    tier: 0,
    from: d.from,
    usd_in: d.base.in ?? 0,
    usd_out: d.base.out ?? 0,
    ...(d.base.read !== null ? { usd_cache_read: d.base.read } : {}),
    ...writes(d.base, d.split),
    ...(tiers.length ? { context_tiers: tiers } : {}),
    ...(windows.length ? { peak_windows: windows } : {}),
  };
}

type Drop = Extract<UsageChange, { op: "drop_price" }>;

/** Dropping one of a model's own standard prices, by the day it starts. */
export const dropAt = (model: string, from: string): Drop => ({ op: "drop_price", model, tier: 0, from });

/** Dropping the member's own price a draft edits. */
export function dropOf(d: PriceDraft): Drop | null {
  return d.own ? dropAt(d.model, d.own.from) : null;
}

/** "Reset to default": every own standard price of the model dropped, so its bundled price (or none) applies again. */
export function resetOf(d: PriceDraft): Drop[] {
  return [...new Set([...d.owns, ...(d.own ? [d.own.from] : [])])].map((from) => dropAt(d.model, from));
}

/** An own price saved with a new start: the row at its old start, dropped once the new one is kept. */
export function movedOf(d: PriceDraft): Drop | null {
  return d.own && d.own.from !== d.from ? dropAt(d.model, d.own.from) : null;
}

const FIELDS: Array<[RegExp, string]> = [
  [/\busd_write_short\b|\bcache_write\b/g, "cache write (5 min)"],
  [/\busd_write_long\b|\bcache_write_1h\b/g, "cache write (1 hour)"],
  [/\busd_cache_read\b|\bcache_read\b/g, "cache read"],
  [/\busd_in\b/g, "input"],
  [/\busd_out\b/g, "output"],
  [/\babove_tokens\b|\btier_over\b/g, "threshold"],
  [/\bstart_minute\b/g, "start"],
  [/\bend_minute\b/g, "end"],
  [/\bcontext_tiers\b/g, "context tiers"],
  [/\bpeak_windows\b/g, "peak windows"],
];

/** A refused price in the member's words: the hub's sentence with its field names said plainly, else `fallback`. */
export function priceRefusal(reason: unknown, fallback = t("usage.usageSettings.notSaved")): string {
  let raw = typeof reason === "string" ? reason : reason instanceof Error ? reason.message : "";
  if (/a price needs a model/i.test(raw)) return t("usage.pricing.pickDayStarts");
  for (const [re, words] of FIELDS) raw = raw.replace(re, words);
  raw = raw.replace(/`([^`]*)`/g, "$1").replace(/\s*[\u2014\u00b7]\s*/g, ", ");
  return plainWords(raw, fallback);
}

/** Whether a row carries rules beyond its base rates. */
export const hasTiers = (r: PriceRow) => r.rules.contextTiers.length > 0;
export const hasWindows = (r: PriceRow) => r.rules.peakWindows.length > 0;

export type { ModelRates };
