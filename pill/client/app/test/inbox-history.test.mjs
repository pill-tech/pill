// Inbox History (`#/inbox/history`; owner, 21 Dec 2026): its pure parts (`asks/inboxHistory.ts`: the filters, the read
// they make, the words, where an entry opens), its address and Back (`route.ts`, `shell/backLabel.ts`, `shell/dock.ts`,
// `asks/openAsk.ts`), and the wiring read as source: the Inbox links to it on every frame and Cmd+K goes to it; the
// page keeps to the design rules (no mid-dot, no orange, logical properties, no focus ring); a past notice reads only.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));

// What `route.ts` reads of the page: an address, a window (phone-wide or not), and a browser's history as a stack of
// entries that `go(n)` moves through, telling of it as a popstate and a hash change (every write logged in `entries`).
const entries = [];
const listeners = {};
let stack = [{ state: null, url: "#/" }];
let at = 0;
let phoneWide = false;
globalThis.location = { hash: "#/" };
const moveTo = (i) => {
  at = Math.max(0, Math.min(stack.length - 1, i));
  globalThis.location.hash = stack[at].url;
  for (const f of listeners.popstate ?? []) f();
  for (const f of listeners.hashchange ?? []) f();
};
globalThis.history = {
  get state() {
    return stack[at].state;
  },
  get length() {
    return stack.length;
  },
  pushState: (s, _t, url) => {
    entries.push(["push", url]);
    stack.splice(at + 1, Infinity, { state: s, url });
    at = stack.length - 1;
    globalThis.location.hash = url;
  },
  replaceState: (s, _t, url) => {
    entries.push(["replace", url]);
    stack[at] = { state: s, url };
    globalThis.location.hash = url;
  },
  go: (n) => (entries.push(["go", n]), moveTo(at + n)),
  back: () => (entries.push(["go", -1]), moveTo(at - 1)),
  forward: () => (entries.push(["go", 1]), moveTo(at + 1)),
};
globalThis.window = { matchMedia: () => ({ matches: phoneWide, addEventListener() {} }), addEventListener: (type, f) => (listeners[type] ??= []).push(f) };
globalThis.performance ??= { now: () => 0 };

const STUBS = {
  "./sync": "const the = () => ({ view() {} }), warm = () => {};",
  "../sync": "const the = () => ({ row: (kind, id) => (globalThis.__rows ?? {})[`${kind}:${id}`] ?? null, list: (spec) => (globalThis.__lists ?? {})[spec.kind] });",
  "./focusQueue": "const markOpened = (id) => void (globalThis.__openedFromList = id);",
};
const { flush } = await import(import.meta.resolve("solid-js"));
// Each load is a copy of its own: told, as `features.ts` tells the app's, whether the hub offers Inbox History. It
// does, but where a test says otherwise.
let offered = true;

/** `route.ts` (with the label and keyboard modules sharing it) loaded afresh at `hash`, with no history of its own. */
async function at_(hash, opts = {}) {
  for (const k of Object.keys(listeners)) delete listeners[k];
  phoneWide = !!opts.phone;
  stack = [{ state: null, url: hash }];
  at = 0;
  globalThis.location.hash = hash;
  const [R, L, K, A, D, O] = await loadMany(["route", "shell/backLabel", "shell/navKeys", "asks/openAsk", "shell/dock", "asks/historyOffered"], STUBS);
  O.historyOfferedBy(() => offered);
  entries.length = 0;
  return { R, L, K, A, D };
}
const P = (project, screen) => ({ project, screen });
const J = JSON.stringify;
/** The app's Back, then its step landed. */
const backed = (R) => {
  const went = R.back();
  flush();
  return went;
};

/** The app's own word for a line that is down (`sync.ts` `lineDown`), from its source: the module itself needs a page. */
const LINE_DOWN = (() => {
  const s = source("sync.ts");
  const from = s.indexOf("const LINE_DOWN = ");
  return s.slice(from, s.indexOf("\n}\n", from) + 3).replace(/^export /gm, "");
})();
const H = await load("asks/inboxHistory", { "../sync": LINE_DOWN });

test("the filters: each kind offers its own statuses, and a kind changed drops a status it does not offer", () => {
  assert.deepEqual(H.statusOptions("all").map((o) => o.name), ["All statuses", "Open", "Answered", "Withdrawn", "Dismissed"]);
  assert.deepEqual(H.statusOptions("asks").map((o) => o.value), ["all", "open", "answered", "withdrawn"]);
  assert.deepEqual(H.statusOptions("notices").map((o) => o.name), ["All statuses", "Active", "Dismissed"], "a notice is Active, never Open");
  const f = { ...H.DEFAULT_FILTERS, status: "dismissed" };
  assert.equal(H.withKind(f, "asks").status, "all", "an ask is never dismissed");
  assert.equal(H.withKind(f, "notices").status, "dismissed");
  assert.equal(H.withKind({ ...f, status: "open" }, "notices").status, "open", "Open is a notice's Active");
  assert.equal(H.narrowed(H.DEFAULT_FILTERS, false), false);
  assert.equal(H.narrowed({ ...H.DEFAULT_FILTERS, query: "  " }, false), false, "a search of spaces narrows nothing");
  assert.equal(H.narrowed({ ...H.DEFAULT_FILTERS, project: "prj_1" }, false), true);
  assert.equal(H.narrowed({ ...H.DEFAULT_FILTERS, range: "7d" }, true), true);
  assert.equal(H.narrowed({ ...H.DEFAULT_FILTERS, kind: "asks" }, false), false, "a tab is no filter");
});

test("the filters that are on: in order, never a project's own scope; cleared, the tab and the search stay", () => {
  const f = { query: "venue", kind: "asks", status: "answered", project: "prj_1", range: "7d" };
  assert.deepEqual(H.filterKeys(false), ["status", "project", "range"]);
  assert.deepEqual(H.filterKeys(true), ["status", "range"]);
  assert.deepEqual(H.filtersOn(f, false), ["status", "project", "range"]);
  assert.deepEqual(H.filtersOn(f, true), ["status", "range"]);
  assert.deepEqual(H.filtersOn(H.DEFAULT_FILTERS, false), []);
  assert.deepEqual(H.withoutFilters(f), { query: "venue", kind: "asks", status: "all", project: "", range: "any" });
});

test("an empty list: nothing yet by its tab, or no matches with what its button clears", () => {
  const D = H.DEFAULT_FILTERS;
  assert.deepEqual(H.emptyHistory(D, false), { title: "No history yet", clear: null });
  assert.deepEqual(H.emptyHistory({ ...D, kind: "asks" }, false), { title: "No asks yet", clear: null });
  assert.deepEqual(H.emptyHistory({ ...D, kind: "notices" }, true), { title: "No notices yet", clear: null });
  assert.deepEqual(H.emptyHistory({ ...D, query: "zz" }, false), { title: "No matches", clear: "Clear search" });
  assert.deepEqual(H.emptyHistory({ ...D, range: "7d" }, false), { title: "No matches", clear: "Clear filters" });
  assert.deepEqual(H.emptyHistory({ ...D, query: "zz", status: "open" }, false), { title: "No matches", clear: "Clear all" });
});

test("the keys along the tabs: arrows wrap and follow the page's direction, Home and End; any other key is not theirs", () => {
  assert.equal(H.tabStep("ArrowRight", 0, 3), 1);
  assert.equal(H.tabStep("ArrowRight", 2, 3), 0);
  assert.equal(H.tabStep("ArrowLeft", 0, 3), 2);
  assert.equal(H.tabStep("ArrowLeft", 0, 3, true), 1, "right to left, the left arrow goes on");
  assert.equal(H.tabStep("ArrowRight", 0, 3, true), 2);
  assert.equal(H.tabStep("Home", 2, 3), 0);
  assert.equal(H.tabStep("End", 0, 3), 2);
  assert.equal(H.tabStep("a", 1, 3), -1);
});

test("a key with a modifier is the app's, never the tabs' (Alt+Left is Back); both Inbox tab lists ask the one helper", () => {
  let direction = "ltr";
  globalThis.getComputedStyle = () => ({ direction });
  const key = (k, held = {}) => ({ key: k, altKey: false, metaKey: false, ctrlKey: false, currentTarget: {}, ...held });
  assert.equal(H.tabKeyStep(key("ArrowRight"), 0, 3), 1);
  assert.equal(H.tabKeyStep(key("End"), 0, 3), 2);
  for (const held of [{ altKey: true }, { metaKey: true }, { ctrlKey: true }]) for (const k of ["ArrowLeft", "ArrowRight", "Home", "End"]) assert.equal(H.tabKeyStep(key(k, held), 1, 3), -1, `${JSON.stringify(held)} ${k}`);
  direction = "rtl";
  assert.equal(H.tabKeyStep(key("ArrowLeft"), 0, 2), 1, "right to left, the left arrow goes on");
  delete globalThis.getComputedStyle;
  for (const file of ["asks/InboxHistory.tsx", "asks/MobileInbox.tsx"]) {
    const s = source(file);
    assert.match(s, /const to = tabKeyStep\(e, /, file);
    assert.ok(!/ArrowLeft|ArrowRight/.test(s), `${file}: no arrows of its own`);
  }
});

test("an empty list is still empty for its own search typed further, and for nothing else", () => {
  const f = { ...H.DEFAULT_FILTERS, kind: "asks", query: "zep", range: "7d" };
  assert.equal(H.sameFilters(f, { ...f }), true);
  assert.equal(H.stillEmpty(f, { ...f }), true);
  assert.equal(H.stillEmpty(f, { ...f, query: "zeppelin" }), true, "more letters never find more");
  assert.equal(H.stillEmpty(f, { ...f, query: "ze" }), false);
  assert.equal(H.stillEmpty(f, { ...f, query: "" }), false);
  assert.equal(H.stillEmpty(f, { ...f, kind: "notices" }), false, "another tab");
  assert.equal(H.stillEmpty(f, { ...f, query: "zeppelin", kind: "all" }), false);
  assert.equal(H.stillEmpty(f, { ...f, range: "any" }), false, "a filter cleared");
  assert.equal(H.stillEmpty({ ...f, query: "" }, { ...f, query: "zep" }), false, "no search yet is no search typed further");
});

test("a hub too old for the read is said in plain words, a line that is down never in the engine's; any other failure as it says itself, where those are plain words", () => {
  const old = "Update your hub to view Inbox history";
  assert.equal(H.failWords(new Error("`inbox.history` is not one of the reads")), old);
  assert.equal(H.failWords("inbox.history is not one of the reads"), old);
  for (const down of ["offline", "the line dropped"]) assert.equal(H.failWords(new Error(down)), "Couldn't load Inbox history", down);
  assert.equal(H.failWords(new Error("`files.find` is not one of the reads")), "Couldn't load Inbox history", "only its own read, and never a read's name");
  assert.equal(H.failWords(new Error("Too many reads at once")), "Too many reads at once");
  assert.equal(H.failWords(new Error("")), "Couldn't load Inbox history");
  assert.equal(H.failWords(null), "Couldn't load Inbox history");
});

test("the hub's own workings are never said: its store's errors, its record, code and ids give way to what did not happen", () => {
  const raw = [
    "sqlite: database is locked",
    "sqlite: database disk image is malformed",
    "json: missing field `title` at line 1 column 20",
    "json: EOF while parsing a value at line 1 column 0",
    "the read failed: sqlite: disk I/O error",
    "the record's writer has stopped",
    "there is no such thing this caller may see",
    "`1:2` is not a cursor `inbox.history` gave",
    "no thread thr_01JQ4ZK3G5M8N2P6R9S7T1V3W5 here",
  ];
  for (const said of raw) {
    for (const e of [new Error(said), said]) {
      assert.equal(H.failWords(e), "Couldn't load Inbox history", said);
      assert.equal(H.staleReason(e), "Couldn't update Inbox history", said);
      assert.equal(H.moreReason(e), "Couldn't load more", said);
    }
  }
  // Retry stands beside it: the words never ask for it too.
  for (const say of [H.failWords, H.staleReason, H.moreReason]) assert.equal(say(new Error("timed out")), "Couldn't reach your hub");
});

test("the read the filters make: Home's project filter, a project's own scope, the search and the time", () => {
  const now = Date.UTC(2026, 11, 21, 15, 0, 0);
  assert.deepEqual(H.historyArgs(H.DEFAULT_FILTERS, null, { now }), { limit: 40 });
  const all = H.historyArgs({ query: " launch venue ", kind: "asks", status: "answered", project: "home", range: "7d" }, null, { now, cursor: "1:2:ask_x" });
  assert.deepEqual(all, { limit: 40, kind: "asks", status: "answered", home_only: true, query: "launch venue", since: now - 7 * 86_400_000, cursor: "1:2:ask_x" });
  assert.deepEqual(H.historyArgs({ ...H.DEFAULT_FILTERS, project: "prj_2" }, null, { now }), { limit: 40, project: "prj_2" });
  assert.deepEqual(H.historyArgs({ ...H.DEFAULT_FILTERS, project: "home" }, "prj_1", { now }), { limit: 40, project: "prj_1" }, "a project's list is its own, whatever Home's filter said");
  assert.deepEqual(H.historyArgs({ ...H.DEFAULT_FILTERS, project: "prj_2" }, "home", { now }), { limit: 40, home_only: true }, "Home's own the same, never a project named home");
  const today = H.sinceOf("today", now);
  assert.ok(today <= now && now - today < 86_400_000, "Today starts at the device's own midnight");
  assert.equal(H.sinceOf("any", now), undefined);
  assert.equal(H.sinceOf("90d", now), now - 90 * 86_400_000);
});

test("the words: counts, Load more with no mid-dot, statuses, kinds and places", () => {

  assert.equal(H.countWords(1), "1 result");
  assert.equal(H.countWords(148), "148 results");
  assert.equal(H.moreWords(23), "Load more (23)");
  assert.equal(H.moreWords(0), "Load more");
  for (const w of [H.moreWords(5), H.countWords(5)]) assert.ok(!w.includes("\u00b7"), w);
  assert.deepEqual(["open", "answered", "withdrawn", "active", "dismissed"].map((status) => H.statusWord({ status })), ["Open", "Answered", "Withdrawn", "Active", "Dismissed"]);
  assert.deepEqual(["ask", "notice", "access_request"].map((kind) => H.kindWord({ kind })), ["Ask", "Notice", "Access"]);
  assert.equal(H.placeWords({}), "Home");
  assert.equal(H.placeWords({ project: "prj_1", project_name: "Spring launch" }), "Spring launch");
});

test("where an entry opens: an ask and a request on the Inbox's screen, a delivered file in Notice Focus, a plain notice in its sheet", () => {
  assert.deepEqual(H.entryOpens({ kind: "ask", id: "ask_1" }, "prj_1"), P("prj_1", { kind: "needs", ask: "ask_1" }));
  assert.deepEqual(H.entryOpens({ kind: "access_request", id: "irq_1" }, null), P(null, { kind: "needs", ask: "irq_1" }));
  assert.deepEqual(H.entryOpens({ kind: "notice", id: "ntc_1", deliverable_name: "Q4 budget.xlsx" }, null), P(null, { kind: "needs", notice: "ntc_1" }));
  assert.equal(H.entryOpens({ kind: "notice", id: "ntc_2" }, null), "sheet");
  // Home's own History opens each in Home's own Inbox.
  assert.deepEqual(H.entryOpens({ kind: "ask", id: "ask_1" }, "home"), P(null, { kind: "needs", home: true, ask: "ask_1" }));
  assert.deepEqual(H.entryOpens({ kind: "notice", id: "ntc_1", deliverable_name: "Q4 budget.xlsx" }, "home"), P(null, { kind: "needs", home: true, notice: "ntc_1" }));
  assert.deepEqual(H.historyPlace("home"), P(null, { kind: "needs", home: true, history: true }));
  const asked = [];
  H.openEntry({ kind: "ask", id: "ask_1" }, "home", { ask: (...a) => asked.push(a), go: () => assert.fail("through openAsk"), sheet: () => assert.fail("no sheet") });
  assert.deepEqual(asked, [["ask_1", { fromList: false, project: null, home: true }]]);
});

test("Home's own Inbox has addresses of its own: read, written, and Back from what is open in it, after a reload too", async () => {
  const { R, L, A, D } = await at_("#/");
  const home = (open = {}) => P(null, { kind: "needs", home: true, ...open });
  for (const [hash, to] of [
    ["#/inbox/home", home()],
    ["#/inbox/home/history", home({ history: true })],
    ["#/inbox/home/notice/ntc_01", home({ notice: "ntc_01" })],
    ["#/inbox/home/ask_01", home({ ask: "ask_01" })],
  ]) {
    assert.deepEqual(R.parseHash(hash), to, hash);
    assert.equal(R.hashOf(to), hash);
    assert.deepEqual(R.parseHash(hash.replace("inbox", "needs")), to, "the older address");
    if (hash !== "#/inbox/home") assert.deepEqual(R.parentOf(to), home(), `${hash} is under Home's own Inbox`);
  }
  assert.equal(R.parentOf(home()), null, "at the top, as every place's Inbox");
  assert.equal(L.placeLabel(home()), "Inbox");
  assert.equal(D.isRoot(home()), true);
  assert.deepEqual(R.parseHash("#/inbox"), P(null, { kind: "needs" }), "every place's says nothing of Home");
  // In a project there is no Home: neither read nor written.
  assert.deepEqual(R.parseHash("#/p/prj_1/inbox/home").screen, { kind: "needs", ask: "home" });
  assert.equal(R.hashOf(P("prj_1", { kind: "needs", home: true })), "#/p/prj_1/inbox");
  assert.deepEqual(R.parentOf(P("prj_1", { kind: "needs", ask: "ask_01" })), P("prj_1", { kind: "needs" }));

  // An ask opened from its list stays in it, and Back to the list is to that list.
  R.go(home());
  flush();
  A.openAsk("ask_01");
  flush();
  assert.equal(location.hash, "#/inbox/home/ask_01");
  assert.deepEqual(A.listPlace(), home());
  A.backToList();
  flush();
  assert.equal(location.hash, "#/inbox/home");
  // Named, the Inbox named wins over the one shown: every place's, a project's, Home's own.
  for (const [opts, hash] of [[{ project: null }, "#/inbox/ask_02"], [{ project: "prj_1" }, "#/p/prj_1/inbox/ask_02"], [{ project: null, home: true }, "#/inbox/home/ask_02"]]) {
    A.openAsk("ask_02", opts);
    flush();
    assert.equal(location.hash, hash, J(opts));
  }
  // Opened by its address (a reload): Back with nothing behind it is that Inbox.
  const again = await at_("#/inbox/home/ask_01");
  assert.equal(backed(again.R), true);
  assert.equal(location.hash, "#/inbox/home");
});

test("each list keeps its filters while the app is open, and pages join without a row twice", () => {
  H.keepFilters(null, { ...H.DEFAULT_FILTERS, query: "venue" });
  H.keepFilters("prj_1", { ...H.DEFAULT_FILTERS, kind: "notices" });
  assert.equal(H.keptFilters(null).query, "venue");
  assert.equal(H.keptFilters("prj_1").kind, "notices");
  assert.equal(H.keptFilters("prj_2").kind, "all");
  const kept = H.keptFilters(null);
  kept.query = "changed";
  assert.equal(H.keptFilters(null).query, "venue", "a copy, never the kept one");
  H.forgetFilters();
  assert.equal(H.keptFilters(null).query, "");
  const e = (id) => ({ id });
  assert.deepEqual(H.joinPages([e("a"), e("b")], [e("b"), e("c")]).map((x) => x.id), ["a", "b", "c"]);
});

test("its address, Back and the dock: `#/inbox/history` (and `#/needs/history`), a pushed screen under the Inbox", async () => {
  const { R, L, A, D } = await at_("#/");
  const home = P(null, { kind: "needs", history: true });
  const proj = P("prj_1", { kind: "needs", history: true });
  assert.equal(R.hashOf(home), "#/inbox/history");
  assert.equal(R.hashOf(proj), "#/p/prj_1/inbox/history");
  assert.deepEqual(R.parseHash("#/inbox/history").screen, { kind: "needs", history: true });
  assert.deepEqual(R.parseHash("#/needs/history").screen, { kind: "needs", history: true });
  assert.deepEqual(R.parseHash("#/p/prj_1/inbox/history"), proj);
  assert.deepEqual(R.parseHash("#/inbox/ask_01").screen, { kind: "needs", ask: "ask_01" }, "an ask is still an ask");
  assert.deepEqual(R.parentOf(proj), P("prj_1", { kind: "needs" }), "History's parent is its Inbox");
  assert.equal(L.placeLabel(home), "Inbox history");
  assert.equal(L.placeLabel(home, {}), "Inbox history");
  // The page's own open path (`openEntry`, with the real `openAsk`): an ask the Inbox's list opened before leaves its
  // marker (here left behind by a Back that skipped the ask's own, as an edge swipe does); opened again from History it
  // is no Inbox list's: the marker is cleared, Back returns to History, never into the Inbox or the Review queue.
  R.go(P(null, { kind: "needs" }));
  flush();
  A.openAsk("ask_01");
  flush();
  assert.equal(globalThis.__openedFromList, "ask_01", "the premise: the Inbox's list opened it");
  R.go(home);
  flush();
  const sheets = [];
  const how = { ask: A.openAsk, go: R.go, sheet: (id) => sheets.push(id) };
  H.openEntry({ kind: "ask", id: "ask_01" }, null, how);
  flush();
  assert.equal(location.hash, "#/inbox/ask_01");
  assert.equal(globalThis.__openedFromList, null, "the stale marker is cleared: not the Inbox list's");
  assert.equal(backed(R), true);
  assert.equal(location.hash, "#/inbox/history");
  // An access request the same way; a delivering notice in Notice Focus; a plain one in the page's sheet.
  H.openEntry({ kind: "access_request", id: "irq_01" }, null, how);
  flush();
  assert.equal(location.hash, "#/inbox/irq_01");
  assert.equal(globalThis.__openedFromList, null);
  assert.equal(backed(R), true);
  H.openEntry({ kind: "notice", id: "ntc_01", deliverable_name: "Q4 budget.xlsx" }, null, how);
  flush();
  assert.equal(location.hash, "#/inbox/notice/ntc_01");
  H.openEntry({ kind: "notice", id: "ntc_02" }, null, how);
  assert.deepEqual(sheets, ["ntc_02"]);
  assert.equal(D.isRoot(home), false, "History has Back on the phone");
  assert.equal(D.isRoot(P(null, { kind: "needs" })), true);
  assert.equal(D.dockShown(home), true);
  assert.equal(D.dockTab(home), "needs", "the dock marks the Inbox");
});

test("on a hub that does not offer it, its address is the Inbox: Back's words, the dock, and an ask opened there is the list's", async () => {
  const home = P(null, { kind: "needs", history: true });
  const inbox = P(null, { kind: "needs" });
  try {
    offered = false;
    const { R, L, A, D } = await at_("#/");
    assert.equal(L.placeLabel(home), "Inbox");
    assert.equal(L.placeLabel(home, {}), "Inbox");
    assert.equal(D.isRoot(home), true, "a root, as the Inbox is");
    assert.equal(D.dockTab(home), "needs");
    // The address is left as it is: once a welcome says so, the page is there.
    R.go(home);
    flush();
    assert.equal(location.hash, "#/inbox/history");
    assert.deepEqual(R.place().screen, home.screen);
    offered = true;
    assert.equal(L.placeLabel(home), "Inbox history");
    assert.equal(D.isRoot(home), false);
    offered = false;
    // The list's: an answer steps on, and closing it is one step back onto the list's own entry, never a second one.
    A.openAsk("ask_01");
    flush();
    assert.equal(globalThis.__openedFromList, "ask_01");
    assert.equal(location.hash, "#/inbox/ask_01");
    entries.length = 0;
    A.backToList();
    flush();
    assert.deepEqual(entries, [["go", -1]]);
    assert.equal(location.hash, "#/inbox/history");
    assert.equal(globalThis.__openedFromList, null);
    // Another project's is no list of this one's: the list is written over the ask.
    R.go(P("prj_1", { kind: "needs", history: true }));
    R.go(P(null, { kind: "needs", ask: "ask_02" }));
    flush();
    A.backToList();
    flush();
    assert.equal(location.hash, R.hashOf(inbox));
  } finally {
    offered = true;
  }
});

test("wired on every frame: the Inbox's head on desktop, tablet and phone, Cmd+K's Go to, and the app's screens", () => {
  assert.match(source("asks/NeedsYou.tsx"), /<HistoryLink where=\{where\}/);
  assert.match(source("asks/MobileInbox.tsx"), /<HistoryLink where=\{props\.where \?\? null\}/);
  assert.match(source("search/Search.tsx"), /\["panels\.search\.inboxHistory", \{ kind: "needs", history: true \}\]/);
  assert.match(source("App.tsx"), /<Match when=\{inboxHistoryActive\(shown\(\)\)\}>[\s\S]{0,200}<InboxHistory\b/);
  assert.match(source("asks/inboxHistory.ts"), /"inbox\.history"|inbox\.history/);
  assert.match(source("asks/InboxHistory.tsx"), /const where = untrack\(\(\) => \(props\.project === undefined \? inboxScopeOf\(place\(\)\) : props\.project\)\);/, "the Inbox it is given, never the place being moved to");
  assert.match(source("asks/InboxHistory.tsx"), /read<HistoryPage>\("inbox\.history"/);
  assert.match(source("asks/InboxHistory.tsx"), /openEntry\(e, where, \{ ask: openAsk, go, sheet: openSheet \}\)/, "the page opens through openEntry");
});

test("the design rules: no mid-dot (but between the filters that are on) or status dot, no orange, logical properties only, no focus ring, literal attributes", () => {
  for (const file of ["asks/InboxHistory.tsx", "asks/HistoryLink.tsx", "asks/inboxHistory.ts", "asks/inbox-history.css"]) {
    // The one mid-dot (the design audit's, 23 Dec 2026): between the values of the filters that are on.
    const text = source(file).replace('<span class="ih-dot">{" \u00b7 "}</span>', "");
    assert.ok(!text.includes("\u00b7") && !/\\u00b7|&middot;/.test(text), `${file}: a mid-dot`);
    assert.ok(!/orange|#f(?:f|e)[0-9a-f]{4}\b|--u-accent/i.test(text), `${file}: orange`);
  }
  const css = source("asks/inbox-history.css");
  assert.ok(!/(?:^|[\s;{])(?:margin|padding|border)-(?:left|right)\s*:|(?:^|[\s;{])(?:left|right)\s*:|text-align:\s*(?:left|right)/m.test(css), "physical sides in the CSS");
  assert.ok(!/outline\s*:/.test(css), "a focus ring in the CSS");
  // No pills but the controls that are ones: a row's status is a word on the ground, a filter has no fill at rest.
  const rule = (sel) => css.slice(css.indexOf(`${sel} {`), css.indexOf("}", css.indexOf(`${sel} {`)));
  for (const sel of [".ih .ih-state", '.ih .ih-status:is([data-status="open"], [data-status="active"])']) {
    assert.ok(css.includes(`${sel} {`), sel);
    assert.ok(!/background|border-radius/.test(rule(sel)), `${sel} is a plain word`);
  }
  assert.ok(!/ih-chip|ih-seg/.test(css), "no status capsule, no segmented control");
  assert.match(css, /--step: transparent;/);
  const page = source("asks/InboxHistory.tsx");
  assert.ok(!/segmented-control|SegmentedControl|u-seg|ih-chip/.test(page), "underlined tabs, plain status words");
  assert.match(page, /role="tablist"[\s\S]*role="tab"[\s\S]*role="status"[\s\S]*role="tabpanel"/);
  assert.match(page, /draggable="false"/);
  assert.ok(!/draggable=\{|spellcheck=\{/.test(page), "enumerated attributes are string literals");
});

test("a past notice is read only: its sheet says Dismissed and offers no Dismiss; Notice Focus reads the record first", () => {
  const sheet = source("asks/NoticeDetailSheet.tsx");
  assert.match(sheet, /<Show when=\{!past\(\) && !kept\(\) && props\.onDismiss\}/);
  assert.match(sheet, /Dismissed/);
  const focus = source("asks/NoticeView.tsx");
  assert.match(focus, /const had = keptNotice\(id\);\s*if \(had\) setFetched\(\(\) => had\);\s*void fetchNotice\(id\)/, "a kept past copy at once, the record read afresh either way");
  assert.match(focus, /<Show when=\{!past\(\)\}>/);
  assert.match(source("settings/integrations/api.ts"), /collection: "integration_access_requests", id/);
  assert.match(source("asks/noticeRow.ts"), /collection: "notices", id, state: "all"/);
});

test("a dismissal from History: held for its Undo the row reads Dismissed, the list is read again once the hub has it, and the kept copy is forgotten", () => {
  const page = source("asks/InboxHistory.tsx");
  assert.match(page, /shownStatus\(e, heldNotices\(\)\)/);
  assert.match(page, /shownEntries\(l\.entries, l\.filters\.status, heldNotices\(\)\)/);
  assert.match(page, /\(\) => noticesSent\(\),\s*\(\) => reload\(\)/, "read again as deep as it is loaded");
  assert.match(page, /load\(f, l && sameFilters\(l\.filters, f\) \? l\.entries\.length : HISTORY_PAGE, pressed\);/);
  const dismiss = source("asks/noticeDismiss.ts");
  assert.match(dismiss, /setNoticesSent\(\(n\) => n \+ 1\)/);
  assert.match(dismiss, /forgetNotice\(id\);/);
});

test("Load more reads the list it extends: never while other filters are read, with that list's filters and time", () => {
  const page = source("asks/InboxHistory.tsx");
  assert.match(page, /if \(!had\?\.cursor \|\| more\(\) \|\| loading\(\) \|\| had\.turn !== turn\) return;/);
  assert.match(page, /historyArgs\(had\.filters, where, \{ now: had\.now, cursor: had\.cursor \}\)/);
  assert.match(page, /if \(mine !== turn \|\| listed\(\) !== had\) return;/);
  const now = Date.UTC(2026, 11, 21, 15, 0, 0);
  const a = H.historyArgs({ ...H.DEFAULT_FILTERS, range: "7d" }, null, { now, cursor: "1:2:ask_x" });
  const b = H.historyArgs({ ...H.DEFAULT_FILTERS, range: "7d" }, null, { now, cursor: "1:2:ask_x" });
  assert.equal(a.since, b.since, "one frozen time, one range");
});

test("a next page the hub refused says why under its button, which is Retry then; a line that is down says nothing here", () => {
  assert.equal(H.moreReason(new Error("Too many reads at once")), "Too many reads at once");
  assert.equal(H.moreReason(new Error("`inbox.history` is not one of the reads")), "Update your hub to view Inbox history");
  assert.equal(H.moreReason(new Error("")), "Couldn't load more");
  for (const down of ["offline", "the line dropped"]) assert.equal(H.moreReason(new Error(down)), null, `${down}: the app says Offline`);
  const page = source("asks/InboxHistory.tsx");
  assert.match(page, /if \(mine !== turn\) return;\s*setMore\(false\);\s*setMoreFailed\(moreReason\(e\)\);\s*seeWhy\(\);/, "said for the list it was read for, which stays as it is");
  assert.match(page, /\{moreFailed\(\) \? RETRY_WORDS\(\) : moreWords\(left\(\)\)\}/);
  assert.match(page, /sayAfter\(again \? RETRY_SEEN_MS - \(Date\.now\(\) - from\) : 0,/, "pressed again there, its reading is seen");
  assert.match(page, /aria-disabled=\{loading\(\) \|\| more\(\) \? "true" : undefined\}\s*onClick=\{loadMore\}/, "dimmed, never disabled: the keyboard stays on it");
  assert.match(page, /b\.top >= p\.bottom \|\| b\.bottom <= p\.top\) return;/, "brought into sight only by a button still in sight");
  const css = source("asks/inbox-history.css");
  assert.match(css, /\.ih \.ih-more-n \{[^}]*min-height: 24px;[^}]*padding-block-start: 8px;/, "its line's room is there before it is: the button never moves");
  assert.match(css, /\.ih \.ih-more-w\[data-reading\] \{\s*color: var\(--u-text-2\);/, "quiet while it reads");
  assert.match(css, /\.u-fail:has\(> \.u-btn\[aria-busy="true"\]\),\s*\.ih \.ih-scroll \.u-fail:has\(> \.u-btn\[aria-busy="true"\]\) > \.u-ic \{\s*color: var\(--u-text-2\);/, "as a list not read at all is");
  assert.match(css, /\.u-fail:has\(> \.u-btn\[aria-busy="true"\]\) > \.u-btn \{\s*color: var\(--u-text\);/, "its Retry keeps its own ink, dimmed once");
  assert.match(page, /setMore\(false\);\s*setMoreFailed\(null\);\s*const step/, "a list read again starts with nothing refused");
  assert.match(page, /const stopHub = onHubSwitch\(\(\) => \{[\s\S]*?setMoreFailed\(null\);[\s\S]*?\}\);/, "nor has another hub's list");
  // The last page takes the button with it: the keyboard goes to the first row it brought, the picked tab if none.
  assert.match(page, /if \(!p\.has_more && !!moreEl && document\.activeElement === moreEl\) focusRow\(entries\.slice\(had\.entries\.length\)\);\s*setListed\(/);
  assert.match(page, /if \(!row\) return keepFocus\(\);\s*row\.focus\(\{ preventScroll: true \}\);\s*row\.scrollIntoView\(\{ block: "nearest" \}\);/);
});

test("Retry by a list that could not be read at all keeps the keyboard: its line stands, dimmed, until the list is there", () => {
  const page = source("asks/InboxHistory.tsx");
  const load = page.slice(page.indexOf("const load = ("), page.indexOf("const reload = ("));
  assert.equal((load.match(/setFailed\(null\)/g) ?? []).length, 1, "gone as the list comes, never as it is asked for");
  assert.match(load, /if \(onFailed\(\)\) keepFocus\(\);\s*setFailed\(null\);/);
  assert.match(page, /if \(untrack\(failed\)\) setRefused\(false\);\s*setFailed\(null\);\s*load\(untrack\(filters\), depth\);/, "another list starts with the bars and no Retry of its own refused; a narrow page's reason over rows is left to go with them");
  assert.equal((page.match(/<Fail [^>]*busy=\{loading\(\)\}/g) ?? []).length, 2);
  assert.match(page, /<Show when=\{failed\(\) && \(loading\(\) \|\| refused\(\)\)\}>\s*<span class="u-sr">/, "its reading, and refused again, said to a screen reader");
  assert.match(source("kit/States.tsx"), /<Btn aria-busy=\{props\.busy \? "true" : undefined\} aria-disabled=\{props\.busy \? "true" : undefined\}/);
});

test("a hub switch forgets what one hub's History kept: its filters, its past notices and its answered requests", async () => {
  const S = await load("shell/hubSwitch");
  let n = 0;
  const stop = S.onHubSwitch(() => n++);
  S.hubSwitched();
  assert.equal(n, 1);
  stop();
  S.hubSwitched();
  assert.equal(n, 1);
  // On the write lanes' own edges: a line started, and a status that says another hub, a sign-out or the copy gone back.
  assert.match(source("settings/writeLane.ts"), /export function resetWriteLanes\(wentBack = false\): void \{[\s\S]*?hubSwitched\(wentBack\);\s*\}/);
  assert.match(source("sync.ts"), /resetWriteLanes\(\);\s*const fresh = sessionWatch\(\);/);
  assert.match(source("sync.ts"), /if \(fresh\(s\)\) resetWriteLanes\(fresh\.wentBack\(\)\);/);
  assert.match(source("asks/inboxHistory.ts"), /onHubSwitch\(forgetFilters\);/);
  assert.match(source("asks/noticeRow.ts"), /onHubSwitch\(forgetNotices\);/);
  assert.match(source("settings/integrations/api.ts"), /onHubSwitch\(forgetAccessRequests\);/);
  assert.equal(/^import /m.test(source("shell/hubSwitch.ts")), false, "a leaf: it imports nothing, so no import cycle");
});

test("a list on screen outlives a read that fails, and a page all held for Undo keeps its Load more", () => {
  const page = source("asks/InboxHistory.tsx");
  assert.match(page, /if \(had && sameFilters\(had\.filters, f\)\) \{\s*sayStale\(staleReason\(e\), pressed\);\s*setListed\(\{ \.\.\.had, turn: mine \}\);\s*\} else \{\s*sayStale\(null\);\s*setFailed\(failWords\(e\)\);\s*if \(pressed\) setRefused\(true\);\s*\}/);
  assert.match(page, /if \(mine !== turn\) return;[^;]*missed = true;\s*const say = \(\) => \{\s*if \(mine !== turn\) return;/, "missed from the refusal itself, so a line back while Retry's reading is still shown reads it again");
  assert.match(page, /if \(!switched && !missed && !untrack\(failed\)\) return;/, "asked again on the next line");
  assert.match(page, /when=\{shown\(\)\.length > 0 \|\| l\(\)\.more\}/, "never No matches with more to load");
});

test("the last active notice dismissed, then the filters cleared: its list says nothing of the one being read", () => {
  const active = { ...H.DEFAULT_FILTERS, kind: "notices", status: "open" };
  const cleared = H.withoutFilters(active);
  const entries = [{ id: "ntc_1", kind: "notice", status: "active" }];
  const drawn = (held) => H.shownEntries(entries, active.status, new Set(held)).length;
  assert.equal(drawn(["ntc_1"]), 0, "held for its Undo: left out, though the list still has it");
  assert.equal(H.listStands(drawn(["ntc_1"]), active, active), true, "under its own filters it is empty: No matches");
  assert.equal(H.emptyHistory(active, false).title, "No matches");
  assert.equal(H.listStands(drawn(["ntc_1"]), active, cleared), false, "cleared: the bars, never No notices yet and 0 results");
  assert.equal(H.listStands(drawn([]), active, cleared), true, "while it draws something it stands until the next is read");
  const page = source("asks/InboxHistory.tsx");
  assert.match(page, /return l && listStands\(shown\(\)\.length, l\.filters, filters\(\)\) \? l : null;/);
});

test("a list the hub would not read again says so in the count's place, with Retry; a line that is down says nothing here", () => {
  assert.equal(H.staleReason(new Error("Too many reads at once")), "Too many reads at once");
  assert.equal(H.staleReason(new Error("`inbox.history` is not one of the reads")), "Update your hub to view Inbox history");
  assert.equal(H.staleReason(new Error("")), "Couldn't update Inbox history", "refused with no reason: still said, and never as a list that is not there");
  for (const down of ["offline", "the line dropped"]) assert.equal(H.staleReason(new Error(down)), null, `${down}: the app says Offline, and the next line reads it`);
  assert.equal(H.STALE_WORDS(), "Not updated");
  const page = source("asks/InboxHistory.tsx");
  assert.match(page, /const outdated = \(\) => !!stale\(\) && !failed\(\) && !!list\(\);/, "only of the list on screen, never over a failure said whole");
  assert.match(page, /\{outdated\(\) \? \(loading\(\) \? UPDATING_WORDS\(\) : STALE_WORDS\(\)\) : countWords\(shownTotal\(\)\)\}/);
  assert.match(page, /aria-disabled=\{loading\(\) \? "true" : undefined\}\s*onClick=\{retry\}/, "the focus kept while it reads");
  assert.match(page, /const retry = \(\) => \{\s*if \(!untrack\(loading\)\) reload\(true\);\s*\};/, "one read at a time");
  assert.match(page, /const stopHub = onHubSwitch\(\(\) => \{[\s\S]*?setStale\(null\);\s*setRefused\(false\);[\s\S]*?\}\);/, "another hub's refusal is not this one's");
  const css = source("asks/inbox-history.css");
  const at = css.indexOf(".ih .ih-tabs > .u-btn.ih-retry {");
  assert.ok(at >= 0);
  assert.ok(!/border-radius|box-shadow|outline|border:/.test(css.slice(at, css.indexOf("}", at))), "the kit's flat pill, as it is");
});

test("why the hub refused is read on the page by a finger, a key and a screen reader, never in a tip alone or a toast; Retry refused again is seen", () => {
  const page = source("asks/InboxHistory.tsx");
  assert.match(page, /const why = \(\) => \(outdated\(\) && !loading\(\) \? stale\(\) : null\);/, "it goes as Retry reads and comes back if it is refused again: a change to see and to hear");
  assert.match(page, /role="status" aria-live="polite" data-stale=/);
  assert.match(page, /class=\{narrow\(\) \? "ih-why u-sr" : "ih-why"\}/, "beside the words on a wide page, and always in the region a screen reader says");
  assert.match(page, /<Show when=\{narrow\(\) && refused\(\) && outdated\(\)\}>\s*<p class="ih-said" aria-hidden="true">/, "a narrow page's line: only once Retry is refused, kept while it reads, said once");
  assert.ok(!/toast\(\{[^}]*(stale|why)\(/.test(page), "no toast: it would cover Retry, and the Undo of a notice just dismissed (ruling 35)");
  // A refusal answered at once still reads for a moment; one answered late is said as it comes.
  assert.ok(H.RETRY_SEEN_MS >= 300 && H.RETRY_SEEN_MS <= 600);
  assert.match(page, /sayAfter\(pressed \? RETRY_SEEN_MS - \(Date\.now\(\) - now\) : 0, say\);/);
  assert.match(page, /onCleanup\(\(\) => clearTimeout\(seen\)\);/);
  const css = source("asks/inbox-history.css");
  assert.match(css, /\.u-btn\.ih-retry\[aria-disabled="true"\] \{\s*opacity: var\(--u-dim\);/, "dimmed under a mouse too, over the kit's hover fade");
});

test("one word reads again what failed, all over the page: Retry", () => {
  const page = source("asks/InboxHistory.tsx");
  assert.equal(H.RETRY_WORDS(), "Retry");
  assert.equal((page.match(/<Fail [^>]*label=\{RETRY_WORDS\(\)\} onRetry=\{retry\}/g) ?? []).length, 2);
  assert.ok(!/Try again/.test(page));
});

test("narrow or wide by the page's own width: one Filter press and its sheet, gone for good once the page has room", () => {
  const page = source("asks/InboxHistory.tsx");
  assert.match(page, /const NARROW_UNDER = 640;/);
  assert.match(page, /const narrow = createMemo\(\(\) => phone\(\) \|\| \(paneWidth\(\) > 0 && paneWidth\(\) < NARROW_UNDER\)\);/);
  assert.match(page, /createEffect\(narrow, \(n\) => \{\s*if \(!n\) setFiltering\(false\);\s*\}\);/);
  assert.match(page, /<Sheet\s+open=\{filtering\(\)\}/, "open on its own state alone: nothing hides it while it still holds the page's keys");
  const css = source("asks/inbox-history.css");
  assert.ok(!/flex-wrap/.test(css.slice(css.indexOf(".ih .ih-find {"), css.indexOf("}", css.indexOf(".ih .ih-find {")))), "the tools never wrap");
  // Under a finger a value is its whole row's press, never as wide as its words alone (the kit's own `start`).
  assert.match(css, /inset: 0 -12px;[^}]*justify-self: stretch;/);
  // The sheet floats outside the page: the keyboard's tint names it too, as no ring is drawn anywhere.
  assert.match(css, /:is\(\.ih, \.ih-sheet\) \.ih-sel:has\(> select:focus-visible\) \{\s*--step: var\(--u-hover\);/);
});

test("the `/` key and the notice sheet: no search under an open layer; a sheet read answered late opens nothing", () => {
  const page = source("asks/InboxHistory.tsx");
  assert.match(page, /if \(untrack\(reading\)\) return;\s*if \(untrack\(filtering\)\) return;/, "neither the notice's sheet nor the filters'");
  assert.match(page, /\[data-slot=dialog-content\]\[data-open\]/);
  assert.match(page, /if \(mine !== sheetSeq\) return;/);
  assert.match(page, /\.catch\(/);
});

test("a list read again keeps its depth: the reads that list it again, a page at the least, 100 at most each", () => {
  assert.deepEqual(H.depthReads(0), [40]);
  assert.deepEqual(H.depthReads(12), [40], "a page at the least");
  assert.deepEqual(H.depthReads(80), [80]);
  assert.deepEqual(H.depthReads(100), [100]);
  assert.deepEqual(H.depthReads(120), [100, 20], "the hub takes 100 at most a read");
  assert.deepEqual(H.depthReads(250), [100, 100, 50]);
  const page = source("asks/InboxHistory.tsx");
  assert.match(page, /historyArgs\(f, where, \{ now, cursor, limit: reads\[i\] \}\)/);
  assert.match(page, /if \(mine === turn && p\.has_more && next && i \+ 1 < reads\.length\) return step\(i \+ 1, entries, next\);/);
});

test("under Active, a notice held for its Undo is left out at once and back with Undo; elsewhere it reads Dismissed", () => {
  const e = (id, kind, status) => ({ id, kind, status });
  const list = [e("ask_1", "ask", "open"), e("ntc_1", "notice", "active"), e("ntc_2", "notice", "active")];
  const held = new Set(["ntc_1"]);
  assert.equal(H.shownStatus(list[1], held), "dismissed");
  assert.equal(H.shownStatus(list[2], held), "active");
  assert.equal(H.shownStatus(e("ask_9", "ask", "open"), new Set(["ask_9"])), "open", "only a notice is held");
  assert.deepEqual(H.shownEntries(list, "open", held).map((x) => x.id), ["ask_1", "ntc_2"], "never Dismissed in a list of the active ones");
  assert.deepEqual(H.shownEntries(list, "all", held).map((x) => x.id), ["ask_1", "ntc_1", "ntc_2"], "every status: it stays, as Dismissed");
  assert.equal(H.shownEntries(list, "open", new Set()), list, "Undo: back in place");
  const page = source("asks/InboxHistory.tsx");
  assert.match(page, /<For each=\{shown\(\)\}/);
  assert.match(page, /countWords\(shownTotal\(\)\)/);
});

test("Back to History: the list as it was left, every page and its scroll, only on a step back with the same filters", () => {
  H.forgetFilters();
  const f = { ...H.DEFAULT_FILTERS, kind: "notices" };
  const key = H.filtersKey(f);
  assert.notEqual(key, H.filtersKey(H.DEFAULT_FILTERS));
  const entries = Array.from({ length: 80 }, (_, i) => ({ id: `ntc_${i}` }));
  const snap = { key, entries, total: 120, cursor: "c80", more: true, now: 5, scroll: 1840 };
  H.keepSnapshot("prj_1", snap);
  entries.push({ id: "late" });
  assert.equal(H.takeSnapshot(null, key), null, "each list its own");
  assert.equal(H.takeSnapshot("prj_1", H.filtersKey(H.DEFAULT_FILTERS)), null, "other filters: afresh");
  H.keepSnapshot("prj_1", { ...snap, entries: entries.slice(0, 80) });
  const got = H.takeSnapshot("prj_1", key);
  assert.equal(got.entries.length, 80);
  assert.equal(got.scroll, 1840);
  assert.equal(got.cursor, "c80");
  assert.equal(H.takeSnapshot("prj_1", key), null, "taken once");
  H.keepSnapshot(null, { ...snap, key: H.filtersKey(H.DEFAULT_FILTERS) });
  H.forgetFilters();
  assert.equal(H.takeSnapshot(null, H.filtersKey(H.DEFAULT_FILTERS)), null, "a hub switch forgets it");
  const now = 1_000_000;
  assert.equal(H.steppedBack(now - 200, now), true);
  assert.equal(H.steppedBack(now - 5000, now), false, "come to afresh (the Inbox's link): from the top");
  assert.equal(H.steppedBack(0, now), false, "never stepped");
  const page = source("asks/InboxHistory.tsx");
  // The entry it was left on, where the browser names its entries: however late the Back lands, and never for a press on
  // the Inbox's link right after one. The clock stands in where it names none.
  assert.equal(H.steppedBackTo({ entry: "a" }, "a", now - 60_000, now), true, "a Back held a minute by unsaved edits");
  assert.equal(H.steppedBackTo({ entry: "a" }, "b", now - 200, now), false, "the link pressed 0.2s after a Back: a new entry");
  assert.equal(H.steppedBackTo({ entry: null }, "b", now - 200, now), true);
  assert.equal(H.steppedBackTo({ entry: null }, null, now - 5000, now), false);
  assert.equal(H.entryShown(), null, "no Navigation API here");
  globalThis.navigation = { currentEntry: { key: "k1" } };
  assert.equal(H.entryShown(), "k1");
  // A Back's screen is up before the history lands: the entry it is on is the one the step goes to, not the browser's yet.
  const [k0, k1, k2] = [0, 1, 2].map((index) => ({ key: `k${index}`, index }));
  globalThis.navigation = { currentEntry: k1, entries: () => [k0, k1, k2] };
  assert.deepEqual([H.entryShown(0), H.entryShown(-1), H.entryShown(1), H.entryShown(-2)], ["k1", "k0", "k2", null]);
  delete globalThis.navigation;
  assert.equal(H.entryShown(-1), null, "no Navigation API: the clock stands in");
  assert.match(page, /const entry = entryShown\(stepAhead\(\)\);/);
  assert.match(page, /const restored = snapshot && steppedBackTo\(snapshot, entry, lastTraversalAt\(\)\) \? snapshot : null;/);
  assert.match(page, /keepSnapshot\(where, \{ key: filtersKey\(l\.filters\)/);
  assert.match(page, /let opening = restored \? restored\.entries\.length : HISTORY_PAGE;/);
});

test("a hub switched under an open History starts it afresh: its filters, its list, a read on its way and its sheet", () => {
  const page = source("asks/InboxHistory.tsx");
  assert.match(page, /const stopHub = onHubSwitch\(\(\) => \{[\s\S]*?closeSheet\(\);[\s\S]*?turn\+\+;[\s\S]*?setFilters\(\{ \.\.\.DEFAULT_FILTERS \}\);[\s\S]*?setListed\(null\);[\s\S]*?\}\);\s*onCleanup\(stopHub\);/);
});

test("the notice rows read: a read on its way when the notice is forgotten keeps nothing, and is read once more", async () => {
  const reads = [];
  globalThis.__noticeRead = (method, args) =>
    new Promise((resolve) => reads.push({ args, answer: (row) => resolve({ rows: row ? [row] : [] }) }));
  const [N, S] = await loadMany(["asks/noticeRow", "shell/hubSwitch"], {
    "../sync": "const read = (m, a) => globalThis.__noticeRead(m, a);",
    "../ui": "const str = (v) => (typeof v === 'string' ? v : '');",
  });
  const tick = () => new Promise((r) => setTimeout(r, 0));
  // Plain: read, kept; an active copy is drawn at once only where the caller knows it is still active.
  const a = N.fetchNotice("ntc_a");
  assert.equal(N.fetchNotice("ntc_a"), a, "a read of the same id on its way is shared");
  reads.shift().answer({ id: "ntc_a", past: false });
  assert.equal((await a).id, "ntc_a");
  assert.equal(N.keptNotice("ntc_a"), undefined, "an active copy may be past now");
  assert.equal(N.keptNotice("ntc_a", true), undefined);
  assert.equal(N.keptNotice("ntc_a", false).id, "ntc_a", "the row says active: drawn at once");
  // Forgotten (dismissed here) while a read is on its way: what it answers keeps nothing, and it is read once more.
  const b = N.fetchNotice("ntc_a");
  N.forgetNotice("ntc_a");
  reads.shift().answer({ id: "ntc_a", past: false });
  await tick();
  assert.equal(N.keptNotice("ntc_a", false), undefined, "the stale answer is not kept");
  assert.equal(reads.length, 1, "read once more");
  reads.shift().answer({ id: "ntc_a", past: true });
  assert.equal((await b).past, true, "the caller gets the record as it is now");
  assert.equal(N.keptNotice("ntc_a").past, true, "a past copy: drawn at once anywhere");
  // A hub switched while a read is on its way: nothing of the other hub's kept.
  const c = N.fetchNotice("ntc_c");
  S.hubSwitched();
  assert.equal(N.keptNotice("ntc_a"), undefined, "the hub's copies forgotten");
  reads.shift().answer({ id: "ntc_c", past: true });
  await tick();
  reads.shift().answer(null);
  assert.equal(await c, null, "the new hub has none");
  assert.equal(N.keptNotice("ntc_c"), undefined);
  // Forgotten twice over: the second read's answer is given but kept neither.
  const d = N.fetchNotice("ntc_d");
  N.forgetNotice("ntc_d");
  reads.shift().answer({ id: "ntc_d", past: true });
  await tick();
  N.forgetNotice("ntc_d");
  reads.shift().answer({ id: "ntc_d", past: true });
  assert.equal((await d).id, "ntc_d");
  assert.equal(N.keptNotice("ntc_d"), undefined);
  assert.equal(reads.length, 0, "never a third read");
  delete globalThis.__noticeRead;
});

// What the hub says in English in an entry (`previewWord`, `whoWord`, `titleWord`), in each language the app speaks.
const [Z, Current, Simplified, Traditional] = await loadMany(["asks/inboxHistory", "i18n/current", "i18n/catalogs/zh-CN/index", "i18n/catalogs/zh-TW/index"], {
  ...STUBS,
  // The Chinese is a chunk of the build's; here it is the catalogs themselves.
  "./catalogs": "const wordsOf = (locale, namespace) => globalThis.__zhWords[locale]?.[namespace];",
});
globalThis.__zhWords = { "zh-CN": Simplified.words, "zh-TW": Traditional.words };
let speaks = "en";
Current.localeReadBy(() => speaks);
/** What `say` says in English, in zh-CN and in zh-TW. */
const each = (say) => {
  try {
    return ["en", "zh-CN", "zh-TW"].map((l) => ((speaks = l), say()));
  } finally {
    speaks = "en";
  }
};
const answered = (preview, parts_count = 1) => ({ kind: "ask", status: "answered", preview, parts_count });
const decided = (preview) => ({ kind: "access_request", status: "answered", preview, parts_count: 0 });
/** Each preview said as the hub wrote it in English, and as given in each Chinese. */
const said = (entry, cases) => {
  for (const [preview, cn, tw, parts] of cases) assert.deepEqual(each(() => Z.previewWord(entry(preview, parts))), [preview, cn, tw], preview);
};
/** Previews that are a person's or an agent's own words, the same in every language. */
const asWritten = (entry, previews) => said(entry, previews.map((p) => (Array.isArray(p) ? [p[0], p[0], p[0], p[1]] : [p, p, p])));

/** Every answer the hub words itself (`answer_said`), and `Merged`. */
const VERDICTS = [
  ["Approved", "已批准", "已核准"],
  ["Merged", "已合并", "已合併"],
  ["Declined", "已拒绝", "已拒絕"],
  ["Denied", "未允许", "未允許"],
  ["Cancellation not confirmed", "取消尚未确认", "取消尚未確認"],
  ["Not cancelled", "未取消", "未取消"],
  ["Signed off", "已验收", "已驗收"],
  ["Secret saved", "已保存机密", "已儲存機密"],
  ["Given", "已提供", "已提供"],
  ["Yes", "是", "是"],
  ["No", "否", "否"],
  ["Always allowed", "始终允许", "一律允許"],
  ["Default model", "默认模型", "預設模型"],
  ["1 file", "1 个文件", "1 個檔案"],
  ["3 files", "3 个文件", "3 個檔案"],
];
/** What an action on a pull request says (`forge_note`, `settlement`). */
const FORGE = [
  ["Approved as a review on GitHub; not merged", "已在 GitHub 审查并批准，未合并", "已在 GitHub 審查並核准，未合併"],
  ["Approved as a review on GitLab; not merged. Review comment: Ship it; {forge} is fine", "已在 GitLab 审查并批准，未合并。审查评论：Ship it; {forge} is fine", "已在 GitLab 審查並核准，未合併。審查留言：Ship it; {forge} is fine"],
  ["Merged on GitHub (1a2cfbb) via squash", "已在 GitHub 合并（1a2cfbb，压缩并合并）", "已在 GitHub 合併（1a2cfbb，壓縮並合併）"],
  ["Merged on GitLab (1a2cfbb) via merge", "已在 GitLab 合并（1a2cfbb，合并提交）", "已在 GitLab 合併（1a2cfbb，合併提交）"],
  ["Merged on Forgejo via rebase", "已在 Forgejo 合并（变基并合并）", "已在 Forgejo 合併（重定基底並合併）"],
  ["Changes requested: Name the flag; then `rebase`…", "已要求更改：Name the flag; then `rebase`…", "已要求變更：Name the flag; then `rebase`…"],
  ["Changes requested:", "已要求更改", "已要求變更"],
];

test("an answered ask's second line in Chinese: a pull request approved reads as its card does, and so does every answer the hub words", () => {
  assert.deepEqual(each(() => Z.previewWord(answered("Approved"))), ["Approved", "已批准", "已核准"], "as reported");
  said(answered, [...VERDICTS, ...FORGE]);
  // Whatever the count of its parts, one answer is one.
  said(answered, [...VERDICTS, ...FORGE].map(([p, cn, tw]) => [p, cn, tw, 3]));
});

test("several parts' answers: each the hub's is said, a person's stays, and nothing of the hub's leaves the line as it was", () => {
  said(answered, [
    ["Approved; Declined; 2 files", "已批准；已拒绝；2 个文件", "已核准；已拒絕；2 個檔案", 3],
    ["Harbor Hall; Yes", "Harbor Hall；是", "Harbor Hall；是", 2],
    // A review's own `; not merged` is no end of it, first, last or between.
    ["Approved as a review on GitHub; not merged; Yes", "已在 GitHub 审查并批准，未合并；是", "已在 GitHub 審查並核准，未合併；是", 2],
    ["No; Approved as a review on GitHub; not merged", "否；已在 GitHub 审查并批准，未合并", "否；已在 GitHub 審查並核准，未合併", 2],
    // A forge's name never reaches over the next answer.
    ["Merged on GitHub via squash; Merged on GitLab via merge", "已在 GitHub 合并（压缩并合并）；已在 GitLab 合并（合并提交）", "已在 GitHub 合併（壓縮並合併）；已在 GitLab 合併（合併提交）", 2],
    ["Merged on GitHub via merge; Merged on GitLab (1a2cfbb) via squash", "已在 GitHub 合并（合并提交）；已在 GitLab 合并（1a2cfbb，压缩并合并）", "已在 GitHub 合併（合併提交）；已在 GitLab 合併（1a2cfbb，壓縮並合併）", 2],
  ]);
  // A hub that says no count of parts.
  assert.deepEqual(each(() => Z.previewWord({ kind: "ask", status: "answered", preview: "Approved; No" })), ["Approved; No", "已批准；否", "已核准；否"]);
  asWritten(answered, [["Friday; or Saturday", 2], ["Yes; but after the launch", 1], ["not merged; Friday", 2]]);
  // More of them than the ask has parts: a person's own `; ` is among them, so neither it nor a `No` of theirs is touched.
  asWritten(answered, [["Approved; Friday; No; or Saturday", 2], ["Yes; No; but after the launch", 2], ["Approved as a review on GitHub; not merged; Friday; No", 2]]);
});

/** An answered ask from a hub that says its answers apart: each `[text]` the hub's own words, `[text, true]` a person's. */
const apart = (...answers) => ({ kind: "ask", status: "answered", preview: answers.map(([text]) => text).join("; "), parts_count: 9, answers: answers.map(([text, own]) => (own ? { text, own } : { text })) });

test("answers said apart: only the hub's are said, a person's stay whole with their own `; `, and one of no answers is a note", () => {
  for (const [entry, cn, tw] of [
    // One required answer of a person's, beside an optional part left open (`parts_count` 2).
    [{ ...apart(["Yes; but after the launch", true]), parts_count: 2 }, "Yes; but after the launch", "Yes; but after the launch"],
    [{ ...apart(["Approved"], ["Friday; No; or Saturday", true]), parts_count: 2 }, "已批准；Friday; No; or Saturday", "已核准；Friday; No; or Saturday"],
    // A person's own `Approved` beside the hub's.
    [apart(["Approved", true], ["Approved"], ["2 files"]), "Approved；已批准；2 个文件", "Approved；已核准；2 個檔案"],
    [apart(["Approved", true]), "Approved", "Approved"],
    [apart(["Yes", true], ["No", true]), "Yes; No", "Yes; No"],
    // The hub's, cut to the line's length.
    [apart(["Yes"], ["Appro…"]), "是；Appro…", "是；Appro…"],
    [apart(["Approved as a review on GitHub; not merged. Review comment: Ship it; th…"], ["No"]), "已在 GitHub 审查并批准，未合并。审查评论：Ship it; th…；否", "已在 GitHub 審查並核准，未合併。審查留言：Ship it; th…；否"],
    // No part had an answer with words: the line is a note, a person's.
    ...["Approved", "Yes; No"].map((preview) => [{ ...apart(), preview }, preview, preview]),
  ]) assert.deepEqual(each(() => Z.previewWord(entry)), [entry.preview, cn, tw], entry.preview);
  for (const [text, cn, tw] of [...VERDICTS, ...FORGE]) assert.deepEqual(each(() => Z.previewWord(apart([text]))), [text, cn, tw], text);
  // An older hub says none apart: its line is read as before.
  for (const answers of [undefined, null]) assert.deepEqual(each(() => Z.previewWord({ ...answered("Approved; No", 2), answers })), ["Approved; No", "已批准；否", "已核准；否"]);
});

test("what is left of a denied payment is drawn apart, the hub's word for it alone, and the line reads the same", () => {
  const own = [["Denied"], ["Cancellation not confirmed"], ["Not cancelled", true]];
  for (const [entry, left] of [
    [apart(...own), ["Cancellation not confirmed", "取消尚未确认", "取消尚未確認"]],
    [apart(["Denied"], ["Not cancelled"]), ["Not cancelled", "未取消", "未取消"]],
    [apart(["Denied"]), []],
    [apart(["Not cancelled", true]), []],
    // An older hub says none apart: nothing is known to be the hub's.
    [answered("Denied; Not cancelled", 1), []],
    [{ kind: "notice", status: "active", preview: "Not cancelled" }, []],
  ]) {
    const spans = each(() => Z.previewSpans(entry));
    assert.deepEqual(spans.flatMap((s) => s.filter((p) => p.left).map((p) => p.text)), left, entry.preview);
    assert.deepEqual(spans.map((s) => s.map((p) => p.text).join("")), each(() => Z.previewWord(entry)), entry.preview);
  }
  assert.deepEqual(Z.previewSpans({ ...apart(), preview: "" }), []);
});

test("an answered access request: its decision is said, and why it was asked for is as it was written, a cut one too", () => {
  said(decided, [
    ["Granted", "已授权", "已授權"],
    ["Allowed once", "已允许一次", "已允許一次"],
    ["Denied", "未允许", "未允許"],
    ["Granted: Read the release PRs: all of them…", "已授权：Read the release PRs: all of them…", "已授權：Read the release PRs: all of them…"],
    ["Allowed once: 查看 PR", "已允许一次：查看 PR", "已允許一次：查看 PR"],
    ["Denied: Granted: before", "未允许：Granted: before", "未允許：Granted: before"],
    // Asked for in Markdown's marks alone, which the hub says as no words.
    ["Granted:", "已授权", "已授權"],
    ["Allowed once:", "已允许一次", "已允許一次"],
    ["Denied:", "未允许", "未允許"],
  ]);
  asWritten(decided, ["Approved", "Approved:", "Granted:now", "granted", "Read the release PRs", "Later: Granted"]);
});

test("what a person or an agent wrote is never said for them: other words, an object's own names, what is not answered, a notice", () => {
  asWritten(answered, ["Nadia Farouk", "approved", "Approved.", "Approved by Sam", "12 files changed", "files", "Merged on Friday", "Merged on GitHub via fax", "Changes requested by Sam", "constructor", "toString", "__proto__", "hasOwnProperty"]);
  asWritten(answered, [["constructor; toString", 2], ["__proto__; valueOf", 2]]);
  asWritten(decided, ["constructor", "toString: why", "__proto__"]);
  for (const e of [{ kind: "ask", status: "open" }, { kind: "ask", status: "withdrawn" }, { kind: "access_request", status: "open" }, { kind: "access_request", status: "withdrawn" }, { kind: "notice", status: "active" }, { kind: "notice", status: "dismissed" }])
    for (const preview of ["Approved", "Granted", "Yes; No", "1 file"]) assert.deepEqual(each(() => Z.previewWord({ ...e, preview, parts_count: 2 })), [preview, preview, preview], `${e.kind} ${e.status}: ${preview}`);
  for (const e of [answered(undefined), answered(""), decided(undefined)]) assert.deepEqual(each(() => Z.previewWord(e)), ["", "", ""]);
});

test("who raised it: the hub's own names in Chinese; Pill, Hive, a role's name and a person's as they are", () => {
  for (const [who, cn, tw] of [["Assistant", "助手", "助理"], ["Routine", "自动化", "自動化"], ["Member", "成员", "成員"], ["Outside", "外部人员", "外部人員"], ["Hive", "Hive", "Hive"], ["Pill", "Pill", "Pill"], ["Workhorse", "Workhorse", "Workhorse"], ["assistant", "assistant", "assistant"], ["constructor", "constructor", "constructor"], ["", "", ""]])
    assert.deepEqual(each(() => Z.whoWord(who, undefined)), [who, cn, tw], who);
  // In a project the hub names a thread of no role Hive, so an Assistant there is a role's name; the others are its own there too.
  for (const [who, cn, tw] of [["Assistant", "Assistant", "Assistant"], ["Hive", "Hive", "Hive"], ["Routine", "自动化", "自動化"], ["Member", "成员", "成員"], ["Outside", "外部人员", "外部人員"]])
    assert.deepEqual(each(() => Z.whoWord(who, "prj_1")), [who, cn, tw], `${who} in a project`);
});

test("a role or a person named as the hub's own words are keeps that name, where the hub says it is one", () => {
  for (const [who, cn, tw] of [["Member", "成员", "成員"], ["Routine", "自动化", "自動化"], ["Outside", "外部人员", "外部人員"], ["Assistant", "助手", "助理"], ["Hive", "Hive", "Hive"]]) {
    for (const project of [undefined, "prj_1"]) assert.deepEqual(each(() => Z.whoWord(who, project, true)), [who, who, who], `${who}, a name`);
    // The hub's own word, and an older hub's, which says neither.
    for (const own of [false, undefined]) assert.deepEqual(each(() => Z.whoWord(who, undefined, own)), [who, cn, tw], `${who}, ${own}`);
  }
});

test("an entry's title: an access request by the catalog's name, else the id as the hub writes it; a notice with no words; any other as written", () => {
  const request = { kind: "access_request", title: "Github access", integration: "github", preview: "Granted" };
  assert.deepEqual(each(() => Z.titleWord(request, "GitHub")), ["GitHub access", "GitHub 访问权限", "GitHub 存取權限"]);
  for (const none of [undefined, "", " "]) assert.deepEqual(each(() => Z.titleWord(request, none)), ["Github access", "Github 访问权限", "Github 存取權限"]);
  assert.deepEqual(each(() => Z.titleWord({ kind: "access_request", title: " access" })), [" access", " access", " access"], "one that names no integration");
  assert.deepEqual(each(() => Z.titleWord({ kind: "notice", title: "Notice", preview: "" })), ["Notice", "通知", "通知"]);
  for (const e of [{ kind: "notice", title: "Notice", preview: "Two clauses changed" }, { kind: "notice", title: "Notice period" }, { kind: "ask", title: "Notice", preview: "" }, { kind: "ask", title: "Approved", preview: "Approved" }]) assert.deepEqual(each(() => Z.titleWord(e)), [e.title, e.title, e.title]);
});

test("the hub still says what is known here: every answer, decision and sender in its source, and nothing it says is unknown", () => {
  const rust = (path) => readFileSync(resolve(SRC, "../../../crates/hub/src", path), "utf8");
  const history = rust("inbox_history.rs");
  /** A function's own source: from its name to the brace that closes it at the margin. */
  const fn = (text, name) => {
    const from = text.search(new RegExp(`^(?:pub )?fn ${name}\\b`, "m"));
    assert.ok(from >= 0, `fn ${name}`);
    return text.slice(from, text.indexOf("\n}\n", from));
  };
  const literals = (text) => [...text.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1]);
  const chinese = (words) => each(words).slice(1).every((w) => /\p{Script=Han}/u.test(w));

  const answers = literals(fn(history, "answer_said")).filter((w) => w !== ", ");
  assert.deepEqual([...new Set(answers)].sort(), ["1 file", "Always allowed", "Approved", "Declined", "Default model", "Given", "No", "Secret saved", "Signed off", "Yes", "{n} files"]);
  for (const w of answers) assert.ok(chinese(() => Z.previewWord(answered(w.replace("{n}", "4")))), w);
  assert.match(fn(history, "answers_said"), /answers\.iter\(\).*\.join\("; "\)/);

  const decisions = literals(fn(history, "decision_said"));
  assert.deepEqual(decisions, ["Granted", "Allowed once", "Denied"]);
  for (const w of decisions) assert.ok(chinese(() => Z.previewWord(decided(w))) && chinese(() => Z.previewWord(decided(`${w}: why`))), w);
  assert.match(fn(history, "request_entry"), /if !reason\.is_empty\(\) => format!\("\{said\}: \{reason\}"\)/);
  assert.match(fn(history, "request_entry"), /title: format!\("\{\} access", capitalized\(&integration\)\)/);

  const names = [...literals(fn(history, "thread_who")), ...literals(fn(history, "actor_who"))];
  assert.deepEqual(names, ["Hive", "Assistant", "Pill", "Routine", "Member", "Outside"]);
  for (const w of names) assert.equal(chinese(() => Z.whoWord(w, undefined)), !["Hive", "Pill"].includes(w), w);
  assert.match(fn(history, "thread_who"), /None if project\.is_some\(\) => Who::hubs\("Hive"\),\s*None => Who::hubs\("Assistant"\)/, "an Assistant of the hub's is in no project");
  for (const entry of ["ask_entry", "notice_entry", "request_entry"]) assert.match(fn(history, entry), /who_own: !who\.hubs,/, `${entry} says whose the name is`);
  assert.match(fn(history, "notice_entry"), /title: if title\.is_empty\(\) \{ "Notice"\.into\(\) \}/);

  const forge = rust("integrations/git_forge.rs");
  const filled = (w) => w.replace("{on}", "GitHub").replace("{said}", "Fine").replace("({})", "(1a2cfbb)").replace("{}", "squash");
  const notes = literals(fn(forge, "forge_note"));
  assert.deepEqual(notes, ["Approved as a review on {on}; not merged. Review comment: {said}", "Approved as a review on {on}; not merged", "Merged on {on} ({}) via {}", "Merged on {on} via {}", "Changes requested on {on}"]);
  // The last is a note's alone: a request for changes answers with its words (`settlement`).
  for (const w of notes.slice(0, 4)) assert.ok(chinese(() => Z.previewWord(answered(filled(w)))), w);
  assert.match(fn(forge, "settlement"), /PrAction::RequestChanges => json!\(\{ "kind": "text", "text": format!\("Changes requested: \{\}"/);
  const methods = [...forge.matchAll(/MergeMethod::\w+ => "(\w+)",/g)].map((m) => m[1]);
  assert.deepEqual([...new Set(methods)].sort(), ["merge", "rebase", "squash"]);
  for (const m of methods) assert.ok(each(() => Z.previewWord(answered(`Merged on GitHub via ${m}`))).slice(1).every((w) => !w.includes(m)), m);
  // The English the app would say of the same is the hub's own, word for word.
  const english = readFileSync(resolve(SRC, "i18n/catalogs/en/asks.ts"), "utf8");
  for (const w of ["Approved as a review on {forge}; not merged", "Approved as a review on {forge}; not merged. Review comment: {comment}", "Merged on {forge} ({sha}) via {method}", "Merged on {forge} via {method}", "Secret saved", "1 file", "{n} files", "Granted"]) assert.ok(english.includes(`: "${w}",`), w);
});

test("the hub's search knows its words by the very Chinese the app says of them, in both, and leaves out none", () => {
  const history = readFileSync(resolve(SRC, "../../../crates/hub/src/inbox_history.rs"), "utf8");
  const from = history.indexOf("const CHINESE: &[");
  const table = history.slice(from, history.indexOf("\n];\n", from));
  const rows = [...table.matchAll(/^ {4}\("([^"]+)", "([^"]+)", "([^"]+)", "([^"]+)"\),$/gm)].map((m) => m.slice(1));
  assert.ok(from >= 0 && rows.length > 0 && rows.length === table.split("\n").length - 1, "every line of the table is read");
  const english = readFileSync(resolve(SRC, "i18n/catalogs/en/asks.ts"), "utf8");
  for (const [key, en, cn, tw] of rows) {
    assert.ok(english.includes(`  "${key}": "${en}",`), `${key}: ${en}`);
    assert.deepEqual([Simplified.words.asks[key], Traditional.words.asks[key]], [cn, tw], key);
  }
  const known = new Map(rows.map(([, en, cn, tw]) => [en, [en, cn, tw]]));
  assert.equal(known.size, rows.length, "each English once");
  // What a row reads, through the page's own words for it.
  const reads = (en, say) => assert.deepEqual(each(say), known.get(en), en);
  const verdicts = VERDICTS.map(([w]) => w).filter((w) => w !== "3 files");
  for (const w of verdicts) reads(w, () => Z.previewWord(apart([w])));
  for (const w of ["Granted", "Allowed once", "Denied"]) reads(w, () => Z.previewWord(decided(w)));
  for (const w of ["Assistant", "Routine", "Member", "Outside"]) reads(w, () => Z.whoWord(w, undefined));
  reads("Notice", () => Z.titleWord({ kind: "notice", title: "Notice" }));
  reads("Access", () => Z.kindWord({ kind: "access_request" }));
  // An access request's title says it in a key of its own (`asks.hist.access`), its integration's name before it.
  const titled = each(() => Z.titleWord({ kind: "access_request", title: "Github access", integration: "github" }, "GitHub"));
  assert.deepEqual(titled.map((w) => w.replace(/^GitHub ?/, "")), known.get("Access").map((w, i) => (i ? w : w.toLowerCase())), "asks.hist.access");
  assert.deepEqual(each(() => Z.previewWord(apart(["Changes requested:"]))).slice(1), known.get("Changes requested").slice(1));
  const phrases = ["{n} files", "Approved as a review on {forge}; not merged", "Approved as a review on {forge}; not merged. Review comment: {comment}", "Merged on {forge} ({sha}) via {method}", "Merged on {forge} via {method}"];
  assert.deepEqual([...known.keys()].sort(), [...verdicts, "Granted", "Allowed once", "Assistant", "Routine", "Member", "Outside", "Notice", "Access", "Changes requested", "merge", "squash", "rebase", ...phrases].sort(), "none more, none less");
  // What came of a pull request is told by the way its answer came, as `git_forge` says it.
  const forge = readFileSync(resolve(SRC, "../../../crates/hub/src/integrations/git_forge.rs"), "utf8");
  const kinds = [...forge.matchAll(/PrAction::\w+ => "(pr_\w+)"/g)].map((m) => m[1]);
  assert.equal(kinds.length, 3);
  assert.ok(history.includes(`matches!(answer.through.as_str(), "pr_approve" | "pr_merge" | "pr_request_changes")`));
  assert.deepEqual([...kinds].sort(), ["pr_approve", "pr_merge", "pr_request_changes"]);
});

test("History's rows say the hub's words through these, never as they came", () => {
  const page = source("asks/InboxHistory.tsx");
  const row = page.slice(page.indexOf("const row = (e: HistoryEntry)"), page.indexOf("const select = "));
  assert.match(row, /<Show when=\{e\.deliverable_name \|\| previewWord\(e\)\}>/);
  assert.match(row, /<Show when=\{previewWord\(e\)\}>\s*<span class="ih-pv">\s*<For each=\{previewSpans\(e\)\}>\{\(p\) => \(p\.left \? <span class="ih-left">\{p\.text\}<\/span> : <>\{p\.text\}<\/>\)\}<\/For>\s*<\/span>\s*<\/Show>/);
  assert.match(row, /metaWords\(!where && placeWords\(e\), whoWord\(e\.who, e\.project, e\.who_own\)\)/);
  assert.match(row, /<span class="ih-title" dir="auto">\{titleOf\(e\)\}<\/span>/);
  assert.match(page, /const titleOf = \(e: HistoryEntry\) => titleWord\(e, /);
  assert.doesNotMatch(row.replaceAll("previewWord(e)", "").replaceAll("whoWord(e.who, e.project, e.who_own)", ""), /\be\.(?:preview|who|title)\b/, "none of them raw");
});
