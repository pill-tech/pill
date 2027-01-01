// Unified UX, Stage 3 wave U1-B2 (UNIFIED_SPEC 7.1, 7.13, 9; slices S10 and S11): the Usage screen on one geometry,
// and What's new, the three update notices and the first sync. The page's arithmetic is run (`usage/price.ts`); the
// wiring and the stylesheets are read as source, as the app's other unit tests read them. No page is opened.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
// Usage and Settings are read as the English they say; the shell is read with its keys.
const source = (path) => ((text) => (/^(?:usage|settings)\//.test(path) ? asEnglish(text) : text))(readFileSync(resolve(SRC, path), "utf8"));
// Its re-pricing helpers are @pill/sync's, which nothing here calls.
const P = await load("usage/price", { "@pill/sync": "const rateFor = () => null, valueOf = () => ({});" });

const sum = (a) => a.reduce((x, y) => x + y, 0);

// ------------------------------------------------------------------ S11: lanes

test("S11: four groups or fewer each keep a lane; more are three lanes and the rest, in the range's own order", () => {
  const four = P.lanesOf({ 7: [1, 1], 8: [5, 5], 9: [3, 0], 10: [0, 4] }, 2);
  assert.deepEqual(
    four.map((l) => [l.key, l.tone]),
    [
      ["8", 1],
      ["10", 2],
      ["9", 3],
      ["7", 4],
    ],
  );
  const five = P.lanesOf({ 1: [9, 9], 2: [8, 8], 3: [7, 7], 4: [1, 0], 5: [0, 2], other: [1, 1] }, 2);
  assert.equal(five.length, 4);
  assert.deepEqual(five.map((l) => l.key), ["1", "2", "3", "other"]);
  assert.deepEqual(five.map((l) => l.tone), [1, 2, 3, 4]);
  // The rest sums every group past the third, the hub's own "other" with them.
  assert.deepEqual(five[3].keys.sort(), ["4", "5", "other"]);
  assert.deepEqual(five[3].values, [2, 3]);
  assert.equal(sum(five.map((l) => l.total)), 9 + 9 + 8 + 8 + 7 + 7 + 1 + 2 + 2);
  // A group with nothing is no lane; a short series is read as zeros.
  assert.deepEqual(P.lanesOf({ 1: [0, 0], 2: [3] }, 2).map((l) => l.values), [[3, 0]]);
  // A row of the breakdown takes its lane's step, or the rest's.
  assert.equal(P.toneIn(five, 2), 2);
  assert.equal(P.toneIn(five, "5"), 4);
  assert.equal(P.toneIn(five, 99), 4);
  assert.deepEqual(P.bucketTotals(five, 2), [26, 27]);
});

test("S11: the scale has three to five round steps over the tallest bar; names count back from the last bar", () => {
  for (const max of [0.37, 3, 42, 97, 1234, 98765]) {
    const s = P.scaleOf(max);
    assert.ok(s.parts >= 3 && s.parts <= 5, `${max}: ${s.parts} steps`);
    assert.ok(s.top >= max, `${max}: the top ${s.top} is over the tallest bar`);
    assert.ok(Math.abs(s.top - s.step * s.parts) < 1e-9);
  }
  const ticks = P.tickIndexes(30, 7);
  assert.equal(ticks.at(-1), 29, "the bar that is now always has a name");
  assert.ok(ticks.length <= 7);
  assert.deepEqual(P.tickIndexes(3, 7), [0, 1, 2]);
  assert.deepEqual(P.tickIndexes(0, 7), []);
  assert.equal(P.peakIndex([1, 5, 5, 2]), 1);
  assert.equal(P.peakIndex([0, 0]), -1);
  assert.equal(P.barWidth(100), 24, "a bar is at most 24px wide");
  assert.equal(P.barWidth(3), 2);
});

test("S11: the arrow keys read each bar and each day", () => {
  assert.equal(P.stepPick("ArrowRight", null, 7), 0);
  assert.equal(P.stepPick("ArrowLeft", null, 7), 6);
  assert.equal(P.stepPick("ArrowRight", 6, 7), 6);
  assert.equal(P.stepPick("ArrowLeft", 3, 7), 2);
  assert.equal(P.stepPick("Home", 4, 7), 0);
  assert.equal(P.stepPick("End", 0, 7), 6);
  assert.equal(P.stepPick("a", 0, 7), undefined);
  assert.equal(P.stepPick("ArrowLeft", null, 0), undefined);
  // The map: seven days to a column, up to the last day that has come.
  assert.equal(P.stepDay("ArrowLeft", 20, 85), 13);
  assert.equal(P.stepDay("ArrowRight", 80, 85), 85);
  assert.equal(P.stepDay("ArrowUp", 0, 85), 0);
  assert.equal(P.stepDay("ArrowDown", 4, 85), 5);
  assert.equal(P.stepDay("ArrowDown", null, 85), 85);
  assert.equal(P.stepDay("Home", 4, 85), undefined);
});

// ------------------------------------------------------------------ S11: the figure's stats

const view = (over = {}) => ({
  asOf: 30 * 86_400_000,
  range: { name: "30d", from: 0, to: 30 * 86_400_000, grain: "day", buckets: 30, partialLast: true, starts: [] },
  totals: { events: 1200, input: 600_000, output: 200_000, reasoning: 0, cacheRead: 300_000, cacheWriteShort: 100_000, cacheWriteLong: 0, genMs: 0, usd: 300, usdSaved: 12.5, unpricedTokens: 0, estimatedUsd: 0 },
  prior: { usd: 200, tokens: 1, events: 10 },
  rhythm: { days: [0, 1], usd: [0, 1], streak: 1, fromDay: 0, today: 1, peakDay: null, peakUsd: null },
  ...over,
});

test("S11: five stats, in order: Change, Per day (Per hour for 24 hours), Tokens, Cache saved, Turns", () => {
  const s = P.statsOf(view(), "30d");
  assert.deepEqual(
    s.map((x) => x.name),
    ["Change", "Per day", "Tokens", "Cache saved", "Turns"],
  );
  assert.deepEqual(s[0], { name: "Change", value: "Up 50%", second: "on the 30 days before" });
  assert.equal(s[1].value, "$10.00");
  assert.equal(s[2].second, "30% from cache");
  assert.equal(s[3].second, "against fresh input");
  assert.equal(s[4].value, "1,200");
  assert.equal(s[4].second, "200K output tokens");
  const hourly = P.statsOf(view({ range: { name: "24h", from: 0, to: 86_400_000, grain: "hour", buckets: 24, partialLast: true, starts: [] }, asOf: 86_400_000 }), "24h");
  assert.equal(hourly[1].name, "Per hour");
  assert.equal(hourly[1].value, "$12.50");
});

test("S11: Change reads Up, Down, Level, New, and Since for all time", () => {
  assert.equal(P.changeStat("7d", 80, 100).value, "Down 20%");
  assert.equal(P.changeStat("7d", 100.2, 100).value, "Level");
  assert.deepEqual(P.changeStat("90d", 5, 0), { name: "Change", value: "New", second: "nothing in the 90 days before" });
  assert.deepEqual(P.changeStat("all", 5, null, { day: "3 Sep 2026", weeks: 14.2 }), { name: "Since", value: "3 Sep 2026", second: "14 weeks" });
  assert.equal(P.changeStat("all", 5, null, { day: "1 Dec 2026", weeks: 1 }).second, "1 week");
});

test("S11: Settings' two ways, the zone's words, and nothing ever used", () => {
  assert.equal(P.zoneWords("Asia/Dubai"), "Dubai time");
  assert.equal(P.zoneWords("America/Los_Angeles"), "Los Angeles time");
  assert.equal(P.zoneWords(""), "UTC time");
  assert.equal(P.pricesAddress([]), "#/settings/models/prices");
  assert.equal(P.pricesAddress([{ model: 9, name: "kimi-k3" }]), "#/settings/models/prices/kimi-k3");
  assert.equal(P.pricesAddress([{ model: 9, name: "a" }, { model: 8, name: "b" }]), "#/settings/models/prices");
  assert.equal(P.neverUsed(view()), false);
  assert.equal(P.neverUsed(view({ totals: { ...view().totals, events: 0 }, prior: null, rhythm: { ...view().rhythm, days: [0, 0] } })), true);
  assert.equal(P.neverUsed(view({ totals: { ...view().totals, events: 0 }, prior: null })), false, "older days still count");
  assert.equal(P.pct(0.0001), "under 0.1%");
  assert.equal(P.pct(0.5), "50%");
});

// ------------------------------------------------------------------ S11: the screen's wiring

test("S11: no bar is orange, on the page or on the card", () => {
  for (const tone of [...P.TONES.ink, ...P.TONES.paper]) assert.notEqual(tone.toUpperCase(), "#FF4019");
  const css = source("design/usage2.css");
  assert.doesNotMatch(css, /#ff4019|--signal|--u-signal/i);
  for (const f of ["usage/Usage.tsx", "usage/UsageChart.tsx", "usage/ShareCard.tsx", "usage/UsageLedger.tsx", "usage/UsageShares.tsx", "usage/UsageRhythm.tsx"]) assert.doesNotMatch(source(f), /#ff4019|--(u-)?signal/i, f);
});

test("S11: Group by asks the hub once and the chart and the breakdown change together", () => {
  const store = source("usage/usageStore.ts");
  assert.match(store, /usageDashboard\(\{ range: range\(\), group_by: group\(\), live: true \}\)/);
  assert.match(store, /keptKey\(r, g\)/);
  assert.doesNotMatch(store, /group_by: "model", live: true/);
  const usage = source("usage/Usage.tsx");
  assert.match(usage, /useUsage\(range, \(\) => by\(\) as UsageGroup\)/);
  // One breakdown at a time: the one Group by names.
  assert.match(usage, /\.breakdown\[shownBy\(\)\]/, "UX-13: read once, in whole cents (`cent()`), by the grouping on show");
  assert.equal((usage.match(/<UsageLedger /g) ?? []).length, 1);
  assert.doesNotMatch(usage, /breakdown\.harness|breakdown\.role\b/);
  for (const g of ['"Model"', '"Project"', '"Role"', '"Harness"']) assert.match(source("usage/price.ts"), new RegExp(g));
  assert.match(source("usage/price.ts"), /Swarm roles/);
});

test("S11: the address names the range and a change replaces it; Settings has its two ways; no Back on the phone", () => {
  const usage = source("usage/Usage.tsx");
  assert.match(usage, /go\(\{ project: null, screen: \{ kind: "usage", range: r \} \}, \{ replace: true \}\)/);
  assert.match(usage, /const PRICES = "#\/settings\/models\/prices";/);
  assert.match(usage, /const GENERAL = "#\/settings\/general";/);
  assert.match(usage, /<Page\s+title="Usage"\s+layout="wide"/);
  // A root: its trail is a pop-out's alone (phone-root-back.test.mjs).
  assert.doesNotMatch(usage, /\bback=/);
  assert.match(usage, /trail=\{<ScreenTrail \/>\}/);
  assert.doesNotMatch(usage, /setDrawer|aria-label="Back"/);
  assert.match(usage, /label="Share card"/);
  assert.match(usage, /import "\.\.\/design\/usage2\.css";/);
  // The words of its states.
  for (const words of ["Usage did not load. Check the connection and try again.", "No usage yet", "What your agents use shows here as turns finish.", "Read from hours, to the nearest hour.", "Set prices in Settings", "View as table", "View as chart", "Show as a table", "Totals"])
    assert.ok(usage.includes(words), words);
  assert.match(usage, /Offline, updated /);
  assert.match(usage, /Importing history from /);
  assert.match(usage, /"Live"/);
});

test("S11: the chart and the map are read with the keys; the table is always there for a screen reader", () => {
  const chart = source("usage/UsageChart.tsx");
  assert.match(chart, /role="group"/);
  assert.match(chart, /The arrow keys read each \$\{props\.step === "hour" \? "hour" : props\.step === "day" \? "day" : "week"\}\./);
  assert.match(chart, /stepPick\(e\.key/);
  assert.match(chart, /e\.key === "Escape"/);
  assert.match(chart, /\$\{b\.long\} so far/);
  assert.match(chart, /class=\{props\.table \? "uu-twin" : "uu-twin u-sr"\}/);
  // The key is read out only while a bar is picked (P2-1): with none, live ticks move its totals.
  assert.match(chart, /aria-live=\{pick\(\) !== null \? "polite" : "off"\}/);
  assert.doesNotMatch(chart, /class="uu-key" aria-live="polite"/);
  assert.match(chart, /Nothing was used in this range\./);
  assert.match(chart, /props\.phone \? 196 : 236/);
  const rhythm = source("usage/UsageRhythm.tsx");
  assert.match(rhythm, /The arrow keys read each day\./);
  assert.match(rhythm, /stepDay\(e\.key/);
  for (const words of ["Peak hour", "Peak day", "Streak", "Output speed", "tokens a second", "None yet", "Less", "More", "API value by day, last 13 weeks"]) assert.ok(rhythm.includes(words), words);
});

test("S11: the share card is the kit's wide sheet: Wide or Square, Dark or Light, Hide handle, and a save that fails stays open", () => {
  const card = source("usage/ShareCard.tsx");
  assert.match(card, /<Sheet[\s\S]*title="Share card"[\s\S]*wide/);
  for (const words of ['"Wide"', '"Square"', '"Dark"', '"Light"', "Hide handle", "Share image", "Download image", "The image was not saved. Try again.", '"day streak"'])
    assert.ok(card.includes(words), words);
  assert.doesNotMatch(card, /Not saved:/);
});

test("S11: one geometry: tables start and end on the column's edges, and the page answers to its own column", () => {
  const css = source("design/usage2.css");
  assert.match(css, /\.uu-t :is\(th, td\):first-child \{\s*padding-inline-start: 0;/);
  assert.match(css, /\.uu-t :is\(th, td\):last-child \{\s*padding-inline-end: 0;/);
  assert.match(css, /container: uu \/ inline-size;/);
  for (const w of [1000, 760, 640, 440]) assert.match(css, new RegExp(`@container uu \\(max-width: ${w}px\\)`));
  assert.match(css, /grid-template-columns: minmax\(0, 1fr\) 224px;\s*gap: 40px;/);
  assert.doesNotMatch(css, /@media \(max-width/, "never the window's width");
});

// ------------------------------------------------------------------ S10

test("S10: What's new is the kit's sheet with one action to the page; never over a sheet, never while typing", async () => {
  const { panels: words } = await load("i18n/catalogs/en/panels");
  const wn = source("shell/WhatsNew.tsx");
  assert.match(wn, /import \{ Btn, Sheet \} from "\.\.\/kit";/);
  assert.doesNotMatch(wn, /@ui-sdk\/solid\/dialog/);
  assert.match(wn, /title=\{t\("panels\.whatsNew\.title"\)\}/);
  assert.equal(words["whatsNew.title"], "What's new");
  assert.match(wn, /export const WHATS_NEW_PAGE = "#\/settings\/updates\/whats-new";/);
  assert.match(wn, /t\("panels\.whatsNew\.seeAll"\)/);
  assert.equal(words["whatsNew.seeAll"], "See all changes");
  assert.match(wn, /releaseHeadline\(view\(\)\.title\) \|\| t\("panels\.whatsNew\.highlights"\)/);
  assert.equal(words["whatsNew.highlights"], "Highlights");
  // Held while a sheet or confirm is open, or the member types (`whatsNewState.ts`, the mobile update's too); waited out, then shown.
  const held = source("shell/whatsNewState.ts");
  assert.match(held, /export function whatsNewHeld\(\)/);
  assert.match(held, /\[aria-modal="true"\], \[role="dialog"\], \[role="alertdialog"\], dialog\[open\]/);
  // The one reading of typing the shell shares (`shell/typing.ts`): the focus through open shadow roots.
  assert.match(wn, /import \{ typingIn \} from "\.\/typing";/);
  assert.match(held, /import \{ isTypingActive \} from "\.\/typing";/);
  assert.match(held, /if \(isTypingActive\(document\) \|\| document\.documentElement\.hasAttribute\("data-u-kb"\)\) return "typing";/);
  for (const src of [wn, held]) assert.doesNotMatch(src, /function typing(?:In)?\(/, "no copy of its own");
  assert.match(wn, /if \(!whatsNewHeld\(\)\) return void tryWaiting\(\);/);
  // Seen on one device clears it on the member's others: the synced mark, and the close when it moves.
  assert.match(wn, /send\("member\.whats_new_seen", \{ version: v \}\)/);
  assert.match(wn, /const s = shown\(\) \?\? waiting;/);
  assert.match(wn, /closeWhatsNew\(false\)/);
});

test("S10: the update notices: View opens Updates in a toast of the kit's stack; Updating the hub keeps its row over the dock", async () => {
  const { shell: words } = await load("i18n/catalogs/en/shell");
  const upd = source("shell/Update.tsx");
  // "Update ready" / "Update available" are one persistent, silent toast (#12952): View opens Updates.
  assert.equal(words["health.viewUpdate"], "View update");
  assert.match(upd, /label: t\("shell\.health\.viewUpdate"\),\s*primary: true,\s*run: \(\) => \{\s*setViewed\(v\);\s*go\(settingsAt\("updates"\)\);\s*\},/);
  // Over Settings' Updates and its pages a release found is said, never drawn (the page says it); "Update ready" is.
  assert.match(upd, /return s\.kind === "settings-page" && s\.area === "updates";/);
  assert.match(upd, /const card = \(\) => \(onUpdates\(\) && !visible\(\) \? null : offer\(\)\);/);
  assert.match(upd, /createEffect\(offer, \(o\) => \{\s*if \(!o \|\| o === lastSaid\) return;/);
  // Drawn once per offer; again only for how its button stands: Restart, which waits while the app's file is moved into
  // Applications, or View update where a restart cannot put it in.
  assert.match(upd, /createEffect\(\(\) => \(\{ o: card\(\), how: drawsWith\(\) \}\), \(\{ o, how \}\) => \{/);
  assert.match(upd, /const redraw = how !== drawnWith && !!o\?\.startsWith\("install"\) && isToastOpen\(UPDATE_TOAST\);\s*drawnWith = how;\s*if \(o === drawn && !redraw\) return;/);
  assert.doesNotMatch(upd, /openSystem\("Places"/);
  assert.match(upd, /id: UPDATE_TOAST,[\s\S]*?duration: 0,\s*silent: true,/);
  assert.match(upd, /const offer = \(\) => \(visible\(\) \? `ready \$\{ready\(\)\}` : quiet\(\) \? null : staged\(\) \? `install \$\{stagedKey\(staged\(\)!\)\}` : found\(\) \? `available \$\{found\(\)\}` : null\);/);
  assert.doesNotMatch(upd, /class="updr"|class="upd"/, "no banner of its own");
  // Both notices read the dock's one leaf (`shell/dockOn.ts`): over the dock only while it shows, and quiet while a flow's
  // foot has put it away (`footsUp() === 0`), never `Dock.tsx`, which reaches the sidebar. The one offered waits for a dock
  // up to stay (`dockSettled`): never put up over a list only peeked at under a finger, and taken away as it lets go.
  assert.match(source("shell/dockOn.ts"), /export const dockSettled = \(\): boolean => phone\(\) && !isPopoutWindow\(\) && dockState\(place\(\), phone\(\) && drawer\(\)\)\.shown && footsUp\(\) === 0;/);
  assert.match(source("shell/dockOn.ts"), /export const dockOn = \(\): boolean => dockSettled\(\) \|\| \(phone\(\) && swipePeeking\(\)\);/);
  const leafImports = [...source("shell/dockOn.ts").matchAll(/^import [^;]*? from "([^"]+)";$/gm)].map((m) => m[1]);
  assert.deepEqual(leafImports, ["../route", "../kit/PhoneFoot", "./dock", "./popoutDesktop", "./swipePeek"], "a leaf: only these, nothing that reaches the sidebar");
  assert.doesNotMatch(source("shell/popoutDesktop.ts"), /^import /m, "which imports nothing itself");
  assert.match(upd, /import \{ dockSettled \} from "\.\/dockOn";/);
  assert.match(upd, /const quiet = \(\) => phone\(\) && !dockSettled\(\);/);
  const updating = source("shell/Updating.tsx");
  assert.match(updating, /import \{ dockSettled \} from "\.\/dockOn";/);
  assert.match(updating, /data-at=\{dockSettled\(\) \? "dock" : undefined\}/);
  assert.doesNotMatch(upd + updating, /footsUp\(\)/, "the guard is written once, in the leaf");
  const css = source("shell/sync.css");
  assert.doesNotMatch(css, /\.updr|\.upd[^a-z-]/, "the banner's dock rules are gone with it");
  assert.match(css, /\.uphr\[data-at="dock"\] \.uphc\{top:auto;bottom:calc\(var\(--u-dock,0px\) \+ 12px\)\}/);
  assert.match(css, /padding-bottom:calc\(var\(--u-dock,0px\) \+ 76px\)/);
});

test("S10: the four points of the first sync are kept from main", async () => {
  const [{ shell: words }, { common }] = await Promise.all([load("i18n/catalogs/en/shell"), load("i18n/catalogs/en/common")]);
  const link = source("shell/link.ts");
  assert.match(link, /"Connecting"/);
  assert.match(link, /t\("shell\.sync\.workspace"\)/);
  assert.match(link, /t\("shell\.sync\.slow"\)/);
  assert.deepEqual([words["sync.workspace"], words["sync.slow"]], ["Syncing workspace", "Taking longer than usual"]);
  const gate = source("shell/InitialSync.tsx");
  assert.match(gate, /export function InitialSyncGate/);
  assert.match(gate, /t\("common\.tryAgain"\)/);
  assert.match(gate, /t\("shell\.health\.signInAgain"\)/);
  assert.deepEqual([common.tryAgain, words["health.signInAgain"]], ["Try again", "Sign in again"]);
  // The rest of a sync in the chrome (waves/active #19262): one hairline, the words in a header, offline under it.
  assert.match(gate, /export function SyncChromeHost/);
  assert.match(gate, /export function SyncChromeStatus/);
  assert.match(gate, /export function SyncOfflineBar/);
  assert.doesNotMatch(gate, /export function (SyncStrip|SyncPill)/);
  // "Set up Pill" only of a workspace known to have no thread, once its first whole catch-up has ended.
  assert.match(source("home/GettingStarted.tsx"), /useSteady\(\(\) => syncSettled\(\) && anyThread\(\)\?\.length === 0\)/);
  const css = source("shell/sync.css");
  assert.match(css, /\.syt\{position:relative;height:3px;/);
  // Never a fixed 52px on the phone: the hairline is put along the foot of the screen's own header by measure.
  assert.doesNotMatch(css, /\.syb\{[^}]*52px/);
  assert.doesNotMatch(css, /\.(csy|syp)\b/);
  // The six words of the line, the first three said calmly.
  for (const w of ["Connecting", "Syncing", "Reconnecting", "Connected", "Offline", "Signed out"]) assert.ok(link.includes(`"${w}"`), w);
});

// ------------------------------------------------------------------ Step 4: the fix round (Review 1 #10629, Audit #10647)

// Solid's browser build: effects run and settle on `flush()`, as the page has them.
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
const settle = async () => {
  for (let i = 0; i < 3; i++) {
    await new Promise((r) => setTimeout(r, 0));
    solid.flush();
  }
};

/** A dashboard reply as the hub sends it, of a range and a grouping. */
const reply = (range, groupBy, usd = 10) => ({
  v: 1,
  asOf: 1,
  watermark: 1,
  priceBook: "",
  pricesAsOf: "2026-12-01",
  tz: "UTC",
  hubTz: "UTC",
  tzApprox: false,
  range: { name: range, from: 0, to: 1, grain: "day", first: 0, buckets: 1, partialLast: true, starts: [0] },
  groupBy,
  dims: { models: [], providers: [], harnesses: [], roles: [], projects: [] },
  totals: { events: 1, input: 1, output: 1, reasoning: 0, cacheRead: 0, cacheWriteShort: 0, cacheWriteLong: 0, genMs: 0, usd, usdSaved: 0, unpricedTokens: 0, estimatedUsd: 0 },
  prior: null,
  series: { usd: { 1: [usd] }, tokens: { 1: [2] } },
  breakdown: { model: [], provider: [], harness: [], role: [], project: [] },
  modelSplit: [],
  categoryUsd: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
  rhythm: { fromDay: 0, fromDate: "1970-01-01", today: 0, days: [1], usd: [usd], streak: 1, peakDay: 0, peakUsd: usd },
  plans: [],
  unpriced: [],
  estimated: [],
  prices: [],
  geoUs: 0,
  importing: [],
});

test("P1-1: a range or grouping not read yet keeps the last view on show, pending, until its own reply comes", async () => {
  const asks = [];
  const [link] = solid.createSignal(0, { ownedWrite: true });
  globalThis.__us = {
    link,
    status: () => ({ line: "open" }),
    the: () => ({
      usageDashboard: (a) => (a.live ? new Promise((res, rej) => asks.push({ a, res, rej })) : Promise.resolve(null)),
      onUsageTick: () => () => {},
    }),
  };
  const S = await load("usage/usageStore", {
    "solid-js": `import { createEffect, createSignal, onCleanup } from ${JSON.stringify(SOLID)};`,
    "@pill/sync": 'import { UsageFollower } from "../../../sync/src/usage";',
    "../sync": "const { link, status, the } = globalThis.__us;",
  });
  let st;
  let setRange;
  let setGroup;
  const dispose = solid.createRoot((d) => {
    const [range, sr] = solid.createSignal("30d", { ownedWrite: true });
    const [group, sg] = solid.createSignal("model", { ownedWrite: true });
    setRange = sr;
    setGroup = sg;
    st = S.useUsage(range, group);
    return d;
  });
  try {
    await settle();
    assert.deepEqual(asks.map((x) => x.a), [{ range: "30d", group_by: "model", live: true }]);
    assert.equal(st.view(), null);
    assert.equal(st.pending(), false, "nothing on show yet: the page's loading state, not a pending one");
    asks[0].res(reply("30d", "model"));
    await settle();
    assert.equal(st.view().groupBy, "model");

    // Group by Project: asked once; the model view stays on show (the page and its focused control stay), pending.
    setGroup("project");
    await settle();
    assert.equal(asks.length, 2);
    assert.deepEqual(asks[1].a, { range: "30d", group_by: "project", live: true });
    assert.ok(st.view(), "the last view is never dropped");
    assert.equal(st.view().groupBy, "model", "named as what it is: the page labels from the reply's own grouping");
    assert.equal(st.pending(), true);
    asks[1].res(reply("30d", "project", 20));
    await settle();
    assert.equal(st.view().groupBy, "project");
    assert.equal(st.pending(), false);

    // Back to Model: kept, so drawn at once (and read again behind it).
    setGroup("model");
    await settle();
    assert.equal(st.view().groupBy, "model");
    assert.equal(st.pending(), false);

    // A range that fails: the last view stays, with the failure, and the controls to switch back.
    setRange("7d");
    await settle();
    assert.equal(st.pending(), true);
    asks.at(-1).rej(new Error("the line dropped"));
    await settle();
    assert.equal(st.failed(), true);
    assert.equal(st.pending(), false);
    assert.equal(st.view().range.name, "30d");
  } finally {
    dispose();
    delete globalThis.__us;
  }
  const usage = source("usage/Usage.tsx");
  // Lanes and the breakdown are named from the reply's own grouping, never from the control's new choice.
  assert.match(usage, /const g = u\.view\(\)\?\.groupBy;/);
  assert.match(usage, /lanesOf\(v\.series\[measure\(\)\], v\.range\.buckets\)/);
  assert.match(usage, /const g = shownBy\(\);\s*const drawn = lanesOf/);
  assert.match(usage, /\.breakdown\[shownBy\(\)\]/, "UX-13: read once, in whole cents (`cent()`), by the grouping on show");
  assert.doesNotMatch(usage, /breakdown\[by\(\)\]/);
  // The range row stays drawn while a read fails, with the failure under it.
  assert.match(usage, /<Show when=\{u\.failed\(\)\}>\s*<div class="uu-notes">\s*<Fail /);
});

test("M-1, M-3: the breakdown's swatches keep their own order; the choices last the visit and a step back", () => {
  // Breakdown order: value, then tokens; four or fewer each their own step, more: three and the rest on the fourth.
  const rows = [
    [7, 1, 1, 1, 0, 0, 2, 0],
    [8, 1, 9, 9, 0, 0, 5, 0],
    [9, 1, 0, 0, 0, 0, 0, 0],
    [10, 1, 50, 50, 0, 0, 0, 100],
  ];
  assert.deepEqual(P.breakdownRows(rows).map((r) => r[0]), [8, 7, 10]);
  assert.deepEqual([...P.rankTones([8, 7, 10])], [[8, 1], [7, 2], [10, 3]]);
  assert.deepEqual([...P.rankTones([1, 2, 3, 4, 5])].map(([, t]) => t), [1, 2, 3, 4, 4]);
  const left = { by: "project", picked: "tokens", table: true };
  assert.deepEqual(P.openingChoices(left, 1_000, 1_500), left, "a step back finds what was chosen");
  assert.deepEqual(P.openingChoices(left, 1_000, 9_000), { by: "model", picked: null, table: false }, "any other way in starts afresh");
  assert.deepEqual(P.openingChoices(null, 1_000, 1_100), { by: "model", picked: null, table: false });
  const usage = source("usage/Usage.tsx");
  assert.doesNotMatch(usage, /^const \[by, setBy\]/m, "no choice outlives the visit at module level");
  // Review 1 #45371 P2-1: the router stamps the step before it puts the screen up; no popstate listener of Usage's own.
  assert.match(usage, /const opening = openingChoices\(leftWith, lastTraversalAt\(\), Date\.now\(\)\);/);
  assert.doesNotMatch(usage, /addEventListener\("popstate"/, "never a listener of its own: it would hear the step after the screen was drawn");
  const route = source("route.ts");
  assert.match(route, /if \(pop\) \{\s*(?:\/\/[^\n]*\n\s*)*if \(!stepping\?\.reset\) traversedAt = Date\.now\(\);/, "stamped first thing at the popstate, before arrive() puts the screen up; never for a phone root's own step (#62368)");
  assert.match(route, /export function lastTraversalAt\(\): number \{\s*return traversedAt;\s*\}/);
  assert.match(usage, /tone: partTones\(\)\.get\(id\) \?\? 4/);
});

/** `shell/WhatsNew.tsx`, compiled with its page parts stood in for: its waiting, run against a stub document. */
async function loadWhatsNew() {
  globalThis.__wnLogic = await load("shell/whatsNewLogic");
  globalThis.__wnState = await load("shell/whatsNewState");
  globalThis.__wnTyping = await load("shell/typing");
  globalThis.__wnWords = await load("fleet/words");
  let text = readFileSync(resolve(SRC, "shell/WhatsNew.tsx"), "utf8");
  const stubs = [
    [/import\s*\{[^}]*\}\s*from\s*"solid-js";/, `import { For, Show, createEffect, createMemo, createSignal, onCleanup } from ${JSON.stringify(SOLID)};`],
    [/import\s*\{[^}]*\}\s*from\s*"\.\.\/kit";/, "const Btn = () => null, Sheet = () => null;"],
    [/import\s*\{[^}]*\}\s*from\s*"\.\.\/model";/, "const useModel = () => ({});"],
    [/import\s*\{[^}]*\}\s*from\s*"\.\.\/sync";/, "const { read, send, status, useRow } = globalThis.__wn;"],
    [/import\s*\{[^}]*\}\s*from\s*"\.\.\/fleet\/data";/, "const updateFields = () => ({ available: null });"],
    [/import\s*\{([^}]*)\}\s*from\s*"\.\.\/fleet\/words";/, (_, names) => `const {${names}} = globalThis.__wnWords;`],
    [/import\s*\{[^}]*\}\s*from\s*"\.\.\/ui";/, 'const Ic = () => null, str = (v) => (typeof v === "string" ? v : "");'],
    // (The key's name is the import's own. CI's browser-free filter skips only a file that starts a hub or reads one
    // from the environment, so naming the key would not drop this file; taking the import's name just keeps it in step.)
    [/import\s*\{([^}]*)\}\s*from\s*"\.\/link";/, (_, names) => `const ${names.trim()} = "pill.hub";`],
    [/import\s*\{([^}]*)\}\s*from\s*"\.\/whatsNewLogic";/, (_, names) => `const {${names}} = globalThis.__wnLogic;`],
    [/import\s*\{([^}]*)\}\s*from\s*"\.\/whatsNewState";/, (_, names) => `const {${names}} = globalThis.__wnState;`],
    [/import\s*\{([^}]*)\}\s*from\s*"\.\/typing";/, (_, names) => `const {${names}} = globalThis.__wnTyping;`],
    [/import\s*"\.\/sync\.css";/, ""],
    // Its words, which nothing here draws.
    [/import\s*"\.\.\/i18n\/catalogs\/en\/panels";/, ""],
    [/import\s*\{[^}]*\}\s*from\s*"\.\.\/i18n\/t";/, "const t = (key) => key;"],
  ];
  for (const [re, to] of stubs) {
    assert.match(text, re);
    text = text.replace(re, to);
  }
  let js = ts.transpileModule(text, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.ReactJSX, jsxImportSource: "stub" } }).outputText;
  js = js.replace(/import\s*\{([^}]*)\}\s*from\s*"stub\/jsx-runtime";/, (_, names) => `const ${names.split(",").map((n) => `${n.trim().split(/\s+as\s+/).pop()} = () => null`).join(", ")};`);
  const file = join(mkdtempSync(join(tmpdir(), "pill-wn-")), "WhatsNew.mjs");
  writeFileSync(file, js);
  return import(pathToFileURL(file).href);
}

test("See all changes: the page, or the sheet's own release while one on offer would lead the page", async () => {
  globalThis.__wn = { read: () => {}, send: () => {}, status: () => null, useRow: () => () => null };
  const { WHATS_NEW_PAGE, changesPage } = await loadWhatsNew();
  const offer = (version, notes = "## Calmer threads") => ({ version, notes });
  assert.equal(changesPage("0.3.0", null), WHATS_NEW_PAGE, "nothing on offer");
  assert.equal(changesPage("0.3.0", offer("0.3.1")), `${WHATS_NEW_PAGE}/0.3.0`);
  assert.equal(changesPage("v0.1.1-redpill.9", offer("0.1.1-redpill.10")), `${WHATS_NEW_PAGE}/0.1.1-redpill.9`);
  // One with no notes never leads the page, nor the sheet's own release (a catch-up of the machines, or a row behind).
  for (const none of ["", undefined]) assert.equal(changesPage("0.3.0", { version: "0.3.1", notes: none }), WHATS_NEW_PAGE);
  for (const same of ["0.3.0", "v0.3.0", "0.3.0+g9f8e7d6"]) assert.equal(changesPage("0.3.0", offer(same)), WHATS_NEW_PAGE, same);
  assert.equal(changesPage(null, offer("0.3.1")), WHATS_NEW_PAGE, "a sheet with no release");
});

test("P2-2, M-8: What's new waits out a sheet and typing, never comes up mid-move, and a dismissal elsewhere cancels it", async () => {
  class El {
    checkVisibility() {
      return true;
    }
    closest() {
      return null;
    }
  }
  class Input extends El {
    constructor(type) {
      super();
      this.type = type;
      this.readOnly = false;
      this.disabled = false;
    }
  }
  class Area extends El {}
  // A composer's words that took the focus on their own, no one's hand on them yet (`data-autofocused`, thread/Composer.tsx).
  class SelfFocused extends Area {
    closest(sel) {
      return sel === "[data-autofocused]" ? this : null;
    }
  }
  const keep = { HTMLElement: globalThis.HTMLElement, HTMLInputElement: globalThis.HTMLInputElement, HTMLTextAreaElement: globalThis.HTMLTextAreaElement, document: globalThis.document };
  Object.assign(globalThis, { HTMLElement: El, HTMLInputElement: Input, HTMLTextAreaElement: Area });
  const body = new El();
  const listeners = new Set();
  const page = { modals: [], kb: false };
  globalThis.document = {
    body,
    activeElement: body,
    documentElement: { hasAttribute: (n) => n === "data-u-kb" && page.kb },
    querySelectorAll: () => page.modals,
    addEventListener: (t, fn) => t === "focusout" && listeners.add(fn),
    removeEventListener: (t, fn) => t === "focusout" && listeners.delete(fn),
  };
  globalThis.__wn = { read: async () => null, send: () => ({ answer: Promise.resolve() }), status: () => null, useRow: () => () => null };
  const focusOut = async (relatedTarget = null) => {
    for (const fn of [...listeners]) fn({ relatedTarget });
    await settle();
  };
  try {
    const W = await loadWhatsNew();
    const feed = { schema: 1, channel: "stable", current_version: "1.2.0", releases: [{ version: "1.2.0", released_at: "2026-12-10", title: "Calmer", summary: "S.", highlights: [], sections: [] }] };
    const after = { updatedFrom: "1.1.0", lastSeen: "1.1.0" };

    // Over an open sheet it waits, and a move of the focus does not put it up while the sheet stays.
    page.modals = [new El()];
    assert.equal(W.autoWhatsNew(feed, after), "show");
    await settle();
    assert.equal(W.whatsNewWaiting(), true);
    assert.equal(W.whatsNewShown(), null);
    assert.equal(W.whatsNewHeld(), "sheet");
    await focusOut();
    assert.equal(W.whatsNewShown(), null);

    // The sheet closes, but the member types: still waiting. Tabbing from one field to the next (the focus moves into
    // a typing field) is never a gap it comes up in, nor the moment the focus is on its way (the body).
    page.modals = [];
    const field = new Input("text");
    globalThis.document.activeElement = field;
    assert.equal(W.whatsNewHeld(), "typing");
    // The words focused on their own as they were drawn (P2-1): no one is typing there, nothing holds it; the same words
    // once the member's hand is on them (the mark gone) do.
    globalThis.document.activeElement = new SelfFocused();
    assert.equal(W.whatsNewHeld(), null, "a composer focused on its own is no one's typing");
    globalThis.document.activeElement = new Area();
    assert.equal(W.whatsNewHeld(), "typing", "the same words, the member's");
    globalThis.document.activeElement = body;
    for (const fn of [...listeners]) fn({ relatedTarget: new Input("search") });
    globalThis.document.activeElement = field;
    await settle();
    assert.equal(W.whatsNewShown(), null, "mid-move into the next field");
    await focusOut();
    assert.equal(W.whatsNewShown(), null, "the focus landed in a field");
    // The phone's keyboard up holds it too.
    globalThis.document.activeElement = body;
    page.kb = true;
    await focusOut();
    assert.equal(W.whatsNewShown(), null);

    // Nothing holds it once the focus has landed outside a field: it comes up, by itself, and stops waiting.
    page.kb = false;
    await focusOut();
    assert.deepEqual(W.whatsNewShown(), { auto: true });
    assert.equal(W.whatsNewWaiting(), false);
    assert.equal(listeners.size, 0, "no listener is left behind");
    W.closeWhatsNew(false);
    await settle();
    assert.equal(W.whatsNewShown(), null);

    // Seen on another device while it waits here: it is dropped, and never comes up.
    page.modals = [new El()];
    W.autoWhatsNew(feed, after);
    await settle();
    assert.equal(W.whatsNewWaiting(), true);
    W.closeWhatsNew(false);
    assert.equal(W.whatsNewWaiting(), false);
    assert.equal(listeners.size, 0);
    page.modals = [];
    await focusOut();
    assert.equal(W.whatsNewShown(), null);
  } finally {
    Object.assign(globalThis, keep);
    delete globalThis.__wn;
    delete globalThis.__wnLogic;
    delete globalThis.__wnTyping;
  }
});

test("P2-3, P2-4, M-2, M-4, M-5, M-6: room for Updating over the dock, said once per offer, Close first, Try again", () => {
  const css = source("shell/sync.css");
  // Said on the frame (`updatingOverDock`), not asked of the page with `:has()` at each of its changes.
  assert.match(css, /\.bd \.app\.r27\.phn\.dock\.uph-on,/);
  assert.match(css, /\.phn\.dock:not\(\.side\)\.uph-on\{padding-bottom:calc\(var\(--u-dock,0px\) \+ 76px\)\}/);
  const upd = source("shell/Update.tsx");
  assert.match(upd, /let lastSaid: string \| null = null;/);
  assert.match(upd, /if \(!o \|\| o === lastSaid\) return;/);
  assert.doesNotMatch(upd, /offer !== was/);
  const wn = source("shell/WhatsNew.tsx");
  assert.doesNotMatch(wn, /initialFocus/, "the kit's first focus, Close");
  assert.match(wn, /import "\.\/sync\.css";/);
  assert.match(wn, /setTimeout\(tryWaiting, 0\)/);
  const gate = source("shell/InitialSync.tsx");
  assert.match(gate, />\s*\{t\("common\.tryAgain"\)\}\s*</);
  assert.doesNotMatch(gate, />\s*Retry\s*<|\.retry"/);
  assert.match(source("usage/ShareCard.tsx"), /createMemo\(\(\) => \(props\.open \? shareSvg\(/);
});
