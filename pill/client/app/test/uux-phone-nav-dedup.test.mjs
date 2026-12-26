// Unified UX (UNIFIED_SPEC 4.2): on a phone the column never repeats what the dock and the More sheet already hold.
// Inbox lives in the dock (scoped to Home or the project shown); Home's Overview, Assistant, Routines, Files and Usage
// live in More. A project's Overview, which neither has, stays a row of its own list. The pure rule is run; the wiring and the stylesheet are read as source. No page is opened.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");

const ROWS = ["overview", "inbox", "assistant", "routines", "wiki", "roles", "files", "usage"];
const only = (...on) => Object.fromEntries(ROWS.map((r) => [r, on.includes(r)]));

test("desktop and iPad Home: every Home destination stays in the column", async () => {
  const { columnNavShown } = await load("shell/columnNav");
  assert.deepEqual(columnNavShown(false, false), { list: true, ...only("inbox", "assistant", "routines", "files", "usage") });
});

test("desktop and iPad project: Inbox, Routines, Wiki and Roles", async () => {
  const { columnNavShown } = await load("shell/columnNav");
  assert.deepEqual(columnNavShown(false, true), { list: true, ...only("inbox", "routines", "wiki", "roles") });
});

test("phone Home: no built-in row, every one is in the dock or More", async () => {
  const { columnNavShown } = await load("shell/columnNav");
  const { DOCK_TABS, MORE_PLACES } = await load("shell/dock");
  assert.deepEqual(columnNavShown(true, false), { list: false, ...only() });
  assert.ok(DOCK_TABS.some((t) => t.tab === "needs" && t.label === "Inbox"), "Inbox is a dock tab");
  const more = MORE_PLACES.map((p) => p.label);
  for (const label of ["Overview", "Assistant", "Routines", "Files", "Usage"]) assert.ok(more.includes(label), `${label} is in More`);
  // Every Home row the desktop shows is reachable from the dock or More on a phone.
  const reach = new Map([
    ["inbox", DOCK_TABS.some((t) => t.tab === "needs")],
    ["assistant", more.includes("Assistant")],
    ["routines", more.includes("Routines")],
    ["files", more.includes("Files")],
    ["usage", more.includes("Usage")],
  ]);
  const desktop = columnNavShown(false, false);
  for (const r of ROWS) if (desktop[r]) assert.equal(reach.get(r), true, `${r} has a phone home outside the column`);
});

test("phone Home: More and the dock go exactly where Home's column rows go", async () => {
  const { MORE_PLACES } = await load("shell/dock");
  const sb = source("shell/Sidebar.tsx");
  const col = sb.slice(sb.indexOf("export function Column("), sb.indexOf("function RolesRow("));
  // Each Home row's target as the column writes it; at Home `place().project` is null.
  const rowTarget = (name) => {
    const m = col.match(new RegExp(`<SideRow name="${name}"[^\\n]*?onClick=\\{\\(\\) => go\\(\\{ project: (null|place\\(\\)\\.project), screen: \\{ kind: "([a-z-]+)" \\} \\}\\)\\}`));
    assert.ok(m, `${name} row has a go() target`);
    return { project: m[1] === "null" ? null : "place().project", kind: m[2] };
  };
  const expected = { Assistant: "assistant", Routines: "runs", Files: "files", Usage: "usage" };
  for (const [label, kind] of Object.entries(expected)) {
    const more = MORE_PLACES.find((p) => p.label === label);
    assert.ok(more, `${label} is in More`);
    assert.deepEqual(more.to, { project: null, screen: { kind } }, `More's ${label} goes to Home's ${kind}`);
    const row = rowTarget(label);
    assert.equal(row.kind, kind, `Home's ${label} row goes to ${kind}`);
    assert.equal(row.project, label === "Routines" ? "place().project" : null, `Home's ${label} row is Home-scoped at Home`);
  }
  // Overview is no row of Home's on a desktop (it stands beside the list): More opens Home's own.
  assert.deepEqual(MORE_PLACES.find((p) => p.label === "Overview")?.to, { project: null, screen: { kind: "overview" } });
  // The dock's Inbox is scoped to the place shown, as the column's Inbox row was: Home at Home, the project inside one.
  const dock = source("shell/Dock.tsx");
  assert.match(dock, /inboxCountAt\(inbox\(\), place\(\)\.project\)/, "the dock's Inbox count is scoped by place().project");
  assert.match(dock, /go\(\{ project: p\.project, screen: \{ kind: "needs" \} \}, \{ under: null \}\)/, "the dock's Inbox goes to the place's own Inbox");
  assert.match(col, /go\(\{ project: place\(\)\.project, screen: \{ kind: "needs" \} \}\)/, "the column's Inbox went to the same place");
});

test("phone with pinned Views or Deliverables: Home lists the pins alone, a project its rows and the pins after them", async () => {
  const { columnNavShown } = await load("shell/columnNav");
  assert.deepEqual(columnNavShown(true, false, true), { list: true, ...only() });
  assert.deepEqual(columnNavShown(true, true, true), { list: true, ...only("overview", "routines", "wiki", "roles") });
  assert.deepEqual(columnNavShown(false, false, true), columnNavShown(false, false), "desktop is unchanged by pins");
  assert.deepEqual(columnNavShown(true, false, false), columnNavShown(true, false), "hasPinned defaults to false");
});

test("phone project: Inbox goes to the project's dock tab; Overview, Routines, Wiki and Roles stay", async () => {
  const { columnNavShown } = await load("shell/columnNav");
  assert.deepEqual(columnNavShown(true, true), { list: true, ...only("overview", "routines", "wiki", "roles") });
});

test("wiring: the column asks columnNavShown and gates the list and each row", () => {
  const sb = source("shell/Sidebar.tsx");
  assert.match(sb, /import \{ columnNavShown\b[^}]*\} from "\.\/columnNav";/);
  const col = sb.slice(sb.indexOf("export function Column("), sb.indexOf("function RolesRow("));
  // Pinned Views and Deliverables live in the same list (Sidebar Pages S4): the list stands whenever any are pinned.
  assert.match(col, /const nav = createMemo\(\(\) => columnNavShown\(phone\(\), !!project\(\), hasPinned\(views\(\), projectId\(\)\)\)\);/);
  assert.match(col, /<SidebarSlot project=\{projectId\(\)\} views=\{views\} \/>\s*<\/ul>/, "the slot closes the list, after the scope's own rows");
  assert.match(col, /<Show when=\{nav\(\)\.list\}>\s*<ul>/, "the list itself is gated");
  for (const r of ["overview", "inbox", "assistant", "routines", "wiki", "files", "usage"]) {
    assert.match(col, new RegExp(`<Show when=\\{nav\\(\\)\\.${r}\\}>`), `${r} is gated`);
  }
  assert.match(col, /<Show when=\{nav\(\)\.roles \? shownId\(\) : null\}>\{\(id\) => <RolesRow project=\{id\(\)\} \/>\}<\/Show>/, "roles is gated");
  // No nav row outside the gates.
  const list = col.slice(col.indexOf("<Show when={nav().list}>"), col.indexOf("<For each={halves()}>"));
  const rows = list.match(/<SideRow name="[^"]+"/g) ?? [];
  const gates = list.match(/<Show when=\{nav\(\)\.(overview|inbox|assistant|routines|wiki|files|usage)\}>/g) ?? [];
  assert.equal(rows.length, gates.length, "one gate per row");
});
