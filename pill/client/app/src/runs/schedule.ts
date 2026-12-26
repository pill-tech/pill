// The form's schedule, worked out as it is set: a time as it is typed, the days as presets, when it would run next,
// how often that is in a day, and whether that passes the limit it is given. Pure, so the units test it with no page
// (test/routines-schedule.test.mjs). `target.ts` keeps the draft and what is sent; nothing here is.

import { WEEKDAYS, everyMs, typedTime } from "./target";
import type { Draft } from "./target";
import { moment, parts } from "./standing";

const MIN = 60_000;
const DAY = 24 * 60 * MIN;

// ------------------------------------------------------------------------------------------------- a time, typed

/** Read in `target.ts`, which sends it: what the field shows and what is saved are one reading. */
export { typedTime };

export const hhmm = (minutes: number): string => `${String(Math.floor(minutes / 60)).padStart(2, "0")}:${String(minutes % 60).padStart(2, "0")}`;

/** The draft's times ("09:00, 13:30") as the picker's own fields, one a time, each kept as it was typed. */
export const timeFields = (times: string): string[] => {
  const bits = times.split(",").map((t) => t.trim());
  return bits.length ? bits : [""];
};
export const timesText = (fields: readonly string[]): string => fields.join(", ");

/** The draft's times in minutes, read as loosely as they are typed: what is not a time yet is passed over. */
const looseTimes = (times: string): number[] => [...new Set(timeFields(times).map(typedTime).filter((t): t is number => t !== null))].sort((a, b) => a - b);

/**
 * The time to offer next to those there are: an hour after the last, round the clock; with every hour taken, the first
 * free minute after it. Null once every minute of the day is there.
 */
export function nextTime(fields: readonly string[]): string | null {
  const all = new Set(fields.map(typedTime).filter((t): t is number => t !== null));
  if (!all.size) return "09:00";
  const day = 24 * 60;
  const last = Math.max(...all);
  for (const step of [60, 1])
    for (let by = step; by < day; by += step) {
      const t = (last + by) % day;
      if (!all.has(t)) return hhmm(t);
    }
  return null;
}

// ------------------------------------------------------------------------------------------------- the days

export type DaysPreset = "every" | "weekdays" | "weekends" | "custom";

/** The preset a set of days is; none picked is every day, as the wire reads it. */
export function presetOf(days: readonly string[]): DaysPreset {
  const picked = WEEKDAYS.filter((d) => days.includes(d)).join();
  if (!picked || picked === WEEKDAYS.join()) return "every";
  if (picked === "mon,tue,wed,thu,fri") return "weekdays";
  if (picked === "sat,sun") return "weekends";
  return "custom";
}

export const PRESET_DAYS: Readonly<Record<Exclude<DaysPreset, "custom">, string[]>> = { every: [], weekdays: ["mon", "tue", "wed", "thu", "fri"], weekends: ["sat", "sun"] };

/** The days it runs, every one named: none picked is all seven. */
export const daysOn = (days: readonly string[]): string[] => (days.length ? WEEKDAYS.filter((d) => days.includes(d)) : [...WEEKDAYS]);

/** A day pressed: off if it was on, on if it was off; never the last one off. All seven are kept as none, as the wire has it. */
export function pressDay(days: readonly string[], day: string): string[] {
  const on = daysOn(days);
  const next = on.includes(day) ? on.filter((d) => d !== day) : WEEKDAYS.filter((d) => on.includes(d) || d === day);
  if (!next.length) return [...days];
  return next.length === 7 ? [] : [...next];
}

// ------------------------------------------------------------------------------------------------- an interval

/** The intervals offered at a press: what the field is set to, and how the choice reads. */
export const INTERVALS: ReadonlyArray<readonly [text: string, name: string]> = [["15 minutes", "15 min"], ["30 minutes", "30 min"], ["1 hour", "1 h"], ["6 hours", "6 h"], ["1 day", "24 h"]];

/** The interval in force, by its `INTERVALS` text, or "" for one that is typed. */
export const intervalOf = (every: string): string => INTERVALS.find(([t]) => everyMs(t) === everyMs(every))?.[0] ?? "";

// ------------------------------------------------------------------------------------------------- what comes of it

/**
 * The moment a day's clock reads `minutes` in a zone, as the hub finds it (`next_at`, record/src/zone.rs): the first of
 * the two where the clocks go back, and null where they skip it: nothing runs at that time that day.
 */
function atClock(y: number, m: number, d: number, minutes: number, zone?: string): number | null {
  const wall = Date.UTC(y, m, d) + minutes * MIN;
  const reads = (ms: number): number => {
    const p = parts(ms, zone);
    return Date.UTC(p.y, p.m, p.d) + p.minutes * MIN;
  };
  // How far off the zone is a day before and a day after: a change of hour that day lies between the two.
  const at = [wall - DAY, wall + DAY].map((ms) => wall - (reads(ms) - ms)).filter((ms) => reads(ms) === wall);
  return at.length ? Math.min(...at) : null;
}

/** The next `n` times a draft would run, soonest first; none for one an event, a watcher or a person sets off. */
export function nextRuns(d: Draft, now = Date.now(), zone?: string, n = 3): number[] {
  if (d.starts !== "schedule") return [];
  if (d.runs === "every") {
    const ms = everyMs(d.every);
    return ms === null || ms < MIN ? [] : Array.from({ length: n }, (_, i) => now + ms * (i + 1));
  }
  if (d.runs !== "at") return [];
  const times = looseTimes(d.times);
  const on = new Set(daysOn(d.days));
  const from = parts(now, zone);
  const out: number[] = [];
  // A week for each, and one more: a weekly time may have gone by today, or be skipped once by a change of hour.
  for (let i = 0; i <= 7 * (n + 1) && out.length < n; i++) {
    const day = new Date(Date.UTC(from.y, from.m, from.d + i));
    if (!on.has(["sun", "mon", "tue", "wed", "thu", "fri", "sat"][day.getUTCDay()]!)) continue;
    for (const t of times) {
      const at = atClock(day.getUTCFullYear(), day.getUTCMonth(), day.getUTCDate(), t, zone);
      if (at !== null && at > now && out.length < n) out.push(at);
    }
  }
  return out;
}

/**
 * A draft's next runs as they are said. Set times are read and said in `zone`, which the form names beside them: none
 * until it is known, never a guess on this device's clock. An interval goes by no clock: it is said on this device's, as
 * a routine's next run is everywhere else.
 */
export function nextSaid(d: Draft, zone: string, now = Date.now()): string[] {
  if (d.runs !== "at") return nextRuns(d, now).map((at) => moment(at, now));
  return zone ? nextRuns(d, now, zone).map((at) => moment(at, now, zone)) : [];
}

/** How many times a day a draft would run, on a day it runs; null where that is not known before it happens, and for an interval longer than a day. */
export function runsADay(d: Draft): number | null {
  if (d.starts !== "schedule") return null;
  if (d.runs === "at") return looseTimes(d.times).length || null;
  if (d.runs !== "every") return null;
  const ms = everyMs(d.every);
  return ms === null || ms < MIN || ms > DAY ? null : Math.floor(DAY / ms);
}

/**
 * A schedule its own daily limit cuts short, or null: every run it wakes for counts, so 96 a day against a limit of 24
 * leaves three of four undone. With a check it is not known: a run the check skips does not count.
 */
export function overLimit(d: Draft): { runs: number; limit: number } | null {
  const runs = runsADay(d);
  const limit = /^\d+$/.test(d.perDay.trim()) ? Number(d.perDay.trim()) : null;
  return runs !== null && limit !== null && limit > 0 && !d.check && runs > limit ? { runs, limit } : null;
}
