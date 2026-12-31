// The project's overflow menu in the sidebar (ProjectHead) keeps nine items (Overview, the first, not on a phone, whose
// list has it; Terminal, after Message board, on every frame, only for a member who has it) and no checkbox: Views left it (owner, 19 Dec 2026: a project's Views stand in its sidebar once made, with `All views (N)` there for hidden or suggested ones), as
// Decisions and Group discussions by outcome did (owner, 18 Dec 2026), and Icon, Wiki and Usage before. The icon is
// edited in Project Settings, the Wiki is the sidebar's own row for a project, and Usage is Home's row (and the phone's
// More sheet). The wiring is read as source, as the app's other unit tests read it. No page is opened.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));

const sidebar = source("shell/Sidebar.tsx");
const headStart = sidebar.indexOf("function ProjectHead(");
const headEnd = sidebar.indexOf("export function Column(", headStart);
const head = sidebar.slice(headStart, headEnd);
const menu = head.slice(head.indexOf("<MenuContent"), head.indexOf("</MenuContent>"));
const items = [...menu.matchAll(/<MenuItem class="([^"]*)" value="([^"]*)">\s*([^<]*?)\s*<\/MenuItem>/g)].map((m) => ({
  cls: m[1],
  value: m[2],
  label: m[3],
}));

test("ProjectHead is found, and its menu is read", () => {
  assert.ok(headStart > 0, "function ProjectHead");
  assert.ok(headEnd > headStart, "Column follows it");
  assert.ok(menu.startsWith("<MenuContent"), "its menu");
});

test("the menu holds exactly nine items, in order, with labels, and no checkbox", () => {
  assert.deepEqual(
    items.map((i) => i.value),
    ["overview", "agent-discussions", "deliverables", "queue", "settings", "board", "terminal", "pause", "stop"],
  );
  assert.deepEqual(
    items.map((i) => i.label),
    ["Overview", "Agent Activity", "Deliverables", "Queue", "Settings", "Message board", "Terminal", "Pause", "Stop"],
  );
  assert.equal((menu.match(/<MenuItem\b/g) ?? []).length, 9, "no other MenuItem");
  assert.equal((menu.match(/<MenuCheckboxItem\b/g) ?? []).length, 0, "no checkbox");
});

test("Overview leads the project's menu and Home's, not on a phone, and opens the scope's own page as the rail does", () => {
  const gated = /^<MenuContent[^>]*>\s*(?:\{\/\*[\s\S]*?\*\/\}\s*)?<Show when=\{!phone\(\)\}>\s*<MenuItem class="mi" value="overview">\s*Overview\s*<\/MenuItem>\s*<\/Show>/;
  assert.match(menu, gated, "the project's: first, and only off a phone");
  assert.match(head, /value === "overview"\) go\(\{ project: id\(\), screen: \{ kind: "none" \} \}\)/, "#/p/<id>");
  const column = sidebar.slice(sidebar.indexOf("export function Column("));
  const home = column.slice(column.indexOf('aria-label="Home menu"'), column.indexOf("<ProjectHead"));
  assert.match(home.slice(home.indexOf("<MenuContent")), gated, "Home's: first, and only off a phone");
  assert.match(column, /value === "overview"\) go\(\{ project: null, screen: \{ kind: "none" \} \}\)/, "#/");
  assert.equal((sidebar.match(/value="overview"/g) ?? []).length, 2, "once in each");
});

test("only Pause carries the divider", () => {
  for (const i of items) {
    if (i.value === "pause") assert.equal(i.cls, "mi sep", "Pause");
    else assert.equal(i.cls, "mi", i.value);
  }
});

test("Icon, Wiki, Usage, Decisions, the grouping and Views are neither offered nor handled by the menu", () => {
  for (const v of ["icon", "wiki", "usage", "decisions", "group-by-outcome", "views"]) {
    assert.doesNotMatch(head, new RegExp(`value="${v}"`), `no ${v} item`);
    assert.doesNotMatch(head, new RegExp(`value === "${v}"`), `no ${v} branch in act`);
  }
  assert.doesNotMatch(menu, />\s*(Icon|Wiki|Usage|Decisions|Group discussions by outcome|Views)\s*</, "no such label");
});

test("the sidebar no longer reaches for the icon picker", () => {
  assert.doesNotMatch(sidebar, /IconPicker/, "no import or render of IconPicker");
  assert.doesNotMatch(head, /createPopoverController/, "no popover controller in the head");
  assert.doesNotMatch(head, /\bicons\b/, "no icons controller");
  assert.doesNotMatch(head, /ref=\{\(el\) => \(head = el\)\}/, "no anchor ref on .pj");
  assert.match(head, /<div class="pj">/, "the head stays");
});

test("each remaining item still goes where it did", () => {
  assert.match(head, /value === "queue"\) go\(\{ project: id\(\), screen: \{ kind: "queue" \} \}\)/);
  assert.match(head, /value === "board"\) go\(\{ project: id\(\), screen: \{ kind: "board" \} \}\)/);
  assert.match(head, /value === "agent-discussions"\) go\(\{ project: id\(\), screen: \{ kind: "agent-discussions" \} \}\)/);
  assert.match(head, /value === "settings"\) go\(settingsAt\("projects", id\(\)\)\)/);
  assert.match(head, /value === "pause" \|\| value === "stop"\) setStopping\(value\)/);
});

test("a project's All views stays reachable from its sidebar slot, not its menu", () => {
  assert.doesNotMatch(head, /kind: "views"/, "the menu goes to no All views");
  const slot = source("views/SidebarSlot.tsx");
  assert.match(slot, /slotOf\(props\.views\(\), props\.project, !phone\(\) && props\.project === null, props\.project !== null\)/, "a project's slot draws All views (N) for hidden or suggested rows");
  assert.match(source("App.tsx"), /shown\(\)\.kind === "views"/, "the All views screen is still mounted");
  const search = source("search/Search.tsx");
  assert.ok(search.includes('["common.views", { kind: "views" }]'), "Search (⌘K) goes to Views by name");
  const only = search.slice(search.indexOf("const goTo"), search.indexOf("const goTo") + 1500);
  assert.doesNotMatch(only, /screen\.kind === "views"/, "offered for the project and for Home alike");
});

test("the icon is still edited in Project Settings", () => {
  const parts = source("settings/ProjectParts.tsx");
  assert.match(parts, /import \{ IconPicker \} from "\.\.\/shell\/IconPicker";/);
  assert.match(parts, /<IconPicker project=\{props\.project\} \/>/);
});

test("Wiki and Usage stay reachable outside the menu", () => {
  const column = sidebar.slice(sidebar.indexOf("export function Column("));
  assert.match(column, /<SideRow name="Wiki"[^\n]*screen: \{ kind: "wiki" \}/, "a project's Wiki row");
  assert.match(column, /<SideRow name="Usage"[^\n]*screen: \{ kind: "usage" \}/, "Home's Usage row");
  const dock = source("shell/dock.ts");
  const more = dock.slice(dock.indexOf("export const MORE_PLACES"));
  assert.match(more, /\{ get label\(\) \{ return "Usage"; \}[^\n]*screen: \{ kind: "usage" \}/, "the phone's More sheet");
});

test("the Terminal is in Home's menu and a project's, never a row of the list nor of the rail; a phone has it in More; Search goes to it", () => {
  const column = sidebar.slice(sidebar.indexOf("export function Column("));
  const rail = sidebar.slice(sidebar.indexOf("export function Rail("), headStart);
  const menu = column.slice(column.indexOf('aria-label="Home menu"'), column.indexOf("<ProjectHead"));
  assert.match(menu, /Deliverables\s*<\/MenuItem>[\s\S]*<Show when=\{terminalOffered\(\) && !phone\(\)\}>\s*<MenuItem class="mi" value="terminal">\s*Terminal\s*<\/MenuItem>\s*<\/Show>\s*<\/MenuContent>/, "after Deliverables, only where the hub offers it, and not on a phone");
  assert.match(column, /if \(value === "deliverables" \|\| value === "terminal"\) go\(\{ project: null, screen: \{ kind: value \} \}\);/);
  assert.doesNotMatch(sidebar, /<SideRow name="Terminal"/, "no row of the list");
  assert.deepEqual([...rail.matchAll(/<button type="button" class="hmi fxr" aria-label="([^"]+)"/g)].map((m) => m[1]), ["Files"], "nothing of it in the rail");
  assert.doesNotMatch(rail, /terminal/i);
  // A project's: the last place it goes to, before Pause, a phone's too, and only where the hub offers it to its owner.
  assert.match(head, /Message board\s*<\/MenuItem>\s*(?:\{\/\*[^*]*\*\/\}\s*)?<Show when=\{terminalOffered\(\)\}>\s*<MenuItem class="mi" value="terminal">\s*Terminal\s*<\/MenuItem>\s*<\/Show>\s*<MenuItem class="mi sep" value="pause">/);
  assert.match(head, /if \(value === "terminal"\) terminal\(\);/);
  assert.match(head, /resolveProjectTerminalTarget\(props\.project, [^\n]*sessionsSure\(\) : \[\]\)/, "where the project's work runs");
  const dock = source("shell/dock.ts");
  const more = dock.slice(dock.indexOf("export const MORE_PLACES"));
  assert.match(more, /\{ get label\(\) \{ return "Files"; \}[^\n]*\n\s*\{ get label\(\) \{ return "Terminal"; \}, icon: "i-term", to: \{ project: null, screen: \{ kind: "terminal" \} \} \},/, "the phone's More sheet, after Files");
  assert.match(source("search/Search.tsx"), /\["common\.files", \{ kind: "files" \}\],\n\s*\["common\.terminal", \{ kind: "terminal" \}\],/, "Search's Go to, after Files");
});
