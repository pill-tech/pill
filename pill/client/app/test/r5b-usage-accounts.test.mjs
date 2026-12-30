// R5B-2: Settings, Usage model prices (R4A) and Settings, Harnesses' API
// providers and System (R4B, R4C). The pure parts first, with no page: a
// price draft read from either rates shape and written back in R4A's
// snake_case, its checks, refusals in plain words; a sign-in's way, a
// refused API provider on the field it is about, a model catalog's tags, a
// harness's versions and the naming model's auto choice. Then the screens
// against a real hub: the price editor's tiers and peak windows saved and
// reset, an API provider added by preset and refused on its base URL, its
// model catalog, the harness version dropdown and the naming model's auto
// words. No mid-dots, no em or en dashes, no plan.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const P = await load("usage/pricing");
const A = await load("settings/authModel");

// ------------------------------------------------------------ pricing

const RULES = {
  contextTiers: [{ aboveTokens: 200000, usdIn: 6, usdOut: 22.5, usdCacheRead: 0.6, usdWriteShort: 7.5, usdWriteLong: 12 }],
  peakWindows: [],
};

test("price rows read the five-rate tuple and its rules, an older three-rate tuple, and own prices the list lacks", () => {
  const rows = P.priceRows({
    models: [
      ["claude-sonnet-4-5", "Claude Sonnet 4.5", "anthropic", [3, 15, 0.3, 3.75, 6], RULES],
      ["old-1", "Old One", "acme", [1, 2, 0.1]],
      ["nil-1", "No Price", "acme", null, { contextTiers: [], peakWindows: [] }],
    ],
    prices: [
      { model: "acme-1", tier: 0, from: "2026-01-01", tierOver: null, usdIn: 3, usdOut: 15, usdCacheRead: 0.3, usdWriteShort: 3.75, usdWriteLong: 6, contextTiers: [], peakWindows: [] },
      { model: "old-1", tier: 0, from: "2025-01-01", tierOver: null, usdIn: 1, usdOut: 2, usdCacheRead: null, usdWriteShort: null, usdWriteLong: null, contextTiers: [], peakWindows: [] },
    ],
  });
  const by = Object.fromEntries(rows.map((r) => [r.id, r]));
  assert.deepEqual(by["claude-sonnet-4-5"].rates, [3, 15, 0.3, 3.75, 6]);
  assert.equal(by["claude-sonnet-4-5"].rules.contextTiers.length, 1);
  assert.deepEqual(by["old-1"].rates, [1, 2, 0.1, null, null]);
  assert.deepEqual(by["old-1"].rules, { contextTiers: [], peakWindows: [] });
  assert.equal(by["old-1"].own.from, "2025-01-01");
  assert.equal(by["nil-1"].rates, null);
  assert.equal(by["acme-1"].own.usdIn, 3, "an own price the model list lacks is listed");
  // Own prices first, then by name.
  assert.deepEqual(rows.slice(0, 2).map((r) => r.id).sort(), ["acme-1", "old-1"]);
  assert.equal(P.rowSummary(by["claude-sonnet-4-5"]), "$3 in, $15 out");
  assert.equal(P.rowSummary(by["nil-1"]), "No price");
  assert.deepEqual(P.searchRows(rows, "sonnet anthropic").map((r) => r.id), ["claude-sonnet-4-5"]);
});

test("a draft opens on bundled rates and rules and writes R4A's snake_case price, tiers sorted, empty rules left out", () => {
  const row = P.priceRows({ models: [["claude-sonnet-4-5", "Claude Sonnet 4.5", "anthropic", [3, 15, 0.3, 3.75, 6], RULES]], prices: [] })[0];
  const d = P.draftOf("claude-sonnet-4-5", row);
  assert.equal(d.from, P.SINCE);
  assert.equal(d.split, true, "5-minute and 1-hour writes differ: split");
  assert.equal(d.tiers[0].above, "200K");
  assert.equal(d.own, null);
  d.tiers.push({ ...P.newTier("100K"), rates: { in: 4, out: 18, read: null, write5m: null, write1h: null } });
  const c = P.changeOf(d);
  assert.equal(c.op, "price");
  assert.equal(c.tier, 0);
  assert.equal(c.usd_write_short, 3.75);
  assert.equal(c.usd_write_long, 6);
  assert.deepEqual(c.context_tiers.map((t) => t.above_tokens), [100000, 200000]);
  assert.deepEqual(c.context_tiers[0], { above_tokens: 100000, usd_in: 4, usd_out: 18 });
  assert.equal("peak_windows" in c, false);
  // One cache write rate (not split) goes as both lifetimes.
  const one = P.changeOf({ ...P.draftOf("x", null), base: { in: 1, out: 2, read: 0.1, write5m: 1.25, write1h: 9 }, split: false });
  assert.equal(one.usd_write_short, 1.25);
  assert.equal(one.usd_write_long, 1.25);
  assert.equal("context_tiers" in one, false);
});

test("peak windows: days Monday first, an overnight window, a multiplier or own rates, never both", () => {
  const d = { ...P.draftOf("m", null), base: { in: 1, out: 2, read: null, write5m: null, write1h: null } };
  const w = { ...P.newWindow("Asia/Dubai"), days: ["fri", "mon"], start: "22:00", end: "06:00", label: "Night" };
  const r = { ...P.newWindow("UTC"), days: [], start: "00:00", end: "00:00", mode: "rates", multiplier: 2, rates: { in: 0.5, out: null, read: null, write5m: null, write1h: null } };
  const c = P.changeOf({ ...d, windows: [w, r] });
  assert.deepEqual(c.peak_windows[0], { label: "Night", days: ["mon", "fri"], start_minute: 1320, end_minute: 360, tz: "Asia/Dubai", multiplier: 1.5 });
  assert.deepEqual(c.peak_windows[1], { days: [], start_minute: 0, end_minute: 1440, tz: "UTC", usd_in: 0.5 });
  assert.equal(P.minuteOf("00:00", true), 1440);
  assert.equal(P.timeOf(1440), "00:00");
  assert.equal(P.daysWords(["mon", "tue", "wed", "thu", "fri"]), "Weekdays");
  assert.equal(P.daysWords([]), "Every day");
  assert.equal(P.daysWords(["sat", "sun"]), "Weekends");
  assert.equal(P.daysWords(["wed", "mon"]), "Mon, Wed");
});

test("a draft is checked as the hub checks it: rates, thresholds, at most 7 tiers and 3 windows, start not end, a rate or multiplier", () => {
  const base = { ...P.draftOf("m", null), base: { in: 1, out: 2, read: null, write5m: null, write1h: null } };
  assert.equal(P.checkDraft(base), null);
  assert.match(P.checkDraft({ ...base, base: { ...base.base, out: null } }).words, /input and an output/);
  assert.match(P.checkDraft({ ...base, base: { ...base.base, in: 100001 } }).words, /\$0 to \$100,000/);
  assert.match(P.checkDraft({ ...base, from: "2026-13-40" }).words, /day it starts/);
  // A start moved, or a new price put, onto another own price's day is refused: saving would replace that price.
  const dated = { ...base, own: { from: "2026-01-01" }, owns: ["2026-01-01", "2026-06-01"] };
  assert.equal(P.checkDraft(dated), null, "its own day");
  assert.deepEqual(P.checkDraft({ ...dated, from: "2026-06-01" }), { at: "from", words: "Another price starts that day" });
  assert.equal(P.checkDraft({ ...dated, from: "2026-03-01" }), null, "a free day");
  assert.equal(P.checkDraft({ ...dated, own: null, from: "2026-01-01" }).at, "from", "a new price on a taken day");
  assert.equal(P.checkDraft({ ...dated, from: "2026-06-01" }, ["2026-01-01"]), null, "the live list wins: that price was removed");
  const tier = (above) => ({ ...P.newTier(above), rates: { in: 1, out: 2, read: null, write5m: null, write1h: null } });
  assert.equal(P.checkDraft({ ...base, tiers: Array.from({ length: 8 }, (_, i) => tier(`${i + 1}K`)) }).at, "tiers");
  assert.match(P.checkDraft({ ...base, tiers: [tier("200K"), tier("200,000")] }).words, /Each threshold once/);
  assert.match(P.checkDraft({ ...base, tiers: [tier("lots")] }).words, /like 200K/);
  const win = P.newWindow("UTC");
  assert.equal(P.checkDraft({ ...base, windows: [win, win, win, win] }).at, "windows");
  assert.match(P.checkDraft({ ...base, windows: [{ ...win, start: "09:00", end: "09:00" }] }).words, /different times/);
  assert.match(P.checkDraft({ ...base, windows: [{ ...win, multiplier: 101 }] }).words, /0 to 100/);
  assert.match(P.checkDraft({ ...base, windows: [{ ...win, mode: "rates" }] }).words, /at least one rate/);
  assert.equal(P.parseTokens("1.5M"), 1500000);
  assert.equal(P.parseTokens("200k"), 200000);
  assert.equal(P.tokensWords(1000000), "1M");
});

test("an own price's draft resets to the bundled one with drop_price on its own day", () => {
  const rows = P.priceRows({ models: [], prices: [{ model: "acme-1", tier: 0, from: "2026-02-01", tierOver: null, usdIn: 3, usdOut: 15, usdCacheRead: null, usdWriteShort: null, usdWriteLong: null, contextTiers: [], peakWindows: [{ label: null, days: ["sat"], startMinute: 0, endMinute: 1440, tz: "UTC", multiplier: 0.5, usdIn: null, usdOut: null, usdCacheRead: null, usdWriteShort: null, usdWriteLong: null }] }] });
  const d = P.draftOf("acme-1", rows[0]);
  assert.equal(d.windows[0].mode, "multiplier");
  assert.equal(d.windows[0].end, "00:00");
  assert.deepEqual(P.dropOf(d), { op: "drop_price", model: "acme-1", tier: 0, from: "2026-02-01" });
  assert.equal(P.dropOf(P.draftOf("x", null)), null);
});

test("a 1-hour-only cache write opens apart and is saved as it was", () => {
  const own = { model: "m1h", tier: 0, from: "2026-01-01", tierOver: null, usdIn: 1, usdOut: 2, usdCacheRead: null, usdWriteShort: null, usdWriteLong: 4, contextTiers: [], peakWindows: [] };
  const row = P.priceRows({ models: [], prices: [own] })[0];
  const d = P.draftOf("m1h", row);
  assert.equal(d.split, true, "one lifetime alone: apart");
  assert.equal(d.base.write1h, 4);
  const c = P.changeOf(d);
  assert.equal(c.usd_write_long, 4, "the 1-hour rate is kept");
  assert.equal("usd_write_short" in c, false, "no 5-minute rate made up");
  // The 5-minute rate alone likewise.
  const short = P.changeOf(P.draftOf("m5", P.priceRows({ models: [], prices: [{ ...own, model: "m5", usdWriteShort: 3, usdWriteLong: null }] })[0]));
  assert.equal(short.usd_write_short, 3);
  assert.equal("usd_write_long" in short, false);
  assert.equal(P.splitOf({ in: 1, out: 2, read: null, write5m: 2, write1h: 2 }), false, "one rate for both: together");
  assert.equal(P.splitOf({ in: 1, out: 2, read: null, write5m: null, write1h: null }), false);
});

test("own prices: every dated row is listed, a future one is scheduled and can be opened, Reset drops them all, a moved start drops the old row", () => {
  const at = (from, usdIn) => ({ model: "acme-1", tier: 0, from, tierOver: null, usdIn, usdOut: usdIn * 4, usdCacheRead: null, usdWriteShort: null, usdWriteLong: null, contextTiers: [], peakWindows: [] });
  const prices = [at("2099-01-01", 9), at("2020-01-01", 1), at("2026-06-01", 2), { ...at("2026-06-01", 7), tier: 1 }];
  const row = P.priceRows({ models: [["acme-1", "Acme 1", "acme", [2, 8, null, null, null]]], prices })[0];
  assert.deepEqual(row.owns.map((p) => p.from), ["2020-01-01", "2026-06-01", "2099-01-01"], "standard tier only, earliest first");
  assert.equal(row.own.from, "2026-06-01", "the one in force today");
  assert.equal(P.scheduled(row, "2026-12-01"), true);
  assert.equal(P.scheduled({ owns: row.owns.slice(0, 2) }, "2026-12-01"), false);
  // The editor opens on the one in force; the future one opens by its day.
  const now = P.draftOf("acme-1", row);
  assert.equal(now.own.from, "2026-06-01");
  assert.deepEqual(now.owns, ["2020-01-01", "2026-06-01", "2099-01-01"]);
  const later = P.draftOf("acme-1", row, "2099-01-01");
  assert.equal(later.from, "2099-01-01");
  assert.equal(later.base.in, 9);
  // Another dated price: from today, on the rates in force, a new row (nothing dropped when saved).
  const added = P.draftOf("acme-1", row, "new");
  assert.equal(added.own, null);
  assert.equal(added.base.in, 2);
  assert.equal(added.from, P.todayOf());
  assert.equal(P.movedOf(added), null);
  // Reset drops every own standard row, not only the one open.
  assert.deepEqual(P.resetOf(now), [
    { op: "drop_price", model: "acme-1", tier: 0, from: "2020-01-01" },
    { op: "drop_price", model: "acme-1", tier: 0, from: "2026-06-01" },
    { op: "drop_price", model: "acme-1", tier: 0, from: "2099-01-01" },
  ]);
  assert.deepEqual(P.resetOf(P.draftOf("x", null)), []);
  // Its start moved: the old row goes once the new one is kept; unmoved, nothing goes.
  assert.deepEqual(P.movedOf({ ...now, from: "2026-07-01" }), { op: "drop_price", model: "acme-1", tier: 0, from: "2026-06-01" });
  assert.equal(P.movedOf(now), null);
  assert.deepEqual(P.dropAt("acme-1", "2099-01-01"), { op: "drop_price", model: "acme-1", tier: 0, from: "2099-01-01" });
});

test("a peak window's long name is refused in few words", () => {
  const d = { ...P.draftOf("m", null), base: { in: 1, out: 2, read: null, write5m: null, write1h: null }, windows: [{ ...P.newWindow("UTC"), label: "x".repeat(65) }] };
  assert.equal(P.checkDraft(d).words, "64 characters at most");
});

test("a refused price names fields in words, never snake_case or backticks", () => {
  assert.equal(P.priceRefusal("context tier 2: usd_out must be zero or more"), "Context tier 2: output must be zero or more");
  assert.equal(P.priceRefusal("peak window 1: `Mars/Base` is not a time zone the time zone database knows"), "Peak window 1: Mars/Base is not a time zone the time zone database knows");
  assert.equal(P.priceRefusal("a price needs a model, a tier from 0 to 3 and a day written YYYY-MM-DD"), "Pick the day it starts");
});

test("a rate is typed as a plain decimal: empty is not given, anything else not a number is NaN, never dropped", () => {
  const ok = { "0": 0, "0.5": 0.5, "0.05": 0.05, "0.005": 0.005, ".5": 0.5, "2.": 2, "1.50": 1.5, " 2.5 ": 2.5, "-1": -1, "0.": 0 };
  for (const [raw, n] of Object.entries(ok)) assert.equal(P.parseDecimal(raw), n, raw);
  assert.equal(P.parseDecimal(""), null);
  assert.equal(P.parseDecimal("   "), null);
  for (const raw of [".", "-", "-.", "1.2.3", "abc", "1e5", "0x10", "+1", "Infinity", "2.5$"]) assert.ok(Number.isNaN(P.parseDecimal(raw)), raw);
  // Shown back: empty for none or NaN, never exponent form, and read back to the same number.
  assert.equal(P.decimalText(null), "");
  assert.equal(P.decimalText(Number.NaN), "");
  for (const [n, text] of [[0.05, "0.05"], [2.5, "2.5"], [1e-7, "0.0000001"], [1.5e-7, "0.00000015"], [1e21, "1000000000000000000000"], [1.25e21, "1250000000000000000000"]]) {
    assert.equal(P.decimalText(n), text);
    assert.equal(P.parseDecimal(text), n, text);
  }
  assert.ok(P.sameDecimal(null, null) && P.sameDecimal(Number.NaN, Number.NaN) && P.sameDecimal(2.5, 2.5));
  assert.ok(!P.sameDecimal(null, Number.NaN) && !P.sameDecimal(0, null) && !P.sameDecimal(2, 2.5));
});

test("the decimal separator is the locale's: a comma only where it is one, full-width and Arabic-Indic digits as digits", () => {
  assert.equal(P.localeDecimal("en-US"), ".");
  assert.equal(P.localeDecimal("de-DE"), ",");
  assert.equal(P.localeDecimal("fr-FR"), ",");
  assert.equal(P.localeDecimal("not a locale!"), ".", "a bad locale falls back to a dot");
  assert.ok([".", ","].includes(P.deviceDecimal()) || P.deviceDecimal().length === 1);
  // A dot locale: a comma groups thousands there, so it is never read as a decimal.
  for (const raw of ["1,000", "0,05", ",5", "1,5"]) assert.ok(Number.isNaN(P.parseDecimal(raw, ".")), `${raw} in a dot locale`);
  assert.equal(P.parseDecimal("0.05", "."), 0.05);
  // A comma locale: the comma is the decimal separator, and a dot still works (the fields show rates with one).
  const comma = { "0,05": 0.05, ",5": 0.5, "2,": 2, "1,000": 1, "1,50": 1.5, "2.5": 2.5, "0.25": 0.25, " 0,005 ": 0.005, "-1,5": -1.5 };
  for (const [raw, n] of Object.entries(comma)) assert.equal(P.parseDecimal(raw, ","), n, `${raw} in a comma locale`);
  for (const raw of [",", "1,2,3", "1.000,5", "1,000.5", "1 000,5"]) assert.ok(Number.isNaN(P.parseDecimal(raw, ",")), `${raw} in a comma locale`);
  assert.equal(P.parseDecimal("", ","), null);
  // NFKC: full-width digits, point and comma (a CJK IME's), each read as its plain form.
  assert.equal(P.parseDecimal("０．５", "."), 0.5);
  assert.equal(P.parseDecimal("１２．２５", "."), 12.25);
  assert.equal(P.parseDecimal("２，５", ","), 2.5);
  assert.ok(Number.isNaN(P.parseDecimal("２，５", ".")), "a full-width comma is still a comma");
  // Arabic-Indic digits, with the Arabic decimal separator where it is the locale's.
  assert.equal(P.parseDecimal("١٫٥", "٫"), 1.5);
  assert.equal(P.parseDecimal("۱۲.۵", "."), 12.5);
  // Too many digits for a number: Infinity, refused as out of range rather than as not a number.
  const huge = "1" + "0".repeat(400);
  assert.equal(P.parseDecimal(huge, "."), Number.POSITIVE_INFINITY);
  assert.equal(P.parseDecimal(`-${huge}`, "."), Number.NEGATIVE_INFINITY);
  const d = { ...P.draftOf("m", null), base: { in: 1, out: 2, read: null, write5m: null, write1h: null } };
  assert.match(P.checkDraft({ ...d, base: { ...d.base, read: P.parseDecimal(huge, ".") } }).words, /\$0 to \$100,000/);
  assert.match(P.checkDraft({ ...d, windows: [{ ...P.newWindow("UTC"), multiplier: P.parseDecimal(huge, ".") }] }).words, /Pick a multiplier from 0 to 100/);
  assert.equal(P.decimalText(Number.POSITIVE_INFINITY), "");
});

test("a window switched between a multiplier and its own rates clears what is not a number, and keeps the rest", () => {
  const w = { ...P.newWindow("UTC"), multiplier: Number.NaN, rates: { in: 0.5, out: Number.NaN, read: Number.POSITIVE_INFINITY, write5m: null, write1h: 2 } };
  const rates = P.windowMode(w, "rates");
  assert.equal(rates.mode, "rates");
  assert.equal(rates.multiplier, null, "a hidden NaN multiplier is not kept");
  assert.deepEqual(rates.rates, { in: 0.5, out: null, read: null, write5m: null, write1h: 2 });
  const back = P.windowMode({ ...rates, multiplier: 1.25 }, "multiplier");
  assert.equal(back.mode, "multiplier");
  assert.equal(back.multiplier, 1.25);
  // The empty multiplier is then asked for, not called "not a number".
  const d = { ...P.draftOf("m", null), base: { in: 1, out: 2, read: null, write5m: null, write1h: null } };
  assert.match(P.checkDraft({ ...d, windows: [P.windowMode(P.windowMode(w, "rates"), "multiplier")] }).words, /Pick a multiplier from 0 to 100/);
  assert.equal(P.splitDraft({ ...d, base: { ...d.base, write1h: Number.POSITIVE_INFINITY } }, true).base.write1h, null);
});

test("a draft with decimals is kept to the cent and below; text that is not a number is refused in every rate, given or optional", () => {
  const R = (r = {}) => ({ in: null, out: null, read: null, write5m: null, write1h: null, ...r });
  const base = { ...P.draftOf("m", null), base: R({ in: P.parseDecimal("0.05"), out: P.parseDecimal("2.5"), read: P.parseDecimal(".25"), write5m: P.parseDecimal("0.005"), write1h: P.parseDecimal("0.005") }) };
  assert.equal(P.checkDraft(base), null);
  const c = P.changeOf(base);
  assert.deepEqual([c.usd_in, c.usd_out, c.usd_cache_read, c.usd_write_short, c.usd_write_long], [0.05, 2.5, 0.25, 0.005, 0.005]);
  const NUM = "Write each rate as a number, like 2.5";
  const NaN_ = P.parseDecimal("abc");
  for (const k of ["in", "out", "read", "write5m"]) assert.deepEqual(P.checkDraft({ ...base, base: { ...base.base, [k]: NaN_ } }), { at: "base", words: NUM }, k);
  // The 1-hour write is its own field only when split: then a bad one is refused, joined it is not sent at all.
  assert.deepEqual(P.checkDraft({ ...base, split: true, base: { ...base.base, write1h: NaN_ } }), { at: "base", words: NUM });
  assert.equal(P.checkDraft({ ...base, split: false, base: { ...base.base, write1h: NaN_ } }), null);
  // Out of range stays its own words; a negative is out of range.
  assert.match(P.checkDraft({ ...base, base: { ...base.base, in: P.parseDecimal("-1") } }).words, /\$0 to \$100,000/);
  // A tier's rates, given and optional.
  const tier = { ...P.newTier("200K"), rates: R({ in: 1, out: 2 }) };
  assert.equal(P.checkDraft({ ...base, tiers: [tier] }), null);
  for (const k of ["in", "out", "read", "write5m"]) assert.deepEqual(P.checkDraft({ ...base, tiers: [{ ...tier, rates: { ...tier.rates, [k]: NaN_ } }] }), { at: tier.key, words: NUM }, `tier ${k}`);
  // A window's own rates (all optional) and its multiplier.
  const own = { ...P.newWindow("UTC"), mode: "rates", rates: R({ in: 0.5 }) };
  assert.equal(P.checkDraft({ ...base, windows: [own] }), null);
  for (const k of ["in", "out", "read", "write5m"]) assert.deepEqual(P.checkDraft({ ...base, windows: [{ ...own, rates: R({ in: 0.5, [k]: NaN_ }) }] }), { at: own.key, words: NUM }, `window ${k}`);
  assert.deepEqual(P.checkDraft({ ...base, split: true, windows: [{ ...own, rates: R({ write1h: NaN_ }) }] }), { at: own.key, words: NUM }, "window write1h");
  assert.deepEqual(P.checkDraft({ ...base, windows: [{ ...own, rates: R({ read: NaN_ }) }] }), { at: own.key, words: NUM }, "a bad rate alone is not 'no rate'");
  const mul = P.newWindow("UTC");
  assert.equal(P.checkDraft({ ...base, windows: [{ ...mul, multiplier: P.parseDecimal("1.25") }] }), null);
  assert.equal(P.changeOf({ ...base, windows: [{ ...mul, multiplier: P.parseDecimal("1.25") }] }).peak_windows[0].multiplier, 1.25);
  assert.deepEqual(P.checkDraft({ ...base, windows: [{ ...mul, multiplier: P.parseDecimal("1.2.5") }] }), { at: mul.key, words: "Write the multiplier as a number, like 1.5" });
  assert.match(P.checkDraft({ ...base, windows: [{ ...mul, multiplier: null }] }).words, /Pick a multiplier/);
  for (const d of [NUM, "Write the multiplier as a number, like 1.5"]) assert.ok(!/[·—–]/.test(d), d);
});

test("cache writes split on: a 1-hour rate that is not a number is cleared, a real one kept; split off keeps the rates", () => {
  const R = (r = {}) => ({ in: 1, out: 2, read: null, write5m: null, write1h: null, ...r });
  const d = { ...P.draftOf("m", null), base: R({ write5m: Number.NaN, write1h: Number.NaN }), tiers: [{ ...P.newTier("200K"), rates: R({ write5m: 3, write1h: 3 }) }], windows: [{ ...P.newWindow("UTC"), mode: "rates", rates: R({ write1h: Number.NaN }) }] };
  const on = P.splitDraft(d, true);
  assert.equal(on.split, true);
  assert.equal(on.base.write1h, null);
  assert.ok(Number.isNaN(on.base.write5m), "the shown field keeps what is wrong with it");
  assert.equal(on.tiers[0].rates.write1h, 3);
  assert.equal(on.windows[0].rates.write1h, null);
  assert.equal(P.checkDraft(on).words, "Write each rate as a number, like 2.5");
  const off = P.splitDraft(on, false);
  assert.equal(off.split, false);
  assert.equal(off.tiers[0].rates.write1h, 3);
});

// ------------------------------------------------------------ accounts

test("a sign-in finishes the way the hub runs it: device code, code page, landed address, or a token", () => {
  assert.equal(A.signInMode({ ways: ["browser", "paste"], landsOn: "code_page", shape: "paste" }), "browser_code");
  assert.equal(A.signInMode({ ways: ["browser", "paste"], landsOn: "loopback", shape: "paste" }), "browser_address");
  assert.equal(A.signInMode({ ways: ["browser", "device", "paste"], landsOn: "loopback", shape: "device_code" }), "device");
  assert.equal(A.signInMode({ ways: ["browser", "paste"], landsOn: "loopback", code: "WXYZ-0001" }), "device", "a code in the answer is a device sign-in");
  assert.equal(A.signInMode({ ways: ["paste"] }), "paste");
  assert.equal(A.signInMode({ oauth: true }), "browser_address", "an older hub's oauth lands on an address");
  assert.equal(A.signInMode({}), "paste");
  assert.equal(A.deviceWords("waiting"), "Waiting for you to enter the code");
  assert.equal(A.deviceWords("failed", "the sign-in was turned down at the provider"), "The sign-in was turned down at the provider");
});

test("a refused API provider is said on the field it is about", () => {
  assert.deepEqual(A.providerRefusal({ rejected: { why: "key_refused", field: "key" } }), { field: "key", words: "The provider turned this key down" });
  assert.deepEqual(A.providerRefusal({ rejected: { why: "key_refused", field: "address", retry_later: false } }), { field: "address", words: "Nothing answered at that address" });
  assert.equal(A.providerRefusal({ rejected: { why: "key_refused", field: "address", retry_later: true } }).words, "Couldn't reach it. Try again in a moment.");
  assert.equal(A.providerRefusal({ rejected: { why: "exists" } }).field, "name");
  assert.equal(A.providerRefusal({ rejected: { why: "invalid" }, reason: "`http://x.example` is not a provider's base URL: http only to this machine" }).field, "address");
  assert.equal(A.providerRefusal({ rejected: { why: "invalid" }, reason: "`a b` is not a model id" }).words, "Model IDs have no spaces");
  assert.equal(A.providerRefusal({ rejected: { why: "invalid" }, reason: "Anthropic API does not speak the `openai_compatible` wire" }).field, "form");
});

test("a custom base URL is https anywhere, or http only to this machine or a .tail name", () => {
  assert.equal(A.baseUrlProblem("https://api.example.com/v1"), "");
  assert.equal(A.baseUrlProblem("http://localhost:11434"), "");
  assert.equal(A.baseUrlProblem("http://127.0.0.1:8080"), "");
  assert.equal(A.baseUrlProblem("http://router.tail"), "");
  assert.match(A.baseUrlProblem("http://api.example.com"), /https:\/\//);
  assert.match(A.baseUrlProblem("https://u:p@api.example.com"), /user and password/);
  assert.match(A.baseUrlProblem("https://api.example.com/?k=1"), /query/);
  assert.match(A.baseUrlProblem("ftp://x"), /https/);
  assert.match(A.baseUrlProblem(""), /base URL/);
  assert.deepEqual(A.idsOf("a, b c,,a"), ["a", "b", "c"]);
});

test("an API provider's models: a router's vendor ids are served under the workspace's names, which fallback looks up", () => {
  assert.equal(A.workspaceModelOf("anthropic/claude-opus-5.5"), "claude-opus-5-5");
  assert.equal(A.workspaceModelOf("anthropic/claude-sonnet-5.5:thinking"), "claude-sonnet-5-5");
  assert.equal(A.workspaceModelOf("openai/gpt-6-sol"), "gpt-6-sol");
  assert.equal(A.workspaceModelOf("openai/gpt-6.1-terra"), "gpt-6.1-terra", "GPT keeps its dots");
  assert.equal(A.workspaceModelOf("openrouter/moonshotai/kimi-k2"), "kimi-k2");
  assert.equal(A.workspaceModelOf("Lab-Model-7"), "Lab-Model-7", "a plain id is its own name");
  // OpenRouter's defaults, as the Add sheet sends them: the names the workspace's models (and the gateway's lookup by
  // model name, pick.rs `models.contains_key`) use, each mapped to OpenRouter's id.
  const or = A.API_PRESETS.find((p) => p.preset === "openrouter");
  const served = A.modelsMapOf(A.idsOf(or.models.map((m) => m.id).join(", ")));
  assert.deepEqual(served, { "claude-opus-5-6": "anthropic/claude-opus-5.6", "claude-sonnet-5-6": "anthropic/claude-sonnet-5.6", "gpt-6-sol": "openai/gpt-6-sol" });
  const workspace = new Set([...A.API_PRESETS.find((p) => p.preset === "anthropic").models, ...A.API_PRESETS.find((p) => p.preset === "openai").models].map((m) => m.id));
  for (const name of Object.keys(served)) assert.ok(workspace.has(name), `${name} is not a workspace model name`);
  // Plain ids stay as they are; `name=id` names one outright; the same twice is once.
  assert.deepEqual(A.modelsMapOf(["claude-sonnet-5-5", "gpt-6-sol"]), { "claude-sonnet-5-5": "", "gpt-6-sol": "" });
  assert.deepEqual(A.modelsMapOf(["opus=anthropic/claude-opus-5.5", "lab=lab", "anthropic/claude-opus-5.5", "claude-opus-5-5"]), { opus: "anthropic/claude-opus-5.5", lab: "", "claude-opus-5-5": "" });
});

test("naming threads back to Auto empties the harness and effort; the default model reads as an object or a name", () => {
  assert.deepEqual(A.autoOf("role_1"), { role: "role_1", model: "auto", clear: ["harness", "effort"] });
  assert.equal(A.modelOf({ model: "claude-sonnet-5-5", harness: "claude-code", effort: "high" }), "claude-sonnet-5-5");
  assert.equal(A.modelOf("claude-sonnet-5-5"), "claude-sonnet-5-5");
  assert.equal(A.modelOf(null), null);
  assert.equal(A.modelOf({ model: "" }), null);
  const naming = { set: "auto", is_auto: true, auto: { model: "claude-sonnet-5-5", effort: "low" } };
  assert.equal(A.autoWords(naming, A.modelOf({ model: "claude-sonnet-5-5", harness: null, effort: null })), "Auto (Default model, low)");
});

test("a catalog lists models on first with where they came from and what they can do; an old account reads as its models", () => {
  const cat = A.catalogOf({
    kind: "sign_in",
    catalog: {
      models: {
        "claude-opus-5-5": { id: "claude-opus-5-5", source: "discovered", enabled: false, caps: { supports_tools: true, supports_reasoning: true, supports_vision: true, context_window: 200000, is_small_fast: false }, tier: "large" },
        "claude-haiku-5-5": { id: "claude-haiku-5-5", source: "discovered", enabled: true, caps: { supports_tools: true, supports_reasoning: true, supports_vision: true, context_window: 200000, is_small_fast: true }, tier: "small" },
      },
      discovery: { at: 1000, ok: true, found: 2 },
    },
  });
  assert.deepEqual(cat.models.map((m) => m.name), ["claude-haiku-5-5", "claude-opus-5-5"]);
  assert.deepEqual(A.capsTags(cat.models[0]), ["Tools", "Reasoning", "Vision", "200K context", "Small"]);
  assert.equal(A.sourceWords(cat.models[0], "Claude", false), "From Claude");
  assert.equal(A.sourceWords({ source: "discovered" }, "", true), "Listed by provider");
  assert.equal(A.sourceWords({ source: "custom" }, "Claude", false), "Custom");
  assert.deepEqual(A.discoveryWords(cat.discovery, 1000 + 2 * 60_000), { words: "Listed 2 min ago", bad: false }, "how many is said by the count over them");
  assert.deepEqual(A.discoveryWords({ at: 1000, ok: true, cause: null, found: 0 }, 1000), { words: "No models found", bad: false });
  assert.deepEqual(A.discoveryWords({ at: 0, ok: true, found: 1 }, 1000), { words: "Listed", bad: false }, "a time not known is left out");
  assert.equal(A.discoveryWords({ at: 0, ok: false, cause: "it is not signed in yet", found: 0 }, 0).words, "It is not signed in yet");
  const old = A.catalogOf({ kind: "key", models: { "Lab Model 7": "lab-7" } });
  assert.deepEqual(old.models.map((m) => [m.name, m.id, m.source, m.enabled]), [["Lab Model 7", "lab-7", "custom", true]]);
  assert.equal(A.parseContext("1M"), 1000000);
  assert.equal(A.parseContext(""), 0);
  assert.equal(A.parseContext("lots"), null);
  assert.deepEqual(A.testedWords({ at: 0, ok: true, missing: ["x"] }, 0), { words: "Works, but it doesn't list x", bad: true });
});

test("a model its provider refused says why beside its switch while it is off, and nothing once it is on", () => {
  const why = "Refused on this account's plan. Turn it on to try again, or sign in again.";
  const cat = A.catalogOf({
    kind: "sign_in",
    catalog: {
      models: {
        "gpt-6.1-terra": { id: "gpt-6.1-terra", source: "discovered", enabled: false, refused: why },
        "gpt-6-sol": { id: "gpt-6-sol", source: "discovered", enabled: true },
        "gpt-6-luna": { id: "gpt-6-luna", source: "discovered", enabled: false },
      },
    },
  });
  assert.deepEqual(cat.models.map((m) => [m.name, A.refusedWords(m)]), [["gpt-6-sol", ""], ["gpt-6-luna", ""], ["gpt-6.1-terra", why]]);
  assert.equal(A.refusedWords({ enabled: false, refused: "  Refused by this provider. Turn it on to try again.  " }), "Refused by this provider. Turn it on to try again.");
  // On again (a stale row still carrying why), nothing is said.
  assert.equal(A.refusedWords({ enabled: true, refused: why }), "");
  assert.equal(A.refusedWords({ enabled: false, refused: null }), "");
});

test("a hidden model kept only for its refusal is tagged Hidden, not Custom, and cannot be removed as one a member added", () => {
  const why = "Refused on this account's plan. Turn it on to try again, or sign in again.";
  const cat = A.catalogOf({
    kind: "sign_in",
    catalog: {
      models: {
        "gpt-6.1-terra": { id: "codex-terra", source: "custom", enabled: false, refused: why, learned_hidden: true },
        "by-hand": { id: "by-hand", source: "custom", enabled: true },
      },
    },
  });
  const learned = cat.models.find((m) => m.name === "gpt-6.1-terra");
  const byHand = cat.models.find((m) => m.name === "by-hand");
  assert.equal(A.sourceWords(learned, "ChatGPT", false), "Hidden");
  assert.equal(A.addedByHand(learned), false, "no Custom tag, no Remove button");
  assert.equal(A.refusedWords(learned), why, "why is still said beside its switch");
  assert.equal(A.sourceWords(byHand, "ChatGPT", false), "Custom");
  assert.equal(A.addedByHand(byHand), true);
  // Turned on by a member, the hub clears the mark: a model added by hand like any other.
  assert.equal(A.addedByHand({ source: "custom", learned_hidden: false }), true);
  assert.equal(A.addedByHand({ source: "discovered" }), false);
});

test("a harness's versions: Latest first, real versions newest first with their nodes, only Latest and the set one when it can't pin", () => {
  const h = { harness: "claude-code", set: "2.1.0", pinnable: true, versions: [{ version: "latest", label: "Latest", nodes: [], current: false }, { version: "2.1.3", label: "2.1.3", nodes: ["mac"], current: false }, { version: "2.1.0", label: "2.1.0", nodes: ["linux", "mac"], current: true }] };
  assert.deepEqual(A.versionOptions(h, "2.1.0"), [
    { value: "latest", name: "Latest" },
    { value: "2.1.3", name: "2.1.3 on mac" },
    { value: "2.1.0", name: "2.1.0 on linux, mac" },
  ]);
  assert.deepEqual(A.versionOptions({ ...h, pinnable: false }, "2.1.0").map((o) => o.value), ["latest", "2.1.0"]);
  assert.deepEqual(A.versionOptions(undefined, "1.0.0").map((o) => o.value), ["latest", "1.0.0"]);
});

test("the naming model's auto words: the mapped small model at low, or Default model", () => {
  assert.equal(A.autoWords({ set: "auto", is_auto: true, auto: { model: "claude-haiku-5-5", harness: "claude-code", effort: "low" } }, "claude-sonnet-5-5"), "Auto (claude-haiku-5-5, low)");
  assert.equal(A.autoWords({ set: "auto", is_auto: true, auto: { model: "claude-sonnet-5-5", effort: "low" } }, "claude-sonnet-5-5"), "Auto (Default model, low)");
  assert.equal(A.autoWords(null, null), "Auto");
  assert.ok(A.isAuto("auto") && A.isAuto("") && A.isAuto(null) && A.isAuto({ model: "Auto" }) && !A.isAuto("claude-haiku-5-5"));
});

test("how long ago a look or a test was: the kit's words inside a line, and the date from a week on", () => {
  const now = new Date(2026, 11, 27, 11, 34).getTime();
  const [MIN, H, D] = [60_000, 3_600_000, 86_400_000];
  for (const [gone, text] of [[-5_000, "just now"], [0, "just now"], [MIN - 1, "just now"], [MIN, "1 min ago"], [59 * MIN, "59 min ago"], [H, "1 h ago"], [D - 1, "23 h ago"], [3 * D, "3 d ago"], [7 * D - 1, "6 d ago"], [7 * D, "20 Dec"], [14 * D, "13 Dec"], [361 * D, "31 Dec 2025"]]) {
    assert.equal(A.agoWords(now - gone, now), text, String(gone));
    assert.equal(A.discoveryWords({ at: now - gone, ok: true, found: 2 }, now).words, `Listed ${text}`);
    assert.equal(A.testedWords({ at: now - gone, ok: true }, now).words, `Works, checked ${text}`);
  }
  for (const at of [0, -1, Number.NaN, undefined]) {
    assert.equal(A.agoWords(at, now), "", String(at));
    assert.equal(A.discoveryWords({ at, ok: true, found: 2 }, now).words, "Listed", String(at));
    assert.equal(A.testedWords({ at, ok: true }, now).words, "Works", String(at));
  }
});

test("no mid-dot, em dash or en dash in the new words", () => {
  const words = [...A.WIRES.map((w) => w.name), A.discoveryWords({ at: 0, ok: true, found: 3 }, 0).words, P.daysWords(["mon"])];
  for (const w of words) assert.ok(!/[·—–]/.test(w), w);
});

// ------------------------------------------------------------ against a real hub

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const live = existsSync(HUB) && !!process.env.CHROME;
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const settle = async (ok) => {
  for (let i = 0; i < 100 && !ok(); i++) await sleep(100);
  return ok();
};
const BAD = /[·—–]/;
const typeIn = (input, words) => `(() => { const e = ${input}; if (!e) return false; e.focus(); e.value = ${J(words)}; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
// Settings is a place (UNIFIED_SPEC 7.12): no window and no tabs. Each page has an address, and its bar holds its name
// (`#us-t`): the prices are Models' page "Model prices", the harnesses and providers are Models', System is General.
const PAGE = `document.querySelector('.us-page')`;
const AT = { prices: ["#/settings/models/prices", "Model prices"], models: ["#/settings/models", "Models"], general: ["#/settings/general", "General"] };
const openPage = async (app, at) => {
  const [hash, title] = AT[at];
  await app.run(`(location.hash = ${J(hash)}, true)`);
  await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(title)}`, 20_000);
};

for (const [width, height] of [[1440, 900], [390, 844]]) {
  test(`Usage at ${width}px: a model's price, simple first, then tiers and peak windows, saved in R4A's shape and reset`, { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (width <= 600) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await openPage(app, "prices");
      const list = `document.querySelector('.us-page .r5p')`;
      await app.until(`(${list}?.querySelectorAll('.r5p-pick').length ?? 0) > 0`, 20_000);
      // No plan anywhere, and the list is searchable.
      assert.ok(!/plan/i.test(await app.run(`${PAGE}.textContent`)), "a plan in Settings, Model prices");
      const first = await app.run(`${list}.querySelector('.r5p-pick .r5p-name .one').textContent`);
      assert.ok(await app.run(typeIn(`${list}.querySelector('.r5p-q input')`, first)));
      await app.until(`[...${list}.querySelectorAll('.r5p-pick .r5p-name .one')].every((n) => n.textContent.toLowerCase().includes(${J(first.toLowerCase())}))`);
      // Opened: four base rates and the day; the tiers and windows closed.
      await app.run(`${list}.querySelector('.r5p-pick').click()`);
      const ed = `${list}.querySelector('form.r5p-ed')`;
      await app.until(`!!${ed}`);
      const labels = await app.run(`[...${ed}.querySelector('.r5p-grid').querySelectorAll('.kl')].map((k) => k.textContent.trim())`);
      assert.deepEqual(labels.slice(0, 3), ["Input", "Output", "Cache read"]);
      assert.ok(labels.includes("Cache write") || labels.includes("Write 5 min"), JSON.stringify(labels));
      const model = await app.run(`${ed}.querySelector('h3').textContent`);
      // Rates, then a tier and a window.
      const rate = (label, v) => app.run(typeIn(`[...${ed}.querySelector('.r5p-grid').querySelectorAll('.r5p-f')].find((f) => f.querySelector('.kl').textContent.trim() === ${J(label)}).querySelector('input')`, v));
      await rate("Input", "2.5");
      await rate("Output", "12");
      await app.run(`[...${ed}.querySelectorAll('details.r5p-more')].forEach((d) => (d.open = true))`);
      const tiersBefore = await app.run(`[...${ed}.querySelectorAll('details.r5p-more')][0].querySelectorAll('.r5p-rule').length`);
      await app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Add tier').click()`);
      await app.until(`[...${ed}.querySelectorAll('details.r5p-more')][0].querySelectorAll('.r5p-rule').length === ${tiersBefore + 1}`);
      const lastTier = `[...${ed}.querySelectorAll('details.r5p-more')][0].querySelector('.r5p-rule:last-child')`;
      assert.ok(await app.run(typeIn(`${lastTier}.querySelector('.r5p-above input')`, "300K")));
      for (const [i, v] of [[0, "5"], [1, "20"]]) await app.run(typeIn(`${lastTier}.querySelectorAll('.r5p-grid input')[${i}]`, v));
      await app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Add window').click()`);
      const win = `[...${ed}.querySelectorAll('details.r5p-more')][1].querySelector('.r5p-rule:last-child')`;
      await app.until(`!!${win}`);
      // Weekdays by default; Saturday added.
      await app.run(`${win}.querySelector('.r5p-day[aria-label="Saturday"]').click()`);
      assert.equal(await app.run(`${win}.querySelector('.r5p-day[aria-label="Saturday"]').getAttribute('aria-pressed')`), "true");
      // Saved: the hub keeps the tier and the window, and the row says Custom.
      await app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Save').click()`);
      await app.until(`!${ed}`, 20_000);
      const got = await app.run(`__pill.the().usageSettings().then((s) => s.prices.find((p) => p.model === ${J(model)} || p.model === [...(s.models ?? [])].find((m) => m[1] === ${J(model)})?.[0]))`);
      assert.ok(got, "the own price is kept");
      assert.equal(got.usdIn, 2.5);
      assert.ok(got.contextTiers.some((t) => t.aboveTokens === 300000 && t.usdIn === 5 && t.usdOut === 20), J(got.contextTiers));
      assert.equal(got.peakWindows.length, 1);
      assert.deepEqual(got.peakWindows[0].days, ["mon", "tue", "wed", "thu", "fri", "sat"]);
      assert.equal(got.peakWindows[0].multiplier, 1.5);
      await app.until(`[...${list}.querySelectorAll('.r5p-row')].some((r) => r.querySelector('.r5p-own') && r.textContent.includes(${J(model)}))`, 15_000);
      // A refusal stays in the editor, in words: two windows starting and ending alike are refused before sending.
      await app.run(`[...${list}.querySelectorAll('.r5p-pick')].find((b) => b.textContent.includes(${J(model)})).click()`);
      await app.until(`!!${ed}`);
      assert.ok(await app.run(`[...${ed}.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Reset to default')`));
      assert.ok(!BAD.test(await app.run(`${ed}.textContent`)), "a mid-dot or em dash in the price editor");
      assert.ok(await app.run(`document.scrollingElement.scrollWidth <= document.scrollingElement.clientWidth + 1`), "the page scrolls sideways");
      // Reset: the own price is dropped.
      await app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Reset to default').click()`);
      await app.until(`!${ed}`, 20_000);
      const left = await app.run(`__pill.the().usageSettings().then((s) => s.prices.filter((p) => p.usdIn === 2.5).length)`);
      assert.equal(left, 0, "the own price is still kept after Reset to default");
    } finally {
      await app.close();
    }
  });
}

test("Usage: a model's dated own prices are listed, a later one says Scheduled, and Reset to default drops every one", { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await openPage(app, "prices");
    const list = `document.querySelector('.us-page .r5p')`;
    await app.until(`(${list}?.querySelectorAll('.r5p-pick').length ?? 0) > 0`, 20_000);
    const model = await app.run(`__pill.the().usageSettings().then((s) => s.models.find((m) => Array.isArray(m) && m[0])[0])`);
    const price = (from, usd_in) => ({ op: "price", model, tier: 0, from, usd_in, usd_out: usd_in * 4 });
    for (const c of [price("2020-01-01", 1.11), price("2026-06-01", 2.22), price("2099-01-01", 3.33)]) await app.run(`__pill.the().usageSettings(${J(c)}).then(() => true)`);
    const owns = () => app.run(`__pill.the().usageSettings().then((s) => s.prices.filter((p) => p.model === ${J(model)} && (p.tier ?? 0) === 0).map((p) => p.from).sort())`);
    assert.deepEqual(await owns(), ["2020-01-01", "2026-06-01", "2099-01-01"]);
    // The row says Scheduled once the list is read again.
    const pick = `[...${list}.querySelectorAll('.r5p-row')].find((r) => r.querySelector('.r5p-pick') && [...r.querySelectorAll('.tag')].some((t) => t.textContent === 'Scheduled'))`;
    await openPage(app, "models");
    await openPage(app, "prices");
    await app.until(`(${list}?.querySelectorAll('.r5p-pick').length ?? 0) > 0`, 20_000);
    await app.run(typeIn(`${list}.querySelector('.r5p-q input')`, model));
    await app.until(`!!${pick}`, 15_000);
    await app.run(`${pick}.querySelector('.r5p-pick').click()`);
    const ed = `${list}.querySelector('form.r5p-ed')`;
    await app.until(`!!${ed}`);
    // Every dated price, the one in force marked, the later one openable.
    const dated = await app.run(`[...${ed}.querySelectorAll('.r5p-dated li')].map((li) => [li.querySelector('.r5p-dd').textContent, li.getAttribute('aria-current')])`);
    assert.deepEqual(dated, [["2020-01-01", null], ["2026-06-01", "true"], ["2099-01-01", null]]);
    await app.run(`[...${ed}.querySelectorAll('.r5p-dated li')].at(-1).querySelector('.r5p-open').click()`);
    await app.until(`${ed}?.querySelector('input[type=date]')?.value === '2099-01-01'`);
    assert.ok(!BAD.test(await app.run(`${ed}.textContent`)), "a mid-dot or em dash in the price editor");
    // Reset to default: none of the model's own prices is left.
    await app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Reset to default').click()`);
    await app.until(`!${ed}`, 20_000);
    assert.deepEqual(await owns(), [], "an own price outlived Reset to default");
  } finally {
    await app.close();
  }
});

/** Keys pressed one at a time through the browser (`Input.dispatchKeyEvent`), as a person types: Backspace by name. */
const press = async (app, key) => {
  if (key === "Backspace") {
    const k = { key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8, nativeVirtualKeyCode: 8 };
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...k });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
    return;
  }
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key, text: key, unmodifiedText: key });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key });
};

/**
 * A price's Input typed into as a person does, in the editor open under `at` (a page expression), and checked to be
 * left alone since: `focusOn` keeps the very field it focused, `kept` says whether it is that one still.
 */
const priceTyping = (app) => {
  const inputOf = (at) => `[...(${at}?.querySelectorAll('form.r5p-ed .r5p-grid .r5p-f') ?? [])].find((f) => f.querySelector('.kl').textContent.trim() === 'Input')?.querySelector('input')`;
  const drawn = () => app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => r(true), 50))))`);
  /** The very input that was focused is still on the page, focused, holding `text`. */
  const kept = async (at, text, when) =>
    assert.deepEqual(
      await app.run(`(() => { const e = window.__field; return { mounted: e.isConnected, same: ${inputOf(at)} === e, focused: document.activeElement === e, text: ${inputOf(at)}?.value }; })()`),
      { mounted: true, same: true, focused: true, text },
      when,
    );
  const focusOn = async (at) => {
    await app.until(`!!${inputOf(at)}`);
    await app.run(`(() => { const e = window.__field = ${inputOf(at)}; e.focus(); e.select(); return true; })()`);
    if (await app.run(`window.__field.value`)) await press(app, "Backspace");
  };
  const typed = async (keys) => {
    for (const k of keys) await press(app, k);
    await drawn();
  };
  return { inputOf, drawn, kept, focusOn, typed };
};

/** From here on, every usage tick the page asks for (`onUsageTick`) can be sent by `tick`, as when another device changes a price. */
const tickable = (app) =>
  app.run(`(() => { const p = __pill.the(), o = p.onUsageTick.bind(p); window.__ticks = new Set(); p.onUsageTick = (fn) => { const off = o(fn); window.__ticks.add(fn); return () => (window.__ticks.delete(fn), off()); }; return true; })()`);
const tick = (app) => app.run(`(() => { for (const fn of [...window.__ticks]) fn({ changed: true }); return window.__ticks.size; })()`);

/** From here on, each pricing read of the page waits (`__held`) until `letGo`; each one's answer is kept as it lands (`__landed`). */
const holdPricing = (app) =>
  app.run(`(() => { const p = __pill.the(), o = p.read.bind(p); window.__held = []; window.__landed = []; window.__hold = true; p.read = (n, a) => { if (n !== 'usage.dashboard' || a?.range !== 'all' || a?.group_by !== 'model') return o(n, a); const go = () => o(n, a).then((r) => (window.__landed.push(r), r)); return window.__hold ? new Promise((r) => window.__held.push(r)).then(go) : go(); }; return true; })()`);
const letGo = async (app) => {
  await app.run(`(() => { window.__hold = false; const held = window.__held.splice(0); window.__out = held.length; for (const go of held) go(); return true; })()`);
  await app.until(`window.__landed.length >= window.__out`, 20_000);
};

/** Lets the pricing reads held so far through, and waits for them to land; any asked for after is still held. */
const landHeld = async (app) => {
  const due = await app.run(`(() => { const held = window.__held.splice(0), due = window.__landed.length + held.length; for (const go of held) go(); return due; })()`);
  await app.until(`window.__landed.length >= ${due}`, 20_000);
};

/** From here on, the next write of the kind armed (`arm`) waits as `__write`, to be let through or refused by `answer`; the rest go as they are. */
const holdWrites = (app) =>
  app.run(`(() => { const p = __pill.the(), o = p.usageSettings.bind(p); window.__arm = null; window.__write = null; p.usageSettings = (c) => { if (!c || c.op !== window.__arm) return o(c); window.__arm = null; return new Promise((go, no) => (window.__write = { go, no })).then(() => o(c)); }; return true; })()`);
const arm = (app, op) => app.run(`(window.__arm = ${J(op)}, true)`);
const answer = (app, how) => app.run(`(() => { const w = window.__write; window.__write = null; w.${how}; return true; })()`);

/** The page in `locale` (its `Intl` default, so its decimal separator), reloaded so the app reads it from the start. */
const inLocale = async (app, locale) => {
  await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
  await app.send("Emulation.setLocaleOverride", { locale });
  await app.run(`window.__stale = true`);
  await app.send("Page.reload", {});
  await app.until(`!window.__stale && typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
  assert.equal(await app.run(`new Intl.NumberFormat().formatToParts(1.5).find((p) => p.type === 'decimal').value`), locale.startsWith("de") ? "," : ".");
};

test("Usage: decimals typed key by key into an unpriced model's rates and a window's multiplier stay as typed and save exactly", { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await inLocale(app, "en-US");
    // A caller that still asks for the retired Usage tab lands on Models' "Model prices" (route.ts settingsOfTab).
    await app.run(`window.__pill.openSystem('Usage')`);
    await app.until(`location.hash === '#/settings/models/prices'`);
    const part = `document.querySelector('.us-page .uzp')`;
    await app.until(`[...(${part}?.querySelectorAll('li .u-row-n') ?? [])].some((b) => b.textContent === 'kimi-k3')`, 20_000);
    await app.run(`[...${part}.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === 'Set a price for kimi-k3').click()`);
    const ed = `${part}.querySelector('form.r5p-ed')`;
    await app.until(`!!${ed}`);
    const field = (label) => `[...${ed}.querySelector('.r5p-grid').querySelectorAll('.r5p-f')].find((f) => f.querySelector('.kl').textContent.trim() === ${J(label)}).querySelector('input')`;
    /** Focuses the input with its text selected (so the first key replaces it), then types each step's last key, checking what stays on screen. */
    const typeKeys = async (input, steps, { clear = true } = {}) => {
      await app.run(`(() => { const e = ${input}; e.focus(); ${clear ? "e.select();" : "e.setSelectionRange(e.value.length, e.value.length);"} return true; })()`);
      if (clear && (await app.run(`${input}.value`))) {
        await press(app, "Backspace");
        await sleep(40);
        assert.equal(await app.run(`${input}.value`), "", "cleared");
      }
      let was = clear ? "" : await app.run(`${input}.value`);
      for (const want of steps) {
        const key = want.length < was.length ? "Backspace" : want.slice(was.length);
        assert.ok(key === "Backspace" || (key.length === 1 && want.startsWith(was)), `a step is one key: ${J(was)} to ${J(want)}`);
        await press(app, key);
        await sleep(40);
        const [value, caret] = await app.run(`[${input}.value, ${input}.selectionStart]`);
        assert.equal(value, want, `typed ${J(was)} then ${key}`);
        assert.equal(caret, want.length, `the caret stays at the end of ${J(want)}`);
        was = want;
      }
    };
    assert.equal(await app.run(`${field("Input")}.type`), "text");
    assert.equal(await app.run(`${field("Input")}.inputMode`), "decimal");
    await typeKeys(field("Input"), ["0", "0.", "0.0", "0.05"]);
    await typeKeys(field("Output"), ["2", "2.", "2.5", "2.50", "2.5", "2.", "2", "", "2", "2.", "2.5"]);
    await typeKeys(field("Cache read"), [".", ".2", ".25"]);
    // A comma groups thousands in en: not a number, refused on Save in words, the field marked, the editor still open.
    await typeKeys(field("Cache write"), ["1", "1,", "1,0", "1,00", "1,000"]);
    assert.equal(await app.run(`${field("Cache write")}.getAttribute('aria-invalid')`), null, "not marked before Save is tried");
    await app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Save').click()`);
    await app.until(`${ed}?.querySelector('.why')?.textContent.trim() === 'Write each rate as a number, like 2.5'`);
    assert.equal(await app.run(`${field("Cache write")}.getAttribute('aria-invalid')`), "true");
    assert.equal(await app.run(`${field("Input")}.getAttribute('aria-invalid')`), null);
    // A trailing zero that the number drops: it stays, and stays through the split below (the field is not remade).
    await typeKeys(field("Cache write"), ["0", "0.", "0.0", "0.00", "0.005", "0.0050"]);
    assert.equal(await app.run(`${field("Cache write")}.getAttribute('aria-invalid')`), null, "unmarked once it is a number");
    // A peak window's multiplier, from its 1.5 to 1.25.
    await app.run(`[...${ed}.querySelectorAll('details.r5p-more')].forEach((d) => (d.open = true))`);
    await app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Add window').click()`);
    const win2 = `[...${ed}.querySelectorAll('details.r5p-more')].at(-1).querySelector('.r5p-rule:last-child')`;
    const mul = `${ed}.querySelector('.r5p-mul input')`;
    await app.until(`${mul}?.value === '1.5'`);
    // Not a number, then Own rates and back: the multiplier comes back empty and asked for, never a hidden NaN.
    const winWhy = `${win2}.querySelector('.why')?.textContent.trim()`;
    await typeKeys(mul, ["1", "1,"]);
    await app.until(`${winWhy} === 'Write the multiplier as a number, like 1.5'`);
    assert.equal(await app.run(`${mul}.getAttribute('aria-invalid')`), "true");
    const mode = (name) => app.run(`[...${win2}.querySelectorAll('[data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === ${J(name)}).click()`);
    await mode("Own rates");
    await app.until(`${winWhy} === 'Give at least one rate'`);
    await mode("Multiplier");
    await app.until(`${mul}?.value === '' && ${winWhy} === 'Pick a multiplier from 0 to 100'`);
    await typeKeys(mul, ["1", "1.", "1.2", "1.25"]);
    await app.until(`!${win2}.querySelector('.why')`);
    // Split on: the write field keeps its text under its new label; the 1-hour field opens on the same rate.
    await app.run(`${ed}.querySelector('.r5p-split [role=switch]').click()`);
    await app.until(`!!${field("Write 1 hour")}`);
    assert.equal(await app.run(`${field("Write 5 min")}.value`), "0.0050", "the write field kept its text: not remade");
    assert.equal(await app.run(`${field("Write 1 hour")}.value`), "0.005");
    await typeKeys(field("Write 1 hour"), ["0.0051"], { clear: false });
    // Earlier fields kept what was typed through every change since.
    assert.deepEqual(await app.run(`[${field("Input")}.value, ${field("Output")}.value, ${field("Cache read")}.value]`), ["0.05", "2.5", ".25"]);
    assert.ok(!BAD.test(await app.run(`${ed}.textContent`)), "a mid-dot or em dash in the price editor");
    await app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Save').click()`);
    await app.until(`!${part} || ![...${part}.querySelectorAll('li .u-row-n')].some((b) => b.textContent === 'kimi-k3')`, 20_000);
    const got = await app.run(`__pill.the().usageSettings().then((s) => s.prices.find((p) => p.model === 'kimi-k3' || p.model === [...(s.models ?? [])].find((m) => m[1] === 'kimi-k3')?.[0]))`);
    assert.ok(got, "the own price is kept");
    assert.deepEqual([got.usdIn, got.usdOut, got.usdCacheRead, got.usdWriteShort, got.usdWriteLong], [0.05, 2.5, 0.25, 0.005, 0.0051]);
    assert.equal(got.peakWindows.length, 1);
    assert.equal(got.peakWindows[0].multiplier, 1.25);
  } finally {
    await app.close();
  }
});

test("Usage: a price being typed keeps its field, its text and the focus as the pricing read lands and the settings are read again", { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    await holdPricing(app);
    await tickable(app);
    await openPage(app, "prices");
    const part = `document.querySelector('.us-page .uzp')`;
    const list = `document.querySelector('.us-page .r5p')`;
    const set = `[...(${part}?.querySelectorAll('button') ?? [])].find((b) => b.getAttribute('aria-label') === 'Set a price for kimi-k3')`;
    await app.until(`!!${set} && window.__held.length > 0`, 20_000);
    await app.run(`${set}.click()`);
    const { inputOf, drawn, kept, focusOn, typed } = priceTyping(app);

    await focusOn(part);
    await typed("0.0");
    await kept(part, "0.0", "typed while the pricing read is out");
    assert.equal(await app.run(`window.__landed.length`), 0, "the pricing read is still held");
    // Let go: it lands, naming the model by the usage's own id beside its name.
    await letGo(app);
    assert.ok(await app.run(`window.__landed.every((r) => r.unpricedModels.includes('kimi-k3') && r.modelPricing.some((m) => m.name === 'kimi-k3' && String(m.model) !== m.name))`), "the read that landed asks for the model's price");
    await drawn();
    await kept(part, "0.0", "the pricing read landed");
    await typed("5");
    await kept(part, "0.05", "typed on after the pricing read landed");

    // The settings read again, as when another device changes a price: a listed model's new price shows, the field stays.
    const other = await app.run(`__pill.the().usageSettings().then((s) => { const names = [...${list}.querySelectorAll('.r5p-pick .r5p-name .one')].map((n) => n.textContent); const m = s.models.find((m) => m[1] === names.at(-1)); return { id: m[0], name: m[1] }; })`);
    const row = `[...${list}.querySelectorAll('.r5p-row')].find((r) => r.querySelector('.r5p-name .one').textContent === ${J(other.name)})`;
    const priced = async (usd_in) => {
      await app.run(`__pill.the().usageSettings(${J({ op: "price", model: other.id, tier: 0, from: "2020-01-01", usd_in, usd_out: 9.5 })}).then(() => true)`);
      const landed = await app.run(`window.__landed.length`);
      assert.ok((await tick(app)) > 0, "the page listens for usage ticks");
      await app.until(`(${row}?.querySelector('.r5p-sum').textContent ?? '').includes(${J(`$${usd_in}`)}) && window.__landed.length > ${landed}`, 20_000);
      await drawn();
    };
    await priced(7.25);
    await kept(part, "0.05", "the settings read again");
    await typed("1");
    await kept(part, "0.051", "typed on after the settings were read again");

    // A listed model's own editor is kept the same way.
    const mine = `[...${list}.querySelectorAll('.r5p-row')].find((r) => r.querySelector('.r5p-name .one').textContent !== ${J(other.name)})`;
    await app.run(`${mine}.querySelector('.r5p-pick').click()`);
    const opened = `${list}.querySelector('.r5p-row:has(form.r5p-ed)')`;
    await focusOn(opened);
    await typed("3.");
    await priced(7.75);
    await kept(opened, "3.", "a listed model's editor, the settings read again");
    await typed("5");
    await kept(opened, "3.5", "a listed model's editor, typed on");
  } finally {
    await app.close();
  }
});

test("Usage: an own price moved to another start day says nothing while it saves, and only why when its old day is not dropped", { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const model = await app.run(`__pill.the().usageSettings().then((s) => s.models.find((m) => Array.isArray(m) && m[0])[0])`);
    await app.run(`__pill.the().usageSettings(${J({ op: "price", model, tier: 0, from: "2025-06-01", usd_in: 1.25, usd_out: 5 })}).then(() => true)`);
    const owns = () => app.run(`__pill.the().usageSettings().then((s) => s.prices.filter((p) => p.model === ${J(model)} && (p.tier ?? 0) === 0).map((p) => p.from).sort())`);
    assert.deepEqual(await owns(), ["2025-06-01"]);
    // Every write is noted, and a drop waits to be let through or refused.
    await app.run(`(() => { const p = __pill.the(), o = p.usageSettings.bind(p); window.__writes = []; window.__drop = null; p.usageSettings = (c) => { if (c) window.__writes.push([c.op, c.from]); if (c?.op !== 'drop_price') return o(c); return new Promise((go, no) => (window.__drop = { go, no })).then(() => o(c)); }; return true; })()`);
    await openPage(app, "prices");
    const list = `document.querySelector('.us-page .r5p')`;
    const ed = `${list}.querySelector('form.r5p-ed')`;
    await app.until(`(${list}?.querySelectorAll('.r5p-pick').length ?? 0) > 0`, 20_000);
    await app.run(typeIn(`${list}.querySelector('.r5p-q input')`, model));
    const row = `[...${list}.querySelectorAll('.r5p-row')].find((r) => r.querySelector('.r5p-own'))`;
    await app.until(`!!${row}`, 15_000);
    // Every problem said in the list, however briefly: each is a node put in as it is said.
    await app.run(`(() => { window.__said = []; const note = (n) => { for (const e of n.nodeType === 1 ? [...(n.matches('.why') ? [n] : []), ...n.querySelectorAll('.why')] : []) window.__said.push(e.textContent.trim()); }; new MutationObserver((ms) => { for (const m of ms) { m.addedNodes.forEach(note); const at = m.target.nodeType === 3 ? m.target.parentElement : m.target; if (at?.closest('.why')) window.__said.push(at.closest('.why').textContent.trim()); } }).observe(${list}, { childList: true, subtree: true, characterData: true }); return true; })()`);
    const drawn = () => app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => r(true), 50))))`);
    const whys = () => app.run(`[...${ed}.querySelectorAll('.why')].map((e) => e.textContent.trim())`);
    const take = (name) => app.run(`(() => { const was = window.${name}; window.${name} = []; return was; })()`);
    const save = () => app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Save').click()`);
    /** The open price moved to start on `day` and saved, as far as its old day's drop, which waits. */
    const moveTo = async (day) => {
      await app.until(`!!${ed}`);
      assert.ok(await app.run(typeIn(`${ed}.querySelector('input[type=date]')`, day)));
      await save();
      await app.until(`!!window.__drop`, 20_000);
      // The new day has landed in the editor's own list, beside the old one still to be dropped.
      await app.until(`[...${ed}.querySelectorAll('.r5p-dd')].some((e) => e.textContent === ${J(day)})`);
      await drawn();
      assert.deepEqual(await whys(), [], "a problem said while the old day is being dropped");
      assert.ok(await app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Save').disabled`), "Save waits for the drop");
    };
    const answer = (how) => app.run(`(() => { const d = window.__drop; window.__drop = null; d.${how}; return true; })()`);

    // Refused: only why, and the editor is on the day the price now starts.
    await app.run(`${row}.querySelector('.r5p-pick').click()`);
    await moveTo("2025-07-01");
    assert.deepEqual(await take("__said"), [], "a problem flashed between the two writes");
    assert.deepEqual(await take("__writes"), [["price", "2025-07-01"], ["drop_price", "2025-06-01"]]);
    await answer("no(new Error(''))");
    const still = "Saved. The price from 2025-06-01 is still there";
    await app.until(`!!${ed}?.querySelector('.why') && ${ed}.querySelector('.r5p-dated li[aria-current=true] .r5p-dd')?.textContent === '2025-07-01'`);
    await drawn();
    assert.deepEqual(await whys(), [still]);
    assert.deepEqual([...new Set(await take("__said"))], [still], "nothing else was said on the way");
    assert.deepEqual(await app.run(`[${ed}.querySelector('input[type=date]').value, [...${ed}.querySelectorAll('.r5p-dd')].map((e) => e.textContent)]`), ["2025-07-01", ["2025-06-01", "2025-07-01"]]);
    // Save again: sent, and closed.
    await save();
    await app.until(`!${ed}`, 20_000);
    assert.deepEqual(await take("__writes"), [["price", "2025-07-01"]]);
    assert.deepEqual(await take("__said"), []);
    assert.deepEqual(await owns(), ["2025-06-01", "2025-07-01"]);

    // Let through: closed with nothing said, and the old day is gone.
    await app.run(`${row}.querySelector('.r5p-pick').click()`);
    await moveTo("2025-08-01");
    await answer("go()");
    await app.until(`!${ed}`, 20_000);
    await drawn();
    assert.deepEqual(await take("__said"), [], "a problem flashed as the move was saved");
    assert.deepEqual(await take("__writes"), [["price", "2025-08-01"], ["drop_price", "2025-07-01"]]);
    assert.deepEqual(await owns(), ["2025-06-01", "2025-08-01"]);

    // A day another own price starts on is still refused, before anything is sent.
    await app.run(`${row}.querySelector('.r5p-pick').click()`);
    await app.until(`!!${ed}`);
    assert.ok(await app.run(typeIn(`${ed}.querySelector('input[type=date]')`, "2025-06-01")));
    await save();
    await app.until(`!!${ed}?.querySelector('.why')`);
    assert.deepEqual(await whys(), ["Another price starts that day"]);
    assert.deepEqual(await take("__writes"), []);
  } finally {
    await app.close();
  }
});

test("Usage: a write still out when its editor is left never closes, reopens or blames the one opened since", { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const { drawn, kept, focusOn, typed } = priceTyping(app);
    const [a, b] = await app.run(`__pill.the().usageSettings().then((s) => s.models.filter((m) => Array.isArray(m) && m[0] && m[1]).slice(0, 2).map((m) => ({ id: m[0], name: m[1] })))`);
    // Both have an own price, so both are among the first rows.
    const put = (m, from) => app.run(`__pill.the().usageSettings(${J({ op: "price", model: m.id, tier: 0, from, usd_in: 1.25, usd_out: 5 })}).then(() => true)`);
    const prices = (m) => app.run(`__pill.the().usageSettings().then((s) => s.prices.filter((p) => p.model === ${J(m.id)} && (p.tier ?? 0) === 0).map((p) => [p.from, p.usdOut]).sort())`);
    const owns = async (m) => (await prices(m)).map(([from]) => from);
    await put(b, "2025-01-01");
    await holdWrites(app);
    await tickable(app);
    await openPage(app, "prices");
    const list = `document.querySelector('.us-page .r5p')`;
    const rowOf = (m) => `[...${list}.querySelectorAll('.r5p-row')].find((r) => r.querySelector('.r5p-name .one').textContent === ${J(m.name)})`;
    const edOf = (m) => `${rowOf(m)}?.querySelector('form.r5p-ed')`;
    const button = (m, words) => `[...(${edOf(m)}?.querySelectorAll('button') ?? [])].find((e) => e.textContent.trim() === ${J(words)})`;
    const pick = (m) => app.run(`(${rowOf(m)}.querySelector('.r5p-pick').click(), true)`);
    const day = (m) => app.run(`${edOf(m)}?.querySelector('input[type=date]')?.value`);
    const held = async () => {
      await app.until(`!!window.__write`, 20_000);
      await drawn();
    };

    /** What sends a write from A's open editor, as far as the one held (`holds`), which waits. A's latest price starts on `on`. */
    const holds = { "a price saved": "price" };
    const sends = {
      "a price saved": async (on) => {
        const out = `[...${edOf(a)}.querySelectorAll('.r5p-grid .r5p-f')].find((f) => f.querySelector('.kl').textContent.trim() === 'Output').querySelector('input')`;
        assert.ok(await app.run(typeIn(out, "6.5")));
        await app.run(`(${button(a, "Save")}.click(), true)`);
        return on;
      },
      "a start day moved": async (on) => {
        const to = `${on.slice(0, 8)}15`;
        assert.ok(await app.run(typeIn(`${edOf(a)}.querySelector('input[type=date]')`, to)));
        await app.run(`(${button(a, "Save")}.click(), true)`);
        return to;
      },
      "Reset to default": async (on) => {
        await app.run(`(${button(a, "Reset to default")}.click(), true)`);
        return on;
      },
      "a dated price removed": async (on) => {
        await app.run(`(${edOf(a)}.querySelector(${J(`button[aria-label="Remove the price from ${on}"]`)}).click(), true)`);
        return on;
      },
    };
    /** What the person does meanwhile: the model whose editor is open since. */
    const leaves = {
      "another model opened": async () => {
        await pick(b);
        return b;
      },
      "cancelled and opened again": async () => {
        await app.run(`(${button(a, "Cancel")}.click(), true)`);
        await app.until(`!${edOf(a)}`);
        await pick(a);
        return a;
      },
    };
    const answers = { refused: "no(new Error(''))", saved: "go()" };

    let round = 0;
    for (const [sent, send] of Object.entries(sends))
      for (const [left, leave] of Object.entries(leaves))
        for (const [how, said] of Object.entries(answers)) {
          const when = `${sent}, ${left}, then ${how}`;
          // Two own prices, both in force by now, the later one opened; each round's later than any left before it.
          const month = `${2025 + Math.floor(round / 12)}-${String((round % 12) + 1).padStart(2, "0")}`;
          round++;
          const early = `${month}-01`;
          const on = `${month}-05`;
          await put(a, early);
          await put(a, on);
          assert.ok((await tick(app)) > 0, "the page listens for usage ticks");
          await app.until(`(${rowOf(a)}?.querySelector('.r5p-sum').textContent ?? '').includes(${J(on)})`, 20_000);
          await pick(a);
          await app.until(`${edOf(a)}?.querySelector('input[type=date]')?.value === ${J(on)}`);
          await arm(app, holds[sent] ?? "drop_price");
          const now = await send(on);
          await held();
          const since = await leave();
          await focusOn(rowOf(since));
          await typed("4.2");
          const was = await day(since);
          if (since === a) assert.equal(was, now, `${when}: opened again on the day in force`);
          await answer(app, said);
          // Answered in full: Save can be pressed again, or (what must not be) the editor is gone.
          await app.until(`!${edOf(since)} || !${button(since, "Save")}.disabled`, 20_000);
          await drawn();
          await kept(rowOf(since), "4.2", when);
          assert.deepEqual(await app.run(`[...document.querySelectorAll('.us-page form.r5p-ed')].map((e) => e === ${edOf(since)})`), [true], `${when}: one editor open, the one opened since`);
          assert.deepEqual(await app.run(`[...document.querySelectorAll('.us-page .why')].map((e) => e.textContent.trim())`), [], `${when}: a problem of the editor left, said in the one opened since`);
          assert.equal(await day(since), was, `${when}: on the day it was opened on`);
          await typed("5");
          await kept(rowOf(since), "4.25", `${when}: typed on`);
          // The write itself did what it was asked, or nothing where it was refused.
          const days = await owns(a);
          if (sent === "a price saved") assert.deepEqual((await prices(a)).find(([from]) => from === on), [on, how === "refused" ? 5 : 6.5], `${when}: its price`);
          else if (how === "refused") assert.ok(days.includes(on), `${when}: its price is kept`);
          else if (sent === "Reset to default") assert.deepEqual(days, [], when);
          else assert.ok(!days.includes(on), `${when}: its price is gone`);
          await app.run(`(${button(since, "Cancel")}.click(), true)`);
          await app.until(`!document.querySelector('.us-page form.r5p-ed')`);
        }
    assert.deepEqual(await owns(b), ["2025-01-01"], "nothing typed was saved");
  } finally {
    await app.close();
  }
});

/** The page as in a browser with `moveBefore`, or (`moves` false) one without: WebKit, where a row that is moved is taken out and put back, and loses the focus. */
const moving = async (app, moves) => {
  assert.equal(await app.run(`typeof Element.prototype.moveBefore`), "function", "this Chrome has moveBefore");
  if (!moves) assert.equal(await app.run(`(delete Element.prototype.moveBefore, typeof document.body.moveBefore)`), "undefined");
};

for (const moves of [true, false]) test(`Usage: the last listed model's open price stays, with its field, text and focus, as another model's own price sorts above it, ${moves ? "with" : "without"} moveBefore`, { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const { drawn, kept, focusOn, typed } = priceTyping(app);
    await moving(app, moves);
    await tickable(app);
    // Once `__only` is set, the hub's reply as from one that knows no other models.
    await app.run(`(() => { const p = __pill.the(), o = p.usageSettings.bind(p); window.__only = null; p.usageSettings = (c) => o(c).then((s) => (window.__only ? { ...s, models: s.models.filter((m) => window.__only.includes(m[0])) } : s)); return true; })()`);
    await openPage(app, "prices");
    const list = `document.querySelector('.us-page .r5p')`;
    const names = () => app.run(`[...(${list}?.querySelectorAll('.r5p-pick .r5p-name .one') ?? [])].map((n) => n.textContent)`);
    const all = () => app.run(`${list}.querySelector('.r5p-all')?.textContent.trim() ?? null`);
    const rowAt = (name) => `[...${list}.querySelectorAll('.r5p-row')].find((r) => r.querySelector('.r5p-name .one').textContent === ${J(name)})`;
    await app.until(`${list}?.querySelectorAll('.r5p-pick').length === 12`, 20_000);
    /** The 12th row opened and typed in, then a model not listed given an own price elsewhere: what is listed then. */
    const pushed = async (text, when) => {
      const before = await names();
      const last = before[11];
      const other = await app.run(`__pill.the().usageSettings().then((s) => { const shown = ${J(before)}; const m = s.models.find((m) => !shown.includes(m[1])); return { id: m[0], name: m[1] }; })`);
      await app.run(`(${rowAt(last)}.querySelector('.r5p-pick').click(), true)`);
      await focusOn(rowAt(last));
      await typed(text);
      await app.run(`__pill.the().usageSettings(${J({ op: "price", model: other.id, tier: 0, from: "2020-01-01", usd_in: 7.25, usd_out: 9.5 })}).then(() => true)`);
      assert.ok((await tick(app)) > 0, "the page listens for usage ticks");
      await app.until(`!!${rowAt(other.name)}?.querySelector('.r5p-own')`, 20_000);
      await drawn();
      await kept(rowAt(last), text, when);
      await typed("5");
      await kept(rowAt(last), `${text}5`, `${when}, typed on`);
      const after = await names();
      assert.deepEqual([...after].sort(), [...before, other.name].sort(), `${when}: the rows before, and the one priced`);
      assert.equal(after.at(-1), last, `${when}: the open row is under the first 12`);
      return { last, other };
    };
    const cancel = async () => {
      await app.run(`([...${list}.querySelectorAll('form.r5p-ed button')].find((b) => b.textContent.trim() === 'Cancel').click(), true)`);
      await app.until(`${list}.querySelectorAll('.r5p-pick').length === 12`);
    };

    const { other } = await pushed("1.2", "many models");
    assert.equal((await names())[0], other.name, "an own price sorts first");
    assert.match((await all()) ?? "", /^Show all \d+$/, "more models than are listed");
    await cancel();

    // Thirteen models, all listed while the 13th is open: nothing more to show until it is closed.
    await app.run(`__pill.the().usageSettings().then((s) => { window.__only = [...new Set([...s.prices.map((p) => p.model), ...s.models.map((m) => m[0])])].slice(0, 13); return true; })`);
    await tick(app);
    await app.until(`${list}.querySelector('.r5p-all')?.textContent.trim() === 'Show all 13'`, 20_000);
    await pushed("3.4", "thirteen models");
    assert.equal(await all(), null, "Show all, with every model listed");
    await cancel();
    assert.equal(await all(), "Show all 13");
  } finally {
    await app.close();
  }
});

test("Usage: a model's price opened by its address keeps its field, its text and the focus as the pricing read lands", { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const { inputOf, drawn, kept, typed } = priceTyping(app);
    await holdPricing(app);
    await app.run(`(location.hash = '#/settings/models/prices/kimi-k3', true)`);
    const page = `document.querySelector('.us-page')`;
    // It opens with the focus in its first field, unasked.
    await app.until(`window.__held.length > 0 && !!${inputOf(page)} && document.activeElement === ${inputOf(page)}`, 20_000);
    assert.equal(await app.run(`${page}.querySelector('form.r5p-ed h3').textContent`), "kimi-k3");
    await app.run(`(window.__field = ${inputOf(page)}, true)`);
    await typed("0.0");
    await kept(page, "0.0", "typed while the pricing read is out");
    assert.equal(await app.run(`window.__landed.length`), 0, "the pricing read is still held");
    await letGo(app);
    assert.ok(await app.run(`window.__landed.every((r) => r.unpricedModels.includes('kimi-k3'))`), "the read that landed asks for the model's price");
    await drawn();
    await kept(page, "0.0", "the pricing read landed");
    await typed("5");
    await kept(page, "0.05", "typed on after the pricing read landed");
  } finally {
    await app.close();
  }
});

/** Model prices as `kimi-k3`, a used model the hub has no price for, comes and goes in its two lists. */
const crossing = (app) => {
  const page = `document.querySelector('.us-page')`;
  const uzp = `${page}?.querySelector('.uzp')`;
  const list = `${page}?.querySelector('.r5p')`;
  const unpricedRow = `[...(${uzp}?.querySelectorAll('.r5p-row') ?? [])].find((r) => r.querySelector('.u-row-n').textContent === 'kimi-k3')`;
  const pricedRow = `[...(${list}?.querySelectorAll('.r5p-row') ?? [])].find((r) => r.querySelector('.r5p-name .one').textContent === 'kimi-k3')`;
  const setPrice = () => app.run(`([...${unpricedRow}.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === 'Set a price for kimi-k3').click(), true)`);
  const pick = () => app.run(`(${pricedRow}.querySelector('.r5p-pick').click(), true)`);
  const press = (words) => app.run(`([...${page}.querySelectorAll('form.r5p-ed button')].find((b) => b.textContent.trim() === ${J(words)}).click(), true)`);
  /** Where each open editor is, whether the listed row says it is open, and every problem said. */
  const editors = () => app.run(`({ in: [...${page}.querySelectorAll('form.r5p-ed')].map((e) => (${unpricedRow}?.contains(e) ? 'unpriced' : ${pricedRow}?.contains(e) ? 'listed' : 'elsewhere')), expanded: ${pricedRow}?.querySelector('.r5p-pick').getAttribute('aria-expanded') ?? null, why: [...${page}.querySelectorAll('.why')].map((e) => e.textContent.trim()) })`);
  const cancel = async () => {
    await press("Cancel");
    await app.until(`!${page}.querySelector('form.r5p-ed')`);
  };
  /** Another device's change: written, and the settings read again. */
  const elsewhere = async (c) => {
    await app.run(`__pill.the().usageSettings(${J({ model: "kimi-k3", tier: 0, ...c })}).then(() => true)`);
    assert.ok((await tick(app)) > 0, "the page listens for usage ticks");
  };
  return { page, uzp, list, unpricedRow, pricedRow, setPrice, pick, press, editors, cancel, elsewhere };
};

test("Usage: a model with only a price that starts later, in both lists or one, opens one editor, in the list it was opened from", { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const { drawn } = priceTyping(app);
    const { page, unpricedRow, pricedRow, setPrice, pick, editors, elsewhere } = crossing(app);
    await holdPricing(app);
    await tickable(app);
    await openPage(app, "prices");
    await app.until(`!!${unpricedRow} && window.__held.length > 0`, 20_000);
    await landHeld(app);
    // Priced from 2099 on: listed for that price, and still among the unpriced until the pricing read is in.
    await elsewhere({ op: "price", from: "2099-01-01", usd_in: 1.5, usd_out: 6 });
    await app.until(`!!${pricedRow} && window.__held.length > 0`, 20_000);
    await drawn();
    assert.ok(await app.run(`!!${unpricedRow}`), "in both lists");
    assert.ok(await app.run(`[...${pricedRow}.querySelectorAll('.tag')].some((e) => e.textContent.trim() === 'Scheduled')`));

    await setPrice();
    await app.until(`!!${page}.querySelector('form.r5p-ed')`);
    await drawn();
    assert.deepEqual(await editors(), { in: ["unpriced"], expanded: "false", why: [] }, "opened by Set a price");
    await pick();
    await app.until(`!!${pricedRow}.querySelector('form.r5p-ed')`);
    await drawn();
    assert.deepEqual(await editors(), { in: ["listed"], expanded: "true", why: [] }, "opened by its row");
    await pick();
    await drawn();
    assert.deepEqual(await editors(), { in: [], expanded: "false", why: [] }, "closed by its row");

    // The pricing read in: the hub asks for no price of a model that has one, whenever it starts. No price is in force.
    await landHeld(app);
    await app.until(`!${unpricedRow}`, 20_000);
    await pick();
    await app.until(`!!${page}.querySelector('form.r5p-ed')`);
    await drawn();
    assert.deepEqual(await editors(), { in: ["listed"], expanded: "true", why: [] }, "opened by its row, in one list");
    assert.ok(!(await app.run(`!!${unpricedRow}`)), "opening it puts it back among the unpriced");
  } finally {
    await app.close();
  }
});

for (const moves of [true, false]) test(`Usage: a price being typed stays, with its field, text, focus and place, as a write from the editor left before moves its model to the other list, ${moves ? "with" : "without"} moveBefore`, { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const { drawn, kept, focusOn, typed } = priceTyping(app);
    const { page, list, unpricedRow, pricedRow, setPrice, pick, press, editors, cancel, elsewhere } = crossing(app);
    await moving(app, moves);
    await holdPricing(app);
    // The pricing read as from a hub with other models to price, before kimi-k3 and after it, and those in `__more`.
    await app.run(`(() => { const p = __pill.the(), o = p.read.bind(p); p.read = (n, a) => o(n, a).then((r) => (n === 'usage.dashboard' && r?.unpricedModels ? { ...r, unpricedModels: [...r.unpricedModels, 'acme-1', 'zeta-1', 'zeta-2', ...(window.__more ?? [])].sort() } : r)); return true; })()`);
    await holdWrites(app);
    await tickable(app);
    // The hub's reply as from one that knows only the models in `__only`: thirteen, one more than are listed at first.
    // Every write the page sends is noted (`__sent`).
    await app.run(`(() => { const p = __pill.the(), o = p.usageSettings.bind(p); window.__sent = []; p.usageSettings = (c) => (c && window.__sent.push(c.op), o(c)).then((s) => ({ ...s, models: s.models.filter((m) => !window.__only || window.__only.includes(m[0])) })); return o().then((s) => { window.__only = [...new Set(s.models.map((m) => m[0]))].slice(0, 13); return window.__only.length; }); })()`);
    await openPage(app, "prices");
    await app.until(`!!${unpricedRow} && ${list}?.querySelectorAll('.r5p-pick').length === 12 && window.__held.length > 0`, 20_000);
    await landHeld(app);
    await drawn();
    const showAll = () => app.run(`${list}.querySelector('.r5p-all')?.textContent.trim() ?? null`);
    assert.equal(await showAll(), "Show all 13");
    const field = (label) => `[...${page}.querySelectorAll('form.r5p-ed .r5p-grid .r5p-f')].find((f) => f.querySelector('.kl').textContent.trim() === ${J(label)}).querySelector('input')`;
    /** Where a row is in its list, and of how many. */
    const place = (row) => app.run(`(() => { const all = [...${row}.parentElement.children]; return [all.indexOf(${row}), all.length]; })()`);
    const one = async (where, when) => {
      const now = await editors();
      assert.deepEqual([now.in, now.why], [[where], []], when);
    };

    // Unpriced to priced: saved, cancelled and opened again while the save is out.
    assert.deepEqual(await place(unpricedRow), [1, 4]);
    await setPrice();
    await app.until(`!!${page}.querySelector('form.r5p-ed')`);
    assert.ok(await app.run(typeIn(field("Input"), "1.5")));
    assert.ok(await app.run(typeIn(field("Output"), "6")));
    await arm(app, "price");
    await press("Save");
    await app.until(`!!window.__write`, 20_000);
    await cancel();
    await setPrice();
    await focusOn(unpricedRow);
    await typed("4.2");
    await answer(app, "go()");
    await app.until(`!!${pricedRow} && window.__held.length > 0`, 20_000);
    await drawn();
    await kept(unpricedRow, "4.2", "saved, the pricing read still out");
    await one("unpriced", "saved, the pricing read still out: one editor");
    await landHeld(app);
    assert.ok(!(await app.run(`window.__landed.at(-1).unpricedModels.includes('kimi-k3')`)), "the read that landed asks for no price");
    await drawn();
    await kept(unpricedRow, "4.2", "saved, the pricing read in");
    await one("unpriced", "saved, the pricing read in: one editor");
    assert.deepEqual(await place(unpricedRow), [1, 4], "saved, the pricing read in: where it was");
    /**
     * More models to price. With some before the row kimi-k3 was under and one right after kimi-k3, Solid would take both
     * out where there is no `moveBefore` were it still right under that row: it goes one place on, and stays there.
     */
    const arrive = async (more, at, when) => {
      await app.run(`(window.__more = ${J(more)}, true)`);
      assert.ok((await tick(app)) > 0, "the page listens for usage ticks");
      await app.until(`window.__held.length > 0`, 20_000);
      await landHeld(app);
      await app.until(`[...${page}.querySelectorAll('.uzp .u-row-n')].some((n) => n.textContent === ${J(more.at(-1))})`, 20_000);
      await drawn();
      await kept(unpricedRow, "4.2", when);
      assert.deepEqual(await place(unpricedRow), at, `${when}: its place`);
      assert.equal(await app.run(`${unpricedRow}.previousElementSibling.querySelector('.u-row-n').textContent`), "lima-1", `${when}: under lima-1`);
    };
    await arrive(["aaa-0", "aab-0", "lima-1"], [4, 7], "two more above, one right below");
    await arrive(["aaa-0", "aab-0", "lima-1", "a-0"], [5, 8], "one more, above them all");
    await typed("5");
    await kept(unpricedRow, "4.25", "saved, typed on");
    // This editor was opened before that save landed: it does not replace the price saved, which it shows by its day.
    assert.ok(await app.run(typeIn(field("Output"), "6")));
    const ed = `${unpricedRow}.querySelector('form.r5p-ed')`;
    assert.equal(await app.run(`${ed}.querySelector('input[type=date]').value`), "2020-01-01");
    assert.deepEqual(await app.run(`[...${ed}.querySelectorAll('details[open] .r5p-dd')].map((e) => e.textContent)`), ["2020-01-01"], "the price saved is shown, unasked");
    await app.run(`(window.__sent = [], true)`);
    await press("Save");
    await app.until(`!!${ed}?.querySelector('.why')`);
    await drawn();
    assert.deepEqual((await editors()).why, ["Another price starts that day"]);
    assert.deepEqual(await app.run(`window.__sent`), [], "refused before anything is sent");
    await cancel();
    await drawn();
    assert.ok(!(await app.run(`!!${unpricedRow}`)), "closed: no longer among the unpriced");
    assert.match(await app.run(`${pricedRow}.querySelector('.r5p-sum').textContent`), /\$1\.5\b/, "listed on the price saved, not the one typed");

    /** Priced to unpriced: its only price reset, cancelled and opened again while the drop is out. Left open, typed in. */
    const dropped = async (when) => {
      await pick();
      await app.until(`!!${pricedRow}.querySelector('form.r5p-ed')`);
      await arm(app, "drop_price");
      await press("Reset to default");
      await app.until(`!!window.__write`, 20_000);
      await cancel();
      await pick();
      await focusOn(pricedRow);
      await typed("4.2");
      assert.equal((await place(pricedRow))[0], 0, `${when}: an own price sorts first`);
      await answer(app, "go()");
      await app.until(`${pricedRow}?.querySelector('.r5p-own') === null && window.__held.length > 0`, 20_000);
      await drawn();
      await kept(pricedRow, "4.2", `${when}: dropped, the pricing read still out`);
      await landHeld(app);
      await app.until(`!!${unpricedRow}`, 20_000);
      await drawn();
      await kept(pricedRow, "4.2", `${when}: dropped, the pricing read in`);
      await one("listed", `${when}: dropped, one editor`);
      assert.equal((await place(pricedRow))[0], 0, `${when}: dropped, where it was`);
      await typed("5");
      await kept(pricedRow, "4.25", `${when}: dropped, typed on`);
    };
    const closed = async (when) => {
      await cancel();
      await drawn();
      assert.deepEqual(await app.run(`[!!${pricedRow}, !!${unpricedRow}]`), [false, true], `${when}: closed, only among the unpriced`);
    };
    await dropped("many models");
    assert.equal(await showAll(), "Show all 13", "one of the thirteen is not listed: the open row is none of them");
    // A search that names it lists it, its field the same one; one that does not leaves it out.
    const search = (words) => app.run(typeIn(`${list}.querySelector('.r5p-q input')`, words));
    await search("kimi");
    await drawn();
    assert.deepEqual(await app.run(`[${list}.querySelectorAll('.r5p-pick').length, window.__field.isConnected, window.__field.value, !!${list}.querySelector('.u-set-none')]`), [1, true, "4.25", false]);
    await search("zzz");
    await drawn();
    assert.deepEqual(await app.run(`[${list}.querySelectorAll('.r5p-pick').length, !!${list}.querySelector('.u-set-none')]`), [0, true]);
    await search("");
    await app.until(`!!${pricedRow}?.querySelector('form.r5p-ed')`);
    await closed("many models");

    // The same where it is the only model listed: the section stays for it, and goes with it.
    await app.run(`(window.__only = [], true)`);
    await elsewhere({ op: "price", from: "2020-01-01", usd_in: 1.5, usd_out: 6 });
    await app.until(`${list}?.querySelectorAll('.r5p-pick').length === 1 && !!${pricedRow} && window.__held.length > 0`, 20_000);
    await landHeld(app);
    await app.until(`!${unpricedRow}`, 20_000);
    await dropped("the only model");
    // A search that leaves it out leaves the search box, still typed in.
    await app.run(`(window.__q = ${list}.querySelector('.r5p-q input'), true)`);
    await search("zzz");
    await drawn();
    assert.deepEqual(await app.run(`[window.__q.isConnected, document.activeElement === window.__q, window.__q.value, ${list}.querySelectorAll('.r5p-pick').length, !!${list}.querySelector('.u-set-none')]`), [true, true, "zzz", 0, true]);
    await search("");
    await app.until(`!!${pricedRow}?.querySelector('form.r5p-ed')`);
    await closed("the only model");
    assert.ok(!(await app.run(`!!${list}`)), "no model to list");
  } finally {
    await app.close();
  }
});

for (const moves of [true, false]) test(`Usage: a listed model's price being typed stays, with its field, text, focus and place, as its own price dropped or set sorts it elsewhere, ${moves ? "with" : "without"} moveBefore`, { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const { drawn, kept, focusOn, typed } = priceTyping(app);
    const { page, list, press, cancel } = crossing(app);
    await moving(app, moves);
    await holdWrites(app);
    await tickable(app);
    await openPage(app, "prices");
    await app.until(`${list}?.querySelectorAll('.r5p-pick').length === 12`, 20_000);
    const names = () => app.run(`[...${list}.querySelectorAll('.r5p-pick .r5p-name .one')].map((n) => n.textContent)`);
    const rowOf = (m) => `[...${list}.querySelectorAll('.r5p-row')].find((r) => r.querySelector('.r5p-name .one').textContent === ${J(m.name)})`;
    const own = (m) => `!!${rowOf(m)}?.querySelector('.r5p-own')`;
    const pick = async (m) => {
      await app.run(`(${rowOf(m)}.querySelector('.r5p-pick').click(), true)`);
      await app.until(`!!${rowOf(m)}.querySelector('form.r5p-ed')`);
    };
    /** Another device's change: written, and the settings read again. */
    const elsewhere = async (m, c) => {
      await app.run(`__pill.the().usageSettings(${J({ model: m.id, tier: 0, from: "2020-01-01", ...c })}).then(() => true)`);
      assert.ok((await tick(app)) > 0, "the page listens for usage ticks");
    };
    const price = { op: "price", usd_in: 7.25, usd_out: 9.5 };
    /** What is typed in the model's open editor is left alone, in the row at `at`, and can be typed on; then closed. */
    const stays = async (m, at, when) => {
      await drawn();
      await kept(rowOf(m), "4.2", when);
      assert.equal((await names()).indexOf(m.name), at, `${when}: where it was`);
      await typed("5");
      await kept(rowOf(m), "4.25", `${when}, typed on`);
      assert.deepEqual(await app.run(`[...${page}.querySelectorAll('.why')].map((e) => e.textContent.trim())`), [], when);
      await cancel();
      await drawn();
    };

    // By name, none with an own price: the ninth, and one that sorts past the twelve listed.
    const byName = await names();
    assert.equal(await app.run(`${list}.querySelectorAll('.r5p-own').length`), 0);
    const [ninth, past] = await app.run(`__pill.the().usageSettings().then((s) => { const shown = ${J(byName)}; return [s.models.find((m) => m[1] === shown[8]), s.models.find((m) => !shown.includes(m[1]))].map((m) => ({ id: m[0], name: m[1] })); })`);

    // Dropped by a write from the editor left before: it sorts ninth, once closed.
    await elsewhere(ninth, price);
    await app.until(own(ninth), 20_000);
    assert.equal((await names())[0], ninth.name, "an own price sorts first");
    await pick(ninth);
    await arm(app, "drop_price");
    await press("Reset to default");
    await app.until(`!!window.__write`, 20_000);
    await cancel();
    await pick(ninth);
    await focusOn(rowOf(ninth));
    await typed("4.2");
    await answer(app, "go()");
    await app.until(`!!${rowOf(ninth)} && !${own(ninth)}`, 20_000);
    await stays(ninth, 0, "dropped, to sort ninth");
    assert.deepEqual(await names(), byName, "closed: by name again");

    // Dropped by another device: it sorts past the twelve, and is not listed once closed.
    await elsewhere(past, price);
    await app.until(own(past), 20_000);
    await pick(past);
    await focusOn(rowOf(past));
    await typed("4.2");
    await elsewhere(past, { op: "drop_price" });
    await app.until(`!!${rowOf(past)} && !${own(past)}`, 20_000);
    await stays(past, 0, "dropped, to sort past those listed");
    assert.deepEqual(await names(), byName, "closed: no longer among those listed");

    // Set by another device: it sorts first, once closed.
    await pick(ninth);
    await focusOn(rowOf(ninth));
    await typed("4.2");
    await elsewhere(ninth, price);
    await app.until(own(ninth), 20_000);
    await stays(ninth, 8, "set, to sort first");
    assert.deepEqual(await names(), [ninth.name, ...byName.filter((n) => n !== ninth.name)], "closed: first");
    assert.ok(await app.run(own(ninth)));
  } finally {
    await app.close();
  }
});

test("Usage: a listed model's open price is where it was once a search for it is cleared, with the first models listed or all", { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const { drawn, focusOn, typed } = priceTyping(app);
    const { list, cancel } = crossing(app);
    await openPage(app, "prices");
    await app.until(`${list}?.querySelectorAll('.r5p-pick').length === 12`, 20_000);
    const names = () => app.run(`[...${list}.querySelectorAll('.r5p-pick .r5p-name .one')].map((n) => n.textContent)`);
    const rowOf = (name) => `[...${list}.querySelectorAll('.r5p-row')].find((r) => r.querySelector('.r5p-name .one').textContent === ${J(name)})`;
    const search = async (words) => {
      assert.ok(await app.run(typeIn(`${list}.querySelector('.r5p-q input')`, words)));
      await drawn();
    };
    const openOn = async (name) => {
      await app.run(`(${rowOf(name)}.querySelector('.r5p-pick').click(), true)`);
      await focusOn(rowOf(name));
      await typed("4.2");
    };
    /** Its name typed in the search a part at a time, then cleared: every row is where it was, what is typed is kept. */
    const searched = async (name, when) => {
      const before = await names();
      for (const n of [1, Math.ceil(name.length / 2), name.length]) await search(name.slice(0, n));
      const found = await names();
      assert.ok(found.includes(name) && found.length < before.length, `${when}: found among fewer`);
      await search("");
      assert.deepEqual(await names(), before, `${when}: where it was`);
      assert.deepEqual(await app.run(`[window.__field.isConnected, window.__field.value, ${rowOf(name)}.contains(window.__field)]`), [true, "4.2", true], `${when}: still open, as typed`);
    };

    const first = await names();
    for (const i of [3, 8]) {
      await openOn(first[i]);
      await searched(first[i], `row ${i} of the first`);
      await cancel();
    }

    // One that sorts past the first, opened from a search: under them once it is cleared.
    const past = await app.run(`__pill.the().usageSettings().then((s) => s.models.find((m) => !${J(first)}.includes(m[1]))[1])`);
    await search(past);
    await openOn(past);
    await search("");
    assert.deepEqual(await names(), [...first, past], "past the first: under them");
    await cancel();
    await drawn();

    await app.run(`(${list}.querySelector('.r5p-all').click(), true)`);
    await app.until(`${list}.querySelectorAll('.r5p-pick').length > 12`);
    const every = await names();
    for (const i of [8, every.length - 2]) {
      await openOn(every[i]);
      await searched(every[i], `row ${i} of all`);
      await cancel();
    }
  } finally {
    await app.close();
  }
});

test("Usage: a priced model's price opened by its address waits for the settings, then opens in its row on its rates", { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
    const { inputOf, drawn } = priceTyping(app);
    const m = await app.run(`__pill.the().usageSettings().then((s) => { const m = s.models.find((m) => /^[\\w.-]+$/.test(m[0]) && m[3]?.[0] > 0); return { id: m[0], name: m[1], rate: m[3][0] }; })`);
    await app.run(`(() => { const p = __pill.the(), o = p.usageSettings.bind(p); window.__reads = []; p.usageSettings = (c) => new Promise((r) => (window.__reads ? window.__reads.push(r) : r())).then(() => o(c)); return true; })()`);
    await app.run(`(location.hash = ${J(`#/settings/models/prices/${m.id}`)}, true)`);
    const page = `document.querySelector('.us-page')`;
    await app.until(`${page}?.querySelector('#us-t')?.textContent.trim() === 'Model prices' && window.__reads.length > 0`, 20_000);
    await drawn();
    assert.equal(await app.run(`${page}.querySelectorAll('form.r5p-ed').length`), 0, "nothing to edit before its price is known");
    await app.run(`(() => { const held = window.__reads; window.__reads = null; for (const go of held) go(); return true; })()`);
    const row = `[...(${page}?.querySelectorAll('.r5p .r5p-row') ?? [])].find((r) => r.querySelector('.r5p-name .one').textContent === ${J(m.name)})`;
    await app.until(`!!${inputOf(row)} && document.activeElement === ${inputOf(row)}`, 20_000);
    await drawn();
    assert.equal(await app.run(`${inputOf(row)}.value`), String(m.rate));
    assert.equal(await app.run(`${page}.querySelectorAll('form.r5p-ed').length`), 1);
    assert.ok(!(await app.run(`[...${page}.querySelectorAll('.uzp .u-row-n')].some((e) => e.textContent === ${J(m.name)} || e.textContent === ${J(m.id)})`)), "a priced model among the unpriced");
  } finally {
    await app.close();
  }
});

test("Usage in a comma locale (de-DE): a comma is the decimal separator, full-width digits type too, and the price saves exactly", { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await inLocale(app, "de-DE");
    // On a phone Settings opens on its list of areas: Models, then its row "Model prices".
    await app.run(`window.__pill.openSystem()`);
    const areaRow = `[...document.querySelectorAll('.us-main button, .us-main a')].find((b) => b.querySelector('.u-row-n, .us-row-n')?.textContent.trim() === 'Models')`;
    await app.until(`location.hash === '#/settings' && !!${areaRow}`, 20_000);
    await app.run(`${areaRow}.click()`);
    await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === 'Models'`, 20_000);
    const pricesRow = `[...document.querySelectorAll('.us-page button.u-row')].find((b) => b.querySelector('.u-row-n')?.textContent.trim() === 'Model prices')`;
    await app.until(`!!${pricesRow}`);
    await app.run(`${pricesRow}.click()`);
    await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === 'Model prices'`);
    const part = `document.querySelector('.us-page .uzp')`;
    await app.until(`[...(${part}?.querySelectorAll('li .u-row-n') ?? [])].some((b) => b.textContent === 'kimi-k3')`, 20_000);
    await app.run(`[...${part}.querySelectorAll('button')].find((b) => b.getAttribute('aria-label') === 'Set a price for kimi-k3').click()`);
    const ed = `${part}.querySelector('form.r5p-ed')`;
    await app.until(`!!${ed}`);
    const field = (label) => `[...${ed}.querySelector('.r5p-grid').querySelectorAll('.r5p-f')].find((f) => f.querySelector('.kl').textContent.trim() === ${J(label)}).querySelector('input')`;
    const typeKeys = async (input, steps) => {
      await app.run(`(() => { const e = ${input}; e.focus(); e.select(); return true; })()`);
      if (await app.run(`${input}.value`)) await press(app, "Backspace");
      let was = "";
      for (const want of steps) {
        const key = want.slice(was.length);
        await press(app, key);
        await sleep(40);
        assert.equal(await app.run(`${input}.value`), want, `typed ${J(was)} then ${key}`);
        was = want;
      }
    };
    await typeKeys(field("Input"), ["0", "0,", "0,0", "0,05"]);
    // Full-width, as a CJK IME types them: read as 2,5.
    await typeKeys(field("Output"), ["２", "２，", "２，５"]);
    // A dot still works where the comma is the separator.
    await typeKeys(field("Cache read"), ["0", "0.", "0.2", "0.25"]);
    // Two separators are refused, in words.
    await typeKeys(field("Cache write"), ["1", "1.", "1.0", "1.00", "1.000", "1.000,", "1.000,5"]);
    await app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Save').click()`);
    await app.until(`${ed}?.querySelector('.why')?.textContent.trim() === 'Write each rate as a number, like 2.5'`);
    assert.equal(await app.run(`${field("Cache write")}.getAttribute('aria-invalid')`), "true");
    await typeKeys(field("Cache write"), ["0", "0,", "0,0", "0,00", "0,005"]);
    await app.run(`[...${ed}.querySelectorAll('details.r5p-more')].forEach((d) => (d.open = true))`);
    await app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Add window').click()`);
    const mul = `${ed}.querySelector('.r5p-mul input')`;
    await app.until(`${mul}?.value === '1.5'`);
    await typeKeys(mul, ["1", "1,", "1,2", "1,25"]);
    assert.deepEqual(await app.run(`[${field("Input")}.value, ${field("Output")}.value, ${field("Cache read")}.value, ${field("Cache write")}.value]`), ["0,05", "２，５", "0.25", "0,005"]);
    await app.run(`[...${ed}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Save').click()`);
    await app.until(`!${part} || ![...${part}.querySelectorAll('li .u-row-n')].some((b) => b.textContent === 'kimi-k3')`, 20_000);
    const got = await app.run(`__pill.the().usageSettings().then((s) => s.prices.find((p) => p.model === 'kimi-k3' || p.model === [...(s.models ?? [])].find((m) => m[1] === 'kimi-k3')?.[0]))`);
    assert.ok(got, "the own price is kept");
    assert.deepEqual([got.usdIn, got.usdOut, got.usdCacheRead, got.usdWriteShort, got.usdWriteLong], [0.05, 2.5, 0.25, 0.005, 0.005]);
    assert.equal(got.peakWindows[0].multiplier, 1.25);
  } finally {
    await app.close();
  }
});

/** Every command the page sends, kept in `window.__sent` and passed on to the hub as it is. */
const RECORD = `(() => {
  if (window.__sent) return true;
  const p = __pill.the();
  window.__sent = [];
  const send = p.send.bind(p);
  p.send = (name, args, opts) => (window.__sent.push({ name, args }), send(name, args, opts));
  return true;
})()`;
const REMOVED = ["account.prioritize_unlock", "workspace.set_routing", "workspace.set_api_routing", "account.set_order", "account.set_cap"];

test("Models: an API provider by preset (fixed base URL, wire, key link), a custom one refused on its base URL, its models, and Claude Code put on it", { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.run(RECORD);
    // Harnesses and the API providers are Models' page now (UNIFIED_SPEC 7.12, Models); "Add provider" is its page.
    await openPage(app, "models");
    const addButton = `[...document.querySelectorAll('.us-page .u-set-head-act button')].find((b) => b.textContent.trim() === 'Add provider')`;
    const title = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
    const pick = async (name) => {
      await app.until(`!!${addButton}`, 15_000);
      await app.run(`${addButton}.click()`);
      await app.until(`[...document.querySelectorAll('.us-page .acx-add li.acx-preset .u-row-n')].some((b) => b.textContent.trim() === ${J(name)})`);
      await app.run(`[...document.querySelectorAll('.us-page .acx-add li.acx-preset button.u-row')].find((o) => o.querySelector('.u-row-n').textContent.trim() === ${J(name)}).click()`);
    };
    /** Back from a preset's form is to the presets, on the one it was; Cancel there is to Models. */
    const leave = async (form, preset) => {
      await app.run(`[...${form}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Back').click()`);
      await app.until(`!!document.activeElement?.closest('.us-page .acx-add li.acx-preset[data-preset=${preset}]')`);
      assert.equal(await app.run(`location.hash`), "#/settings/models/provider/add");
      await app.run(`[...document.querySelectorAll('.us-page .acx-add button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
      await app.until(`location.hash === '#/settings/models'`);
    };
    // The presets as the hub lists them, and no subscription among them: a sign-in is a harness's own.
    await app.until(`!!${addButton}`, 15_000);
    await app.run(`${addButton}.click()`);
    await app.until(`location.hash === '#/settings/models/provider/add'`);
    await app.until(`[...document.querySelectorAll('.us-page .acx-add [aria-label="API providers"] li.acx-preset .u-row-n')].length >= 5`);
    const presets = await app.run(`[...document.querySelectorAll('.us-page .acx-add [aria-label="API providers"] li.acx-preset .u-row-n')].map((b) => b.textContent.trim())`);
    assert.deepEqual(presets, ["Anthropic API", "OpenAI API", "OpenRouter", "OpenCode Zen", "Meta API", "Custom"]);
    assert.equal(await app.run(`document.querySelector('.us-page .acx-add [aria-label="Subscriptions"]')`), null);
    assert.equal(await app.run(title), "Add provider");
    await app.run(`[...document.querySelectorAll('.us-page .acx-add button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
    await app.until(`location.hash === '#/settings/models'`);

    // OpenRouter: its base URL is fixed (said under its name, no field), it speaks two wires, its keys page is linked,
    // and no models are asked for: they are picked once it is added.
    await pick("OpenRouter");
    const or = `document.querySelector('.us-page form[aria-label="Add OpenRouter"]')`;
    await app.until(`!!${or}`);
    const row = (label) => `[...${or}.querySelectorAll('.stfr')].find((r) => r.querySelector('.kl')?.textContent.trim() === ${J(label)})`;
    assert.equal(await app.run(`!!${row("Base URL")}`), false);
    assert.equal(await app.run(`${or}.querySelector('.acx-at').textContent.trim()`), "openrouter.ai/api");
    assert.deepEqual(await app.run(`[...${row("Format")}.querySelectorAll('option')].map((o) => o.textContent.trim().split(/\\s+/).join(' '))`), ["Anthropic Messages /v1/messages", "OpenAI Responses /v1/responses"]);
    assert.equal(await app.run(`${row("API key")}.querySelector('a').href.startsWith('https://openrouter.ai')`), true);
    assert.equal(await app.run(`${row("API key")}.querySelector('input').type`), "password");
    assert.equal(await app.run(`!!${row("Models")}`), false);
    assert.ok(!BAD.test(await app.run(`${or}.textContent`)));
    await leave(or, "openrouter");

    // Custom (a self-hosted router or cliproxyapi): an http base URL to another host is refused on that field, before anything is sent.
    await pick("Custom");
    const cu = `document.querySelector('.us-page form[aria-label="Add Custom"]')`;
    await app.until(`!!${cu}`);
    const crow = (label) => `[...${cu}.querySelectorAll('.stfr')].find((r) => r.querySelector('.kl')?.textContent.trim() === ${J(label)})`;
    assert.ok(await app.run(typeIn(`${crow("Name")}.querySelector('input')`, "Router")));
    assert.ok(await app.run(typeIn(`${crow("Base URL")}.querySelector('input')`, "http://api.example.com")));
    assert.ok(await app.run(typeIn(`${crow("API key")}.querySelector('input')`, "sk-test")));
    await app.run(`${cu}.requestSubmit()`);
    await app.until(`${crow("Base URL")}?.nextElementSibling?.classList.contains('why')`);
    assert.match(await app.run(`${crow("Base URL")}.nextElementSibling.textContent`), /https:\/\//);
    assert.ok(!rows(app.hub, "account").some((a) => a.name === "Router"), "a refused provider was added");
    await leave(cu, "custom");

    // A provider the hub has (added without a trial): its row opens its own page (never in place) to its wire and the
    // harnesses on it, tests and lists its models.
    cmd(app.hub, "api_provider.add", { name: "Zen", preset: "opencode", wire: "anthropic", models: { "claude-sonnet-5-5": "" }, harnesses: ["opencode"], verify: false, key: "sk-zen-test" });
    const zenRow = `document.querySelector('.us-page ul[aria-label=Providers] li[data-provider="Zen"] .u-row')`;
    await app.until(`!!${zenRow}`, 15_000);
    assert.equal(await app.run(`document.querySelectorAll('.us-page ul[aria-label=Providers] [aria-expanded]').length`), 0, "a provider row unfolds in place");
    assert.equal(await app.run(`${zenRow}.lastElementChild.classList.contains('u-row-e') && ${zenRow}.lastElementChild.lastElementChild.classList.contains('u-row-c')`), true, "the chevron ends the row");
    await app.run(`${zenRow}.click()`);
    await app.until(`${title} === 'Zen' && location.hash === '#/settings/models/provider/Zen'`);
    // The provider's page is a ledger (Wave C, #13007): its column, a row a fact.
    const zen = `document.querySelector('.us-page .u-set-models.acx')`;
    await app.until(`!!${zen}`);
    const kv = await app.run(`Object.fromEntries([...${zen}.querySelectorAll('.acx-prov .acx-rows > li')].map((k) => [k.querySelector('.u-row-n')?.textContent.trim(), k.querySelector('.u-row-e')?.textContent.trim() ?? '']))`);
    assert.equal(kv["Format"], "Anthropic Messages", J(kv));
    assert.equal(kv["Harnesses"], "None", "no harness runs on it yet");
    assert.ok(await app.run(`[...${zen}.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Test connection')`));
    assert.ok(await app.run(`[...${zen}.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Change key')`));
    // Its model, on, custom, with a toggle; one added by hand with its capabilities.
    await app.until(`[...${zen}.querySelectorAll('.acx-m .u-row-n')].some((n) => n.textContent === 'claude-sonnet-5-5')`);
    assert.equal(await app.run(`${zen}.querySelector('.acx-m .acx-src').textContent`), "Custom");
    await app.run(typeIn(`${zen}.querySelector('.acx-addm .acx-ar input')`, "zen-mini"));
    await app.until(`!!${zen}.querySelector('.acx-addm details')`);
    await app.run(`${zen}.querySelector('.acx-addm details').open = true`);
    await app.run(`${zen}.querySelector('.acx-addm .acx-cap [role=switch]')?.click()`);
    await app.run(`${zen}.querySelector('.acx-addm').requestSubmit()`);
    assert.ok(await settle(() => !!rows(app.hub, "account").find((a) => a.name === "Zen")?.catalog?.models?.["zen-mini"]), "the hand-added model is in the catalog");
    await app.until(`[...${zen}.querySelectorAll('.acx-m .u-row-n')].some((n) => n.textContent === 'zen-mini')`);
    await app.run(`[...${zen}.querySelectorAll('.acx-m')].find((m) => m.querySelector('.u-row-n').textContent === 'zen-mini').querySelector('[role=switch]').click()`);
    assert.ok(await settle(() => rows(app.hub, "account").find((a) => a.name === "Zen")?.catalog?.models?.["zen-mini"]?.enabled === false));
    // Each model of an API provider's has the button that changes its capabilities in place (`provider_model_picker`), closed.
    // What it offers there (PDFs, audio and video too: `multimodal_input_controls`): multimodal-live.test.mjs.
    assert.deepEqual(await app.run(`[...${zen}.querySelectorAll('.acx-m')].filter((m) => m.querySelectorAll('button[aria-label^="Capabilities of"][aria-expanded=false]').length !== 1).map((m) => m.dataset.model)`), []);
    assert.equal(await app.run(`document.querySelectorAll('.us-page .acx-edit').length`), 0);

    // Claude Code on Zen: its page, API Provider, Zen picked. The hub is told with harness.set_auth and keeps it.
    const back = `[...document.querySelectorAll('.us-page .u-bar .u-cr-a')].find((e) => e.textContent.trim() === 'Models')`;
    await app.until(`!!${back}`);
    await app.run(`${back}.click()`);
    await app.until(`${title} === 'Models'`);
    const ccRow = `[...document.querySelectorAll('.us-page ul[aria-label=Harnesses] li[data-harness] .u-row')].find((b) => b.querySelector('.u-row-n')?.textContent === 'Claude')`;
    await app.until(`!!${ccRow}`);
    await app.run(`${ccRow}.click()`);
    await app.until(`${title} === 'Claude'`);
    const seg = `document.querySelector('.us-page .hx-seg')`;
    await app.until(`!!${seg}`);
    assert.deepEqual(await app.run(`[...${seg}.querySelectorAll('[data-slot=segmented-control-item]')].map((b) => b.textContent.trim())`), ["Account", "API Provider"]);
    await app.run(`[...${seg}.querySelectorAll('[data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'API Provider').click()`);
    const select = `document.querySelector('.us-page .hx-api select')`;
    await app.until(`!!${select}`);
    // Claude Code's providers speak Anthropic: Zen is offered, the seeded OpenRouter (OpenAI's Responses) is not.
    const offered = await app.run(`[...${select}.options].filter((o) => o.value).map((o) => o.value)`);
    assert.ok(offered.includes("Zen") && !offered.includes("OpenRouter"), J(offered));
    await app.run(`(() => { const s = ${select}; s.value = 'Zen'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await app.until(`window.__sent.some((c) => c.name === 'harness.set_auth')`);
    assert.deepEqual(await app.run(`window.__sent.find((c) => c.name === 'harness.set_auth').args`), { harness: "claude-code", mode: "api", provider: "Zen" });
    assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.routing?.harnesses?.["claude-code"]?.provider === "Zen"), J(rows(app.hub, "workspace")[0]?.routing));
    await app.run(`${back}.click()`);
    await app.until(`${title} === 'Models'`);
    // The harness's row ends in its source.
    await app.until(`['API: OpenCode Zen', 'API: Zen'].includes(${ccRow}?.querySelector('.u-row-e .u-set-v')?.textContent)`, 15_000);

    const sent = await app.run(`window.__sent.map((c) => c.name)`);
    assert.deepEqual(sent.filter((n) => REMOVED.includes(n)), [], "a removed command was sent");
    assert.ok(!BAD.test(await app.run(`${PAGE}.textContent`)), "a mid-dot or a dash on Models");
    assert.ok(!JSON.stringify(rows(app.hub, "account")).includes("sk-zen-test"), "the key's value is in the record");
  } finally {
    await app.close();
  }
});


test("General and Models: naming threads auto-selects in words, the system's own work is naming alone, versions are a dropdown with Latest first", { skip: !live && "needs pill-hub and CHROME" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    // System's rows are General's now, and the system's own work is Models' section "Defaults" (UNIFIED_SPEC 7.12).
    await openPage(app, "models");
    const defaults = `[...document.querySelectorAll('.us-page section.u-sec')].find((s) => s.querySelector('h2')?.textContent.trim() === 'Defaults')`;
    await app.until(`!!${defaults} && ${defaults}.querySelectorAll('.u-row-n').length === 2`, 15_000);
    assert.deepEqual(await app.run(`[...${defaults}.querySelectorAll('.u-row-n')].map((n) => n.textContent.trim())`), ["Default model", "Naming threads"], "the system's own work");
    const naming = `[...${defaults}.querySelectorAll('.u-row')].find((r) => r.querySelector('.u-row-n')?.textContent.trim() === 'Naming threads')`;
    const modelsText = await app.run(`${PAGE}.textContent`);
    for (const gone of ["Judging actions", "Decisions", "Cleaning up", "Voice transcription"]) assert.ok(!modelsText.includes(gone), `${gone} still on Models`);
    // Back to Auto empties the effort and harness set before, so the job picks its own again.
    const titles = rows(app.hub, "role").find((r) => r.built_in === "titles");
    if (titles) {
      cmd(app.hub, "role.update", { role: titles.id, effort: "high" });
      assert.ok(await settle(() => rows(app.hub, "role").find((r) => r.id === titles.id)?.effort === "high"));
      cmd(app.hub, "role.update", { role: titles.id, model: "auto", clear: ["harness", "effort"] });
      assert.ok(await settle(() => {
        const r = rows(app.hub, "role").find((x) => x.id === titles.id);
        return r?.model === "auto" && !r?.effort && !r?.harness;
      }), J(rows(app.hub, "role").find((r) => r.id === titles.id)));
      const read = await app.run(`__pill.the().read("settings.defaults", {}).then((d) => d.naming_model)`);
      assert.equal(read.effort_set ?? null, null, J(read));
      assert.equal(read.is_auto, true, J(read));
      // The row says so in a word.
      await app.until(`${naming}?.querySelector('.u-row-e .u-set-v')?.textContent === 'Auto'`, 15_000);
    }
    // General: the time zone offers this device's zone, then Auto-detect (System), and no job of the system's own is listed there.
    await openPage(app, "general");
    const generalText = await app.run(`${PAGE}.textContent`);
    for (const gone of ["Judging actions", "Decisions", "Cleaning up", "Voice transcription"]) assert.ok(!generalText.includes(gone), `${gone} on General`);
    const tz = `[...document.querySelectorAll('.us-page button.us-row')].find((b) => b.querySelector('.us-row-n')?.textContent.trim() === 'Time zone')`;
    await app.until(`!!${tz} && !${tz}.disabled`, 15_000);
    await app.run(`${tz}.click()`);
    const zones = `document.querySelector('[role=dialog] [role=radiogroup][aria-label="Time zone"]')`;
    await app.until(`!!${zones}?.querySelector('[role=radio]')`);
    assert.equal(await app.run(`${zones}.querySelector('[role=radio] .us-row-tag')?.textContent.trim()`), "This device", "this device's zone first");
    assert.equal(await app.run(`${zones}.querySelectorAll('[role=radio] .us-row-n')[1]?.textContent.trim()`), "Auto-detect (System)", "then Auto-detect");
    await app.run(`document.querySelector('[role=dialog] button[aria-label=Close]').click()`);
    await app.until(`!${zones}`);
    // Models: the list holds rows alone; an installed harness's page says each machine's version, with no select (#25848).
    await openPage(app, "models");
    const harnessRows = `document.querySelectorAll('.us-page ul[aria-label=Harnesses] li[data-harness] .u-row')`;
    await app.until(`${harnessRows}.length > 0`, 15_000);
    assert.equal(await app.run(`document.querySelectorAll('.us-page ul[aria-label=Harnesses] select').length`), 0, "a version select on the list");
    await app.run(`${harnessRows}[0].click()`);
    await app.until(`!!document.querySelector('.us-page .hx-ver')`, 15_000);
    assert.equal(await app.run(`document.querySelectorAll('.us-page .hx-ver select').length`), 0, "a version select");
    assert.equal(await app.run(`document.querySelectorAll('.us-page .hx-ver input').length`), 0, "a typed version field");
    const harnText = await app.run(`${PAGE}.textContent`);
    assert.ok(!BAD.test(harnText), harnText);
  } finally {
    await app.close();
  }
});
