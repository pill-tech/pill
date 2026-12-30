// The Inbox's scope picker (waves/active #51172, Home #76924): All first, then Home, then the projects with asks waiting (most first, the
// projects' own order breaking a tie), then the others in their own order; counts that are the Inbox's own (never a
// snoozed or settled thread's ask, nor one from a channel's thread; open access requests counted); a search on any part
// of a name; an archived project never listed but still named when its Inbox is reached by its address. Pure modules
// are run; the wiring (desktop head, phone bar, route-backed pick) is read as source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));

const PROJECTS = [
  { id: "prj_pill", name: "Pill" },
  { id: "prj_atlas", name: "Atlas" },
  { id: "prj_quiet", name: "Quiet" },
  { id: "prj_old", name: "Old", state: "archived" },
  { id: "prj_bee", name: "Bee" },
  { id: "prj_nap", name: "Nap" },
];

const countsOf = (by, total) => ({ total: total ?? [...by.values()].reduce((a, b) => a + b, 0), by });

test("All first; projects with asks by count, most first, ties in the projects' order; the rest in their order", async () => {
  const { inboxScope } = await load("asks/inboxScope");
  // Bee and Atlas tie at 2: Atlas comes first in the projects' order. Home's asks ("") count in All and in Home, never as a project's.
  const counts = countsOf(new Map([["prj_pill", 1], ["prj_atlas", 2], ["prj_bee", 2], ["prj_old", 4], ["", 3]]));
  const s = inboxScope(PROJECTS, counts, "");
  assert.deepEqual(s.all, { id: null, name: "All", asks: 12 }, "All counts everything, Home's and an archived project's asks too");
  assert.deepEqual(s.home, { id: "home", name: "Home", asks: 3 });
  assert.deepEqual(
    s.withAsks.map((o) => [o.id, o.asks]),
    [
      ["prj_atlas", 2],
      ["prj_bee", 2],
      ["prj_pill", 1],
    ],
  );
  assert.deepEqual(
    s.withoutAsks.map((o) => o.id),
    ["prj_quiet", "prj_nap"],
    "in the projects' order, the archived one never listed",
  );
  assert.deepEqual(
    s.options.map((o) => o.id),
    [null, "home", "prj_atlas", "prj_bee", "prj_pill", "prj_quiet", "prj_nap"],
    "the keyboard walks All, then Home, then with asks, then the rest",
  );
  assert.ok(
    s.withoutAsks.every((o) => o.asks === 0),
    "no count on a project with none",
  );
});

test("with no asks anywhere: All and Home with 0, every open project in its order, nothing in With asks", async () => {
  const { inboxScope } = await load("asks/inboxScope");
  const s = inboxScope(PROJECTS, countsOf(new Map()), "");
  assert.equal(s.all.asks, 0);
  assert.deepEqual(s.home, { id: "home", name: "Home", asks: 0 }, "Home keeps its place with none");
  assert.deepEqual(s.withAsks, []);
  assert.deepEqual(
    s.withoutAsks.map((o) => o.name),
    ["Pill", "Atlas", "Quiet", "Bee", "Nap"],
  );
});

test("a search narrows by any part of a name, case aside; 'all' finds All, 'home' Home; nothing found is an empty list", async () => {
  const { inboxScope } = await load("asks/inboxScope");
  const counts = countsOf(new Map([["prj_atlas", 2], ["prj_pill", 1]]));
  assert.deepEqual(
    inboxScope(PROJECTS, counts, "  a ").options.map((o) => o.id),
    [null, "prj_atlas", "prj_nap"],
    "All holds an a; Atlas waits, Nap does not",
  );
  assert.deepEqual(
    inboxScope(PROJECTS, counts, "ALL").options.map((o) => o.id),
    [null],
  );
  const q = inboxScope(PROJECTS, counts, "qui");
  assert.equal(q.all, null, "All left out by a search it does not match");
  assert.equal(q.home, null, "and Home");
  assert.deepEqual(
    inboxScope(PROJECTS, counts, " Ho").options.map((o) => o.id),
    ["home"],
  );
  assert.deepEqual(
    q.options.map((o) => o.id),
    ["prj_quiet"],
  );
  assert.deepEqual(inboxScope(PROJECTS, counts, "old").options, [], "an archived project is never found");
  assert.deepEqual(inboxScope(PROJECTS, counts, "zzz").options, []);
});

test("the scope in force: All, Home, a project by name and icon, an archived one still named, an unknown one as Project", async () => {
  const { scopeHere, asksSaid } = await load("asks/inboxScope");
  const counts = countsOf(new Map([["prj_old", 4]]), 9);
  assert.deepEqual(scopeHere(PROJECTS, counts, null), { id: null, name: "All", asks: 9 });
  assert.deepEqual(scopeHere(PROJECTS, countsOf(new Map([["", 2]]), 9), "home"), { id: "home", name: "Home", asks: 2 });
  const icon = { kind: "glyph", glyph: "rocket" };
  assert.deepEqual(scopeHere([{ id: "prj_x", name: "X", icon }], counts, "prj_x"), { id: "prj_x", name: "X", icon, asks: 0 });
  assert.equal(scopeHere(PROJECTS, counts, "prj_old").name, "Old", "deep-linked into an archived project's Inbox");
  assert.equal(scopeHere(PROJECTS, counts, "prj_old").asks, 4);
  assert.equal(scopeHere(PROJECTS, counts, "prj_gone").name, "Project");
  assert.equal(asksSaid(1), ", 1 ask");
  assert.equal(asksSaid(3), ", 3 asks");
});

test("counted as the Inbox counts: a channel's ask never, open access requests always (by their place's project)", async () => {
  const [{ inboxCounts }, { inboxScope }] = await loadMany(["shell/inbox", "asks/inboxScope"]);
  // The model's open asks (`m.asks()`): those of a snoozed or settled thread are already apart (`asksAway`).
  const asks = [
    { id: "a1", thread: "t1", project: "prj_pill" },
    { id: "a2", thread: "t2", project: "prj_pill" },
    { id: "a3", thread: "tc", project: "prj_atlas" },
    { id: "a4", thread: "th", project: "" },
  ];
  const threads = new Map([
    ["t1", { id: "t1" }],
    ["t2", { id: "t2" }],
    ["tc", { id: "tc", origin: { kind: "channel" } }],
    ["th", { id: "th" }],
  ]);
  const requests = [
    { id: "r1", place: { kind: "project", project: "prj_bee" } },
    { id: "r2", place: { kind: "project", project: "prj_bee" }, state: "answered" },
    { id: "r3", place: { kind: "personal" } },
  ];
  const counts = inboxCounts(asks, threads, (a) => a.project, requests);
  const s = inboxScope(PROJECTS, counts, "");
  assert.equal(s.all.asks, 5, "a1, a2, Home's a4, and two open requests");
  assert.equal(s.home.asks, 2, "a4, and the open request of no project");
  assert.deepEqual(
    s.withAsks.map((o) => [o.id, o.asks]),
    [
      ["prj_pill", 2],
      ["prj_bee", 1],
    ],
  );
  assert.ok(
    s.withoutAsks.some((o) => o.id === "prj_atlas"),
    "Atlas's only ask is from a channel's thread: no count",
  );
});

test("one Inbox, one scope: what a place shows, where a scope is, and what is listed in it", async () => {
  const { HOME_SCOPE, isHomeScope, inboxScopeOf, inboxPlace, matchesInboxScope } = await load("asks/inboxScope");
  const at = (project, screen) => ({ project, screen });
  assert.deepEqual([isHomeScope(HOME_SCOPE), isHomeScope(null), isHomeScope(undefined), isHomeScope("prj_pill")], [true, false, false, false]);
  for (const scope of [null, HOME_SCOPE, "prj_pill"]) for (const open of [{}, { ask: "a1" }, { notice: "n1" }, { history: true }]) assert.equal(inboxScopeOf(inboxPlace(scope, open)), scope, `${scope} ${JSON.stringify(open)}`);
  assert.deepEqual(inboxPlace(null), at(null, { kind: "needs" }), "every place's says nothing of Home");
  assert.deepEqual(inboxPlace(HOME_SCOPE, { ask: "a1" }), at(null, { kind: "needs", home: true, ask: "a1" }));
  assert.deepEqual(inboxPlace("prj_pill", { history: true }), at("prj_pill", { kind: "needs", history: true }));
  assert.equal(inboxScopeOf(at(null, { kind: "thread", id: "t1" })), null, "Home's other screens are no Inbox of Home's");
  // Home's own lists what has no project; every place's, everything; a project's, its own.
  const listed = (scope) => ["", "prj_pill", "prj_bee"].filter((p) => matchesInboxScope(p, scope));
  assert.deepEqual(listed(null), ["", "prj_pill", "prj_bee"]);
  assert.deepEqual(listed(HOME_SCOPE), [""]);
  assert.deepEqual(listed("prj_pill"), ["prj_pill"]);
});

test("Home in the picker: its house on the shared tile, under All and over the groups; the rest of the Inbox follows it", () => {
  const picker = source("asks/InboxScopePicker.tsx");
  assert.match(picker, /fallback=\{<Ic i=\{props\.o\.id \? "i-home" : "i-layers"\} class="ic s" \/>\}/);
  assert.match(picker, /const top = \(\) => \[scope\(\)\.all, scope\(\)\.home\]/);
  assert.ok(picker.indexOf("<For each={top()}>") < picker.indexOf('aria-label="With asks"'), "in neither group of projects");
  const needs = source("asks/NeedsYou.tsx");
  // Each Inbox keeps its own look (`seen.ts`): Home's never stands for every place's, whose project rows it does not show.
  assert.match(needs, /m\.seen\.look\("needs_you", where, /);
  // A row of no project is read by Home's look in both Inboxes that list it, a project's by the Inbox shown, on the phone too.
  assert.match(needs, /const lastLook = untrack\(\(\) => \(\{ here: m\.seen\.seen\("needs_you", where\), home: m\.seen\.seen\("needs_you", HOME_SCOPE\) \}\)\);\s*const before = \(project: string\) => \(project \? lastLook\.here : lastLook\.home\);/);
  assert.equal(needs.split("madeAt(a()) > props.before(pid())").length - 1, 2, "an ask's row, its weight and what is heard");
  const phoneInbox = source("asks/MobileInbox.tsx");
  assert.match(phoneInbox, /madeAt\(a\(\)\) > props\.before\(pid\(\)\);/);
  assert.match(phoneInbox, /madeAt\(n\(\)\) > props\.before\(props\.project\);/);
  for (const [path, was] of [["asks/AskView.tsx", /place\(\)\.project, screen: \{ kind: "needs"/], ["asks/NoticeView.tsx", /place\(\)\.project, screen: \{ kind: "needs"/], ["asks/openAsk.ts", /place\(\)\.project, screen: \{ kind: "needs"/]]) assert.doesNotMatch(source(path), was, `${path} goes back to the Inbox shown, Home's own too`);
});

test("a snoozed or settled thread's ask is out of every count: the picker counts the model's open asks alone", () => {
  // The model keeps a snoozed thread's ask (till it wakes) and a settled one's apart from `asks` (`asksAway`).
  const model = source("model.ts");
  assert.match(model, /else if \(until\) \{\s*out\.snoozed\.push\(a\);/, "snoozed: apart");
  assert.match(model, /if \(t\?\.state === "archived"\) out\.settled\.push\(a\);/, "settled: apart");
  assert.match(model, /const asks = createMemo\(\(\) => split\(\)\.asks/, "asks: the rest");
  assert.match(model, /const open = createMemo\(\(\) => raw\(\)\.filter\(\(a\) => asksMember\(a\) && !isLeaving\(str\(a\.id\)\)\)\)/, "never one for Hive, held, or just answered");
  const picker = source("asks/InboxScopePicker.tsx");
  assert.match(picker, /inboxCounts\(m\.asks\(\), m\.askThreads\(\), m\.projectOf, integrations\.requests\(\)/, "the Dock's and the sidebar's count");
  assert.ok(!picker.includes("asksAway"), "never the snoozed or settled asks");
});

test("wired: the desktop's head and the phone's bar carry the picker; a pick replaces the Inbox's address", () => {
  const picker = source("asks/InboxScopePicker.tsx");
  assert.match(picker, /go\(inboxPlace\(o\.id\), \{ replace: true \}\)/, "route-backed, Back never walks the scopes");
  assert.match(picker, /if \(o\.id === props\.project\) return;/, "the scope in force: nothing");
  assert.match(picker, /e\.metaKey \|\| e\.ctrlKey/, "Cmd+J or Ctrl+J");
  assert.match(picker, /if \(modalUp\(\)\) return;/, "never under another dialog");
  assert.match(picker, /<Sheet open=\{open\(\)\} title="Inbox"/, "the phone's sheet");
  assert.match(picker, /role="group" aria-label="With asks"/);
  assert.match(picker, /withAsks\(\)\.length \? "Other projects" : "Projects"/);
  assert.match(picker, /hapticTick\(\)/);
  assert.match(
    source("asks/NeedsYou.tsx"),
    /<div class="who akn-who">\s*<h1 class="tt" tabindex="-1">\s*Inbox\s*<\/h1>\s*<InboxScopePicker project=\{where\} away=\{props\.away\} \/>\s*<\/div>\s*<SyncChromeStatus \/>/,
    "beside the desktop's title, one block with it",
  );
  assert.match(source("shell/SessionChromePill.tsx"), /:scope > :is\(\.who, h1,/, "the live sessions' pill goes after that block (`placeIn`), never between the title and the scope");
  assert.match(source("asks/MobileInbox.tsx"), /titleEnd=\{<InboxScopePicker project=\{props\.where\} \/>\}/, "beside the phone's title");
  const css = source("asks/mobile-inbox.css");
  assert.match(css, /html\[data-u-at="phone"\] \.bd \.mbi \.mbi-page > \.u-bar \{\s*display: flex;/, "one line on the phone");
  const badge = source("asks/inbox-scope.css");
  assert.match(picker, /import "\.\/inbox-scope\.css";/);
  assert.match(badge, /\n\.isp \.isp-cnt \{[^}]*border-radius: var\(--u-r-pill\);[^}]*font-variant-numeric: tabular-nums;/, "a capsule of figures");
  assert.doesNotMatch(css, /justify-items: start;\s*gap: 8px;\s*min-width: 0;\s*padding-inline-end: 8px;/, "nothing that a flex row ignores");
});

test("the head gives way by the pill's name alone; on the narrowest pane History is its clock and the words take their own line", () => {
  const css = source("asks/inbox-scope.css");
  const rule = (sel) => css.slice(css.indexOf(`\n${sel} {`)).match(/\{([^}]*)\}/)?.[1] ?? "";
  assert.match(rule(".bd .main.akn > .mh > .akn-who"), /flex: 0 1 auto;[^]*min-width: 0;/, "never `.who`'s own flex: 1, which would push the session's pill off");
  assert.match(rule(".bd .main.akn > .mh > .akn-who > h1.tt"), /flex: none;/);
  assert.match(rule(".bd .main.akn > .mh > .sy-st"), /flex: none;/, "the pill's name is cut, never the words");
  assert.match(rule('.bd .main.akn[data-pw~="le460"] > .mh > .mh-hist > span'), /display: none;/, "History its clock alone there, so Quick review keeps the title's line");
  assert.match(source("asks/HistoryLink.tsx"), /title="Inbox history" aria-label="Inbox history"/, "still named with its word hidden");
  assert.match(rule('.bd .main.akn[data-pw~="le460"] > .mh'), /flex-wrap: wrap;/);
  assert.match(rule('.bd .main.akn[data-pw~="le460"] > .mh > .sy-st'), /order: 1;\s*flex: 1 0 100%;/);
  assert.match(source("shell/viewport.ts"), /PANE_TOKENS = \["le460"/, "the step the pane is marked with");
  // One push to the end, never two, whatever follows the title: the session's pill (the sidebar away), the sync's words
  // (shown, or hidden for another slot), History, Quick review. Each carries a push of its own in its sheet.
  assert.match(rule(".bd .main.akn > .mh > .akn-who"), /margin-inline-end: auto;/, "the title block takes the push");
  const rest = rule(".bd .main.akn > .mh > .akn-who ~ :is(.sy-st, .mh-hist, .rq-go, .btn),\n.bd .main.akn > .mh > .akn-who ~ .scp-at > .scp");
  assert.match(rest, /margin-inline: 0;/, "nothing after the title pushes, on either side");
  assert.match(source("asks/inbox-history.css"), /\.mh > \.mh-hist \{\s*margin-inline-start: auto;/, "History's own push, which the head's rule takes back");
  assert.match(source("shell/session-chrome-pill.css"), /\.scp\[data-at="head"\]\{[^}]*margin-inline:auto 8px/, "the session pill's own push, which the head's rule takes back");
});

test("opened again after a search it is on the scope in force; a pick hands the focus to the new Inbox's pill", () => {
  const picker = source("asks/InboxScopePicker.tsx");
  // Opening clears the words: an effect on them would then run after it and move the highlight to the top.
  assert.doesNotMatch(picker, /createEffect\(query,/, "the highlight goes to the top as words are typed, never as they are cleared");
  assert.match(picker, /const search = \(words: string\) => \{\s*setQuery\(words\);\s*setAt\(0\);\s*requestAnimationFrame\(\(\) => reveal\(0\)\);\s*\};/, "and the top is in sight, however far down the list was");
  assert.match(picker, /onInput=\{\(e\) => search\(e\.currentTarget\.value\)\}/);
  assert.match(picker, /toPill\.picked\(\);\s*go\(/, "said before the address moves: the Inbox is drawn afresh on it");
  assert.match(picker, /onSettled\(\(\) => \{\s*if \(toPill\.arrived\(\)\) toPill\.focus\(\);\s*\}\);/, "taken by the one that comes");
});

test("flat and soft: no outline, no divider; one tile for every mark; the tick stands before the count", () => {
  const css = source("asks/inbox-scope.css").replace(/\/\*[^]*?\*\//g, "");
  for (const [, v] of css.matchAll(/\bborder(?:-top)?:\s*([^;]+);/g)) assert.equal(v, "0", "no outline, no rule");
  assert.doesNotMatch(css, /inset 0 0 0 1px|border-radius: [1-5]px/);
  const shared = source("design/in-app.css");
  assert.match(shared, /\n\.ntp-lead \{[^}]*background: var\(--ntp-tile\);/, "the tile is the shared list's");
  assert.match(source("asks/InboxScopePicker.tsx"), /class="ntp-lead isp-lead"/);
  assert.doesNotMatch(css, /\.(?:ntp-s|ntp-lead|isp-lead|ntp-pop|ntp-lbl)\b/, "the pill and the list are drawn once, in in-app.css: here the Inbox's counts and head alone");
  // Uneven insets are said by the line's direction, so right to left mirrors them.
  assert.match(shared, /\nhtml\[data-u-at="phone"\] \.ntp-pill \{[^}]*height: 44px;\s*padding-inline: 8px 11px;/, "the phone's pill");
  assert.doesNotMatch(source("asks/mobile-inbox.css"), /\.isp-(?:pill|lead)\b/, "drawn once there too");
  const picker = source("asks/InboxScopePicker.tsx");
  const row = picker.slice(picker.indexOf("const optionOf ="), picker.indexOf("const withAsks ="));
  assert.ok(row.indexOf("ntp-c") > 0 && row.indexOf("ntp-c") < row.indexOf("isp-cnt"), "the counts keep the row's end, whatever is ticked");
  assert.ok(row.indexOf("asksSaid") < row.indexOf(", current"), "heard as before: the name, its asks, current");
});

test("the search takes the focus under a mouse or by the shortcut, never as a finger opens the list", () => {
  const picker = source("asks/InboxScopePicker.tsx");
  const rule = picker.match(/const toField = \(\) => ([^;]+);/)?.[1];
  assert.ok(rule, "one rule, asked by the sheet, the popover and the effect");
  const toField = new Function("byKey", "phone", "mayAutoFocusPointer", `return ${rule};`);
  const says = (key, phone, mouse) => toField(() => key, () => phone, () => mouse);
  assert.equal(says(false, true, false), false, "a phone's tap");
  assert.equal(says(false, false, false), false, "a tablet's tap");
  assert.equal(says(true, false, false), true, "Cmd+J on a tablet's keyboard");
  assert.equal(says(true, true, false), true, "Cmd+J on a phone's");
  assert.equal(says(false, false, true), true, "a mouse's click");
  assert.equal(says(true, false, true), true, "Cmd+J on the desktop");
  // Said to the sheet and to the popover, whose own default is the first field in it.
  assert.equal(picker.match(/initialFocus=\{toField\(\) \? FIELD : "content"\}/g)?.length, 2);
  assert.doesNotMatch(picker, /initialFocus="/);
  assert.match(picker, /if \(!o\) return void setByKey\(false\);/, "one opening's alone");
  assert.match(picker, /setByKey\(!open\(\)\);\s*setOpen\(\(o\) => !o\);/);
  assert.match(picker, /if \(field\) document\.querySelector<HTMLInputElement>\(FIELD\)\?\.focus\(\);\s*reveal\(i\);/, "the row in force in sight either way");
});

test("the arrows, Enter and Escape work from the list's frame too, each key taken once", () => {
  const picker = source("asks/InboxScopePicker.tsx");
  assert.match(picker, /closest\?\.\("\.isp, \.isp-sheet"\)/, "Cmd+J closes it from the phone's frame too");
  assert.match(picker, /const frameKey = [^]*?matches\?\.\(FRAME\)\) onKey\(e\);/, "the frame's own keys, never one from the search or Close");
  assert.equal(picker.match(/onKeyDown=\{onKey\}/g)?.length, 1, "the search's, on the search alone");
  assert.match(picker, /const FRAME = "\.isp\.ntp-pop, \.isp-sheet";/);
  assert.match(picker, /removeEventListener\("keydown", frameKey\)/);
});
