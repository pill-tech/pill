// Pictures and measures of the Views kit's rows, tables and boards (sidebar-pages/kit.css) drawn in real Views in the
// app, for the UI quality gate's look by eye (engineering/ui-quality-gate) and the item's own check
// (itm_01MAG53TEMYEASE5ANVTE8JTM1): the row chosen is a surface its controls step off; the focus shows on every row that
// takes it, chosen, pointed at or neither; a Page's own radius and padding win on a two-line row; words line up with the
// heading over them; tables, grids and long tables take a list row's tones, soft at the ends; a board's switch keeps its
// own width and its card is as soft as its column; a control stands 4px clear of its row's edges; a tone stops 8px from
// the page's edge; a table in a box that scrolls sideways gives it nothing to scroll down (Review 1 P2, #57109). Pictured
// too: a chosen row in focus, a row pointed at beside the chosen one, a grid in a split pane. At the desktop (1440x900, a mouse), a tablet (834x1194, a finger)
// and a phone (390x844, a finger), in Dark and Light. Every measure is said (`facts.json`); one that misses is said again
// at the end and the run exits 1. Not a test of the suite.
//
// itm_01MAH5MMK2ATTK0EXNRY0MKA1A and itm_01MAHE2RMTFQBYB3CGCNA881Z7 add "Release traffic" and "Release log": a switch too
// wide for the page draws no bar and squeezes no choice, and one of a single letter is a finger wide; a chart's end labels
// are whole; a quiet button that starts a line has its words on the text's edge; a control on a row pointed at keeps its
// shape, on the page and a panel; the line over a row that takes a tone stands aside; a switch, a field and a long
// table's button stand 4px clear of their row; a grid whose own element scrolls has nothing to scroll. And in the split
// pane, a detail with no padding of its own stands clear of the seam, and so does the list.
//
// The fix round (#59099, #59074) adds: the pointer on the red button and on the field themselves, not their row alone; the
// wide switch's ends fade while there is more past them, and its last choice is reached by pressing what shows, or from
// the keyboard, with no press lost and nothing else moved; a quiet button after bare words is not pulled onto them;
// `scrollTo` lands on its row under `scroll-behavior: smooth`, though rows grow on the way; an emptied `style` moves no
// words; and in High Contrast, the app's mode and the system's apart, a button on a panel's row still reads.
//
// itm_01MAM39RWC6EG3C5RS9SBNDK2Y adds "Release regions" and "Release notes": a switch's track keeps its shape on a row
// pointed at; a long table's switch stands 4px clear of its row; Japanese and long chart labels are whole and apart; a
// quiet "OK" starts on the text's edge; a left-to-right switch in a right-to-left part fades by its own direction; a wide
// switch of several choices, drawn anew with its counts on each press, is walked to its end and stays as the last is
// turned off; a detail that is one padded wrapper starts 24px from the seam, and one that holds more has all of its words
// clear of it; a phone's Back is a chevron and where it goes. "Release rings", measured alone (#67707 1): in Light, a
// panel's table that holds a switch steps its row down and the switch keeps its tones at rest, a table's and a long
// table's, with every other control on it 1.12 off the row; Dark, the page and a table with no switch are as they were.
//
//   CHROME=… node test/sidebar-pages-kit-rows-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp, evalInSession, throwDescribed } from "./browser.mjs";
import { cmd } from "./deliverables-seed.mjs";
import { media } from "./high-contrast-forced-colors-shots.mjs";

const out = resolve(process.argv[2] ?? "sidebar-pages-kit-rows-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const DEVICES = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
  // A tablet on its side, measured alone: the one frame where a finger meets a table that is not yet row cards.
  ["landscape", 1194, 834, true],
];

const row = (name, end, more = "") => `<div role="button" tabindex="0" class="u-row"${more}><span class="u-main">${name}</span>${end}</div>`;
const chip = (t, tone) => `<span class="u-chip"${tone ? ` data-tone="${tone}"` : ""}>${t}</span>`;
/** What stands on a row chosen: each control that is one tone step at rest. */
const CONTROLS = `${chip("Blocked", "outline")}${chip("P1")}<button type="button" class="u-btn soft">Retry</button>`;
const LIST = `<main class="u-page">
<section class="u-sec" data-at="page"><h2 class="u-h2">Checks</h2><div class="u-list">${row("Notes written", chip("Done", "outline"))}${row("Signing key ready", CONTROLS, ' data-on="true"')}<button type="button" class="u-row" data-next><span class="u-main">Upgrade from 0.1.1</span>${chip("Running", "outline")}</button>
<button type="button" class="u-row"><span class="u-two"><span>Rollback rehearsed</span><span class="u-sub">Devon · yesterday</span></span>${chip("Done", "outline")}</button></div></section>
<section class="u-panel" data-at="panel"><div class="u-sec"><h2 class="u-h2">Waiting on you</h2><div class="u-list">${row("Approve the changelog", chip("Today", "outline"))}${row("Pick the rollout hour", CONTROLS, ' data-on="true"')}${row("Confirm the owner on call", chip("Friday", "outline"))}</div></div></section>
<section class="u-sec" data-at="table"><h2 class="u-h2">Runs</h2><table class="u-table"><thead><tr><th>Suite</th><th data-prio="2">Machine</th><th class="u-num">Minutes</th></tr></thead><tbody><tr><td>Upgrade</td><td data-prio="2">Linux</td><td class="u-num">12</td></tr><tr><td>Rollback</td><td data-prio="2">Linux</td><td class="u-num">9</td></tr><tr><td>Boot</td><td data-prio="2">macOS</td><td class="u-num">4</td></tr></tbody></table></section>
</main><script>pill.ready();</script>`;
const card = (id, t, s) => `<article class="u-kcard" data-id="${id}"><div>${t}</div><div class="u-muted">${s}</div></article>`;
const BOARD = `<main class="u-page" data-layout="wide">
<div class="u-kanban"><section class="u-kcol" data-col="doing" data-active="true"><header>In review</header><div class="u-seg" role="radiogroup" aria-label="Whose"><button type="button" role="radio" aria-checked="true">Mine</button><button type="button" role="radio" aria-checked="false">All</button></div>${card("a", "Quieter switch labels", "Priya")}${card("b", "Softer board cards", "Devon")}</section><section class="u-kcol" data-col="done"><header>Done</header>${card("c", "Rows line up with headings", "Sam")}</section></div>
<section class="u-sec" data-at="grid"><h2 class="u-h2">Findings</h2><div id="grid"></div></section>
<section class="u-sec" data-at="long"><h2 class="u-h2">Events</h2><div id="long"></div></section>
</main><script>
function cell(row, c) {
  if (c.key !== "s" && c.key !== "act") return row[c.key];
  var e = document.createElement(c.key === "s" ? "span" : "button");
  e.className = c.key === "s" ? "u-chip" : "u-btn soft";
  if (c.key === "s") e.setAttribute("data-tone", "outline"); else e.type = "button";
  e.textContent = row[c.key];
  return e;
}
pill.ui.dataGrid(document.getElementById("grid"), { label: "Findings", selected: "f2", render: cell, columns: [{ key: "t", label: "Finding" }, { key: "o", label: "Owner", prio: 2 }, { key: "s", label: "State", prio: 2 }, { key: "act", label: "Next", prio: 2 }, { key: "n", label: "Seen", num: true }], rows: [{ id: "f1", t: "Slow first sync", o: "Priya", s: "Open", act: "Assign", n: 14 }, { id: "f2", t: "Login loops on Safari", o: "Devon", s: "In review", act: "Retry", n: 6 }, { id: "f3", t: "Typo on Home", o: "Sam", s: "Open", act: "Assign", n: 1 }] });
pill.ui.virtualTable(document.getElementById("long"), { label: "Events", onRow: function () {}, columns: [{ key: "w", label: "What" }, { key: "m", label: "Minute", num: true }], rows: [{ w: "Release cut", m: 2 }, { w: "Signed", m: 5 }, { w: "Published", m: 9 }] });
pill.ready();</script>`;
/** A grid in a split pane, where the tone ends with the pane. */
const SPLIT = `<main class="u-page" data-layout="wide"><div id="split"><div class="u-split-list"><div id="grid"></div></div><div class="u-split-detail"><section class="u-sec"><h2 class="u-h2">Login loops on Safari</h2><p class="u-note">Seen 6 times since Monday.</p><div class="u-panel"><div class="u-list">${row("Reproduced", chip("Yes", "outline"))}${row("Fix ready", chip("In review", "outline"))}</div></div></section></div></div></main><script>
var pane = pill.ui.splitPane(document.getElementById("split"), { label: "Findings and detail" });
pill.ui.dataGrid(document.getElementById("grid"), { label: "Findings", selected: "f2", onSelect: function () { pane.show("detail"); }, columns: [{ key: "t", label: "Finding" }, { key: "n", label: "Seen", num: true }], rows: [{ id: "f1", t: "Slow first sync", n: 14 }, { id: "f2", t: "Login loops on Safari", n: 6 }, { id: "f3", t: "Typo on Home", n: 1 }] });
pill.ready();</script>`;
/** Measured, not pictured: a Page's own shape on a two-line row, its own box on a list, rows of every kind. */
const KINDS = ['<button type="button" class="u-row" data-k="button"', '<a href="#x" class="u-row" data-k="a"', '<div role="button" tabindex="0" class="u-row" data-k="role-button"', '<div role="option" aria-selected="false" tabindex="0" class="u-row" data-k="option"', '<div tabindex="0" class="u-row" data-k="tabindex"'];
const each = (more) => KINDS.map((k) => `${k}${more}><span class="u-main">Row</span><span class="u-sub">Said</span></${k.slice(1).split(" ")[0]}>`).join("");
const PROBE = `<main class="u-page"><h2 class="u-h2">Own</h2><div class="u-list"><button type="button" class="u-row own" id="own"><span class="u-two"><span>One</span><span class="u-sub">Two</span></span></button></div>
<div data-focus="page"><div class="u-list">${each("")}${each(' data-on="true"')}</div></div><div class="u-panel" data-focus="panel"><div class="u-list">${each("")}${each(' data-on="true"')}</div></div>
<div class="u-panel" id="held"><table class="u-table"><thead><tr><th>Head</th></tr></thead><tbody><tr><td>Cell</td></tr></tbody></table></div>
<div class="u-seg" id="page-seg" role="radiogroup" aria-label="Show"><button type="button" role="radio" aria-checked="true">Mine</button><button type="button" role="radio" aria-checked="false">All</button></div>
<div class="u-list card-list" id="card-list"><button type="button" class="u-row"><span class="u-main">In a card</span></button></div>
<div class="u-list scroll-list" id="scroll-list"><button type="button" class="u-row"><span class="u-main">In a box that scrolls</span></button></div>
<div class="scroll" id="scroll-table"><table class="u-table"><thead><tr><th>Run</th><th class="u-num">Minutes</th></tr></thead><tbody><tr><td>First</td><td class="u-num">4</td></tr><tr><td>Last</td><td class="u-num">9</td></tr></tbody></table></div>
<div class="scroll" id="scroll-long"><div id="long"></div></div>
<div class="u-list" id="held-rows">${["", ' data-on="true"'].map((on) => `<div class="u-row"${on}><span class="u-main">Held</span><button type="button" class="u-btn">Go</button></div><div class="u-row"${on}><span class="u-main">Held</span><div class="u-seg"><button type="button" aria-pressed="true">On</button><button type="button" aria-pressed="false">Off</button></div></div>`).join("")}</div>
<table class="u-table" id="held-cells"><tbody><tr><td>Held</td><td><button type="button" class="u-btn">Go</button></td></tr></tbody></table>
</main><style>.own{border-radius:6px;padding-block:0}.card-list{background:var(--u-panel);border-radius:12px}.scroll-list,.scroll{overflow-x:auto}</style><script>
pill.ui.virtualTable(document.getElementById("long"), { label: "Long", columns: [{ key: "w", label: "What" }], rows: [{ w: "One" }, { w: "Two" }] });
pill.ready();</script>`;
/** The kit's loose ends, on a page an agent might write: a wide switch, a chart, quiet buttons, a table on each surface. */
const SOURCES = ["X", "Search", "Newsletter", "Product Hunt", "Hacker News", "YouTube", "Podcasts", "Partners", "Direct", "Conferences", "Referrals", "Communities", "Webinars", "Documentation", "Marketplaces"];
const suite = (name, state, act, kind = "soft") => `<tr><td>${name}</td><td data-prio="2">${chip(state, "outline")}</td><td data-prio="2">${chip("P1")}</td><td class="u-num"><button type="button" class="u-btn ${kind}">${act}</button></td></tr>`;
const suites = (id) => `<table class="u-table" id="${id}"><thead><tr><th>Suite</th><th data-prio="2">State</th><th data-prio="2">Rank</th><th class="u-num">Next</th></tr></thead><tbody>${suite("Upgrade", "Passed", "Open")}${suite("Rollback", "Blocked", "Retry")}<tr><td>Signing</td><td data-prio="2">${chip("Waiting", "outline")}</td><td data-prio="2">${chip("P1")}</td><td class="u-num"><input class="u-input short" placeholder="Add an owner" aria-label="Owner"></td></tr>${suite("Boot", "Failed", "Drop", "danger")}</tbody></table>`;
const LOOSE = `<main class="u-page">
<section class="u-sec" data-at="visits"><h2 class="u-h2">Visits by source</h2>
<div class="u-seg" id="wide" role="radiogroup" aria-label="Source">${SOURCES.map((t, i) => `<button type="button" role="radio" aria-checked="${i === 0}">${t}</button>`).join("")}</div>
<div id="line"></div>
<div id="said">Updated 3 minutes ago <button type="button" class="u-btn quiet">Refresh</button></div></section>
<section class="u-sec" data-at="page"><h2 class="u-h2">Suites</h2>${suites("on-page")}</section>
<section class="u-panel" data-at="panel"><div class="u-sec"><h2 class="u-h2">Waiting on you</h2><div class="u-list"><button type="button" class="u-row" id="panel-row"><span class="u-main">Approve the changelog</span>${chip("P1")}${chip("Today", "outline")}</button><button type="button" class="u-row"><span class="u-main">Pick the rollout hour</span>${chip("Friday", "outline")}</button></div>${suites("on-panel")}</div></section>
<section class="u-sec" data-at="held"><h2 class="u-h2">Rollout</h2><div class="u-list" id="held-rows"><div class="u-row"><span class="u-main">Audience</span><div class="u-seg" role="radiogroup" aria-label="Audience"><button type="button" role="radio" aria-checked="true">X</button><button type="button" role="radio" aria-checked="false">All</button></div></div><div class="u-row"><span class="u-main">Owner</span><input class="u-input short" value="Priya" aria-label="Owner"></div><div class="u-row"><span class="u-main">Hour</span><select class="u-select short" aria-label="Hour"><option>09:00</option></select></div></div></section>
</main><style>.short{width:140px}</style><script>
document.getElementById("wide").addEventListener("click", function (e) { var b = e.target.closest("button"); if (!b) return; Array.from(this.children).forEach(function (c) { c.setAttribute("aria-checked", String(c === b)); }); });
pill.charts.line(document.getElementById("line"), { label: "Visits a run", height: 140, labels: ["Run 1", "Run 2", "Run 3", "Run 4", "Run 5", "Run 6"], series: [{ name: "Visits", values: [120, 180, 160, 240, 310, 290] }] });
pill.ready();</script>`;
/** A long table with a button in every row, a grid whose own element scrolls, and an empty state that offers one. */
const LOG = `<main class="u-page">
<section class="u-sec" data-at="long"><h2 class="u-h2">Events</h2><div id="long"></div></section>
<section class="u-sec" data-at="grid"><h2 class="u-h2">Machines</h2><div id="grid" class="scroller"></div></section>
<div class="u-empty"><span>No alerts</span><button type="button" class="u-btn quiet" id="empty-lead">Clear filters</button></div>
</main><style>.scroller{overflow-x:auto}</style><script>
pill.ui.virtualTable(document.getElementById("long"), { label: "Events", onRow: function () {}, render: function (row, c) { if (c.key !== "act") return row[c.key]; var b = document.createElement("button"); b.type = "button"; b.className = "u-btn soft"; b.textContent = row.act; return b; }, columns: [{ key: "w", label: "What" }, { key: "m", label: "Minute", num: true, width: "72px" }, { key: "act", label: "Next", width: "88px" }], rows: [{ w: "Release cut", m: 2, act: "Open" }, { w: "Signed", m: 5, act: "Verify" }, { w: "Published", m: 9, act: "Open" }, { w: "Announced", m: 14, act: "Undo" }] });
pill.ui.dataGrid(document.getElementById("grid"), { label: "Machines", selected: "m2", columns: [{ key: "t", label: "Machine" }, { key: "o", label: "System", prio: 2 }, { key: "n", label: "Runs", num: true }], rows: [{ id: "m1", t: "Builder 1", o: "Linux", n: 14 }, { id: "m2", t: "Builder 2", o: "Linux", n: 6 }, { id: "m3", t: "Laptop", o: "macOS", n: 1 }] });
pill.ready();</script>`;
/** What the kit's follow-up (itm_01MAM39RWC6EG3C5RS9SBNDK2Y) touches, on one page. */
const REGIONS = ["Kanto", "Kansai", "Tohoku", "Hokkaido", "Kyushu", "Shikoku", "Chubu", "Chugoku", "Okinawa", "Nordics", "Benelux", "Iberia", "Balkans", "Baltics"];
const ring = (name, on) => `<tr><td>${name}</td><td class="u-num"><div class="u-seg" role="radiogroup" aria-label="${name}"><button type="button" role="radio" aria-checked="${on === 0}">Canary</button><button type="button" role="radio" aria-checked="${on === 1}">All</button></div></td></tr>`;
const rings = (id) => `<table class="u-table" id="${id}"><thead><tr><th>Region</th><th class="u-num">Ring</th></tr></thead><tbody>${ring("Kanto", 0)}${ring("Kansai", 1)}${ring("Tohoku", 0)}</tbody></table>`;
const AREAS = `<main class="u-page">
<section class="u-sec" data-at="regions"><h2 class="u-h2">Regions</h2><div class="u-seg" id="many" role="group" aria-label="Regions"></div></section>
<section class="u-sec" data-at="page"><h2 class="u-h2">Rings</h2>${rings("rings-page")}</section>
<section class="u-panel" data-at="panel"><div class="u-sec"><h2 class="u-h2">Waiting on you</h2>${rings("rings-panel")}</div></section>
<section class="u-sec" data-at="charts"><h2 class="u-h2">Visits by day</h2><div id="ja"></div><h2 class="u-h2">Visits by source</h2><div id="sources"></div></section>
<section class="u-sec" data-at="hosts"><h2 class="u-h2">Hosts</h2><div id="hosts"></div></section>
<section class="u-sec" dir="rtl"><div class="u-seg" id="ltr" dir="ltr" role="radiogroup" aria-label="Source">${SOURCES.map((t, i) => `<button type="button" role="radio" aria-checked="${i === 0}">${t}</button>`).join("")}</div></section>
<div class="u-empty"><span>No alerts</span><button type="button" class="u-btn quiet" id="ok">OK</button></div>
</main><script>
var names = ${J(REGIONS)}, on = new Set([0]);
function draw() { var was = document.getElementById("many"), s = was.cloneNode(false); names.forEach(function (n, i) { var b = document.createElement("button"); b.type = "button"; b.dataset.i = i; b.setAttribute("aria-pressed", String(on.has(i))); b.textContent = on.has(i) ? n : n + " " + (i + 3); s.append(b); }); was.replaceWith(s); }
draw();
document.addEventListener("click", function (e) { var b = e.target.closest("#many > button"); if (!b) return; var i = Number(b.dataset.i); if (on.has(i)) on.delete(i); else on.add(i); draw(); });
pill.charts.line(document.getElementById("ja"), { label: "Visits by day", height: 140, labels: ["十二月十九日", "十二月二十日", "十二月二十一日", "十二月二十二日", "十二月二十三日", "十二月二十四日"], series: [{ name: "Visits", values: [120, 180, 160, 240, 310, 290] }] });
pill.charts.bar(document.getElementById("sources"), { label: "Visits by source", height: 140, labels: ["Search engines", "Newsletter issue", "Conference talks", "Partner referrals", "Podcast adverts", "Documentation", "Product Hunt", "Hacker News"], series: [{ name: "Visits", values: [310, 280, 90, 140, 60, 220, 180, 260] }] });
pill.ui.virtualTable(document.getElementById("hosts"), { label: "Hosts", onRow: function () {}, render: function (row, c) { if (c.key !== "on") return row[c.key]; var s = document.createElement("div"); s.className = "u-seg"; s.setAttribute("role", "radiogroup"); s.setAttribute("aria-label", row.w); ["On", "Off"].forEach(function (w, i) { var b = document.createElement("button"); b.type = "button"; b.setAttribute("role", "radio"); b.setAttribute("aria-checked", String((i === 0) === row.on)); b.textContent = w; s.append(b); }); return s; }, columns: [{ key: "w", label: "Host" }, { key: "on", label: "Alerts", width: "120px" }], rows: [{ w: "Builder 1", on: true }, { w: "Builder 2", on: false }, { w: "Laptop", on: true }] });
pill.ready();</script>`;
/** A split pane whose detail is padded by a wrapper of the Page's own. */
const PADDED = SPLIT.replace('<div class="u-split-detail"><section class="u-sec">', '<div class="u-split-detail"><section class="u-sec inner">').replace("</main><script>", "</main><style>.inner{padding:0 20px}</style><script>");
/** Every control on a row that holds a switch, and on one that does not, as a table and a long table, on each surface. */
const mixed = (name, seg) => `<tr><td>${name}</td><td>${chip("Passed", "outline")}</td><td>${chip("P1")}</td><td><button type="button" class="u-btn soft">Retry</button></td><td><button type="button" class="u-btn danger">Drop</button></td><td><input class="u-input short" placeholder="Add an owner" aria-label="Owner"></td>${seg ? `<td><div class="u-seg" role="radiogroup" aria-label="${name}"><button type="button" role="radio" aria-checked="true">On</button><button type="button" role="radio" aria-checked="false">Off</button></div></td>` : ""}</tr>`;
const mix = (on) => ["seg", "none"].map((k) => `<table class="u-table" id="${on}-table-${k}"><tbody>${mixed("Kanto", k === "seg")}${mixed("Kansai", k === "seg")}${mixed("Tohoku", k === "seg")}</tbody></table><div id="${on}-long-${k}"></div>`).join("");
const MIXED = `<main class="u-page" data-layout="wide"><section class="u-sec">${mix("page")}</section><section class="u-panel">${mix("panel")}</section></main><style>.short{width:140px}</style><script>
["page", "panel"].forEach(function (on) { ["seg", "none"].forEach(function (k) {
  var from = document.getElementById(on + "-table-" + k).rows[0];
  pill.ui.virtualTable(document.getElementById(on + "-long-" + k), { label: on + " " + k, onRow: function () {}, columns: Array.from(from.cells, function (c, i) { return { key: String(i), label: "Column " + i }; }), rows: [{ n: "Kanto" }, { n: "Kansai" }, { n: "Tohoku" }], render: function (row, c) { if (c.key === "0") return row.n; return from.cells[Number(c.key)].firstElementChild.cloneNode(true); } });
}); });
pill.ready();</script>`;
const VIEWS = [
  ["release-regions", "Release regions", "globe", AREAS],
  ["release-notes", "Release notes", "file-text", PADDED],
  ["release-traffic", "Release traffic", "bar-chart", LOOSE],
  ["release-log", "Release log", "activity", LOG],
  ["release-checks", "Release checks", "check-square", LIST],
  ["release-review", "Release review", "kanban", BOARD],
  ["release-findings", "Release findings", "bug", SPLIT],
  ["row-kinds", "Row kinds", "layers", PROBE],
  ["release-rings", "Release rings", "layers", MIXED],
];

const CLEAR = "rgba(0, 0, 0, 0)";
const facts = [], misses = [], shots = [];
function hold(at, what, ok, got) {
  facts.push({ at, what, ok: !!ok, got });
  if (!ok) misses.push(`${at}: ${what} ${J(got)}`);
  console.log(`${ok ? "ok  " : "MISS"} ${at}: ${what} ${J(got)}`);
}
async function attempt(name, fn) {
  try {
    await fn();
  } catch (e) {
    misses.push(`${name}: did not draw (${String(e.message).slice(0, 300)})`);
    console.log(`MISS ${name}: did not draw: ${String(e.message).slice(0, 300)}`);
  }
}

/** In a View's own frame: the tone painted under an element (every ground below it laid over the last), and contrast. */
const TOOLS = `(() => {
  const cv = document.createElement('canvas'); cv.width = cv.height = 1; const cx = cv.getContext('2d', { willReadFrequently: true });
  const lay = (list) => { cx.clearRect(0, 0, 1, 1); for (const c of list) { cx.fillStyle = c; cx.fillRect(0, 0, 1, 1); } return [...cx.getImageData(0, 0, 1, 1).data].slice(0, 3); };
  const grounds = (e) => { const l = []; for (let p = e; p; p = p.parentElement) { const own = [getComputedStyle(p).backgroundColor]; const by = p.matches('.u-table tbody tr') ? p.querySelector('td') : p.matches('.u-vt-row') ? p : null; const b = by && getComputedStyle(by, '::before'); if (b && b.content !== 'none') own.push(b.backgroundColor); l.unshift(...own); } return l; };
  const lum = (c) => { const f = c.map((v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * f[0] + 0.7152 * f[1] + 0.0722 * f[2]; };
  const T = {
    tone: (e) => lay(grounds(e)),
    ink: (e) => { const u = T.tone(e); return lay(['rgb(' + u + ')', getComputedStyle(e).color]); },
    contrast: (e) => { const a = lum(T.ink(e)), b = lum(T.tone(e)); return Math.round(((Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)) * 100) / 100; },
    // A field's placeholder on the field.
    hint: (e) => { const u = T.tone(e); const a = lum(lay(['rgb(' + u + ')', getComputedStyle(e, '::placeholder').color])), b = lum(u); return Math.round(((Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)) * 100) / 100; },
    // Where an element's words start: its first text's own box.
    words: (e) => { const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT, { acceptNode: (n) => (n.textContent.trim() ? 1 : 2) }); const r = document.createRange(); r.selectNodeContents(w.nextNode()); return Math.round(r.getBoundingClientRect().left * 10) / 10; },
  };
  globalThis.__t = T;
  return true;
})()`;

/** `run(expression)` in the open View's own frame (a process of its own), and `close`. */
async function frameOf(app, ready, finger) {
  for (let tries = 0; tries < 200; tries++) {
    const { targetInfos } = await app.cdp("Target.getTargets", {});
    for (const t of targetInfos.filter((x) => x.type === "iframe" && x.url.includes("/sandbox/frame"))) {
      const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true });
      const run = (expression) => evalInSession(app.cdp, sessionId, expression).catch(throwDescribed);
      if (await run(`!!document.querySelector(${J(ready)}) && !!document.documentElement.dataset.pointer`).catch(() => false)) {
        await run(TOOLS);
        // A tablet's and a phone's scrollbars lie over the page and are gone at rest; the test browser's stand in it. By a
        // sheet of the document's own: Emulation.setScrollbarsHidden leaves the bar of a box already drawn (a board's).
        if (finger) await run(`(() => { const s = new CSSStyleSheet(); s.replaceSync('* { scrollbar-width: none !important; }'); document.adoptedStyleSheets = [...document.adoptedStyleSheets, s]; return true; })()`);
        return { run, send: (m, p) => app.cdp(m, p, sessionId), close: () => app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {}) };
      }
      await app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {});
    }
    await wait(100);
  }
  throw new Error(`no View frame showing ${ready}`);
}
/** How far two tones stand apart, as a contrast ratio. */
const lum = (c) => c.map((v) => v / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((n, v, i) => n + v * [0.2126, 0.7152, 0.0722][i], 0);
const apart = (a, b) => Math.round(((Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05)) * 100) / 100;
/** A control at rest stands about this far off the page: on a row pointed at it may not fall under it. */
const HELD = 1.12;
const differ = (a, b) => a.some((v, i) => Math.abs(v - b[i]) >= 4);

for (const [device, width, height, finger] of DEVICES) {
  const app = await openApp({ width, height, hover: !finger });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
    if (finger) {
      await app.send("Emulation.setScrollbarsHidden", { hidden: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    }
    for (const [slug, title, icon, html] of VIEWS) cmd(app.hub, "sidebar_page.upsert", { home: true, slug, title, icon, html });
    for (const mode of ["ink", "paper"]) {
      const tag = (s) => `${s}-${device}-${mode === "ink" ? "dark" : "light"}`;
      const open = async (slug, ready) => {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
        await app.run(`(__pill.go({ project: null, screen: { kind: "view", slug: ${J(slug)} } }), true)`);
        await app.until(`(() => { const e = document.querySelector('.vw-screen iframe'); return !!e && e.getBoundingClientRect().height > 0; })()`, 30_000);
        await wait(900);
        return frameOf(app, ready, finger);
      };
      const shoot = async (name) => {
        await wait(300);
        await app.shot(join(out, `${name}.png`));
        shots.push(`${name}.png`);
      };

      /** The mouse on an element of the open View, in the app's own window. */
      const point = async (f, sel) => {
        const o = await app.run(`(() => { const r = document.querySelector('.vw-screen iframe').getBoundingClientRect(); return { x: r.left, y: r.top }; })()`);
        const b = await f.run(`(() => { const e = document.querySelector(${J(sel)}); e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return { x: r.left + r.width / 3, y: r.top + r.height / 2 }; })()`);
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: Math.round(o.x + b.x), y: Math.round(o.y + b.y) });
        await wait(300);
        return f.run(`document.querySelector(${J(sel)}).matches(':hover')`);
      };
      /** A real press where an element shows: a mouse's, or a finger's. */
      const press = async (f, sel) => {
        const o = await app.run(`(() => { const r = document.querySelector('.vw-screen iframe').getBoundingClientRect(); return { x: r.left, y: r.top }; })()`);
        const b = await f.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        const [x, y] = [Math.round(o.x + b.x), Math.round(o.y + b.y)];
        if (finger) {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
          await wait(60);
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        } else {
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
          await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
          await wait(120); // held as a hand holds it: a track that moved at the press would lose it
          await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
        }
        await wait(900);
      };
      const pictured = device !== "landscape";

      if (pictured) await attempt(tag("checks"), async () => {
        const at = tag("checks");
        const f = await open("release-checks", '[data-at="panel"] .u-row[data-on]');
        // A picture first: nothing pointed at, nothing in focus.
        await shoot(at);
        const v = await f.run(`(() => { const t = __t; const q = (s) => document.querySelector(s); return {
          sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth,
          chosen: ['page', 'panel'].map((p) => { const r = q('[data-at=' + p + '] .u-row[data-on]'); return { on: p, row: t.tone(r), under: t.tone(r.parentElement), clear: (() => { const a = r.getBoundingClientRect(), b = r.querySelector('.u-btn').getBoundingClientRect(); return [b.top - a.top, a.bottom - b.bottom, b.height].map((n) => Math.round(n * 10) / 10); })(), parts: [...r.querySelectorAll('.u-chip, .u-btn')].map((c) => ({ what: c.textContent, tone: t.tone(c), contrast: t.contrast(c) })) }; }),
          heads: ['page', 'panel', 'table'].map((p) => { const s = q('[data-at=' + p + ']'); const body = s.querySelector('.u-row, td'); return { on: p, head: t.words(s.querySelector('h2')), first: t.words(body) }; }),
          reach: ['page', 'panel'].map((p) => { const r = q('[data-at=' + p + '] .u-row[data-on]').getBoundingClientRect(); const b = (p === 'panel' ? q('[data-at=panel]') : document.documentElement).getBoundingClientRect(); return [Math.round(r.left - b.left), Math.round(b.right - r.right)]; }),
          cols: [...document.querySelectorAll('.u-table tbody tr')].map((r) => [...r.children].map((c, i) => { const h = document.querySelectorAll('.u-table thead th')[i]; return h.getClientRects().length && c.getClientRects().length ? Math.round((c.getBoundingClientRect().left - h.getBoundingClientRect().left) * 10) / 10 : 0; })).flat(),
          contrast: [...document.querySelectorAll('.u-sub, .u-num, th')].filter((e) => e.getClientRects().length).map((e) => t.contrast(e)),
        }; })()`);
        for (const c of v.chosen) {
          hold(at, `on the ${c.on}: a button stands 4px clear of the row chosen, and is a finger's 44px under one`, c.clear[0] >= 4 && c.clear[1] >= 4 && (!finger || c.clear[2] >= 44), c.clear);
          hold(at, `on the ${c.on}: the row chosen stands off it`, differ(c.row, c.under), { row: c.row, under: c.under });
          for (const p of c.parts) hold(at, `on the ${c.on}: "${p.what}" keeps its shape on the row chosen, and reads`, differ(p.tone, c.row) && p.contrast >= 4.5, { row: c.row, ...p });
        }
        for (const h of v.heads) hold(at, `on the ${h.on}: the words start where the heading does`, Math.abs(h.head - h.first) <= 0.6, h);
        hold(at, "every cell stands under its own head", v.cols.length === 9 && v.cols.every((d) => d === 0), v.cols);
        hold(at, "a row's tone ends 8px or more inside the page, 4px inside the panel, the same at both ends", v.reach.every(([a, b], i) => a >= [8, 4][i] && Math.abs(a - b) <= 1), v.reach);
        // In focus from the keyboard: the row chosen keeps every control's shape (#57064 m1). Pictured at the desktop.
        await app.run(`(document.querySelector('.vw-screen iframe').focus(), true)`);
        for (const on of ["page", "panel"]) {
          const lit = await f.run(`(() => { const t = __t; const r = document.querySelector('[data-at=${on}] .u-row[data-on]'); r.focus({ focusVisible: true }); return { seen: r.matches(':focus-visible'), row: t.tone(r), parts: [...r.querySelectorAll('.u-chip, .u-btn')].map((c) => ({ what: c.textContent, tone: t.tone(c), contrast: t.contrast(c) })) }; })()`);
          for (const p of lit.parts) hold(at, `on the ${on}, in focus: "${p.what}" keeps its shape on the row chosen, and reads`, lit.seen && differ(p.tone, lit.row) && p.contrast >= 4.5, { row: lit.row, ...p });
          if (device === "desktop") await shoot(tag(`focus-${on}`));
        }
        await f.run(`(document.activeElement.blur(), true)`);
        if (device === "desktop") {
          hold(at, "the row beside the one chosen is pointed at", await point(f, "[data-next]"), true);
          await shoot(tag("hover-list"));
          const both = await f.run(`(() => { const t = __t; const r = document.querySelector('[data-next]'); r.focus({ focusVisible: true }); const c = r.querySelector('.u-chip'); const v = { on: r.matches(':hover') && r.matches(':focus-visible'), row: t.tone(r), chip: t.tone(c) }; r.blur(); return v; })()`);
          hold(at, "pointed at and in focus at once, a chip on the page's row still stands off it", both.on && apart(both.row, both.chip) >= 1.17, { apart: apart(both.row, both.chip), ...both });
          // High Contrast, its palette the app's mode and then the other: a button straight in a panel's row.
          for (const scheme of ["ink", "paper"]) {
            const features = media({ finger, mode, scheme, forced: true });
            await f.send("Emulation.setEmulatedMedia", { features });
            await wait(400);
            const hc = await f.run(`(() => { const t = __t; const r = document.querySelector('[data-at=panel] .u-row[data-on]'), b = r.querySelector('.u-btn'); const a = document.createElement('a'); a.className = 'u-row'; a.id = 'hc'; a.href = '#'; a.innerHTML = '<span class="u-main">Link</span><span class="u-btn soft">Go</span>'; r.parentElement.append(a); return { on: matchMedia('(forced-colors: active)').matches, chosen: t.contrast(b) }; })()`);
            await point(f, "#hc .u-main");
            hc.pointed = await f.run(`(() => { const a = document.getElementById('hc'); const v = a.matches(':hover') ? __t.contrast(a.querySelector('.u-btn')) : 0; a.remove(); return v; })()`);
            hold(at, `High Contrast, the system in ${scheme === "ink" ? "Dark" : "Light"}: a button on a panel's row, chosen or pointed at, reads`, hc.on && hc.chosen >= 7 && hc.pointed >= 7, hc);
          }
          await f.send("Emulation.setEmulatedMedia", { features: media({ finger, mode, forced: false }) });
          await wait(400);
        }
        hold(at, "every second line, number and head reads (4.5)", v.contrast.every((c) => c >= 4.5), v.contrast);
        hold(at, "no sideways overflow", v.sideways <= 0, v.sideways);
        await f.close();
      });

      if (pictured) await attempt(tag("review"), async () => {
        const at = tag("review");
        const f = await open("release-review", "#long .u-vt-row");
        await shoot(at);
        const v = await f.run(`(() => { const t = __t; const q = (s) => document.querySelector(s); const box = (e) => e.getBoundingClientRect(); const col = q('.u-kcol'), seg = col.querySelector('.u-seg');
          const tr = q('.u-dgrid tr[aria-selected=true]'), b = getComputedStyle(tr.firstElementChild, '::before');
          const board = q('.u-kanban');
          return { bar: board.offsetHeight - board.clientHeight, seg: box(seg).width, choices: [...seg.children].reduce((n, c) => n + box(c).width, 0), col: box(col).width, card: getComputedStyle(q('.u-kcard')).borderTopLeftRadius, colR: getComputedStyle(col).borderTopLeftRadius,
          tr: { tone: t.tone(tr), under: t.tone(tr.parentElement), radius: b.borderTopLeftRadius, stripe: getComputedStyle(tr.firstElementChild).borderInlineStartWidth },
          reach: (() => { const r = tr.getBoundingClientRect(), out = parseFloat(b.left); return [Math.round(r.left + out), Math.round(document.documentElement.clientWidth - r.right + parseFloat(b.right))]; })(),
          board: [t.words(col.querySelector('header')), t.words(col.querySelector('.u-kcard'))],
          held: [...tr.querySelectorAll('.u-chip, .u-btn')].filter((c) => c.getClientRects().length).map((c) => ({ what: c.textContent, tone: t.tone(c), contrast: t.contrast(c) })),
          last: ['.u-dgrid tbody tr:last-child td', '.u-vt-row:last-child'].map((s) => getComputedStyle(q(s)).borderBottomColor),
          heads: ['grid', 'long'].map((p) => { const s = q('[data-at=' + p + ']'); return { on: p, head: t.words(s.querySelector('h2')), first: t.words(s.querySelector('td, .u-vt-row')) }; }),
          sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth }; })()`);
        if (finger) hold(at, "no scrollbar of the test browser's stands under the board", v.bar === 0, v.bar);
        hold(at, "a switch in a column is as wide as its choices, not the column", v.seg - v.choices <= 8 && v.seg < v.col - 20, { seg: v.seg, choices: v.choices, col: v.col });
        hold(at, "a card is as soft as its column (12px)", v.card === "12px" && v.colR === "12px", [v.card, v.colR]);
        hold(at, "a grid's chosen row: a tone, soft ends, no stripe", differ(v.tr.tone, v.tr.under) && v.tr.radius === "12px" && v.tr.stripe === "0px", v.tr);
        hold(at, "a grid's tone ends 8px or more inside the page, the same at both ends", v.reach[0] >= 8 && Math.abs(v.reach[0] - v.reach[1]) <= 1, v.reach);
        hold(at, "a column's heading starts where its cards' words do", Math.abs(v.board[0] - v.board[1]) <= 0.6, v.board);
        if (device === "desktop") hold(at, "the grid's chosen row holds a chip and a button", v.held.length === 2, v.held);
        for (const p of v.held) hold(at, `on the grid's chosen row: "${p.what}" keeps its shape, and reads`, differ(p.tone, v.tr.tone) && p.contrast >= 4.5, { row: v.tr.tone, ...p });
        if (device === "desktop") hold(at, "the last row has no line, a grid's or a long table's", v.last.every((c) => c === "rgba(0, 0, 0, 0)"), v.last);
        for (const h of v.heads) hold(at, `${h.on}: the words start where the heading does`, Math.abs(h.head - h.first) <= 0.6, h);
        hold(at, "no sideways overflow", v.sideways <= 0, v.sideways);
        const back = await f.run(`(() => { const g = document.getElementById('grid'); const a = __t.words(g.querySelector('td')); g.style.display = 'none'; g.style.display = ''; const v = { style: g.getAttribute('style'), was: a, now: __t.words(g.querySelector('td')) }; g.removeAttribute('style'); return v; })()`);
        hold(at, "a grid hidden and shown again by its style keeps its words where they were", back.style === "" && back.was === back.now, back);
        // The keyboard on a grid's rows and a long table's, chosen and not.
        await app.run(`(document.querySelector('.vw-screen iframe').focus(), true)`);
        const k = await f.run(`(() => { const t = __t; return ['.u-dgrid tr[aria-selected=true]', '.u-dgrid tr[aria-selected=false]', '.u-vt-row'].map((s) => { const e = document.querySelector(s); const rest = t.tone(e); e.focus({ focusVisible: true }); const lit = t.tone(e); const seen = e.matches(':focus-visible'); e.blur(); return { s, seen, rest, lit }; }); })()`);
        for (const x of k) hold(at, `in focus ${x.s} shows it`, x.seen && differ(x.rest, x.lit), x);
        if (device === "desktop") {
          const next = ".u-dgrid tbody tr:last-child";
          hold(at, "the grid's row beside the one chosen is pointed at", await point(f, next), true);
          const p = await f.run(`(() => { const t = __t; const e = document.querySelector(${J(next)}); return { tone: t.tone(e), under: t.tone(e.parentElement), chosen: t.tone(e.previousElementSibling) }; })()`);
          hold(at, "pointed at, it shows, a part of the chosen one's step", differ(p.tone, p.under) && p.tone.some((v, i) => v !== p.chosen[i]), p);
          await shoot(tag("hover-grid"));
        }
        await f.close();
      });

      if (pictured) await attempt(tag("split"), async () => {
        const at = tag("split");
        const f = await open("release-findings", ".u-split .u-dgrid tr[aria-selected=true]");
        await shoot(at);
        const v = await f.run(`(() => { const pane = document.querySelector('.u-split-list'), tr = pane.querySelector('tr[aria-selected=true]'), b = getComputedStyle(tr.firstElementChild, '::before'); const p = pane.getBoundingClientRect(), r = tr.getBoundingClientRect(); return { left: Math.round(r.left + parseFloat(b.left) - p.left), right: Math.round(p.right - r.right + parseFloat(b.right)), words: Math.round(__t.words(tr) - r.left), sideways: pane.scrollWidth - pane.clientWidth,
          line: getComputedStyle(tr.previousElementSibling.firstElementChild).borderBottomColor, next: getComputedStyle(tr.firstElementChild).borderBottomColor, rowLine: getComputedStyle(tr.previousElementSibling).borderBottomColor, cards: getComputedStyle(tr).display === 'grid',
          list: (() => { const s = document.querySelector('.u-split-sep'); if (!s.getClientRects().length) return null; const x = s.getBoundingClientRect().left; return [x - r.right + parseFloat(b.right), x - document.querySelector('.u-split-list table').getBoundingClientRect().right].map(Math.round); })(),
          seam: (() => { const s = document.querySelector('.u-split-sep'), d = document.querySelector('.u-split-detail'); return s.getClientRects().length ? Math.round(__t.words(d) - s.getBoundingClientRect().right) : null; })() }; })()`);
        hold(at, "the line over the chosen row stands aside, as its own does", v.cards ? v.rowLine === CLEAR : v.line === CLEAR && v.next === CLEAR, v);
        if (device !== "phone") hold(at, "a detail with no padding of its own stands 24px clear of the seam", v.seam === 24, v.seam);
        if (device !== "phone") hold(at, "and on the other side the chosen row's tone and the head's line end 12px short of it", v.list.every((n) => n === 12), v.list);
        else await attempt(`${at} detail`, async () => {
          await f.run(`(document.querySelector('.u-dgrid tr[aria-selected=true]').click(), true)`);
          await shoot(tag("split-detail"));
          const d = await f.run(`(() => { const b = document.querySelector('.u-split-back'), r = b.getBoundingClientRect(); return { words: __t.words(document.querySelector('.u-split-detail')), back: __t.words(b), tone: r.left, says: b.textContent, mark: (() => { const m = getComputedStyle(b, '::before'); return [m.content, m.width, m.height]; })(), top: r.top, under: document.querySelector('.u-split-detail').getBoundingClientRect().top - r.bottom, high: r.height }; })()`);
          hold(at, "Back stands at the page's own 16px, a finger high, with its detail 8px under it", d.top === 16 && d.high >= 44 && d.under === 8, d);
          hold(at, "Back is a chevron and where it goes", d.says === "Back to list" && J(d.mark) === J(['""', "7px", "7px"]), [d.says, d.mark]);
          const turned = await f.run(`(() => { const b = document.querySelector('.u-split-back'), way = () => { const m = new DOMMatrix(getComputedStyle(b, '::before').transform); return [m.a, m.b].map((n) => Math.round(n * 10) / 10); }; const was = way(); document.documentElement.dir = 'rtl'; const now = way(); document.documentElement.removeAttribute('dir'); return { was, now }; })()`);
          hold(at, "its chevron points to the start, right to left too", J(turned.was) === "[-0.7,0.7]" && J(turned.now) === "[0.7,-0.7]", turned);
          hold(at, "stacked on a phone, the detail starts on the page's edge, and so does its Back: the chevron there, its words after it", d.words === 16 && Math.abs(d.back - 29) <= 0.6 && d.tone === 8, d);
        });
        hold(at, "in a pane the tone ends with the grid, whole, and its words stand inside it", v.left >= 0 && v.right >= 0 && v.words >= 12 && v.sideways <= 0, v);
        await f.close();
      });

      if (pictured) await attempt(tag("notes"), async () => {
        const at = tag("notes");
        const f = await open("release-notes", ".u-split .u-dgrid tr[aria-selected=true]");
        if (device === "phone") await f.run(`(document.querySelector('.u-dgrid tr[aria-selected=true]').click(), true)`);
        await shoot(at);
        const v = await f.run(`(() => { const s = document.querySelector('.u-split-sep'), d = document.querySelector('.u-split-detail'); const from = s.getClientRects().length ? s.getBoundingClientRect().right : d.getBoundingClientRect().left; return { words: Math.round(__t.words(d) - from), sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth }; })()`);
        // Stacked on a phone there is no seam: the wrapper's own 20px alone.
        hold(at, "a detail that is one wrapper of the Page's own, padded 20px, starts 24px from the seam", v.words === (device === "phone" ? 20 : 24), v);
        if (device !== "phone") {
          const CASES = [["one wrapper, 4px", [["div", 4]], [24]], ["one wrapper, 40px", [["div", 40]], [40]], ["a padded header, then plain words", [["header", 16], ["p", 0]], [40, 24]], ["a padded quote, then plain words", [["blockquote", 12], ["p", 0]], [36, 24]], ["a list, then plain words", [["ul", 40], ["p", 0]], [64, 24]]];
          for (const [what, parts, want] of CASES) {
            const got = await f.run(`(async () => { const d = document.querySelector('.u-split-detail'), s = document.querySelector('.u-split-sep'); d.textContent = ''; for (const [tag, px] of ${J(parts)}) { const e = document.createElement(tag); e.style.margin = '0'; e.style.listStyle = 'none'; e.style.paddingInlineStart = px + 'px'; e.append(tag === 'ul' ? Object.assign(document.createElement('li'), { textContent: 'Seen twice' }) : 'Seen twice'); d.append(e); } await new Promise((r) => setTimeout(r, 120)); return [...d.children].map((e) => Math.round(__t.words(e) - s.getBoundingClientRect().right)); })()`);
            hold(at, `a detail of ${what}: every word 24px or more from the seam`, J(got) === J(want), { got, want });
          }
        }
        hold(at, "no sideways overflow", v.sideways <= 0, v.sideways);
        await f.close();
      });

      await attempt(tag("regions"), async () => {
        const at = tag("regions");
        const f = await open("release-regions", "#hosts .u-vt-row .u-seg");
        if (pictured) await shoot(at);
        const v = await f.run(`(() => { const t = __t; const q = (s) => document.querySelector(s); const box = (e) => e.getBoundingClientRect(); const r1 = (n) => Math.round(n * 10) / 10; const rows = [...document.querySelectorAll('#hosts .u-vt-row')];
          const chart = (id) => { const svg = q(id + ' svg'), all = [...svg.querySelectorAll('text')]; const cats = all.filter((e) => e.getAttribute('text-anchor') === 'middle').map((e) => ({ t: e.textContent, l: r1(box(e).left - box(svg).left), r: r1(box(e).right - box(svg).left) })); return { wide: r1(box(svg).width), cats, gaps: cats.slice(1).map((c, i) => r1(c.l - cats[i].r)) }; };
          return { rows: rows.map((r) => { const s = r.querySelector('.u-seg'); return [box(r).height, box(s).top - box(r).top, box(r).bottom - box(s).bottom].map(r1); }), steps: rows.slice(1).map((r, i) => r1(box(r).top - box(rows[i]).bottom)), head: r1(box(q('#hosts .u-vt-head')).height),
            charts: [chart('#ja'), chart('#sources')], ok: [t.words(q('.u-empty')), t.words(q('#ok')), r1(box(q('#ok')).width)],
            ltr: (() => { const s = q('#ltr'); return { more: s.hasAttribute('data-more'), back: s.hasAttribute('data-scrolled'), right: /to right/.test(getComputedStyle(s).maskImage), at: s.scrollLeft }; })(),
            sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth }; })()`);
        hold(at, "a long table's switch stands 4px clear of its row, its rows one under another", v.rows.length === 3 && v.rows.every(([h, a, b]) => h === (finger ? 56 : 36) && a >= 4 && b >= 3.9) && v.steps.every((n) => n === 0), [v.rows, v.steps]);
        hold(at, "its head keeps its height", v.head === (device === "phone" ? 52 : finger ? 44 : 36), v.head);
        for (const [i, c] of v.charts.entries()) hold(at, `${["Japanese", "long"][i]} chart labels are whole, and apart`, c.cats.length >= 2 && c.cats.every((x) => x.l >= -0.5 && x.r <= c.wide + 0.5) && c.gaps.every((g) => g >= 4), c);
        hold(at, "a quiet OK starts where the words over it do", Math.abs(v.ok[0] - v.ok[1]) <= 0.6 && (!finger || v.ok[2] >= 44), v.ok);
        hold(at, "a left-to-right switch in a right-to-left part fades at its right end alone", v.ltr.more && !v.ltr.back && v.ltr.right && v.ltr.at === 0, v.ltr);
        hold(at, "no sideways overflow", v.sideways <= 0, v.sideways);
        if (device === "desktop") for (const on of ["page", "panel"]) {
          const sel = `#rings-${on} tbody tr:nth-child(2)`;
          const over = await point(f, sel);
          const p = await f.run(`(() => { const t = __t; const e = document.querySelector(${J(sel)}), s = e.querySelector('.u-seg'), made = s.querySelector('[aria-checked=true]'), not = s.querySelector('[aria-checked=false]'); return { row: t.tone(e), track: t.tone(s), made: t.tone(made), reads: [t.contrast(made), t.contrast(not)] }; })()`);
          hold(at, `a switch on the ${on}'s row pointed at: its track keeps its shape (${HELD}), its choice stands out, and both read`, over && apart(p.track, p.row) >= HELD && differ(p.made, p.track) && p.reads.every((c) => c >= 4.5), { apart: apart(p.track, p.row), cut: apart(p.made, p.track), ...p });
          await shoot(tag(`rings-hover-${on}`));
        }
        if (pictured) {
          await f.run(`(document.scrollingElement.scrollTo(0, document.scrollingElement.scrollHeight), true)`);
          await shoot(tag("regions-end"));
          await f.run(`(document.querySelector('[data-at=charts]').scrollIntoView({ block: 'start' }), true)`);
          await shoot(tag("regions-charts"));
          await f.run(`(document.scrollingElement.scrollTo(0, 0), true)`);
          await wait(200);
        }
        const where = () => f.run(`(() => { const s = document.getElementById('many'), b = s.getBoundingClientRect(); const near = s.hasAttribute('data-scrolled') ? 24 : 0, far = s.hasAttribute('data-more') ? 32 : 0; const shows = [...s.children].map((c, i) => [i, c.getBoundingClientRect()]).filter(([, r]) => { const x = r.left + r.width / 2; return x >= b.left + near && x <= b.right - far; }).map(([i]) => i); return { at: Math.round(s.scrollLeft), far: far > 0, last: shows.at(-1) ?? -1, on: [...s.children].flatMap((c, i) => (c.getAttribute('aria-pressed') === 'true' ? [i] : [])), of: s.childElementCount }; })()`);
        const steps = [];
        let w = await where();
        for (let n = 0; n < 16 && !w.on.includes(w.of - 1) && w.last >= 0 && steps.at(-1) !== w.last; n++) {
          steps.push(w.last);
          await press(f, `#many > :nth-child(${w.last + 1})`);
          w = await where();
        }
        hold(at, "a wide switch of several choices, drawn anew on each press, is walked to its last", w.on.includes(w.of - 1) && w.last === w.of - 1, { steps, ...w });
        if (w.on.includes(w.of - 1)) await press(f, `#many > :nth-child(${w.of})`);
        w = await where();
        hold(at, "and stays there as that one is turned off, though its words change", !w.on.includes(w.of - 1) && w.last === w.of - 1 && !w.far && w.at > 0, w);
        if (pictured) await shoot(tag("regions-switch-end"));
        await f.close();
      });

      if (pictured) await attempt(tag("traffic"), async () => {
        const at = tag("traffic");
        const f = await open("release-traffic", "#line svg");
        await shoot(at);
        const v = await f.run(`(() => { const t = __t; const q = (s) => document.querySelector(s); const box = (e) => e.getBoundingClientRect(); const r1 = (n) => Math.round(n * 10) / 10;
          const wide = q('#wide'), svg = q('#line svg'), said = q('#said'), one = q('#held-rows .u-seg > button');
          return { sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth,
            wide: { bar: wide.offsetHeight - wide.clientHeight, over: wide.scrollWidth - wide.clientWidth, cut: [...wide.children].filter((c) => c.scrollWidth > c.clientWidth).map((c) => c.textContent) },
            letters: [wide.firstElementChild, one].map((e) => [r1(box(e).width), r1(box(e).height)]),
            ends: [...svg.querySelectorAll('text')].map((e) => ({ t: e.textContent, l: r1(box(e).left - box(svg).left), r: r1(box(svg).right - box(e).right) })),
            wideMarks: [wide.hasAttribute('data-scrolled'), wide.hasAttribute('data-more'), /linear-gradient/.test(getComputedStyle(wide).maskImage)], fits: (() => { const s = q('#held-rows .u-seg'); return [s.hasAttribute('data-scrolled'), s.hasAttribute('data-more'), getComputedStyle(s).maskImage]; })(),
            said: (() => { const r = document.createRange(); r.selectNodeContents(said.firstChild); return r1(box(said.querySelector('.u-btn')).left - r.getBoundingClientRect().right); })(),
            held: [...q('#held-rows').children].map((e) => { const c = e.lastElementChild; return { what: c.className, row: r1(box(e).height), top: r1(box(c).top - box(e).top), bottom: r1(box(e).bottom - box(c).bottom) }; }),
          }; })()`);
        hold(at, "a switch too wide for the page scrolls, with no bar in its track, and squeezes no choice", v.wide.over > 0 && v.wide.bar === 0 && v.wide.cut.length === 0, v.wide);
        hold(at, "a choice of one letter is as wide as a finger needs, and no narrower than it is high", v.letters.every(([w, h]) => w >= h && (!finger || (w >= 44 && h >= 44))), v.letters);
        // A phone has room for every second label: Run 1, 3 and 5.
        hold(at, "every word on the chart is whole, the last label too", v.ends.some((e) => e.t === (device === "phone" ? "Run 5" : "Run 6")) && v.ends.every((e) => e.l >= -0.5 && e.r >= -0.5), v.ends);
        hold(at, "a quiet button after bare words keeps off them", v.said >= -0.5, v.said);
        hold(at, "the wide switch fades at its end alone; one that fits has no fade", J(v.wideMarks) === J([false, true, true]) && J(v.fits) === J([false, false, "none"]), [v.wideMarks, v.fits]);
        for (const h of v.held) hold(at, `a ${h.what} stands 4px clear of its row`, h.top >= 4 && h.bottom >= 4 && (finger || h.row === 36), h);
        hold(at, "no sideways overflow", v.sideways <= 0, v.sideways);
        if (device === "desktop") {
          for (const [sel, name] of [["#on-page tbody tr:nth-child(2)", "table on the page"], ["#on-page tbody tr:nth-child(4)", "table's last row"], ["#panel-row", "list on the panel"], ["#on-panel tbody tr:nth-child(2)", "table on the panel"], ["#on-panel tbody tr:nth-child(4)", "table's last row on the panel"]]) {
            const on = await point(f, sel);
            const p = await f.run(`(() => { const t = __t; const e = document.querySelector(${J(sel)}); const over = e.previousElementSibling; return { row: t.tone(e), under: t.tone(e.parentElement), line: over && over.matches('tr') ? getComputedStyle(over.firstElementChild).borderBottomColor : null, parts: [...e.querySelectorAll('.u-chip, .u-btn')].map((c) => ({ what: c.textContent, tone: t.tone(c), contrast: t.contrast(c) })) }; })()`);
            hold(at, `${name}: pointed at, it shows`, on && differ(p.row, p.under), p);
            for (const c of p.parts) hold(at, `${name}, pointed at: "${c.what}" keeps its shape (${HELD}), and reads`, apart(c.tone, p.row) >= HELD && c.contrast >= 4.5, { apart: apart(c.tone, p.row), row: p.row, ...c });
            if (p.line !== null) hold(at, `${name}, pointed at: the line over it stands aside`, p.line === CLEAR, p.line);
            if (sel === "#on-page tbody tr:nth-child(2)") await shoot(tag("traffic-hover-page"));
            if (sel === "#on-panel tbody tr:nth-child(2)") await shoot(tag("traffic-hover-panel"));
            if (sel === "#on-panel tbody tr:nth-child(4)") await shoot(tag("drop-row"));
          }
          // The pointer on the control itself, its row pointed at with it. The View has the keyboard, or none of it is in focus.
          await app.run(`(document.querySelector('.vw-screen iframe').focus(), true)`);
          for (const on of ["page", "panel"]) {
            const drop = `#on-${on} tbody tr:nth-child(4) .u-btn`, field = `#on-${on} tbody tr:nth-child(3) .u-input`;
            const read = (sel, what) => f.run(`(() => { const t = __t; const e = document.querySelector(${J(sel)}); return { row: t.tone(e.closest('tr')), tone: t.tone(e), ink: t.${what}(e) }; })()`);
            await point(f, `#on-${on} tbody tr:nth-child(3) td`);
            const rest = await read(field, "hint");
            hold(at, `a field on the ${on}'s row pointed at: it stands off the row, and its placeholder reads`, apart(rest.tone, rest.row) >= HELD && rest.ink >= 4.5, { apart: apart(rest.tone, rest.row), ...rest });
            let over = await point(f, field);
            const lit = await read(field, "hint");
            hold(at, `the pointer on the field on the ${on}'s row: it steps, and its placeholder reads`, over && lit.ink >= 4.5 && lit.tone.some((n, i) => n !== rest.tone[i]) && apart(lit.tone, lit.row) >= HELD, { apart: apart(lit.tone, lit.row), ...lit });
            await shoot(tag(`field-${on}`));
            over = await point(f, drop);
            const red = await read(drop, "contrast");
            hold(at, `the pointer on the red button on the ${on}'s row: it reads`, over && red.ink >= 4.5 && apart(red.tone, red.row) >= HELD, { apart: apart(red.tone, red.row), ...red });
            await shoot(tag(`drop-button-${on}`));
            const key = await f.run(`(() => { const e = document.querySelector(${J(drop)}); e.focus({ focusVisible: true }); return e.matches(':focus-visible'); })()`);
            await wait(300);
            const held = await read(drop, "contrast");
            hold(at, `and in focus from the keyboard too, on the ${on}`, key && held.ink >= 4.5, held);
            await f.run(`(document.activeElement.blur(), true)`);
          }
          await f.run(`(document.scrollingElement.scrollTo(0, document.scrollingElement.scrollHeight), true)`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 });
          await shoot(tag("traffic-end"));
        } else {
          await f.run(`(document.scrollingElement.scrollTo(0, document.scrollingElement.scrollHeight), true)`);
          await shoot(tag("traffic-end"));
        }
        // Along the wide switch: a first press that brings it nearest its middle, then the last choice whose middle shows,
        // until the end (a desk's would go there at once); then from the keyboard.
        await f.run(`(document.scrollingElement.scrollTo(0, 0), true)`);
        await wait(200);
        const where = () => f.run(`(() => { const s = document.getElementById('wide'), b = s.getBoundingClientRect(); const near = s.hasAttribute('data-scrolled') ? 24 : 0, far = s.hasAttribute('data-more') ? 32 : 0; const kids = [...s.children]; const shows = kids.map((c, i) => [i, c.getBoundingClientRect()]).filter(([, r]) => { const x = r.left + r.width / 2; return x >= b.left + near && x <= b.right - far; }).map(([i]) => i); return { at: Math.round(s.scrollLeft), most: s.scrollWidth - s.clientWidth, near: near > 0, far: far > 0, last: shows.at(-1) ?? -1, mid: shows.map((i) => [i, Math.abs(kids[i].offsetLeft - s.offsetLeft + kids[i].offsetWidth / 2 - s.clientWidth / 2 - (s.scrollWidth - s.clientWidth) / 2)]).sort((x, y) => x[1] - y[1])[0]?.[0] ?? -1, made: kids.findIndex((c) => c.getAttribute('aria-checked') === 'true'), of: kids.length, page: [Math.round(scrollX), Math.round(scrollY)] }; })()`);
        const steps = [];
        let w = await where(), middle = false, lost = 0;
        for (let n = 0; n < 16 && w.made !== w.of - 1; n++) {
          const to = n ? w.last : w.mid;
          if (to < 0) break;
          await press(f, `#wide > :nth-child(${to + 1})`);
          w = await where();
          if (w.made !== to) lost++;
          steps.push([to, w.at]);
          if (!middle && w.near && w.far) {
            middle = true;
            await shoot(tag("switch-middle"));
          }
        }
        hold(at, "pressing what shows reaches the switch's last choice, and no press is lost", w.made === w.of - 1 && lost === 0 && w.last === w.of - 1, { steps, ...w });
        hold(at, "on the way both ends fade; at the end the near one alone; the page has not moved", middle && w.near && !w.far && w.page.every((n) => n === 0), w);
        await shoot(tag("switch-end"));
        const redrawn = await f.run(`(async () => { const s = document.getElementById('wide'); const c = s.cloneNode(true); s.replaceWith(c); await new Promise((r) => setTimeout(r, 300)); const b = c.getBoundingClientRect(), l = c.lastElementChild.getBoundingClientRect(); return { at: Math.round(c.scrollLeft), shows: l.right <= b.right + 1 }; })()`);
        hold(at, "drawn again by the Page, it opens where its choice made shows", redrawn.at > 0 && redrawn.shows, redrawn);
        await app.run(`(document.querySelector('.vw-screen iframe').focus(), true)`);
        await f.run(`(document.querySelector('#wide > :nth-child(1)').focus({ focusVisible: true, preventScroll: true }), true)`);
        await wait(900);
        w = await where();
        hold(at, "a choice reached from the keyboard comes into view", w.at === 0 && !w.near && w.far, w);
        await f.close();
      });

      await attempt(tag("log"), async () => {
        const at = tag("log");
        const f = await open("release-log", "#long .u-vt-row .u-btn");
        if (pictured) await shoot(at);
        const v = await f.run(`(() => { const t = __t; const q = (s) => document.querySelector(s); const box = (e) => e.getBoundingClientRect(); const r1 = (n) => Math.round(n * 10) / 10; const g = q('#grid');
          const rows = [...document.querySelectorAll('.u-vt-row')];
          return { rows: rows.map((r) => { const b = r.querySelector('.u-btn'); return { top: r1(box(b).top - box(r).top), bottom: r1(box(r).bottom - box(b).bottom), button: r1(box(b).height), row: r1(box(r).height) }; }),
            steps: rows.slice(1).map((r, i) => r1(box(r).top - box(rows[i]).bottom)), head: r1(box(q('.u-vt-head')).height),
            grid: [g.scrollWidth - g.clientWidth, g.scrollHeight - g.clientHeight, g.offsetHeight - g.clientHeight], inside: r1(t.words(q('#grid td')) - box(g).left),
            empty: [t.words(q('.u-empty')), t.words(q('#empty-lead'))], first: [t.words(q('[data-at=long] h2')), t.words(rows[0])],
            sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth }; })()`);
        hold(at, "a long table's button stands 4px clear of its row, 44px under a finger and 28px to a mouse", v.rows.length === 4 && v.rows.every((r) => r.top >= 4 && r.bottom >= 4 && r.button === (finger ? 44 : 28)), v.rows);
        hold(at, "its rows stand one under another", v.steps.every((n) => n === 0), v.steps);
        hold(at, "its head keeps its height", v.head === (device === "phone" ? 52 : finger ? 44 : 36), v.head);
        hold(at, "its words still start where the heading does", Math.abs(v.first[0] - v.first[1]) <= 0.6, v.first);
        hold(at, "a grid whose own element scrolls has nothing to scroll and no bar, and its words stand inside it", v.grid.every((n) => n === 0) && v.inside >= 12, v);
        hold(at, "an empty state's quiet button starts where its words do", Math.abs(v.empty[0] - v.empty[1]) <= 0.6, v.empty);
        hold(at, "no sideways overflow", v.sideways <= 0, v.sideways);
        const far = await f.run(`(async () => {
          const host = document.createElement('div'); document.querySelector('main').prepend(host);
          document.documentElement.style.scrollBehavior = 'smooth';
          const t = pill.ui.virtualTable(host, { label: 'Far', columns: [{ key: 'w', label: 'What' }, { key: 'act', label: 'Next' }], rows: Array.from({ length: 300 }, (_, i) => ({ w: 'Row ' + i })), render: (r, c) => { if (c.key !== 'act') return r[c.key]; if (Number(r.w.slice(4)) < 100) return ''; const b = document.createElement('button'); b.type = 'button'; b.className = 'u-btn soft'; b.textContent = 'Open'; return b; } });
          t.scrollTo(200);
          let was = -1, same = 0;
          for (let n = 0; n < 200 && same < 8; n++) { await new Promise((r) => setTimeout(r, 50)); same = Math.abs(scrollY - was) < 0.5 ? same + 1 : 0; was = scrollY; }
          const head = host.querySelector('.u-vt-head').getBoundingClientRect().bottom;
          const row = [...host.querySelectorAll('.u-vt-row')].find((r) => r.getAttribute('aria-rowindex') === '202');
          const v = { off: row ? Math.round((row.getBoundingClientRect().top - head) * 10) / 10 : null, high: row ? row.getBoundingClientRect().height : null };
          t.destroy(); host.remove(); document.documentElement.style.scrollBehavior = ''; scrollTo(0, 0);
          return v; })()`);
        hold(at, "scrollTo lands on its row under the head, scrolled smoothly, though rows grow on the way", far.off !== null && Math.abs(far.off) <= 2 && far.high === (finger ? 52 : 36), far);
        if (device === "desktop") {
          const lead = await point(f, "#empty-lead") && await f.run(`(() => { const e = document.getElementById('empty-lead'), b = e.getBoundingClientRect(); const r = document.createRange(); r.selectNodeContents(e); const w = r.getBoundingClientRect(); return { pad: [w.left - b.left, b.right - w.right].map((n) => Math.round(n * 10) / 10), radius: getComputedStyle(e).borderTopLeftRadius }; })()`);
          hold(at, "a quiet button that starts a line is a pill 8px past its words at both ends", lead && lead.pad.every((n) => Math.abs(n - 8) <= 0.6) && lead.radius === "999px", lead);
          const on = await point(f, ".u-vt-row:nth-child(2)");
          const p = await f.run(`(() => { const t = __t; const e = document.querySelector('.u-vt-row:nth-child(2)'); return { row: t.tone(e), button: t.tone(e.querySelector('.u-btn')), line: getComputedStyle(e.previousElementSibling).borderBottomColor }; })()`);
          hold(at, "a long table's row pointed at: its button keeps its shape, and the line over it stands aside", on && apart(p.row, p.button) >= HELD && p.line === CLEAR, { apart: apart(p.row, p.button), ...p });
          await shoot(tag("log-hover"));
        }
        await f.close();
      });

      if (device === "desktop") await attempt(tag("rings"), async () => {
        const at = tag("rings");
        const f = await open("release-rings", "#panel-long-seg .u-vt-row .u-seg");
        await app.run(`(document.querySelector('.vw-screen iframe').focus(), true)`);
        const light = mode === "paper";
        const read = (sel) => f.run(`(() => { const t = __t, e = document.querySelector(${J(sel)}), s = e.querySelector('.u-seg'), i = e.querySelector('.u-input'), of = (c) => ({ tone: t.tone(c), reads: t.contrast(c) }); return { over: e.matches(':hover'), row: t.tone(e), seg: s && { track: t.tone(s), made: t.tone(s.children[0]), reads: [...s.children].map((c) => t.contrast(c)) }, parts: [...e.querySelectorAll('.u-chip, .u-btn')].map((c) => [c.textContent, of(c)]), field: { tone: t.tone(i), hint: t.hint(i) } }; })()`);
        const tones = {};
        for (const on of ["page", "panel"]) for (const kind of ["table", "long"]) for (const k of ["seg", "none"]) {
          const row = `#${on}-${kind}-${k} ${kind === "table" ? "tbody tr" : ".u-vt-row"}:nth-child(2)`;
          const name = `${kind === "table" ? "a table" : "a long table"} on the ${on} ${k === "seg" ? "with" : "without"} a switch`;
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 });
          await wait(200);
          const rest = await read(row);
          await point(f, `${row} > :first-child`);
          const p = await read(row);
          tones[`${on} ${kind} ${k}`] = p.row;
          hold(at, `${name}: its row pointed at shows`, !rest.over && p.over && differ(p.row, rest.row), { rest: rest.row, row: p.row });
          for (const [what, c] of p.parts) hold(at, `${name}, pointed at: "${what}" stands ${HELD} off the row, and reads`, apart(c.tone, p.row) >= HELD && c.reads >= 4.5, { apart: apart(c.tone, p.row), row: p.row, ...c });
          hold(at, `${name}, pointed at: a field stands ${HELD} off the row, and its placeholder reads`, apart(p.field.tone, p.row) >= HELD && p.field.hint >= 4.5, { apart: apart(p.field.tone, p.row), ...p.field });
          if (k === "seg") {
            hold(at, `${name}, pointed at: the track stands ${HELD} off the row, and its choices read`, apart(p.seg.track, p.row) >= HELD && p.seg.reads.every((n) => n >= 4.5), { apart: apart(p.seg.track, p.row), row: p.row, ...p.seg });
            const way = (s) => Math.sign(lum(s.made) - lum(s.track));
            hold(at, `${name}: the choice made is the same part of the switch, the darker or the lighter, pointed at or not`, way(p.seg) === way(rest.seg) && way(p.seg) !== 0, { rest: rest.seg, now: p.seg });
            if (light && on === "panel") hold(at, `${name}: the switch keeps its tones at rest`, J([p.seg.track, p.seg.made]) === J([rest.seg.track, rest.seg.made]), { rest: rest.seg, now: p.seg });
          }
          for (const [sel, what] of [[".u-btn.danger", "the red button"], [".u-input", "the field"]]) {
            const over = await point(f, `${row} ${sel}`);
            const c = await f.run(`(() => { const t = __t, e = document.querySelector(${J(`${row} ${sel}`)}); return { row: t.tone(e.closest('tr, .u-vt-row')), tone: t.tone(e), ink: e.matches('.u-input') ? t.hint(e) : t.contrast(e) }; })()`);
            hold(at, `${name}, the pointer on ${what}: it reads, and keeps its shape`, over && c.ink >= 4.5 && apart(c.tone, c.row) >= HELD, { apart: apart(c.tone, c.row), ...c });
          }
        }
        // The step down is Light's, in a panel, where there is a switch; every other row is the tone it was.
        for (const kind of ["table", "long"]) {
          hold(at, `on the page a switch changes nothing of ${kind === "table" ? "a table's" : "a long table's"} row`, J(tones[`page ${kind} seg`]) === J(tones[`page ${kind} none`]), tones);
          hold(at, `in a panel it does in Light alone, ${kind === "table" ? "a table's" : "a long table's"}`, (J(tones[`panel ${kind} seg`]) !== J(tones[`panel ${kind} none`])) === light && J(tones[`panel ${kind} none`]) === J(light ? [239, 239, 235] : [37, 38, 34]), tones);
        }
        await f.close();
      });

      await attempt(tag("kinds"), async () => {
        const at = tag("kinds");
        const f = await open("row-kinds", '[data-focus="panel"] .u-row[data-on]');
        const own = await f.run(`(() => { const e = document.getElementById('own'), c = getComputedStyle(e); const th = document.querySelector('#held th'); return { radius: c.borderTopLeftRadius, pad: c.paddingTop, head: __t.words(document.querySelector('h2')), words: __t.words(e), th: getComputedStyle(th).backgroundColor, panel: getComputedStyle(document.getElementById('held')).backgroundColor, sideways: document.documentElement.scrollWidth - document.documentElement.clientWidth }; })()`);
        hold(at, "a Page's own one class wins on a two-line row: 6px, no padding", own.radius === "6px" && own.pad === "0px", own);
        hold(at, "a plain list lines up with its heading, and nothing overflows", Math.abs(own.head - own.words) <= 0.6 && own.sideways <= 0, own);
        const box = await f.run(`(() => { const q = (s) => document.getElementById(s); const r = (e) => e.getBoundingClientRect(); const over = (e) => [e.scrollWidth - e.clientWidth, e.scrollHeight - e.clientHeight, e.offsetHeight - e.clientHeight]; const seg = q('page-seg');
          return { card: Math.round(__t.words(q('card-list')) - r(q('card-list')).left), list: over(q('scroll-list')), table: over(q('scroll-table')), long: over(q('scroll-long')), seg: r(seg).width - [...seg.children].reduce((n, c) => n + r(c).width, 0),
            rows: [...q('held-rows').children].map((e) => { const c = e.lastElementChild; return [r(e).height, r(c).top - r(e).top, r(e).bottom - r(c).bottom].map((n) => Math.round(n * 10) / 10); }),
            cell: (() => { const tr = q('held-cells').querySelector('tr'), c = tr.querySelector('.u-btn'); return { grid: getComputedStyle(tr).display === 'grid', top: Math.round(r(c).top - r(tr).top), bottom: Math.round(r(tr).bottom - r(c).bottom) }; })() }; })()`);
        hold(at, "a list that is a card of the Page's own keeps its words inside it", box.card >= 12, box.card);
        hold(at, "a list that scrolls has nothing to scroll sideways", box.list[0] === 0, box.list);
        hold(at, "a table in a box that scrolls sideways gives it nothing to scroll, and no bar", box.table.every((n) => n === 0), box.table);
        hold(at, "nor does a long table", box.long.every((n) => n === 0), box.long);
        hold(at, "a switch straight on the page is as wide as its choices", box.seg <= 8, box.seg);
        hold(at, "a row that holds a button or a switch is as high chosen as not", box.rows[0][0] === box.rows[2][0] && box.rows[1][0] === box.rows[3][0], box.rows);
        if (finger) {
          hold(at, "under a finger a button and a switch stand 4px clear in a row, chosen or not", box.rows.every((x) => x[1] >= 4 && x[2] >= 4), box.rows);
          hold(at, "and a button 4px clear in a table's cell", box.cell.top >= 4 && box.cell.bottom >= 4, box.cell);
          if (device === "landscape") hold(at, "a table under a finger, not row cards, is what was measured", !box.cell.grid, box.cell);
        }
        hold(at, "a table's head on a panel is the panel's tone", own.th === own.panel, own);
        await app.run(`(document.querySelector('.vw-screen iframe').focus(), true)`);
        // Pointed at as well, under a mouse: the pseudo-class said over CDP, so the row stays where it is.
        await f.send("DOM.enable", {});
        await f.send("CSS.enable", {});
        const { root } = await f.send("DOM.getDocument", { depth: 0 });
        const { nodeIds } = await f.send("DOM.querySelectorAll", { nodeId: root.nodeId, selector: "[data-focus] .u-row" });
        const got = [];
        for (const [i, nodeId] of nodeIds.entries()) {
          const read = (state) => f.run(`(() => { const e = document.querySelectorAll('[data-focus] .u-row')[${i}]; if (${state === "focus"}) e.focus({ focusVisible: true }); const v = { on: e.closest('[data-focus]').dataset.focus, kind: e.dataset.k, chosen: e.dataset.on === 'true', seen: e.matches(':focus-visible'), tone: __t.tone(e), sub: __t.contrast(e.querySelector('.u-sub')) }; e.blur(); return v; })()`);
          const rest = await read("rest");
          const lit = await read("focus");
          await f.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: ["hover"] });
          const hover = await read("rest");
          const both = await read("focus");
          await f.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: [] });
          got.push({ on: rest.on, kind: rest.kind, chosen: rest.chosen, seen: lit.seen && both.seen, rest: rest.tone, lit: lit.tone, hover: hover.tone, both: both.tone, sub: Math.min(rest.sub, lit.sub, hover.sub, both.sub) });
        }
        hold(at, "every kind of row is measured", got.length === 20, got.length);
        for (const g of got) hold(at, `${g.kind} on the ${g.on}${g.chosen ? ", chosen" : ""}: in focus it shows, pointed at or not, and its second line reads`, g.seen && differ(g.rest, g.lit) && differ(g.hover, g.both) && g.sub >= 4.5, g);
        for (const on of ["page", "panel"]) {
          const lit = (chosen) => got.find((g) => g.on === on && g.chosen === chosen);
          hold(at, `on the ${on}: chosen, and in focus, are two tones`, differ(lit(true).rest, lit(false).lit) && differ(lit(true).rest, lit(true).lit), { chosen: lit(true).rest, focus: lit(false).lit, chosenFocus: lit(true).lit });
        }
        await f.close();
      });
    }
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "facts.json"), J({ facts, misses, shots }, null, 2));
console.log(`\nkit-rows shots: ${shots.length} in ${out}; measures: ${facts.length}; misses: ${misses.length}`);
for (const m of misses) console.log(`MISS ${m}`);
process.exit(misses.length ? 1 : 0);
