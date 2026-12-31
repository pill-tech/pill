// A project's redesigned Overview (`feat:project_overview_v2`), where the hub offers it and where it does not: the page, the
// way up from an outcome, the sidebar, Search and Settings. Where it is not offered each is as it was. What the hub said
// last is kept on the device, so a project opened before the hub speaks never draws one page and then the other. The
// modules' own answers, and the wiring read as source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));
const P = "prj_1";
const at = (kind, more = {}) => ({ project: P, screen: { kind, ...more } });

const store = new Map();
globalThis.localStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => void store.set(k, String(v)), removeItem: (k) => void store.delete(k) };
let small = false;
const STUBS = { "@pill/sync": "const LISTED_BY = [], listedThread = () => false;", "./sync": "const the = () => null, warm = () => {};" };
globalThis.location ??= { hash: "", pathname: "/", search: "", origin: "http://localhost", href: "http://localhost/" };
globalThis.window ??= globalThis;
globalThis.addEventListener ??= () => {};
globalThis.removeEventListener ??= () => {};
globalThis.history ??= { state: null, length: 1, pushState() {}, replaceState() {} };
globalThis.innerWidth ??= 1440;
globalThis.matchMedia = (q) => ({ matches: /max-width: 600px/.test(q) ? small : false, media: q, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
const load = () => loadMany(["project/overviewOffered", "route", "search/order", "shell/breadcrumbs"], STUBS);
const [offered, route, order] = await load();

/** `run` with the page offered, then again without. */
const both = (run) => {
  try {
    for (const on of [true, false]) (offered.overviewSaidBy(() => on), run(on));
  } finally {
    offered.overviewSaidBy(() => null);
  }
};

test("off until the hub says it; its last word stands until it speaks again", () => {
  assert.equal(offered.overviewOffered(), false);
  both((on) => assert.equal(offered.overviewOffered(), on));
  offered.overviewOf("wss://one/");
  offered.keepOverview(true);
  assert.deepEqual([offered.overviewOffered(), store.get("pill.overview2:wss://one/")], [true, "on"], "kept");
  offered.overviewOf("wss://two/");
  assert.equal(offered.overviewOffered(), false, "of that hub alone: another has said nothing");
  offered.overviewOf("wss://one/");
  offered.keepOverview(null);
  assert.equal(offered.overviewOffered(), true, "none said yet: the last one");
  offered.overviewSaidBy(() => false);
  assert.equal(offered.overviewOffered(), false, "the hub's word wins");
  offered.keepOverview(false);
  offered.overviewSaidBy(() => null);
  assert.deepEqual([offered.overviewOffered(), store.get("pill.overview2:wss://one/")], [false, "off"]);
});

test("beside a sidebar an outcome stands under its project on both; a task under its outcome", () => {
  both(() => {
    assert.deepEqual(route.parentOf(at("outcome", { id: "out_1" })), at("none"));
    assert.deepEqual(route.parentOf(at("outcome", { id: "other" })), at("none"));
    assert.deepEqual(route.parentOf(at("outcome", { id: "out_1", item: "itm_1" })), at("outcome", { id: "out_1" }));
    assert.deepEqual(route.parentOf(at("overview")), at("none"));
  });
  assert.match(source("route.ts"), /kind: p\.project && phone\(\) && overviewOffered\(\) \? "overview" : "none"/, "on a phone under the Overview, whose list it is on");
});

test("the trail of a screen its sidebar does not list is drawn beside it; any other's as it was", async () => {
  const [, , , crumbs] = await load();
  const trail = [{ key: "p", to: at("none"), label: "Harbor", icon: { kind: "project", id: P }, pending: false }];
  const beside = { phone: false, sidebar: P };
  assert.equal(crumbs.trailDrawn(trail, beside), false);
  assert.equal(crumbs.trailDrawn(trail, { ...beside, unlisted: true }), true);
  assert.equal(crumbs.trailDrawn([], { ...beside, unlisted: true }), false, "nothing above it");
  assert.match(source("shell/useTrail.ts"), /at\(\)\.screen\.kind === "outcome" && overviewOffered\(\) \? \{ unlisted: true \} : \{\}/);
});

test("the sidebar lists outcomes only where the Overview does not, and there its project's name is words alone", () => {
  const sb = source("shell/Sidebar.tsx");
  assert.match(sb, /const listsOutcomes = \(\) => !!shownId\(\) && !overviewOffered\(\);/);
  assert.match(sb, /preview\(\) \?\? halvesShown\(layout\.prefs\(\)\.sidebarOrder, listsOutcomes\(\)\)/);
  assert.match(sb, /const both = \(\) => listsOutcomes\(\) && outcomesHere\(\);/);
  const head = sb.slice(sb.indexOf("function ProjectHead("), sb.indexOf("export function Column("));
  assert.match(head, /when=\{overviewOffered\(\) && !phone\(\)\}\s*fallback=\{\s*<h2 class="pjn" \{\.\.\.armedDragProps\(ref\)\}>\s*\{str\(props\.project\.name\)\}\s*<\/h2>/);
  assert.match(head, /<h2 class="pjn pjl" \{\.\.\.dragProps\(ref\)\}>\s*<a\s*href=\{hashOf\(home\(\)\)\}\s*draggable="false"/, "the heading drags, the link in it does not");
});

test("Search goes to a project's Overview by its name and by what it lists, never Home's, and only where it is offered", () => {
  const screens = [{ key: "overview", name: "Overview", also: ["Outcomes"], screen: { kind: "overview" } }, { key: "needs", name: "Inbox", screen: { kind: "needs" } }];
  const to = (words, here) => order.goToMatches(words, { screens, here, projects: [{ id: P, name: "Harbor", archived: false }], within: () => true, offered: order.offered }).map((h) => [h.name, h.project]);
  for (const words of ["over", "outcomes", "outc", "harbor outcomes"]) assert.deepEqual(to(words, P), [["Harbor Overview", P]], words);
  assert.deepEqual(to("outcomes", null), []);
  const s = source("search/Search.tsx");
  assert.match(s, /\(screen\.kind !== "overview" \|\| overviewOffered\(\)\)/);
  assert.match(s, /if \(k === "overview" && !\(p\.project && overviewOffered\(\)\)\) return null;/, "nor kept among Recent");
});

test("Settings leaves out the switch for the sidebar's settled outcomes, in the list and in its search, while they are not there", () => {
  const s = source("settings/Settings.tsx");
  assert.match(s, /overviewOffered\(\) \? SECTION_SWITCHES\.filter\(\(k\) => k\.field !== "hide_settled_outcomes"\) : SECTION_SWITCHES/);
  assert.match(s, /<For each=\{sectionSwitches\(\)\}>/);
  assert.match(s, /\.\.\.sectionSwitches\(\)\.map\(\(k\) => \(\{ name: k\.spoken/);
});

test("the page: the redesigned one where it is offered, fetched before the first draw at a project's own address", () => {
  const app = source("App.tsx");
  assert.match(app, /<Show when=\{overviewOffered\(\)\} fallback=\{<Project id=\{id\} \/>\}>\s*<ProjectOverview project=\{id\} \/>\s*<\/Show>/);
  assert.match(app, /createEffect\(overviewSaid, keepOverview\);/);
  assert.match(app, /if \(project && \(screen\.kind === "overview" \|\| \(screen\.kind === "none" && \(!untrack\(phone\) \|\| isPopoutWindow\(\)\)\)\) && untrack\(overviewOffered\)\) parts\.push\(ProjectOverview\);/);
  assert.match(source("main.tsx"), /overviewOf\(hub\.cacheName\);[^]*const first = firstScreen\(place\(\)\);/, "told which hub it is before it asks what that hub said");
  assert.match(app, /soon: \(\) => SOON\.filter\(\(part\) => part !== ProjectOverview \|\| untrack\(overviewOffered\)\)/, "not fetched ahead where it is not offered");
  // It waits for its own chunk alone: it draws no file, and as the first screen it would wait for what draws one.
  assert.match(app, /const ProjectOverview = later\(\(\) => import\("\.\/project\/ProjectOverview"\), "ProjectOverview", undefined, true, true\);/);
  assert.match(source("kit/later.tsx"), /Promise\.all\(alone \? \[load\(\)\] : \[load\(\), adaptersReady\(\), lateSheets\(\)\]\)/);
  for (const f of readdirSync(SRC, { recursive: true }).map(String).filter((f) => /\.tsx?$/.test(f) && !/App\.tsx$/.test(f))) assert.doesNotMatch(source(f), /\/ProjectOverview"|\/OutcomesPage"/, f);
  assert.doesNotMatch(source("project/Project.tsx"), /overviewOffered|useFigures/, "the page as it was is untouched");
});
