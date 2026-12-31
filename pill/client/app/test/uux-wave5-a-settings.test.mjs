// Unified Wave U5-A (board #9985, contract #10001; UNIFIED_SPEC 7.12 and 9 as of 12:36): Settings as a place with
// addresses, whose pages are a ledger. Settings 2, the ledger's parts (DetailParts.tsx, Form.tsx, Overlay.tsx);
// Settings 3, the search (find.ts: a word is found where a word starts, every word typed, each area's own finds);
// Settings 4, General with its snooze pages; Settings 5, Memory's pages; Settings 6, Usage's two settings exported to
// their areas. Until Stage 3's Settings 1 wires the router, the window keeps `openSystem` and holds `{ area, path }`.
// The search is compiled and run; the pages are read from their source, as a page cannot be drawn here.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { AS_MARKUP, asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (f) => asEnglish(readFileSync(resolve(SRC, f), "utf8"), {}, AS_MARKUP);
const settings = read("settings/Settings.tsx");
const form = read("settings/Form.tsx");
const parts = read("settings/DetailParts.tsx");
const overlay = read("settings/Overlay.tsx");
const resets = read("settings/Resets.tsx");
const memory = read("settings/Memory.tsx");
const usage = read("usage/UsageSettings.tsx");
const css = read("design/settings2.css");
const ledger = css.slice(css.indexOf("/* ==== Unified Wave U5-A, Settings 2: the ledger"));
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
/** The source of one top-level function. */
const fn = (src, name) => {
  const at = src.search(new RegExp(`(export )?(async )?function ${name}\\b`));
  assert.ok(at >= 0, `function ${name}`);
  // To the function's own closing brace: the first one at the line's start.
  const end = src.indexOf("\n}\n", at);
  return end < 0 ? src.slice(at) : src.slice(at, end + 2);
};

const F = await load("settings/findSettings");
const { LEGAL_LINKS } = await load("home/legal");

test("Settings' search finds a harness by its name and by the one it had before, each once", () => {
  const found = (q) => F.findSettings(q, false).filter((f) => f.tab === "Harnesses").map((f) => f.words);
  for (const [name, before] of [["Claude", "Claude Code"], ["ChatGPT", "Codex"], ["Muse", "Muse Code"]]) {
    assert.deepEqual(found(name), [name], name);
    assert.deepEqual(found(before), [name], before);
  }
});

test("Settings 3: a typed word is found where a word starts, every word typed must be found", () => {
  assert.equal(F.wordsFound("Brand voice", "voice"), true);
  assert.equal(F.wordsFound("Invoice check", "voice"), false, "not inside a word");
  assert.equal(F.wordsFound("Snooze intervals", "int snoo"), true, "every word, in any order");
  assert.equal(F.wordsFound("Snooze intervals", "snooze hours"), false, "one word not found: no find");
  assert.equal(F.wordsFound("Auto-settle", "settle"), true, "after a hyphen a word starts");
  assert.equal(F.wordsFound("記憶の検索", "検索"), true, "a script without spaces: anywhere");
  assert.equal(F.wordsFound("Anything", "   "), false);
});

test("Settings 3: each area's own finds open their page; an area's find wins over the tab's same words", () => {
  const areas = [
    { tab: "System", area: "general", entries: [{ name: "Snooze intervals", words: "snooze later", path: ["snooze"] }, { name: "Later today", words: "snooze", path: ["snooze", "today"] }] },
    { tab: "Memory", area: "memory", entries: [{ name: "Upload sessions", words: "jsonl import", path: ["upload"] }] },
  ];
  const snooze = F.findSettings("snooze", false, [], true, areas);
  const own = snooze.filter((f) => f.words === "Snooze intervals");
  assert.equal(own.length, 1, "the name is offered once");
  assert.deepEqual(own[0], { where: "system", tab: "System", words: "Snooze intervals", area: "general", path: ["snooze"] });
  assert.ok(snooze.some((f) => f.words === "Later today" && f.path?.join("/") === "snooze/today"));
  assert.deepEqual(F.findSettings("jsonl", false, [], true, areas).map((f) => [f.tab, f.words, f.path]), [["Memory", "Upload sessions", ["upload"]]]);
  // The tab names come first; an area's finds before the tab's own lines.
  const mem = F.findSettings("memory", false, [], true, areas).map((f) => f.words);
  assert.equal(mem[0], "Memory");
  // Rows the shipped index missed or misnamed (7.12, Search).
  assert.ok(F.findSettings("runs on", false).some((f) => f.tab === "Assistant" && f.words === "Runs on"));
  assert.ok(!F.findSettings("assistant model", false).some((f) => f.words === "Assistant model"), "drawn as Runs on");
  assert.ok(F.findSettings("pi", false).some((f) => f.tab === "Harnesses" && f.words === "Pi"));
  assert.ok(F.findSettings("hive check", true).some((f) => f.where === "project" && f.words === "Hive check-in"));
  assert.ok(!F.findSettings("merge drafts", false).length, "not by a tab's word list: General's own index finds it");
  // Never what no page draws.
  for (const q of ["workspace name", "rules budget", "decision model"]) assert.deepEqual(F.findSettings(q, false), [], q);
});

test("Settings 3: the search box passes each area's finds and a find opens its page", () => {
  // Settings 1 (U1-B1): the window's search is retired with the window; the list of areas searches every area's finds.
  assert.ok(!/function SettingsSearch\(/.test(settings), "no second search");
  const list = fn(settings, "SettingsAreaList");
  assert.match(list, /const finds = createMemo\(\(\) => \(q\(\)\.trim\(\) \? settingsFinds\(q\(\)\.trim\(\), defs\(\), live\(\)\.map\(\(p\) => \(\{ id: str\(p\.id\), name: str\(p\.name\) \}\)\), inView\(\)\) : \[\]\)\);/);
  assert.match(list, /onEnter=\{\(\) => finds\(\)\[0\] && openFind\(finds\(\)\[0\]!\.area, finds\(\)\[0\]!\.finds\[0\]!\)\}/, "Enter opens the first find");
  assert.match(list, /open\(area, f\.path, \(\) => \{\s*openAdvanced\(f\.adv \?\? null\);\s*f\.run\?\.\(\);\s*(?:\/\/[^\n]*\s*)?const key = f\.key \?\? f\.name;\s*if \(f\.run \|\| \(area === "projects" && !f\.adv\) \|\| key === AREA_NAME\.get\(area\)\) return;\s*reveal\(key, area === "projects" \? "\.pjp" : "\.us-page", \{ or: f\.or, focus: !!f\.adv \}\);\s*\}\);/, "the part a row is in opened, and the row brought into view and marked, as the move is made: never for one held back");
  assert.match(list, /Nothing found/);
});

test("the place: Settings 1 mounts the addresses; what still asks for a tab opens its address, never a window", () => {
  const state = read("settings/state.ts");
  assert.match(state, /export function openSettings\(area = "", path: string\[\] = \[\], opts\?: \{ replace\?: boolean; taken\?: \(\) => void \}\): void \{/);
  assert.match(state, /export function openSystem\(part\?: string, account: string \| null = null, _straight = false, _title\?: string\): void \{/);
  assert.match(fn(state, "openSystem"), /go\(settingsOfTab\(part\)\);/);
  assert.ok(!/<Dialog\b|DialogContent|systemOpen|setAreaPath/.test(settings), "the window, its tab column and its path in memory are gone");
  for (const a of ["models", "voice", "devices"]) assert.match(settings, new RegExp(`\\n  ${a}: \\{`), a);
  // Stage 3 lockstep: U5-C's areas fill their own slots.
  for (const a of ["places", "integrations", "updates", "skills"]) assert.match(settings, new RegExp(`\\n  ${a}: ${a}Area,`), a);
});

test("Settings 2: the page, the section, the rows: a name over a hairline, flat rows, the one thing at a row's end", () => {
  for (const name of ["LPage", "LSection", "LRows", "LRow", "LEmpty", "LActs", "LDanger", "LModel", "LTable"]) assert.match(parts, new RegExp(`export function ${name}\\(`), name);
  // A section's one action: the head's button on the desktop, the section's last row behind a plus on the phone.
  const sec = fn(parts, "LSection");
  assert.match(sec, /<button type="button" class=\{\["u-btn us-sec-a", \{ pri: !!a\(\)\.primary \}\]\}/);
  assert.match(sec, /<button type="button" class="us-row us-add"[\s\S]*?<Ic i="i-plus"/);
  // A row that leads somewhere is one button ending in a chevron; with a help mark the mark is its own control.
  const row = fn(parts, "LRow");
  assert.match(row, /<Show\s+when=\{props\.onOpen && !props\.help\}\s+fallback=\{\s*<div class=\{both\(\) \? "us-row us-press" : "us-row"\}/);
  assert.match(row, /<Ic i="i-chev" class="ic s" \/>/);
  assert.match(row, /props\.fault \? "us-row-v fault" : "us-row-v"/);
  assert.match(fn(parts, "LDanger"), /class="u-btn danger"/);
  assert.equal(parts.match(/export function saidOf/)?.length, 1);
  // The sizes: a head 41 with its hairline, a row 48 at least, its end at most 62 of each 100, words never cut.
  assert.match(ledger, /\.us-sec-h \{[^}]*min-height: 41px;[^}]*border-bottom: 1px solid var\(--u-rule\);/);
  assert.match(ledger, /\.us-row \{[^}]*min-height: var\(--u-row-2\);/);
  assert.match(ledger, /\.us-row-e \{[^}]*max-width: var\(--u-row-e-cap\);/, "a row's end by the kit's one 62% (unified.css)");
  assert.doesNotMatch(css, /--u-row-e-cap\s*:/, "the token never said again in settings2.css");
  // The token is said on unified.css's :root, which main.tsx loads with the first screen: settings2.css comes after it.
  const main = asEnglish(readFileSync(resolve(SRC, "main.tsx"), "utf8"), {}, AS_MARKUP);
  const at = (f) => main.indexOf(`import "./design/${f}";`);
  assert.ok(at("unified.css") >= 0 && at("settings2.css") < 0, "unified.css loads before settings2.css");
  assert.match(ledger, /\.us-rows > li \+ li \{\s*border-top: 1px solid var\(--u-rule\);/);
  assert.match(ledger, /\.us-col \{[^}]*max-width: var\(--u-read\);/);
  assert.match(ledger, /\.us-col > \* \+ \.us-sec \{\s*margin-top: var\(--u-gap-sec, 32px\);/);
  assert.match(ledger, /\.us-col > \.us-lead \+ \.us-sec \{\s*margin-top: 20px;/);
  assert.ok(!/\.us-row-n \{[^}]*(ellipsis|nowrap)/.test(ledger), "a row's name wraps and is never cut");
});

test("Settings 2: the phone's ledger: one gutter, 44 rows (56 with a second line, 52 with a button), the action a row", () => {
  const phone = ledger.slice(ledger.indexOf('html[data-u-at="phone"] {'));
  assert.ok(phone.length > 200);
  assert.match(phone, /\.us-row \{\s*min-height: var\(--u-row\);/);
  assert.match(phone, /\.us-row:has\(\.us-row-s\) \{\s*min-height: var\(--u-row-2\);/);
  assert.match(phone, /min-height: 52px;/);
  assert.match(phone, /\.us-sec-a \{\s*display: none;/);
  assert.match(phone, /\.us-sec > \.us-row\.us-add \{\s*display: flex;/);
  assert.match(phone, /\.us-acts \{\s*display: grid;/, "buttons as wide as the column");
  // Tokens only, and no window width query of the file's own in the ledger.
  assert.deepEqual(code(ledger).match(/#[0-9a-fA-F]{3,8}\b|rgba?\(/g) ?? [], []);
  assert.deepEqual(code(ledger).match(/@media[^{]*width/g) ?? [], []);
});

test("Settings 2: the controls: a text in a sheet, a choice on the native select, a long choice, a switch, a count, some of a list, a code line", () => {
  for (const name of ["LWords", "LText", "LChoice", "LLongChoice", "LSwitch", "LCount", "LSubset", "LCode", "SwitchIn"]) assert.match(form, new RegExp(`export function ${name}\\(`), name);
  const text = fn(form, "LText");
  assert.match(text, /\(key\(\) \? \(props\.value \? "Saved" : none\(\)\) : props\.value \|\| none\(\)\)/, "a key is never shown again");
  assert.match(text, /const none = \(\) => props\.none \?\? "Not set";/);
  assert.match(text, /props\.most && typed\(\)\.length >= props\.most \* 0\.8 \? `\$\{typed\(\)\.length\} of \$\{props\.most\}`/);
  assert.match(text, /if \(area\(\) && !\(e\.metaKey \|\| e\.ctrlKey\)\) return;/, "a sentence: Enter is a new line, Cmd Enter saves");
  assert.match(text, /if \(key\(\) && !v\) return;/, "an empty key saves nothing");
  assert.match(text, /"data-1p-ignore": key\(\) \? "true" : undefined/);
  assert.match(text, /if \(no\) setWrong\(no\);\s*else setOpen\(false\);/, "refused: the sheet stays open and says it");
  // A choice is the app's native select (ruling 41); a row's refused write goes back and says it in a toast.
  assert.match(fn(form, "LChoice"), /<Select class=\{busy\(\) \? "us-wait" : undefined\} aria-labelledby=\{id\} value=\{value\(\)\} options=\{props\.options\} placeholder=\{props\.none\} fault=\{props\.fault\}/);
  assert.match(form, /function rowWrite\(fallback: \(\) => string\) \{[\s\S]*?if \(no\) toast\(\{ text: no, tone: "fault" \}\);[\s\S]*?toast\(\{ text: "Couldn't reach your hub\. Try again\.", tone: "fault" \}\);/);
  const long = fn(form, "LLongChoice");
  assert.match(long, /<KitSearch label=\{props\.search\}/);
  assert.match(long, /No match/);
  assert.match(long, /role="radio" aria-checked=\{o\(\)\.value === value\(\) \? "true" : "false"\}/);
  assert.match(long, /scrollIntoView\(\{ block: "center" \}\)/, "the chosen one in sight as it opens");
  // The switch: the library's Switch in the kit's one look; a press on the row but the mark is the switch's.
  assert.match(fn(form, "SwitchIn"), /class=\{props\.class \? `u-switch \$\{props\.class\}` : "u-switch"\}/);
  assert.match(fn(form, "LSwitch"), /closest\("button, a, \.inf, \[role=switch\]"\)/);
  const count = fn(form, "LCount");
  assert.match(count, /aria-label="One fewer"/);
  assert.match(count, /aria-label="One more"/);
  assert.match(count, /e\.key === "ArrowUp"/);
  assert.match(count, /const atMin = \(\) => !!props\.disabled \|\| props\.value <= props\.min;/);
  const subset = fn(form, "LSubset");
  assert.match(subset, />\s*Done\s*</);
  assert.match(subset, /disabled=\{picked\(\)\.length < \(props\.least \?\? 0\)\}/);
  assert.match(subset, /<Show when=\{props\.options\.length > 8\}>/);
  assert.match(fn(form, "LCode"), /<CopyButton text=\{\(\) => props\.text\} label="Copy" \/>/);
  // Wave U0's PressPill, with its residual R1 fixed: pressed() reads the model's own state, which `press` has just
  // written, never the signal (Solid batches writes, so the signal still holds the value from before the press).
  const pressed = fn(form, "PressPill").slice(fn(form, "PressPill").indexOf("const pressed = () => {"));
  assert.match(pressed, /model\.press\([^\n]*\) && model\.state\(\)\.held && was\) setWidth\(was\);/);
  assert.doesNotMatch(pressed.slice(0, pressed.indexOf("};")), /&& state\(\)\.held/);
});

test("Settings 2: a confirm lists what stops, checks it before it lets the answer go, and can try again", async () => {
  assert.match(overlay, /export interface Stop \{/);
  assert.match(overlay, /stops\?: Stops;/);
  assert.match(overlay, /<div class="us-said" role="status" aria-atomic="true">\s*<Show when=\{!props\.stops\.busy\} fallback=\{<p class="us-none us-stops-wait">\s*Checking what stops\s*<\/p>\}>/, "said, and shown, in words, where the answer comes");
  assert.match(overlay, /disabled=\{props\.busy \|\| !ready\(\) \|\| !!stops\(\)\?\.busy\}/, "only Cancel while it reads");
  assert.match(overlay, /Nothing else stops\./);
  assert.match(overlay, /wakes\(\) === 1 \? "1 wake won't fire" : `\$\{wakes\(\)\} wakes won't fire`/);
  assert.match(overlay, />\s*Try again\s*</);
  // The words of a kind's row, compiled from the source and run.
  const src = fn(overlay, "stopLine");
  const stopLine = new Function(`return ${src.replace(/^export /, "").replace(/\(g: Stop\): string/, "(g)")}`)();
  assert.equal(stopLine({ name: "Threads", items: ["Launch", "Docs", "Ops", "QA", "Ads"], n: 6 }), "Launch, Docs, Ops, QA and 2 more");
  assert.equal(stopLine({ name: "Routines", items: ["Daily", "Weekly"] }), "Daily and Weekly");
  assert.equal(stopLine({ name: "Asks", items: ["One"], note: "Withdrawn" }), "Withdrawn: One");
  // Copy answers in place for the kit's two seconds (ruling 31).
  assert.match(read("settings/Cmd.tsx"), /timer = setTimeout\(\(\) => setCopied\(false\), AFTER_MS\);/);
});

test("Settings 4: General and Agents keep every row and command of the System tab, plus Merge drafts and Days begin in", () => {
  const page = fn(settings, "GeneralPage");
  const names = ["Your name", "Assistant name", "Merge drafts", "Days begin in", "Appearance", "Snooze intervals"].map((n) => {
    const at = page.indexOf(`name="${n}"`);
    return at >= 0 ? at : settings.indexOf(`name="${n}"`) + 1e6;
  });
  assert.ok(names.every((i) => i >= 0), "every row");
  assert.match(page, /<LSection name="Workspace">/);
  assert.match(page, /<LSection name="This device" note="Not synced">/);
  for (const c of ["member.rename", "workspace.name_assistant", "workspace.set_drafts_window"]) assert.ok(page.includes(`"${c}"`), c);
  // How its agents work is Agents' own, and General draws none of it.
  const agents = fn(settings, "AgentsPage");
  for (const w of ['name="Approvals"', '"workspace.set_asks_first"', 'name="Auto-settle"', '"workspace.set_auto_settle"', "<SettleSheet "]) {
    assert.ok(agents.includes(w), w);
    assert.ok(!page.includes(w), `General still has ${w}`);
  }
  assert.match(agents, /const drawn = \(\) => agentsDrawn\(props\.settings\);/);
  assert.match(settings, /agents: \{ Area: \(p\) => <AgentsArea path=\{p\.path\} go=\{p\.go\} settings=\{settings\(\)\} \/>, title: agentsTitle, index: \(\) => agentsIndex\(settings\(\)\) \}/);
  // Its flat bars until the record's list and the workspace's row are in, as General's, and past the same limit only where the list is in: it names every row.
  assert.match(agents, /setTimeout\(\(\) => setLate\(true\), GENERAL_WAIT_MS\);\s*onCleanup\(\(\) => clearTimeout\(waited\)\);/);
  assert.match(agents, /whole \|\|= \(listed\(\) !== null \|\| props\.settings\.length > 0\) && \(late\(\) \|\| !!ws\(\)\)/);
  assert.ok(fn(settings, "TimeZoneRow").includes('"workspace.set_timezone"'));
  assert.match(page, /name="Assistant name"[\s\S]{0,120}most=\{40\}/);
  assert.match(page, /line="Drafts to one person become one ask\."/);
  // The model rows are Models' alone (section "Defaults"): General draws neither "Default model" nor the system's own work.
  assert.ok(!/DefaultsPart|OwnWork|defaultModel/.test(page), "General draws no Defaults");
  assert.ok(!/The system's own work/.test(settings), "no system's own work table");
  assert.ok(!/export function DefaultsPart\(|function OwnWork\(|function Fallbacks\(|const OWN_WORK\b/.test(settings), "the retired parts are gone");
  assert.match(page, /const drawn = \(\) => generalDrawn\(props\.settings\);/, "from the whole record");
  assert.match(settings, /general: \{ Area: \(p\) => <GeneralArea path=\{p\.path\} go=\{p\.go\} settings=\{settings\(\)\} \/>/);
  // Models keeps them: "Default model" and "Naming threads", whose page has its fallbacks.
  const harnesses = read("settings/Harnesses.tsx");
  assert.match(harnesses, /<Sec title="Defaults"/);
  assert.match(harnesses, /name="Default model"/);
  assert.ok(harnesses.includes('"workspace.set_default_model"'));
  assert.match(harnesses, /<LRow name="Naming threads"[^\n]*props\.go\("models", \["naming"\]\)/);
  assert.match(fn(harnesses, "NamingPage"), /<NamingFallbacks role=\{r\(\)\} \/>/);
  const idx = fn(harnesses, "modelsIndex");
  assert.match(idx, /\{ name: "Default model", path: \[\]/);
  assert.match(idx, /\{ name: "Naming threads", path: \["naming"\]/);
  // Merge drafts is General's, not the Assistant tab's.
  assert.ok(!/function AssistantPart\(/.test(settings), "the window's Assistant tab is retired (channels are the Assistant's)");
  // Time zone and Days begin in are long choices searched by "Search time zones".
  assert.equal((settings.match(/search="Search time zones"/g) ?? []).length, 2);
  const days = fn(settings, "DaysBeginIn");
  assert.match(days, /line="Sets the day in Usage\."/);
  assert.match(days, /value="Not read"\s*fault/);
  assert.match(days, /Try again/);
});

test("Settings 4: Auto-settle: Off, the presets, a saved amount in its place by length, Custom in a sheet", () => {
  const presets = ["Off", "1 hour", "6 hours", "12 hours", "24 hours", "3 days", "7 days"];
  const words = (ms) => {
    const u = ms % 86_400_000 === 0 ? "days" : ms % 3_600_000 === 0 ? "hours" : "minutes";
    const n = ms / (u === "days" ? 86_400_000 : u === "hours" ? 3_600_000 : 60_000);
    return `${n} ${u.slice(0, -1)}${n === 1 ? "" : "s"}`;
  };
  assert.equal(words(45 * 60_000), "45 minutes");
  assert.equal(words(2 * 3_600_000), "2 hours");
  assert.equal(words(10 * 86_400_000), "10 days");
  assert.match(fn(settings, "settleWords"), /return amountWords\(n, u\);/);
  const opts = fn(settings, "settleOptions");
  assert.match(opts, /presets\.findIndex\(\(o\) => o\.value !== "" && Number\(o\.value\) > saved\)/, "in its place by length");
  assert.match(opts, /\{ value: "custom", name: "Custom" \}/);
  for (const p of presets) assert.ok(settings.includes(`"${p}"`), p);
  const sheet = fn(settings, "SettleSheet");
  assert.match(sheet, /title="Auto-settle"/);
  assert.match(sheet, /<LCount name="Amount" value=\{amount\(\)\} min=\{1\} max=\{999\}/);
  assert.match(sheet, /<LChoice name="Unit"/);
  assert.match(sheet, /From 1 minute to 365 days/);
  assert.match(sheet, /Not saved\. Try again\./);
  assert.match(sheet, /const start = \(\) => props\.saved \?\? 2 \* 3_600_000;/, "from what is saved, else 2 hours");
});

test("Settings 4: Snooze intervals are a list and a page each; Reset and Remove ask first; the last one stays", () => {
  const list = fn(settings, "SnoozeList");
  assert.match(list, /<LSection name="Intervals" action=\{\{ label: "Add interval", add: true, onPress: add \}\}>/);
  assert.match(list, /label: "3 hours", kind: "relative", amount: 3, unit: "hours"/);
  assert.match(list, /disabled=\{isDefault\(snoozePresets\(\)\)\}/, "Reset dimmed while the list is the defaults");
  assert.match(list, /title="Reset to defaults\?"/);
  assert.match(list, /toast\("Intervals reset"\)/);
  const page = fn(settings, "SnoozePage");
  for (const n of ["Label", "Type", "Amount", "Unit", "Weekday", "Time"]) assert.ok(page.includes(`name="${n}"`), n);
  assert.match(page, /most=\{40\}/);
  assert.match(page, /"Enter a time, like 18:00\."/);
  assert.match(page, /<Show when=\{snoozePresets\(\)\.length > 1\}>\s*<LDanger label=\{`Remove \$\{now\(\)\.label\}`\}/);
  assert.match(page, /lead="What is already snoozed keeps its time\."/);
  assert.match(page, /toast\(`\$\{label\} removed`\)/);
  // When an interval wakes, compiled from the source and run.
  const wakes = new Function("pad2", `const WEEKDAY_NAMES = () => ["Sunday","Monday","Tuesday","Wednesday","Thursday","Friday","Saturday"]; ${fn(settings, "amountWords").replace(/\(n: number, unit: string\): string/, "(n, unit)")} return ${fn(settings, "wakesWords").replace(/^export /, "").replace(/\(p: SnoozePresetSpec\): string/, "(p)")}`)((n) => String(n).padStart(2, "0"));
  assert.equal(wakes({ kind: "relative", amount: 1, unit: "hours" }), "In 1 hour");
  assert.equal(wakes({ kind: "relative", amount: 3, unit: "days" }), "In 3 days");
  assert.equal(wakes({ kind: "today", hour: 18, minute: 0 }), "Today at 18:00");
  assert.equal(wakes({ kind: "tomorrow", hour: 9, minute: 0 }), "Tomorrow at 09:00");
  assert.equal(wakes({ kind: "weekday", weekday: 1, hour: 9, minute: 0 }), "Monday at 09:00");
  const timeOf = new Function(`return ${fn(settings, "timeOf").replace(/^export /, "").replace(/\(text: string\): \{ hour: number; minute: number \} \| null/, "(text)")}`)();
  assert.deepEqual(timeOf("18:00"), { hour: 18, minute: 0 });
  assert.deepEqual(timeOf("9.30"), { hour: 9, minute: 30 });
  assert.equal(timeOf("25:00"), null);
  assert.equal(timeOf("soon"), null);
  // Addresses: general, general/snooze, general/snooze/<interval>; anything else names nothing.
  const title = fn(settings, "generalTitle");
  assert.match(title, /if \(!path\.length\) return "General";/);
  assert.match(title, /if \(path\.length === 1\) return "Snooze intervals";/);
  assert.match(fn(settings, "SettingsNotFound"), /title="Nothing at this address" text="The setting may have moved\."[\s\S]*Open Settings/);
});

test("Settings 5: Memory's pages: the index, search, the machines, what was imported; a source's page; Remove asks first", () => {
  const page = fn(memory, "MemoryPage");
  assert.match(page, /<LPage lead="Grows on its own from your threads and discussions\.">/);
  assert.match(page, /<IndexSection \/>/);
  assert.match(page, /<LSection name="Search">/);
  assert.match(page, /<LRow name="Search memory" onOpen=\{\(\) => props\.go\("memory", \["search"\]\)\}/);
  assert.match(page, /<MemoryModelRow \/>/);
  // UX-25: while it looks, "Looking" is a quiet status note, and the action is back once it is done.
  // Look again stays mounted while it looks, its busy state the quiet word; a status region always there (UX-25).
  assert.match(page, /name="On your machines"\s+class="mmdt"\s+action=\{\{ label: "Look again", busy: d\.looking\(\) \? "Looking" : undefined, onPress: \(\) => void d\.load\(true\) \}\}>\s*<span class="sr" role="status">\s*\{d\.looking\(\) \? "Looking" : ""\}\s*<\/span>/);
  assert.match(page, /<LSection name="Imported" action=\{\{ label: "Upload sessions", onPress: \(\) => props\.go\("memory", \["upload"\]\) \}\}>/);
  for (const w of ["Nothing new found", "No past sessions found", "Nothing imported yet", "Uploaded", "Not checked"]) assert.ok(page.includes(w), w);
  // A machine that is away is said as its State on Places says it: Updating, Reconnecting or Offline (placesWords.ts).
  assert.match(page, /const away = \(node: unknown, name\?: unknown\) => awayWord\(machineHealth\(health\(\), \{ id: node, name \}\)\);/);
  assert.match(page, /value=\{m\.connected === false \? awaySaid\(away\(m\.node, m\.name\)\) : "Not checked"\}/);
  const ix = fn(memory, "IndexSection");
  for (const w of ['name="Status"', 'name="Indexed"', 'name="Waiting"', 'name="Not read"', "indexWord(r())"]) assert.ok(ix.includes(w), w);
  for (const w of ["Not answering", "Up to date", "Checking"]) assert.ok(fn(memory, "indexWord").includes(w), w);
  const model = fn(memory, "MemoryModelRow");
  assert.match(model, /"role\.update"/);
  assert.match(model, /Auto uses the default model"/);
  assert.match(model, /none="Auto"\s*clear="Auto"/);
  const found = fn(memory, "FoundRow");
  assert.match(found, /"source\.add"/);
  assert.match(found, /value="Not installed" onOpen=\{\(\) => props\.go\("models"\)\}/);
  assert.match(found, /toast\(`\$\{name\(\)\} imported`\)/);
  // A source's page, and "Remove" asks first; refused, it stays open with the hub's words.
  const src = fn(memory, "SourcePage");
  for (const n of ['name="Status"', 'name="Sessions"', 'name="Machine"', 'name="Folder"', 'name="Format"', 'name="Project"']) assert.ok(src.includes(n), n);
  assert.match(src, /<LDanger label=\{`Remove \$\{name\(\)\}`\} onPress=\{\(\) => setAsking\(true\)\} why=\{why\(\)\} \/>/);
  assert.match(src, /title=\{`Remove \$\{name\(\)\}\?`\}/);
  assert.match(src, /lead=\{`Memory forgets these sessions\. The files stay on \$\{machine\(\)\}\.`\}/);
  // The confirm closes once answered; refused, nothing has changed and the page says "Not removed".
  assert.match(src, /setAsking\(false\);\s*if \(await act\("source\.remove", \{ node: str\(src\(\)\.node\), path: str\(src\(\)\.path\) \}\)\) \{\s*props\.go\("memory"\);\s*toast\(`\$\{n\} removed`\);\s*\} else toast\(\{ text: "Not removed", tone: "fault" \}\);/);
  assert.equal((memory.match(/"source\.remove"/g) ?? []).length, 1, "sent from one place, behind the confirm");
  // The search, the upload and Copy prompt are kept whole.
  for (const c of ['"recall.search"', '"recall.ask"', '"memory.detect"', '"memory.import_sessions"', "Copy prompt", "Choose folder", "Choose files"]) assert.ok(memory.includes(c), c);
  assert.match(memory, /<LPage lead="A session is a file ending in \.session\.jsonl, in Pill's open format\.">/);
  // Addresses: memory, memory/source/<source>, memory/search, memory/upload; a source by its id, never its name.
  const title = fn(memory, "memoryTitle");
  for (const t of ['"Memory"', '"Search memory"', '"Upload sessions"', '"Not found"']) assert.ok(title.includes(t), t);
  assert.match(memory, /const sourceKey = \(s: Row\) => str\(s\.id\) \|\| `\$\{str\(s\.node\)\}:\$\{str\(s\.path\)\}`;/);
  assert.ok(!memory.includes('from "./Places"'), "Memory no longer draws with Places' parts");
});

test("Settings 6: Usage's two settings go to their areas: Days begin in to General, the prices to Models", () => {
  assert.match(usage, /export function ModelPricesPart\(\): JSX\.Element \{\s*return <UsageSettingsPart only="prices" \/>;/);
  assert.match(usage, /export function useDaysBeginIn\(\) \{/);
  assert.match(usage, /the\(\)\.usageSettings\(\{ op: "tz", tz \}\)/);
  // A section of the ledger (Wave C, #13007), as every page of Models: never the boxed `.sec.sys` card.
  assert.match(usage, /<Show when=\{props\.only !== "prices"\}>\s*<Sec title="Time zone" id=\{ids\.tz\} class="u-set-sec">/);
  assert.match(settings, /import \{ useDaysBeginIn \} from "\.\.\/usage\/UsageSettings";/);
  assert.match(read("settings/Harnesses.tsx"), /<ModelPricesPart \/>/, "the prices are Models' page");
  // Its own switch is the kit's.
  assert.match(usage, /<SwitchIn id=\{ids\.split\} checked=\{d\(\)\.split\}/);
  assert.match(resets, /<SwitchIn checked=\{r\(\)\.when_best\}/);
});

test("no word of the ledger's own uses a dash or a mid-dot", () => {
  for (const [f, t] of [["Form.tsx", form], ["DetailParts.tsx", parts], ["Overlay.tsx", overlay], ["Memory.tsx", memory], ["Settings.tsx", settings]]) {
    const shown = code(t).match(/"[^"\n]*"|`[^`\n]*`|>[^<>{}\n]+</g) ?? [];
    assert.deepEqual(shown.filter((s) => /[—–·]/.test(s)), [], f);
  }
});


test("Settings 2: a table on the ground on the desktop, rows on the phone; the model row ends in the picker's chip", () => {
  const table = fn(parts, "LTable");
  assert.match(table, /<Show\s+when=\{!phone\(\)\}/);
  assert.match(table, /<LRow name=\{String\(r\(\)\.cells\[0\] \?\? ""\)\} line=\{r\(\)\.line\} value=\{r\(\)\.value\} fault=\{r\(\)\.fault\} onOpen=\{r\(\)\.onOpen\} more=\{r\(\)\.more\} \/>/);
  assert.match(table, /<th scope="row">[\s\S]*?<button type="button" class="us-table-b"/);
  assert.match(table, /r\(\)\.fault && cell\.i === r\(\)\.cells\.length - 1 \? "fault"/, "a fault marks the row's last cell only");
  assert.match(css, /\.us-table :is\(th, td\) \{\s*height: 44px;/);
  assert.match(css, /\.us-table thead :is\(th, td\) \{\s*height: 32px;/);
  assert.match(fn(parts, "LModel"), /<div class="us-row us-model">/);
});

test("Settings 1, U5-A's half: the list of areas, the page at an address on one geometry, Not found", () => {
  const order = ["General", "Notifications", "Agents", "Models", "Skills", "Integrations", "Memory", "Vault", "Voice", "Places", "Isolated VMs", "Devices", "Updates"].map((n) => settings.indexOf(`name: "${n}", group:`));
  assert.ok(order.every((i) => i > 0), "every area");
  assert.deepEqual([...order].sort((a, b) => a - b), order, "in the list's order");
  assert.doesNotMatch(settings, /id: "mcp"|name: "MCP servers"/, "no MCP servers area: Integrations holds them");
  assert.match(settings, /\{ id: "updates", name: "Updates", group: "System" \}/);
  assert.ok(!/id: "(channels|usage|assistant)"/.test(settings), "no Channels, Usage or Assistant area");
  const list = fn(settings, "SettingsAreaList");
  assert.match(list, /<h2>Settings<\/h2>/);
  assert.match(list, /label="Search settings"/);
  assert.match(list, /role="group" aria-label=\{group\}/, "the groups are heard by name");
  assert.match(list, /aria-current=\{current\(a\.id\) \? "page" : undefined\}/);
  assert.match(list, /aria-label="New project"/);
  assert.match(list, /aria-label=\{waits\(\) \? joinFacts\(\[a\.name, defs\(\)\[a\.id\]\?\.says\?\.\(\) \?\? ""\]\) : undefined\}/);
  assert.match(list, /Nothing found/);
  assert.match(list, /<Page title="Settings" layout="reading"/, "the phone's root: Settings in its bar, once");
  const at = fn(settings, "SettingsAt");
  assert.match(at, /layout=\{def\(\)\?\.wide\?\.\(rest\(\)\) \? "wide" : "reading"\}/, "760 to read, 1200 for a list (ruling 25)");
  assert.match(at, /trail=\{props\.routed \? <ScreenTrail at=\{page\} crowded=\{crowded\(\)\} \/> : <Crumbs trail=\{hosted\(\)\} crowded=\{crowded\(\)\} \/>\}/, "its trail; hosted in a window, the window's own way up");
  assert.match(at, /const crowded = \(\) => !!def\(\)\?\.tools && rest\(\)\.length > 0;/, "a narrow bar with tools of its own: `…` alone");
  assert.match(at, /This page did not open\./);
  assert.match(at, /<SettingsNotFound go=\{props\.go\} \/>/);
  assert.match(fn(settings, "SettingsNotFound"), /title="Nothing at this address" text="The setting may have moved\."[\s\S]*Open Settings/);
  // The search over the areas: an area the words name before the areas that only hold something by them.
  const finds = fn(settings, "settingsFinds");
  assert.match(finds, /const byName = hits\.filter\(\(h\) => wordsFound\(h\.name, q\)\);/);
  assert.match(finds, /rank: own\.length \? 0 : byName\.length \? 1 : 2/);
  assert.match(finds, /groups\.sort\(\(x, y\) => x\.rank - y\.rank\)/);
  assert.match(finds, /area: "projects", name: "Projects"/, "projects are found too");
});

test("Settings 4: the Sidebar section is live, typed, and reads the acting member's own row (multi-member safe)", () => {
  const side = fn(settings, "SidebarSections");
  // The member's own row, as the sidebar (P2-5) and Search read it: never the first of the workspace's.
  assert.match(side, /const mine = useRow\("member", \(\) => status\(\)\?\.member \?\? null\);/);
  assert.doesNotMatch(side, /useRows\("member"|members\(\)\[0\]/);
  assert.doesNotMatch(code(side), /as unknown as/);
  assert.match(side, /<LSection name="Sidebar" id="us-ss" note="Hidden sections stay in Search">/);
  assert.match(side, /disabled=\{!me\(\)\}/, "not pressed before the member's row is read");
  // One direction: on is shown, whichever way the field is kept.
  for (const [key, field] of [["hideSettledOutcomes", "hide_settled_outcomes"], ["hideSettledThreads", "hide_settled_threads"], ["hideSettledDiscussions", "hide_settled_discussions"], ["hideSnoozedThreads", "hide_snoozed_threads"], ["hideWorkingSection", "hide_working_section"]])
    assert.ok(settings.includes(`on: (p) => !p.${key}, field: "${field}", flip: true`), field);
  assert.match(fn(settings, "GeneralPage"), /<SidebarSections \/>\s*<LSection name="This device" note="Not synced">/);
  // On the phone its switch rows stand 44 apart: each switch's hit area is 44, never lying over the next one's.
  assert.match(css, /html\[data-u-at="phone"\] :is\(\.us-page,\.pjp\) :not\(\.u-toggle\) > \.u-switch::before\{inset:-10px -6px\}/);
  // "Your name" renames the acting member only, read the same way.
  assert.match(fn(settings, "GeneralPage"), /const mine = useRow\("member", \(\) => status\(\)\?\.member \?\? null\);/);
  assert.doesNotMatch(fn(settings, "GeneralPage"), /members\(\)\[0\]/);
});

test("Settings 6 and 3: no Usage tab, and Settings' search names no channel", () => {
  // The window is retired; a way in that names Usage opens Models' prices (route.ts, settingsOfTab).
  assert.match(read("route.ts"), /if \(t === "usage"\) return settingsAt\("models", "prices"\);/);
  assert.match(read("settings/Harnesses.tsx"), /<ModelPricesPart \/>/);
  assert.ok(!settings.includes("<UsageSettingsPart"), "the window draws no Usage tab");
  assert.ok(!F.findSettings("usage", false).some((f) => f.tab === "Usage"));
  assert.ok(F.findSettings("model prices", false).some((f) => f.tab === "Harnesses"));
  for (const q of ["channels", "add a channel", "attach a plugin"]) assert.deepEqual(F.findSettings(q, false), [], q);
  // Integrations Wave B (INTEGRATIONS_UNIFIED_SPEC 2): Settings search finds every built-in integration and "Add custom
  // plugin". The iMessage integration and that page are Integrations' own, never the Assistant's channel or its plugins.
  for (const q of ["imessage", "custom plugin"]) {
    const hits = F.findSettings(q, false);
    assert.ok(hits.length && hits.every((f) => f.tab === "Integrations"), `${q}: ${JSON.stringify(hits)}`);
  }
});

// ------------------------------------------------------------ Step 4 (Review 1 #10174, #10178; audit #10206)

/** The hub's own list of settings (`crates/proto/src/settings.rs`), the system rows with the tab each is filed on. */
const RECORD = [
  ["Models", "Harnesses"], ["Accounts", "Harnesses"], ["Dictation", "Dictation"], ["Harnesses", "Harnesses"], ["Places", "Places"],
  ["Updates", "Places"], ["API providers", "Harnesses"], ["pill-router", "Harnesses"], ["Connections", "Integrations"], ["Channels", "Assistant"],
  ["Plugins", "Assistant"], ["Contacts", "Assistant"], ["Git", "Integrations"], ["Past sessions", "Memory"], ["Devices", "Devices"], ["Nodes", "Places"],
  ["Isolated VM", "Places"], ["Where new runs start", "Places"], ["Hub", "Places"], ["How screens reach the hub", "Places"], ["Sandboxes", "Places"],
  ["Read aloud", "Dictation"], ["Usage", "Usage"], ["Workspace name", "System"], ["Assistant's name", "Assistant"], ["Time zone", "System"],
  ["Rules budget", "System"], ["Default model", "System"], ["Approvals", "System"], ["Auto-settle", "System"], ["Assistant model", "Assistant"],
  ["Merge drafts to one person", "Assistant"], ["Decision model", "System"], ["Your name", "System"],
].map(([name, tab]) => ({ name, tab, scope: "system" }));

test("P1-2: General draws Merge drafts from the whole record, though the hub files it under the Assistant", () => {
  const all = F.generalDrawn(RECORD);
  // The assistant's picture (Wave 2, #45157) is drawn only for a hub whose record names it; this record is older.
  assert.deepEqual(all, { yourName: true, mergeDrafts: true, timeZone: true, assistantPicture: false });
  // Agents' rows the same way; idle compaction (#51636) is newer than this record.
  assert.deepEqual(F.agentsDrawn(RECORD), { approvals: true, autoSettle: true, autoCompactIdle: false });
  // Only the System tab's rows, as the window gave General before: the row was lost.
  const systemOnly = F.generalDrawn(RECORD.filter((r) => r.tab === "System"));
  assert.equal(systemOnly.mergeDrafts, false);
  assert.equal(F.generalDrawn([{ name: "Merge drafts to one person", tab: "Assistant", scope: "system" }]).mergeDrafts, true);
  // A project's own setting of the same name is not the workspace's.
  assert.equal(F.agentsDrawn([{ name: "Approvals", tab: "Project", scope: "project" }]).approvals, false);
  const page = fn(settings, "GeneralPage");
  assert.match(page, /<Show when=\{drawn\(\)\.mergeDrafts\}>\s*<LChoice\s+name="Merge drafts"/);
  assert.ok(page.includes('"workspace.set_drafts_window"'));
});

test("P2-2: with the hub's own record, Settings' search offers General's rows by their page names and no moved row", () => {
  const areas = [
    { tab: "System", area: "general", entries: F.generalFinds(RECORD) },
    { tab: "System", area: "agents", entries: F.agentsFinds(RECORD, true) },
    { tab: "Memory", area: "memory", entries: [{ name: "Upload sessions", words: "upload jsonl", path: ["upload"] }, { name: "Copy prompt", words: "prompt", path: ["upload"] }] },
    // Models' own finds for its Defaults section, as `modelsIndex()` lists them (Harnesses.tsx).
    { tab: "Harnesses", area: "models", entries: [{ name: "Default model", path: [], words: "personal home threads new project roles" }, { name: "Naming threads", path: ["naming"], words: "titles name new threads fallbacks" }] },
  ];
  const find = (q) => F.findSettings(q, false, RECORD, true, areas);
  for (const q of ["channels", "plugins", "assistant model", "assistant's name"]) assert.deepEqual(find(q), [], q);
  // "contacts" finds integrations alone (Wave B), and nothing of the Assistant's.
  assert.ok(find("contacts").every((f) => f.tab === "Integrations"), JSON.stringify(find("contacts")));
  // "usage" finds General's "Days begin in" (its day is Usage's), never a Usage tab or the record's "Usage".
  assert.deepEqual(find("usage").map((f) => [f.tab, f.words]), [["System", "Days begin in"]]);
  for (const [q, name] of [["approvals", "Approvals"], ["auto-settle", "Auto-settle"]]) assert.deepEqual(find(q).map((f) => [f.words, f.area, f.path]), [[name, "agents", []]], q);
  const drafts = find("merge drafts");
  assert.deepEqual(drafts.map((f) => [f.tab, f.words, f.area, f.path]), [["System", "Merge drafts", "general", []]]);
  assert.ok(!find("merge drafts to one person").some((f) => f.words === "Merge drafts to one person"), "the record's name is not offered");
  // Memory's finds open the page they are on.
  assert.deepEqual(find("copy prompt").map((f) => f.path), [["upload"]]);
  // General lists only the rows it draws.
  const bare = F.generalFinds([{ name: "Time zone", tab: "System", scope: "system" }]).map((e) => e.name);
  assert.ok(bare.includes("Time zone") && !bare.includes("Your name") && !bare.includes("Merge drafts") && !bare.includes("Default model"), bare.join());
  // Every link About draws is found by its name, and Discord by its own word.
  const about = F.generalFinds([]).map((e) => e.name);
  assert.deepEqual(LEGAL_LINKS.map((l) => l.name).filter((n) => !about.includes(n)), [], "a link in About the search does not list");
  for (const l of LEGAL_LINKS) assert.ok(find(l.name).some((f) => f.area === "general" && f.words === l.name), l.name);
  assert.deepEqual(find("discord").filter((f) => f.area === "general").map((f) => [f.tab, f.words, f.path]), [["System", "Discord", []]]);
  // The model rows are Models' finds alone: General never lists them, even with the hub's whole record.
  const general = F.generalFinds(RECORD).map((e) => e.name);
  assert.ok(!general.includes("Default model") && !general.includes("Naming threads"), general.join());
  // Search finds each once, on Models at its page, and never on General.
  assert.deepEqual(find("default model").filter((f) => f.area).map((f) => [f.area, f.words, f.path]), [["models", "Default model", []]]);
  assert.deepEqual(find("naming threads").filter((f) => f.area).map((f) => [f.area, f.words, f.path]), [["models", "Naming threads", ["naming"]]]);
  assert.equal(find("default model").filter((f) => f.area === "general").length, 0, "no General hit for Default model");
  assert.equal(find("naming threads").filter((f) => f.area === "general").length, 0, "no General hit for Naming threads");
  // The other tabs still find by the record and their own words.
  assert.ok(find("machines").some((f) => f.tab === "Places"));
  assert.ok(!find("isolated vm").some((f) => f.tab === "Places"), "Isolated VMs is an area of its own");
  assert.ok(find("connections").some((f) => f.tab === "Integrations"));
  // No stale System or Memory word list is left in findSettings.ts.
  const src = read("settings/findSettings.ts");
  assert.ok(!/\n  System: \[/.test(src) && !/\n  Memory: \[/.test(src));
  assert.match(settings, /index: \(\) => generalIndex\(settings\(\)\)/);
});

test("P1-3: up from every Memory page lands on a page, never on Nothing at this address", () => {
  const titleSrc = fn(memory, "memoryTitle").replace(/^export /, "").replace("(path: string[]): string", "(path)").replace(/!\]/g, "]");
  const upSrc = fn(memory, "memoryUp").replace(/^export /, "").replace("(path: string[]): string[]", "(path)");
  const { memoryTitle, memoryUp } = new Function("sourceTitle", `${titleSrc}\n${upSrc}\nreturn { memoryTitle, memoryUp };`)((id) => ({ src_1: "Claude Code" })[id] ?? "Not found");
  const pages = [["search"], ["upload"], ["source", "src_1"]];
  for (const p of pages) {
    const up = memoryUp(p);
    assert.deepEqual(up, [], `${p.join("/")} goes back to Memory`);
    assert.equal(memoryTitle(up), "Memory");
  }
  assert.equal(memoryTitle(["source"]), "Memory", "source alone is Memory's page");
  assert.equal(memoryTitle(["source", "src_1"]), "Claude Code");
  assert.equal(memoryTitle(["source", "gone"]), "Not found");
  assert.equal(memoryTitle(["nope"]), "Not found");
  assert.match(memory, /<Show when=\{page\(\) === "" \|\| \(page\(\) === "source" && props\.path\.length === 1\)\}>\s*<MemoryPage/);
  assert.match(settings, /memory: \{ Area: [^\n]*up: memoryUp \}/);
  // SettingsAt asks the area what stands above a page inside it.
  const at = fn(settings, "SettingsAt");
  assert.match(at, /def\(\) && rest\(\)\.length && !def\(\)!\.within\?\.\(rest\(\)\) \? \(def\(\)!\.up\?\.\(rest\(\)\) \?\? rest\(\)\.slice\(0, -1\)\) : null/);
  assert.match(at, /createEffect\(said, \(x\) => \(x \? sayAbove\(x\.at, x\.steps\) : undefined\)\);/);
  // What is shown within an area's own page (a Vault entry beside its list) is no page of its own: the trail is the area's.
  assert.match(at, /return a && rest\(\)\.length && def\(\)\?\.within\?\.\(rest\(\)\) \? settingsAt\(a\) : null;/);
});

test("P2-3: SettingsAt makes its areas once and keys the page on the area's id", () => {
  const at = fn(settings, "SettingsAt");
  assert.match(at, /const own = ownAreas\(\(\) => props\.settings \?\? \[\]\);\s*const defs = createMemo\(\(\) => \(\{ \.\.\.\(props\.areas \?\? \{\}\), \.\.\.own \}\)\);/);
  assert.match(at, /<Show when=\{area\(\)\} keyed>\s*\{\(at\) =>/);
  // Its title says when there is no page, but for an area that says so itself (`found`).
  assert.match(at, /<Show when=\{def\(\)\?\.found\?\.\(rest\(\)\) \?\? \(!!def\(\) && title\(\) !== "Not found"\)\} fallback=\{<SettingsNotFound go=\{props\.go\} \/>\}>/);
  assert.ok(!/<Show when=\{title\(\) !== "Not found" \? def\(\) : null\} keyed/.test(at), "not keyed on the definition");
  assert.match(fn(settings, "SettingsAreaList"), /const own = ownAreas\(/);
  assert.ok(!/export function NotHere/.test(settings), "one Not found page");
});

test("P2-1 and K21: every control that waits keeps the focus with aria-disabled; nothing after PressPill disables on props.disabled ||", () => {
  const after = form.slice(form.indexOf("export function PressPill"));
  assert.doesNotMatch(after, /disabled=\{props\.disabled \|\| /);
  assert.match(fn(form, "SwitchIn"), /disabled=\{props\.disabled\}\s*aria-disabled=\{props\.busy \? "true" : undefined\}/);
  assert.match(fn(form, "SwitchIn"), /onCheckedChange=\{\(on: boolean\) => props\.busy \|\| props\.onChange\(on\)\}/);
  assert.match(fn(form, "LChoice"), /if \(busy\(\)\) return void \(el && \(el\.value = value\(\)\)\);/, "a change while it waits is put back");
  assert.match(fn(form, "LLongChoice"), /aria-disabled=\{busy\(\) \? "true" : undefined\}/);
  assert.match(fn(form, "LText"), /disabled=\{key\(\) && !typed\(\)\.trim\(\)\} aria-disabled=\{busy\(\) \? "true" : undefined\}/);
  assert.match(fn(form, "LCount"), /aria-label="One fewer" disabled=\{atMin\(\)\}/);
  assert.match(fn(form, "LCount"), /aria-label="One more" disabled=\{atMax\(\)\}/);
  assert.match(fn(parts, "LSection"), /aria-disabled=\{a\(\)\.busy \? "true" : undefined\}/);
  assert.match(fn(settings, "SettleSheet"), /<button type="button" class="u-btn pri" aria-disabled=\{busy\(\) \? "true" : undefined\}/);
  assert.match(css, /button\.us-row:is\(:disabled, \[aria-disabled="true"\]\),\s*\.us-row > \.us-row-e > \.sel\.us-wait,\s*\.us-sec-a\[aria-disabled="true"\] \{\s*opacity: var\(--u-dim\);/);
  assert.ok(!/opacity: 0\.45/.test(code(css)), "the one token");
});

test("P2-4 to P2-8: wide pages, toasts over the window, the phone's whole-row choice, Memory's line, Set a price", () => {
  assert.match(fn(parts, "LPage"), /data-wide=\{props\.wide \? "" : undefined\}/);
  assert.match(css, /\.us-col\[data-wide\] \{\s*max-width: var\(--u-wide\);/);
  // The window that kept the toast out of its inert page is retired: a page leaves the toast alone (Settings 1).
  assert.ok(!/persistentElements/.test(settings));
  // The phone: no select stacked under its name; the native select lies over the whole row.
  const phone = css.slice(css.indexOf('html[data-u-at="phone"] {'));
  assert.match(phone, /\.us-row\.us-pick > \.us-row-e > \.sel \{\s*position: absolute;\s*inset: 0;/);
  assert.ok(!/\.us-row\.us-pick \{\s*flex-wrap: wrap;/.test(css), "the retired stacked choice is gone");
  assert.ok(!/\.us-row\.us-model > \.us-row-e \{\s*flex-basis: 100%;/.test(css));
  assert.match(read("settings/Harnesses.tsx"), /<LRow\s+name="Default model"/, "Models draws the default model");
  assert.match(fn(memory, "MemoryModelRow"), /<LModel name="Memory model"/);
  // Memory's line in the list, and an upload that outlives its page.
  assert.match(memory, /export const memorySays = \(\): string => \(notSent\(\) > 0 \? `\$\{notSent\(\)\} not sent` : indexWord\(recallNow\(\)\)\);/);
  assert.match(memory, /export const memoryWaits = \(\): number => \(notSent\(\) > 0 \? 1 : 0\);/);
  assert.match(memory, /^const \[told, setTold\] = createSignal<Told \| null>\(null, \{ ownedWrite: true \}\);/m, "module state, not the page's");
  assert.match(memory, /value=\{notSent\(\) \? `\$\{notSent\(\)\} not sent` : uploaded\(\) === 1 \? `\$\{uploaded\(\)\} session` : `\$\{uploaded\(\)\} sessions`\} fault=\{notSent\(\) > 0\}/);
  assert.match(settings, /says: memorySays, waits: memoryWaits/);
  const word = new Function("str", "lagWords", `${fn(memory, "indexWord").replace(/^export /, "").replace("(r: Row): string", "(r)")}; return indexWord;`)((v) => (v == null ? "" : String(v)), (s) => `${Math.round(s / 60)} min`);
  assert.equal(word({}), "Checking");
  assert.equal(word({ known: true }), "Up to date");
  assert.equal(word({ known: true, pending: 3 }), "Indexing");
  assert.equal(word({ known: true, pending: 3, behind_s: 600 }), "Indexing, 10 min behind");
  assert.equal(word({ known: true, state: "error", answering: false }), "Not answering");
  // Set a price: the editor in view with the focus in it; prices alone still say a failed read.
  assert.match(usage, /ed\.scrollIntoView\(\{ block: "center" \}\);\s*ed\.querySelector<HTMLElement>\("input, select, button"\)\?\.focus\(\{ preventScroll: true \}\);/);
  assert.match(usage, /<Show when=\{props\.only === "prices" && readWhy\(\)\}>/);
});

test("Minors: LRow's help and its page, the refusal words, the stops' words, the phone's 56 and the count's field, no cycle", () => {
  const row = fn(parts, "LRow");
  assert.match(row, /const both = \(\) => !!props\.onOpen && !!props\.help;/);
  assert.match(row, /class="u-ib us-row-go"/);
  assert.match(fn(settings, "SettleSheet"), /wrote\("workspace\.set_auto_settle", \{ after_ms: ms \}, "Not saved\. Try again\."\)/);
  assert.match(fn(settings, "GeneralPage"), /wrote\("member\.rename", \{ member: str\(me\(\)!\.id\), name: v \}, "Not saved\. Try again\."\)/);
  // Its words keep their own order right to left (`<bdi>`): never the full stop first.
  assert.match(fn(parts, "LEmpty"), /<p class="us-none"><bdi>\{props\.text\}<\/bdi><\/p>/);
  assert.match(fn(settings, "SidebarSections"), /describedBy="us-ss-n"/);
  const phone = css.slice(css.indexOf('html[data-u-at="phone"] {'));
  assert.ok(phone.indexOf(".us-row:has(> .us-row-e > :is(.u-btn, .btn, .us-step))") < phone.indexOf(".us-row:has(.us-row-s)"), "56 wins over 52");
  // U5-A R1 (U1-B1): the phone keeps the kit's 16px for the count's field; its own rule holds only the box (room for
  // five digits, a job count of 10000, as on the desktop).
  assert.match(css, /html\[data-u-at="phone"\] \.us-step > \.us-step-n \{\s*box-sizing: border-box;\s*width: calc\(5ch \+ 4px\);\s*min-width: 44px;\s*height: 44px;\s*margin-block: -4px;\s*padding: 0;\s*font-variant-numeric: tabular-nums;\s*\}/);
  assert.ok(!/from "\.\/Form"/.test(overlay), "Overlay no longer imports Form: no Form -> kit/Sheet -> Overlay -> Form cycle");
});

test("M4: a section's phone row leads with a plus only when its action says it adds, never by the words on it", () => {
  assert.match(parts, /\n  add\?: boolean;\n/);
  assert.match(parts, /const showPlus = \(a: LAction\) => a\.add === true;/);
  assert.match(fn(parts, "LSection"), /<button type="button" class="us-row us-add"[^\n]*onClick=\{\(\) => press\(a\(\)\)\}>\s*<Show when=\{showPlus\(a\(\)\)\}>\s*<Ic i="i-plus" class="ic s" \/>\s*<\/Show>/);
  // So every section's own "Add …" and "New …" says it.
  const missed = [];
  for (const f of readdirSync(SRC, { recursive: true }).filter((n) => n.endsWith(".tsx"))) {
    const text = asEnglish(readFileSync(join(SRC, f), "utf8"), {}, AS_MARKUP);
    for (const m of text.matchAll(/<LSection\b[^\n]*?action=\{[^\n]*?label: "((?:Add|New)\b[^"]*)"([^\n]*)/g)) if (!/\badd: true/.test(m[2])) missed.push(`${f}: ${m[1]}`);
  }
  assert.deepEqual(missed, []);
});
