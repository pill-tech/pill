// Unified UX, Wave 1 (UNIFIED_SPEC 4, 7.1, 7.5, 9; slices S1 to S6): the sidebar's two edges, the Compact frame, the
// phone's dock and More sheet, the addresses, Agent discussions and the Discussions rule. Pure modules are run; the
// wiring and the stylesheets are read as source, as the app's other unit tests read them. No page is opened.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";
import { splitList } from "./css-selectors.mjs";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));

/** `route.ts` with what it reads of the page stood in for. */
async function loadRoute() {
  const g = globalThis;
  const keep = { location: g.location, window: g.window, history: g.history };
  g.location = { hash: "" };
  g.history = { state: null, replaceState() {}, pushState() {}, back() {}, go() {} };
  g.window = { matchMedia: () => ({ matches: false, addEventListener() {} }), addEventListener() {} };
  try {
    return await load("route", { "./sync": "const the = () => ({ view() {} }); const warm = () => {};" });
  } finally {
    Object.assign(g, keep);
  }
}

// ------------------------------------------------------------------ S4: addresses

test("S4: the new addresses open, and each writes back as it was read", async () => {
  const { parseHash, hashOf } = await loadRoute();
  const cases = [
    ["#/p/prj_a/agents", { project: "prj_a", screen: { kind: "agent-discussions" } }],
    ["#/assistant/lines/add", { project: null, screen: { kind: "assistant", tab: "lines", add: true } }],
    ["#/p/prj_a/t/thr_1/lineage", { project: "prj_a", screen: { kind: "thread", id: "thr_1", lineage: true } }],
    ["#/p/prj_a/t/thr_1/in/run_9", { project: "prj_a", screen: { kind: "thread", id: "thr_1", run: "run_9" } }],
    ["#/p/prj_a/t/thr_1/in/run_9/lineage", { project: "prj_a", screen: { kind: "thread", id: "thr_1", run: "run_9", lineage: true } }],
    ["#/t/thr_2/lineage", { project: null, screen: { kind: "thread", id: "thr_2", lineage: true } }],
    ["#/inbox", { project: null, screen: { kind: "needs" } }],
    ["#/inbox/ask_1", { project: null, screen: { kind: "needs", ask: "ask_1" } }],
    ["#/p/prj_a/inbox", { project: "prj_a", screen: { kind: "needs" } }],
    ["#/p/prj_a/inbox/ask_1", { project: "prj_a", screen: { kind: "needs", ask: "ask_1" } }],
  ];
  for (const [hash, place] of cases) {
    assert.deepEqual(parseHash(hash), place, hash);
    assert.equal(hashOf(place), hash, `${hash} written back`);
  }
});

test("S4: every shipped address still resolves as shipped (old deep links keep working)", async () => {
  const { parseHash, hashOf } = await loadRoute();
  const kept = [
    ["#/runs", { project: null, screen: { kind: "runs" } }],
    ["#/runs/rtn_1", { project: null, screen: { kind: "runs", id: "rtn_1" } }],
    ["#/p/prj_a/wiki", { project: "prj_a", screen: { kind: "wiki" } }],
    ["#/p/prj_a/wiki/arch%2Fsync", { project: "prj_a", screen: { kind: "wiki", slug: "arch/sync" } }],
    ["#/p/prj_a/wiki/arch%2F", { project: "prj_a", screen: { kind: "wiki", folder: "arch" } }],
    ["#/p/prj_a/o/out_1", { project: "prj_a", screen: { kind: "outcome", id: "out_1" } }],
    ["#/p/prj_a/o/out_1/i/itm_1", { project: "prj_a", screen: { kind: "outcome", id: "out_1", item: "itm_1" } }],
    // A project's "Other" (its tasks in no outcome) is an outcome screen of its own, and a task opens in it.
    ["#/p/prj_a/o/other", { project: "prj_a", screen: { kind: "outcome", id: "other" } }],
    ["#/p/prj_a/o/other/i/itm_1", { project: "prj_a", screen: { kind: "outcome", id: "other", item: "itm_1" } }],
    ["#/assistant", { project: null, screen: { kind: "assistant" } }],
    ["#/assistant/lines", { project: null, screen: { kind: "assistant", tab: "lines" } }],
    ["#/assistant/lines/iMessage", { project: null, screen: { kind: "assistant", tab: "lines", sel: "iMessage" } }],
    ["#/assistant/approved/con_1", { project: null, screen: { kind: "assistant", tab: "approved", sel: "con_1" } }],
    ["#/p/prj_a/t/thr_1", { project: "prj_a", screen: { kind: "thread", id: "thr_1" } }],
    ["#/p/prj_a/roles", { project: "prj_a", screen: { kind: "roles" } }],
    ["#/c/iMessage/con_1", { project: null, screen: { kind: "chat", channel: "iMessage", contact: "con_1" } }],
  ];
  for (const [hash, place] of kept) {
    assert.deepEqual(parseHash(hash), place, hash);
    assert.equal(hashOf(place), hash, `${hash} written back`);
  }
  // Older names answer and land on the screen they moved to; nothing writes them any more (ruling 45).
  assert.deepEqual(parseHash("#/p/prj_a/agent-discussions"), { project: "prj_a", screen: { kind: "agent-discussions" } });
  for (const [old, now, place] of [
    ["#/needs", "#/inbox", { project: null, screen: { kind: "needs" } }],
    ["#/needs/ask_1", "#/inbox/ask_1", { project: null, screen: { kind: "needs", ask: "ask_1" } }],
    ["#/p/prj_a/needs", "#/p/prj_a/inbox", { project: "prj_a", screen: { kind: "needs" } }],
  ]) {
    assert.deepEqual(parseHash(old), place, `${old} still answers`);
    assert.equal(hashOf(place), now, `and is written ${now}`);
  }
  assert.match(source("route.ts"), /settings\\\/Roles\|changed\|agent-discussions/, "the older Agent discussions address is written over");
});

test("S4: Settings as a place (7.12): areas, things and deeper, a project's page; a project's shipped settings lead to it", async () => {
  const { parseHash, hashOf, settingsAt, settingsPageOf, moved, SETTINGS_AREAS } = await loadRoute();
  assert.deepEqual([...SETTINGS_AREAS], ["general", "appearance", "notifications", "agents", "models", "skills", "integrations", "memory", "vault", "voice", "places", "isolated-vms", "devices", "updates", "projects"]);
  const S = (screen) => ({ project: null, screen: { kind: "settings-page", ...screen } });
  const cases = [
    ["#/settings", S({})],
    ["#/settings/general", S({ area: "general" })],
    ["#/settings/notifications", S({ area: "notifications" })],
    ["#/settings/agents", S({ area: "agents" })],
    ["#/settings/notifications/devices/dev_1", S({ area: "notifications", path: ["devices", "dev_1"] })],
    ["#/settings/notifications/projects/prj_a", S({ area: "notifications", path: ["projects", "prj_a"] })],
    ["#/settings/models", S({ area: "models" })],
    ["#/settings/models/prices/claude-opus-5-5", S({ area: "models", path: ["prices", "claude-opus-5-5"] })],
    ["#/settings/models/provider/acc_1", S({ area: "models", path: ["provider", "acc_1"] })],
    ["#/settings/places/nod_1/computer-use", S({ area: "places", path: ["nod_1", "computer-use"] })],
    ["#/settings/voice/transcription", S({ area: "voice", path: ["transcription"] })],
    ["#/settings/projects/prj_a", S({ area: "projects", path: ["prj_a"] })],
    ["#/settings/projects/add", S({ area: "projects", path: ["add"] })],
    ["#/settings/skills/a%2Fb", S({ area: "skills", path: ["a/b"] })],
  ];
  for (const [hash, place] of cases) {
    assert.deepEqual(parseHash(hash), place, hash);
    assert.equal(hashOf(place), hash, `${hash} written back`);
  }
  for (const area of SETTINGS_AREAS) assert.equal(hashOf(settingsAt(area)), `#/settings/${area}`);
  assert.deepEqual(settingsAt("places", "nod_1", "computer-use"), parseHash("#/settings/places/nod_1/computer-use"));
  assert.deepEqual(parseHash("#/settings/Nowhere"), S({ path: ["Nowhere"], unknown: true }), "an address that names nothing: Not found");
  assert.equal(hashOf(parseHash("#/settings/Nowhere")), "#/settings/Nowhere");
  // Settings 1 (U1-B1): a tab of the retired window, by its name, opens its area (7.12, Ways in, the last row).
  assert.deepEqual(parseHash("#/settings/Harnesses"), S({ area: "models" }));
  // MCP unification: the retired MCP servers area, and any page under it, opens Integrations (written over in place).
  for (const old of ["#/settings/mcp", "#/settings/mcp/", "#/settings/mcp/add", "#/settings/mcp/github", "#/settings/mcp/a%2Fb", "#/settings/MCP servers", "#/settings/MCP%20servers"])
    assert.deepEqual(parseHash(old), S({ area: "integrations" }), old);
  assert.equal(hashOf(parseHash("#/settings/mcp/github")), "#/settings/integrations");
  // A place kept from before that names the area itself (a back trail, a caller) moves too.
  assert.deepEqual(moved({ project: null, screen: { kind: "settings-page", area: "mcp", path: ["docs"] } }), S({ area: "integrations" }));
  assert.deepEqual(parseHash("#/settings/mcpx"), S({ path: ["mcpx"], unknown: true }), "only the retired area's own name");
  assert.match(source("route.ts"), /tabNamed\(location\.hash\) \|\| retiredNamed\(location\.hash\)/, "the older address is written over");
  // A project's shipped settings, whatever tab followed, are its page in Settings; Roles still leads to the Roles page.
  assert.deepEqual(parseHash("#/p/prj_a/settings"), S({ area: "projects", path: ["prj_a"] }));
  assert.deepEqual(parseHash("#/p/prj_a/settings/Project"), S({ area: "projects", path: ["prj_a"] }));
  assert.deepEqual(parseHash("#/p/prj_a/settings/Roles"), { project: "prj_a", screen: { kind: "roles" } }, "Roles still leads to the Roles page");
  assert.equal(hashOf(settingsPageOf({ project: "prj_a", screen: { kind: "settings", part: "Places" } })), "#/settings/projects/prj_a");
  assert.equal(settingsPageOf(parseHash("#/p/prj_a/wiki")), null);
});

test("S3: Settings as a place is under More, a project's own page under Home; the list of areas is a root", async () => {
  const { dockTab, isRoot, dockShown } = await load("shell/dock");
  const S = (screen) => ({ project: null, screen: { kind: "settings-page", ...screen } });
  assert.equal(dockTab(S({})), "more");
  assert.equal(dockTab(S({ area: "models", path: ["prices"] })), "more");
  assert.equal(dockTab(S({ area: "projects", path: ["prj_a"] })), "home");
  assert.equal(isRoot(S({})), true);
  assert.equal(isRoot(S({ area: "voice" })), false, "an area is one step in");
  assert.equal(dockShown(S({ area: "voice" })), true, "the dock stays under Settings (ruling 9)");
});

// ------------------------------------------------------------------ S3: the dock and the More sheet

test("S3: the dock's five places, in order, with New named for where it starts one", async () => {
  const d = await load("shell/dock");
  assert.deepEqual(d.DOCK_TABS.map((t) => t.label), ["Home", "Inbox", "New", "Search", "More"], "the view is the Inbox (ruling 45)");
  assert.equal(d.newName(null), "New thread");
  assert.equal(d.newName("prj_a"), "New discussion");
  assert.equal(d.needsName(0), "Inbox");
  assert.equal(d.needsName(13), "Inbox, 13");
  assert.equal(d.dockCount(0), null, "a count is left out at zero");
  assert.equal(d.dockCount(7), "7");
  assert.equal(d.dockCount(120), "99+");
});

test("S3: More holds what the dock does not, in order", async () => {
  const d = await load("shell/dock");
  assert.deepEqual(d.MORE_PLACES.map((p) => p.label), ["Overview", "Assistant", "Routines", "Files", "Terminal", "Usage", "Views", "Settings"], "adding a channel is the Assistant's Channels' own");
  assert.doesNotMatch(source("shell/MoreSheet.tsx") + source("shell/dock.ts"), /label: "Add a channel"/);
  assert.equal(d.MORE_PLACES.at(-1).to, "settings", "Settings last, as a window until Settings 1 gives it its address");
});

test("S3/S4: the dock marks the place each address belongs to", async () => {
  const [{ dockTab }, { terminalOfferedBy }] = await loadMany(["shell/dock", "terminal/offered"]);
  const at = (project, screen) => dockTab({ project, screen });
  assert.equal(at(null, { kind: "none" }), "home");
  assert.equal(at("prj_a", { kind: "none" }), "home");
  assert.equal(at("prj_a", { kind: "thread", id: "t" }), "home");
  assert.equal(at("prj_a", { kind: "outcome", id: "o" }), "home");
  assert.equal(at("prj_a", { kind: "outcome", id: "other" }), "home", "a project's Other is under its Home, as an outcome is");
  assert.equal(at("prj_a", { kind: "wiki" }), "home");
  assert.equal(at(null, { kind: "overview" }), "more", "Home's overview opens from More");
  assert.equal(at("prj_a", { kind: "overview" }), "home", "a project's overview is a row of its own list");
  assert.equal(at("prj_a", { kind: "agent-discussions" }), "home", "Agent discussions is a pushed step of the project's Home");
  assert.equal(at("prj_a", { kind: "settings" }), "home");
  assert.equal(at(null, { kind: "needs" }), "needs");
  assert.equal(at("prj_a", { kind: "needs", ask: "a" }), "needs");
  for (const kind of ["assistant", "runs", "files", "usage", "chat"]) assert.equal(at(null, { kind }), "more", kind);
  assert.equal(at(null, { kind: "terminal" }), "home", "where the hub does not offer the Terminal its address draws Home");
  terminalOfferedBy(() => true);
  assert.equal(at(null, { kind: "terminal" }), "more", "terminal");
  assert.equal(at(null, { kind: "assistant", tab: "lines", add: true }), "more", "the wizard keeps the Assistant's place");
});

test("S3: the dock stays under a pushed screen and steps aside for a focused flow (ruling 9)", async () => {
  const [{ dockShown, isRoot, homeOf }, { terminalOfferedBy }] = await loadMany(["shell/dock", "terminal/offered"]);
  const P = (project, screen) => ({ project, screen });
  for (const p of [P(null, { kind: "none" }), P("prj_a", { kind: "none" }), P(null, { kind: "needs" }), P("prj_a", { kind: "outcome", id: "o" }), P("prj_a", { kind: "wiki", slug: "x" }), P(null, { kind: "chat", channel: "c", contact: "k" }), P(null, { kind: "runs" }), P("prj_a", { kind: "agent-discussions" })])
    assert.equal(dockShown(p), true, JSON.stringify(p));
  for (const p of [P("prj_a", { kind: "thread", id: "t" }), P(null, { kind: "new" }), P(null, { kind: "needs", ask: "a" }), P(null, { kind: "needs", notice: "n" })])
    assert.equal(dockShown(p), false, JSON.stringify(p));
  // The channel setup wizard reads its address now (U4-A W8): the dock steps aside for every step of it.
  assert.equal(dockShown(P(null, { kind: "assistant", tab: "lines", add: true })), false, "hidden while a channel is added");
  // The Terminal's touch keys own the foot; it is one workspace whatever session it shows (its sessions are tabs).
  assert.equal(dockShown(P(null, { kind: "terminal" })), true, "Home, drawn at its address where the hub does not offer it, keeps the dock");
  terminalOfferedBy(() => true);
  assert.equal(dockShown(P(null, { kind: "terminal" })), false, "the Terminal's keys own the foot");
  assert.equal(isRoot(P(null, { kind: "terminal" })), true, "the Terminal is a root");
  assert.equal(isRoot(P(null, { kind: "terminal", node: "nod_a", session: "s1" })), true, "a session is a tab, never a pushed screen");
  assert.equal(isRoot(P(null, { kind: "none" })), true);
  assert.equal(isRoot(P(null, { kind: "needs" })), true);
  assert.equal(isRoot(P(null, { kind: "needs", ask: "a" })), false);
  assert.equal(isRoot(P(null, { kind: "needs", notice: "n" })), false, "a notice is pushed from the Inbox, as an ask is");
  assert.equal(isRoot(P("prj_a", { kind: "agent-discussions" })), false, "a pushed step: Back returns to the project");
  // What More opens is a root; the same screen of a project's is a row of its list, pushed from it (#62368).
  for (const kind of ["overview", "runs", "views"]) assert.deepEqual([isRoot(P(null, { kind })), isRoot(P("prj_a", { kind }))], [true, false], kind);
  assert.deepEqual(homeOf(P("prj_a", { kind: "outcome", id: "o" })), P("prj_a", { kind: "none" }), "Home from inside a project goes up to its list");
  assert.equal(dockShown(P("prj_a", { kind: "outcome", id: "other" })), true, "Other keeps the dock, as an outcome does");
  assert.equal(isRoot(P("prj_a", { kind: "outcome", id: "other" })), false, "Other is a pushed step of its project");
  assert.deepEqual(homeOf(P("prj_a", { kind: "outcome", id: "other" })), P("prj_a", { kind: "none" }), "Home from Other goes up to its project");
  assert.deepEqual(homeOf(P("prj_a", { kind: "none" })), P(null, { kind: "none" }), "and from the project's list to Home");
});

test("S3: the dock follows what is on screen: Back puts the root list up over a thread, and the list keeps the dock on Home", async () => {
  const { dockState } = await load("shell/dock");
  const P = (project, screen) => ({ project, screen });
  const thread = P("prj_a", { kind: "thread", id: "t" });
  assert.deepEqual(dockState(thread, false), { shown: false, tab: "home" }, "the thread itself: no dock");
  assert.deepEqual(dockState(thread, true), { shown: true, tab: "home" }, "Back from it: the list is up, with the dock, on Home");
  assert.deepEqual(dockState(P(null, { kind: "needs", ask: "a" }), true), { shown: true, tab: "home" }, "from an open ask too");
  assert.deepEqual(dockState(P(null, { kind: "needs" }), false), { shown: true, tab: "needs" });
  assert.deepEqual(dockState(P(null, { kind: "runs" }), true), { shown: true, tab: "home" }, "the list up over Routines marks Home");
  assert.match(source("shell/Dock.tsx"), /dockState\(place\(\), phone\(\) && \(drawer\(\) \|\| swipePeeking\(\)\)\)/, "decided from the drawer (up, or coming in under a swipe back) and the address together");
});

test("S3/S4: the Inbox's count is the Inbox's own: never an ask from a channel's thread, the same in the sidebar, the rail and the dock", async () => {
  const { inboxCounts, inboxCountAt, askFromChannel } = await load("shell/inbox");
  const threads = new Map([
    ["t1", { id: "t1", origin: { kind: "member" } }],
    ["t2", { id: "t2", origin: { kind: "channel", channel: "iMessage" } }],
    ["t3", { id: "t3", origin: { kind: "thread" } }],
  ]);
  const asks = [
    { id: "a1", thread: "t1", project: "prj_a" },
    { id: "a2", thread: "t2", project: "" },
    { id: "a3", thread: "t3", project: "" },
    { id: "a4", thread: "tx", project: "prj_a" },
  ];
  const counts = inboxCounts(asks, threads, (a) => a.project);
  assert.equal(counts.total, 3, "the channel's ask is not counted");
  assert.equal(inboxCountAt(counts, "prj_a"), 2);
  assert.equal(inboxCountAt(counts, null), 3, "Home counts every one");
  assert.equal(counts.by.get(""), 1);
  assert.equal(askFromChannel(threads.get("t2")), true);
  assert.equal(askFromChannel(undefined), false, "a thread not read yet is counted");
  const sb = source("shell/Sidebar.tsx");
  assert.match(sb, /inboxCounts\(m\.asks\(\), m\.askThreads\(\), m\.projectOf, integrations\.requests\(\)/);
  // An open integration access request is counted with the asks, under its place's project; an answered one is not.
  const withRequests = inboxCounts(asks, threads, (a) => a.project, [
    { id: "r1", place: { kind: "project", project: "prj_a" }, state: "open" },
    { id: "r2", place: { kind: "home" } },
    { id: "r3", place: { kind: "project", project: "prj_a" }, state: "answered", decision: "deny" },
  ]);
  assert.equal(withRequests.total, 5);
  assert.equal(inboxCountAt(withRequests, "prj_a"), 3);
  assert.equal(withRequests.by.get(""), 2);
  assert.match(sb, /const needs = \(\) => inboxCountAt\(inbox\(\), id\(\)\) > 0;/, "the rail");
  assert.match(sb, /return inboxCountAt\(inbox\(\), pid\);/, "the sidebar's row");
  // No count beside search in the header (#45478): Personal & Home's asks are the Inbox's to count.
  assert.doesNotMatch(sb, /inbox\(\)\.by\.get\(""\)/, "no head's count outside a project");
  assert.match(source("shell/Dock.tsx"), /inboxCountAt\(inbox\(\), place\(\)\.project\)/, "the dock");
  assert.doesNotMatch(sb + source("shell/Dock.tsx"), /m\.needs\(\)/, "no count of its own anywhere in the shell");
  assert.match(sb, /<SideRow name="Inbox" /, "the sidebar's row reads Inbox");
  assert.match(source("search/Search.tsx"), /\["common\.inbox", \{ kind: "needs" \}\]/, "and Search's Go to");
});

test("S3: wiring: the dock and More on the kit, the frame keeps the dock's room, the keyboard hides it", () => {
  const app = source("App.tsx");
  assert.match(app, /import \{ Dock, MoreSheet, dockOn \} from "\.\/shell\/Dock";/);
  assert.match(app, /<Dock \/>/);
  assert.match(app, /dock: dockOn\(\)/);
  const dock = source("shell/Dock.tsx");
  assert.match(dock, /aria-label="Main"/);
  assert.match(dock, /setSearching\(true\)/, "Search opens the palette");
  assert.match(dock, /<MoreSheet /);
  assert.match(source("shell/MoreSheet.tsx"), /<Sheet open=\{props\.open\} title=\{healthView\(\) \? "Health" : "More"\}/, "More is the kit's sheet (named Health while it shows Health)");
  const css = source("shell/dock.css");
  assert.match(css, /inset: auto max\(12px, var\(--u-safe-r, 0px\)\) max\(10px, var\(--u-safe-b, 0px\)\) max\(12px, var\(--u-safe-l, 0px\)\);/, "12px in from each side (or past a sideways phone's cutout), above the home indicator");
  assert.match(css, /height: 56px/);
  assert.match(css, /html:is\(\[data-u-kb\], \[data-u-kb-bar="native"\]\) \.u-dock \{\s*display: none;/, "away while the keyboard, or the native app's bar, is up");
  // The shell alone measures the keyboard: its one writer sets data-u-kb ("" for the web's keys, "native" for the native
  // app's, which the dock's rule above matches either way) and takes it off when the keys go down.
  const viewport = source("shell/viewport.ts");
  assert.match(viewport, /function keyboard\(up: boolean, native = false\): void \{\s*const want = up \? \(native \? "native" : ""\) : undefined;/, "up: \"\" or \"native\"; down: undefined");
  assert.match(viewport, /if \(want === undefined\) delete root\.dataset\.uKb;\s*else root\.dataset\.uKb = want;/, "down takes the mark off, up puts it on");
  assert.match(viewport, /\bkeyboard\(fullKb, nativeKbUp\);/, "the shell's measure drives it");
  const writers = [];
  const walk = (dir) => {
    for (const ent of readdirSync(dir, { withFileTypes: true })) {
      const path = join(dir, ent.name);
      if (ent.isDirectory()) walk(path);
      else if (/\.(ts|tsx|js|mjs)$/.test(ent.name) && /dataset\.uKb\s*=(?!=)|delete [\w.]*dataset\.uKb\b|(?:set|remove|toggle)Attribute\(\s*["']data-u-kb["']/.test(asEnglish(readFileSync(path, "utf8")))) writers.push(path.slice(SRC.length + 1));
    }
  };
  walk(SRC);
  assert.deepEqual(writers, ["shell/viewport.ts"], "nothing but the shell writes data-u-kb");
  const ux = source("design/sidebar-ux.css");
  assert.match(ux, /\.bd \.app\.r27\.phn\.dock,\.bd \.app\.r27\.phn\.dock:not\(\.side\)\{padding-bottom:var\(--u-dock\)\}/, "the frame owns the dock's room: nothing sits under the dock");
  // It must win over app.css's reset of the phone's padding on a screen that is not the root list.
  const reset = source("design/app.css").match(/^(\.bd \.app\.r27\.phn:not\(\.side\))\{padding:0\}$/m);
  assert.ok(reset, "app.css still resets the phone's padding off the root list");
  // Both selectors are classes alone (a :not() counts as its argument), so their weight is their count of classes.
  const spec = (sel) => (sel.replace(/:not\(([^)]*)\)/g, " $1 ").match(/\.[\w-]+/g) ?? []).length;
  const room = ".bd .app.r27.phn.dock:not(.side)";
  assert.ok(spec(room) > spec(reset[1]), `${room} (${spec(room)}) outweighs ${reset[1]} (${spec(reset[1])})`);
  assert.ok(source("main.tsx").indexOf("./design/sidebar-ux.css") > source("main.tsx").indexOf("./design/app.css"), "and loads after it");
  assert.doesNotMatch(ux, /^\.bd \.app\.r27\.phn\{padding-bottom/m, "no rule that app.css's reset outweighs");
  // With no dock (.dock off) nothing in the frame keeps room: the dock rule needs .dock.
  assert.ok(!/\.phn(?!\.dock)[^{,]*\{[^}]*padding-bottom:var\(--u-dock\)/.test(ux), "room kept only while the dock is up");
  // The phone's new-draft row: Discard in the row's end zone; and a one-digit rank on the 16px edge.
  assert.ok(ux.includes(".bd .app.r27.phn>.col li.ndr>.row{padding-inline-end:52px}"), "the end zone by the words' direction (#28179)");
  assert.ok(ux.includes(".bd .app.r27.phn>.col li.ndr>.ndx{inset-inline-end:8px}"));
  assert.ok(ux.includes(".bd .app.r27.phn>.col ol.ord li.og>.ogh{inset-inline:auto 12px;padding:0 4px;justify-content:flex-end}"));
  assert.match(ux, /\.bd \.app\.r27\.phn \.u-page\{--u-dock:0px\}/, "a kit page inside the frame keeps no second share");
  assert.doesNotMatch(source("agents/agents.css"), /--u-dock/, "nor does a screen of its own");
  assert.match(source("shell/Dock.tsx"), /document\.documentElement\.dataset\.uDock = "off"/, "a screen with no dock keeps no room for one");
});

// ------------------------------------------------------------------ S1, S2: the sidebar and the Compact frame

test("S1: one start edge on the desktop as on the phone (Option A, #37062): headings, rows' words, fold marks on E = 16; a fold's rows on its name", () => {
  const css = source("design/sidebar-ux.css");
  const w1 = css.slice(css.indexOf("Unified UX, Wave 1"));
  assert.ok(w1.length > 0, "the wave's block");
  assert.match(w1, /\.bd \.app\.r27:not\(\.phn\)>\.col\{--side-in:16px;--side-e:var\(--side-in\);--side-tray:calc\(var\(--side-in\) - 8px\);--fold-in:16px\}/, "headings and the project's name on the rows' words (E = 16), as the phone's");
  assert.match(w1, /\.bd \.app\.r27>\.col\{--row-r:16px;--row-zone:36px;--wake-zone:calc\(4\.9 \* var\(--u-fs-13,13px\) \+ 14px\);--fold-gap:4px\}/, "a corner of half a one-line row, the end zones and a fold's gap, named once");
  assert.match(w1, /\.bd \.app\.r27\.phn>\.col\{--row-r:22px;--side-in:8px;--side-e:16px;--fold-in:8px\}\n@media \(pointer:coarse\)\{\.bd \.app\.r27>\.col\{--row-r:22px\}\}/, "the phone's and a finger's 44px row: 22");
  assert.ok(w1.includes(".bd .app.r27:not(.phn)>.col li>.row{padding-inline:var(--side-in)}"), "every row's words start, and what it ends with ends, 16px in");
  assert.match(w1, /\.col>\.pj,\s*\.bd \.app\.r27:not\(\.phn\)>\.col>section:not\(\.tfl\)>:is\(h3\.cl,\.cl-h\)\{padding-inline-start:var\(--side-in\)\}/, "a fold's head keeps no inset of its own");
  assert.match(w1, /\.tfl>\.cl>\.fh\{display:flex;align-items:center;gap:6px;box-sizing:border-box;width:100%;padding-inline:var\(--side-in\);/, "a fold's head the column's width, its mark on E");
  assert.match(w1, /\.tfl-body\{margin-block:2px 4px;margin-inline-start:calc\(var\(--side-in\) \+ 7px\);padding-inline-start:var\(--fold-gap\);border-inline-start:1px solid var\(--line\)\}/, "an open fold's rail at E + 7");
  assert.match(w1, /\.tfl-body li>\.row\{box-sizing:border-box;width:100%;margin-inline:0;padding-inline-start:var\(--fold-in\)\}/, "its rows' words as far inside their box as any row's (23 + 1 + 4 + 16 = 44)");
  assert.match(w1, /\.fh>\.fh-lbl\{flex:1;min-width:0;margin-inline-start:calc\(var\(--fold-gap\) \+ var\(--fold-in\) - 12px\);/, "and the head's name on them (16 + 14 + 6 + 8 = 44)");
  assert.doesNotMatch(w1, /\.fh>\.(chv|rc)\{order:/, "the head in its DOM order: mark, name, count, chevron");
  assert.match(w1, /li\.og>\.row\{padding-inline:var\(--side-in\) var\(--rank\)\}/, "an Outcome's title at 16, not 44, by the words' direction");
  assert.match(w1, /li\.og>\.ogh\{inset-inline:auto var\(--ogh-end\)/, "rank and grip 12px in from the column's end");
  assert.match(w1, /ol\.ord\{--ogh-end:calc\(var\(--side-in\) - 4px\);/, "--ogh-end is 12px, the rank's own 4 inside it");
  assert.match(w1, /ol\.ord\{[^}]*;--rank:calc\(var\(--ogh-end\) \+ var\(--ogh-w\) \+ var\(--cpr-gap\)\)\}/, "a title's room worked out from the rank's box, its end and the copy's gap");
  // 12 + 40 + 4 = 56, 12 + 46 + 4 = 62, 12 + 54 + 4 = 70.
  for (const [digits, px] of [["", 40], ['[data-digits="2"]', 46], ['[data-digits="3"]', 54]])
    assert.match(w1, new RegExp(`ol\\.ord${digits.replace(/[[\]"]/g, "\\$&")}\\{(?:--ogh-end:calc\\(var\\(--side-in\\) - 4px\\);)?--ogh-w:${px}px[;}]`), `a rank of ${digits || "one"} digit(s) is ${px}px wide`);
  assert.match(w1, /li\.og\.cpw>\.cpr\{inset-inline-end:var\(--rank\)\}/, "Copy ID 4px before the rank");
  assert.doesNotMatch(w1, /\.og-n\{order:-1\}/, "the rank stays after the grip, on the end edge");
  // The phone: one start edge at 16 (the list's name, headings, rows' words), the rows' boxes 8px in.
  assert.match(w1, /\.bd \.app\.r27\.phn>\.col\{margin-inline:-12px;padding-inline:0\}/);
  assert.match(w1, /\.bd \.app\.r27\.phn>\.col>\.pj\{padding-inline:16px 4px\}/);
  assert.match(w1, /\.bd \.app\.r27\.phn>\.col \.row\{box-sizing:border-box;width:calc\(100% - 16px\);margin-inline:8px;padding-inline:8px\}/);
  assert.match(w1, /\.bd \.app\.r27\.phn>\.col>\.pj>\.pjn\{font:var\(--u-t-title\)\}/, "the root's name in the title's voice (R4)");
  // The head's lockup on that edge too (owner report, 21 Dec 2026): the head keeps no inline padding, the link none and
  // 4px pulled out, so the buddy (after the drawing's ~4px empty lead) starts at 16. On a desktop and an iPad the link
  // keeps 4px at its start, so its buddy starts on the rail icons' 16; the head's own 8px (the header-fit sweep's room)
  // stays.
  assert.match(w1, /\.bd \.app\.r27\.phn>\.sh\{margin-inline:4px\}/);
  assert.match(w1, /\.bd \.app\.r27\.phn>\.sh\{padding-inline:0\}/, "the phone's head keeps no inline padding: board9c's physical 8 zeroed in either direction");
  assert.match(w1, /\.bd \.app\.r27\.phn>\.sh>\.wmk\{margin-inline:-4px auto;padding-inline:0 8px\}/, "the phone's lockup pulled onto 16, logical sides for a right-to-left frame");
  assert.match(w1, /@media \(pointer:coarse\)\{\.bd \.app\.r27\.phn>\.sh>\.wmk\{box-sizing:border-box;display:inline-flex;align-items:center;min-height:var\(--u-tap\)\}\}/, "a full tap under a finger");
  assert.ok(css.includes(".bd .app.r27:not(.phn)>.sh{box-sizing:border-box;height:calc(var(--u-bar) + 1px);padding-block:0;padding-inline:8px var(--side-end);align-items:center}"), "the wide head's own 8px start padding unchanged (logical, a106867)");
  assert.ok(css.includes(".bd .app.r27:not(.phn)>.sh>.wmk{padding-inline:4px 8px}"), "the wide lockup's buddy on the rail icons' 16");
  // The drawer's offline row is pulled out to the screen's edges by the head's own padding, now 0 (sync.css).
  assert.match(source("shell/sync.css"), /\.sh>\.sy-off\{--sh-frame-x:12px;--sh-mar-x:4px;--sh-pad-s:0px;/, "the drawer's offline row reads the head's 0 inline padding");
  assert.doesNotMatch(w1 + source("shell/dock.ts"), /--u-t-page|large title/, "no large title");
});

test("S1 (R2): one end edge: Draft, counts and marks beside a time end 60px before the column's end, times, counts, ranks and lone marks 24px (60 and 16 at 390)", () => {
  const css = source("design/sidebar-ux.css");
  const w1 = css.slice(css.indexOf("Unified UX, Wave 1"));
  const D = ".bd .app.r27:not(.phn)>.col ";
  // Desktop: the column's 8px end inset, then the row's 52px end zone: the last track ends 60px in.
  assert.match(css, /\.bd \.app\.r27:not\(\.phn\)\{--side-end:max\(0px,8px - var\(--sb-gap,0px\)\)/);
  assert.ok(w1.includes(`${D}li.trw:not(:has(>.wk))>.row{padding-inline-end:calc(var(--side-in) + var(--row-zone))}`), "every row keeps the 52px end zone, with a time or without, at its end by the words' direction (#28179)");
  assert.ok(w1.includes(`${D}li.trw>.row{grid-template-columns:minmax(0,1fr) repeat(4,max-content)}`));
  for (const [part, col] of [[".dft", 2], [":is(.rc,.np)", 3], [".mk", 4]]) assert.ok(w1.includes(`${D}li.trw>.row>${part}{grid-column:${col}}`), `${part} in track ${col}`);
  // A time stands 16px in from the row's end (the app's rule) = 24px; a lone mark's 16px box is pulled into the end zone to the same edge.
  // Both by the words' direction, so right to left (a `dir` attribute or a CSS `direction`) the mark never lands on the title (#28179).
  assert.match(css, /\.bd \.app \.col li\.trw>\.tr-at\{position:absolute;top:0;inset-inline-end:var\(--side-in\);/);
  assert.ok(w1.includes(`${D}li.trw:not(:has(>.tr-at,>.wk))>.row>.mk{grid-column:5;margin-inline-end:calc(0px - var(--row-zone))}`), "a lone mark ends where the times do (60 - 36 = 24)");
  // A nav row's count, the Inbox's (.np) too, ends on the row's own end padding: no margin of its own.
  assert.ok(w1.includes(`${D}li>.row{padding-inline:var(--side-in)}`));
  assert.doesNotMatch(w1, /not\(\.phn\)>\.col>ul>li>\.row>:is\(\.rc,\.np\)/);
  // Show N more's "2 unread" / "24 left" / "Showing all M" (Option A, #37062): the row's own 16px at its end (8 + 16 = 24), by that same rule.
  assert.doesNotMatch(w1, /\.row\.sb-more\{padding-inline/, "Show N more's token on the same end edge");
  assert.ok(w1.includes(`${D}ol.ord li.og>.ogh{inset-inline:auto var(--ogh-end);padding-block:0;padding-inline:2px 4px}`), "an Outcome's rank (8 + 12 + 4 = 24)");
  assert.ok(w1.includes(`${D}ol.ord{--ogh-end:calc(var(--side-in) - 4px);`), "the rank's box 12px from the row's end");
  // Phone: rows 8px in, a 52px end zone (8 + 52 = 60 for the last track), and every end figure 16px from the screen's end.
  const P = ".bd .app.r27.phn>.col ";
  assert.ok(w1.includes(`${P}li.trw:not(:has(>.wk))>.row{padding-inline-end:calc(16px + var(--row-zone))}`), "16 + 36 = 52");
  assert.ok(w1.includes(`${P}li.trw:has(>.wk)>.row{padding-inline-end:calc(var(--side-in) + var(--wake-zone))}`), "8 + 78 = 86");
  assert.ok(w1.includes(`${P}li.trw>:is(.tr-at,.wk){inset-inline-end:16px}`));
  // A snoozed row's Draft, on a phone and off it: under the wake time, ending where it does, no track of its own.
  assert.ok(w1.includes(".bd .app.r27>.col li.trw.trw:has(>.wk)>.row>.dft{grid-column:5;justify-self:end;margin-block-start:var(--u-ls-20,20px);margin-inline:0 calc(0px - var(--wake-zone))}"));
  assert.ok(w1.includes(`${P}li.trw>.row{grid-template-columns:minmax(0,1fr) repeat(4,max-content)}`));
  for (const [part, col] of [[".dft", 2], [":is(.rc,.np)", 3], [".mk", 4]]) assert.ok(w1.includes(`${P}li.trw>.row>${part}{grid-column:${col}}`), `phone: ${part} in track ${col}`);
  assert.ok(w1.includes(`${P}li.trw:not(:has(>:is(.tr-at,.wk)))>.row>.mk{grid-column:5;margin-inline-end:calc(-8px - var(--row-zone))}`), "60 - (8 + 36) = 16");
  assert.ok(w1.includes(`${P}ol.ord li.og>.ogh{inset-inline:auto 12px;padding:0 4px;justify-content:flex-end}`), "12 + 4 = 16, a one-digit rank too");
});

test("Pinned rows carry no pin icon: the pinned stand first under a rule, and screen readers still hear it", () => {
  const css = source("design/sidebar-ux.css");
  const sidebar = source("shell/Sidebar.tsx");
  const app = source("App.tsx");
  for (const [name, text] of [["sidebar-ux.css", css], ["Sidebar.tsx", sidebar], ["App.tsx", app]]) assert.doesNotMatch(text, /pin-mk/, `no pin icon in ${name}`);
  assert.doesNotMatch(sidebar, /i="i-pin"/, "no pin glyph in the sidebar's rows (Pin and Unpin keep their own action icon)");
  assert.doesNotMatch(app, /i="i-pin"/, "no pin glyph in Home's rows");
  assert.ok(sidebar.includes('<span class="sr">, pinned</span>'), "the sidebar's row still says pinned to a screen reader");
  assert.ok(app.includes('<span class="sr">, pinned</span>'), "Home's row still says pinned to a screen reader");
  assert.ok(sidebar.includes('<span class="pin-rule" aria-hidden="true" />'), "the rule under the last pinned row stays");
  assert.match(css, /\.bd \.app \.col li\.trw>\.pin-rule\{position:absolute;/, "the rule is still drawn");
  assert.doesNotMatch(css, /\.ib\.pin\.on\{/, "Pin and Unpin are in the row's `···` menu, not a pin on the row");
  assert.match(source("shell/settle.tsx"), /\{props\.pinned \? "Unpin" : "Pin"\}/, "Pin and Unpin stay in the row's actions");
});

test("S1: an Outcome's Copy ID stands 4px beside its rank on a desktop, on hover or keyboard focus only; an iPad's and a phone's rows have none and keep only the rank's room", () => {
  const css = source("design/sidebar-ux.css");
  const w1 = css.slice(css.indexOf("Unified UX, Wave 1"));
  const D = ".bd .app.r27:not(.phn)>.col ";
  const P = ".bd .app.r27.phn>.col ";
  /** The rules inside the first `@media (any-hover:none),(pointer:coarse)` block after `from`. */
  const coarseAfter = (from) => {
    const at = w1.indexOf("@media (any-hover:none),(pointer:coarse){", w1.indexOf(from));
    assert.ok(at > 0, `a finger's block after ${from}`);
    let depth = 0;
    for (let i = w1.indexOf("{", at); i < w1.length; i++) {
      if (w1[i] === "{") depth++;
      else if (w1[i] === "}" && --depth === 0) return w1.slice(at, i + 1);
    }
    assert.fail("the block closes");
  };
  // Desktop: 4px before the rank's box on every row (a control of its own, not part of the rank), 24 by 28 on the first line,
  // never the middle of a tall row; "Later" keeps a one-digit rank's 40px; a settled outcome's copy on its first line
  // too. Every offset is the list's own custom properties, never a pixel figure worked out by hand.
  assert.ok(w1.includes(`${D}ol.ord{--ogh-end:calc(var(--side-in) - 4px);--ogh-w:40px;--og-tag-w:40px;--ogh-touch-w:44px;--cpr-gap:4px;--rank:calc(var(--ogh-end) + var(--ogh-w) + var(--cpr-gap))}`), "the room the list's end keeps, named once, the title's worked out from it");
  assert.ok(w1.includes(`${D}ol.ord li.og>.ogh{inset-inline:auto var(--ogh-end);padding-block:0;padding-inline:2px 4px}`), "the rank's box tight at its start");
  assert.ok(w1.includes(`${D}ol.ord li.og.cpw>.cpr{inset-inline-end:var(--rank)}`), "Copy ID 4px before the rank, on the title's room's edge");
  assert.ok(w1.includes(`${D}ol.ord li.og-later>.og-tag{box-sizing:border-box;inset-inline-end:var(--ogh-end);min-width:var(--og-tag-w)}`), "Later as wide as a one-digit rank, on the rank's end");
  assert.ok(w1.includes(`${D}ol.ord li.og.og-later.cpw>.cpr{inset-inline-end:calc(var(--ogh-end) + var(--og-tag-w) + var(--cpr-gap))}`), "Copy ID 4px before Later");
  assert.ok(w1.includes(`${D}:is(ol.ord li.og,.tfl li).cpw>.cpr{top:calc(2px + var(--row-grow,0px)/2);inset-inline:auto var(--side-tray);width:24px;height:28px;transform:none;background:var(--control-g)}`), "24 by 28 at top 2: the rank's middle (4 + 24 / 2 = 16), a settled row's first line (6 + 20 / 2 = 16)");
  // A focused rank shows by its colour: every ring is taken off app-wide (owner, 2026-12-15), the rank's too.
  assert.ok(source("design/no-focus-outline.css").includes(":focus-visible::after{outline:none !important}"), "no ring on a focused rank");
  assert.ok(source("shell/sidebar-reorder.css").includes(".ord li.og:hover>.ogh,.ord .ogh:focus-visible{color:var(--text)}"), "a focused rank brightens");
  const sideRules = w1.slice(w1.indexOf(`${D}ol.ord{--ogh-end:`), w1.indexOf("The owner's R2 (UNIFIED_SPEC 7.1)"));
  assert.doesNotMatch(sideRules.replace(/\/\*[^]*?\*\//g, "").replace(/--ogh-w:\d+px/g, ""), /\.cpr\{inset-inline-end:\d+px\}|\b5[04]px\b|--rank:\d|var\(--rank\) - /, "no copy offset or title room worked out by hand (a rank's box width is named, not an offset)");
  assert.doesNotMatch(source("shell/Sidebar.tsx"), /data-rank-digits/, "no row says a rank width nothing reads");
  const tab = coarseAfter(`${D}ol.ord li.og.og-later.cpw>.cpr{inset-inline-end:calc(var(--ogh-end) + var(--og-tag-w) + var(--cpr-gap))}`);
  assert.ok(tab.includes(`${D}ol.ord li.og>.ogh{top:0;height:calc(44px + var(--row-grow,0px));min-width:var(--ogh-touch-w);justify-content:flex-end}`), "an iPad's rank is the finger's 44px from the first line's top");
  assert.doesNotMatch(css, /\.ord \.ogh\{top:0;height:44px/, "one rule owns it: none left in the pointer:coarse block above");
  assert.doesNotMatch(tab, /\.cpr|\+ 44px/, "an iPad places no row copy and keeps no room for one");
  assert.ok(tab.includes(`${D}:is(ol.ord li.og,.tfl li.cpw)>.row{padding-block:calc(12px + var(--row-lead,0px))}`), "12 + 20 + 12 = 44: a wrapped row's first line on the 22px middle");
  // An iPad's trackpad (a Magic Keyboard: `pointer:coarse`, `any-hover:hover`): the hovering copy on that 22px middle,
  // 4px before a rank the finger's 44 widens (12 + 44 + 4 = 60).
  assert.ok(w1.includes(`@media (any-hover:hover) and (pointer:coarse){\n  ${D}:is(ol.ord li.og,.tfl li).cpw>.cpr{top:calc(8px + var(--row-grow,0px)/2)}\n  ${D}ol.ord li.og.cpw>.cpr{inset-inline-end:max(var(--rank),calc(var(--ogh-end) + var(--ogh-touch-w) + var(--cpr-gap)))}\n}`), "a trackpad's copy on the 44px row's first line");
  // The phone: a wrapped title's row grows (not the phone's 44px row) and keeps board9c's 44px and 12px above and below.
  assert.ok(w1.includes(`${P}ol.ord li.og>.row,${P}.tfl li.cpw>.row{height:auto}`), "a wrapped row grows");
  assert.match(source("design/app.css"), /^\.bd \.app\.r27\.phn \.col \.row\{height:44px\}$/m, "the phone's 44px row it grows past");
  assert.ok(source("design/board9c.css").includes(".phn :is(.col,.srl) li>.row:has(>.one){min-height:44px;padding-block:calc(12px + var(--row-lead,0px))}"), "a row's 44px and 12px above and below");
  // The phone (a finger or a mouse): no row has a copy of its own (the header and More copy), so the sidebar places
  // none and keeps no room for one: an open row keeps its rank's room only, a settled row the rows' 8px.
  const copy = source("design/copy-id.css");
  assert.ok(copy.includes(".bd .app.phn .cpw>.cpr{display:none}"), "copy-id.css hides every row's copy on a phone");
  // An iPad (a finger): the sidebar's outcome rows have none either, and copy-id.css keeps no 44px room on them.
  assert.ok(copy.includes("@media (any-hover:none){.bd .app>.col .cpw>.cpr{display:none}}"), "no sidebar row copy by touch alone");
  assert.ok(copy.includes("  .bd .app:not(.phn) .cpw>.ar,"), "no copy's room on a sidebar row (`.row`) by touch");
  // A mouse: hidden at rest, shown on hover, its tick or keyboard focus, never a mouse's focus (`:focus-within`).
  assert.ok(copy.includes(".bd .app:not(.phn)>.col .cpw>.cpr{opacity:0;pointer-events:none}"), "hidden at rest");
  assert.ok(copy.includes(".bd .app:not(.phn)>.col .cpw:has(:focus-visible)>.cpr,.bd .app:not(.phn)>.col .cpw>.cpr[data-copied]{opacity:1;pointer-events:auto}"), "keyboard focus or its tick");
  assert.ok(copy.includes("@media (any-hover:hover){.bd .app:not(.phn)>.col .cpw:hover>.cpr{opacity:1;pointer-events:auto}}"), "hover, with a mouse or an iPad's trackpad");
  assert.ok(w1.includes(`${P}ol.ord li.og>.row{padding-inline-end:var(--rank,52px)}`), "an open row keeps its rank's room");
  assert.doesNotMatch(w1, /\.app\.r27\.phn>[^{}]*\.cpr\{/, "no rule places a row's copy on a phone");
  assert.doesNotMatch(w1, /\.app\.r27\.phn>[^{}]*\{padding-right:calc\(var\(--rank\) \+ 40px\)\}/, "no room kept for a copy beside the rank");
  assert.doesNotMatch(w1, /\.phn>\.col \.tfl li\.cpw>\.row\{padding-right:40px\}/, "nor at a settled row's end");
  // copy-id.css reserves a copy's room off a phone only: every padding-right rule for a row's copy is `.app:not(.phn)`.
  for (const rule of copy.replace(/\/\*[^]*?\*\//g, "").match(/[^{}]+\{padding-right:4[04]px\}/g) ?? []) {
    for (const sel of splitList(rule.slice(0, rule.indexOf("{")))) assert.match(sel, /^\.bd \.app:not\(\.phn\) /, `off a phone only: ${sel}`);
  }
  assert.ok(copy.includes("  .bd .app:not(.phn) .cpw>.cpr{right:0;width:44px;height:44px;background:none;opacity:1;pointer-events:auto}"), "a finger's 44px copy, off a phone");
  assert.doesNotMatch(copy, /\.bd \.phn \.s10h \.qe:not\(\.rn\)\.cpw>\.cpr/, "no phone queue copy left to place");
  assert.doesNotMatch(copy, /(?<!\.app):not\(\.phn\)/, "never a bare :not(.phn): .phn is on .app");
  assert.doesNotMatch(w1, /li\.cpw:not\(\.og\)/, "settled rows are named by their fold");
  // Each outweighs the rule it overrides: the phone's `.col .row`, copy-id.css's and board9c.css's rules for every list.
  /** A selector's weight, [classes, types] (none of these has an id): :not(), :is() and :has() count their heaviest. */
  const weigh = (sel) => {
    let c = 0;
    let t = 0;
    sel = sel.replace(/:(?:not|is|has)\(([^()]*)\)/g, (_, args) => {
      const w = args.split(",").map(weigh).sort((a, b) => a[0] - b[0] || a[1] - b[1]).pop();
      c += w[0];
      t += w[1];
      return " ";
    });
    c += (sel.match(/[.:][\w-]+|\[[^\]]+\]/g) ?? []).length;
    t += (sel.match(/(?:^|[\s>+~])[a-z][\w-]*/gi) ?? []).length;
    return [c, t];
  };
  const heavier = (a, b) => a[0] > b[0] || (a[0] === b[0] && a[1] > b[1]);
  for (const [mine, theirs] of [
    [`${P}ol.ord li.og>.row`, ".bd .app.r27.phn .col .row"],
    [`${P}.tfl li.cpw>.row`, ".bd .app.r27.phn .col .row"],
    [".bd .app.phn .cpw>.cpr", ".bd .cpw:focus-within>.cpr"],
    [".bd .app.phn .cpw>.cpr", ".bd .cpw>.cpr"],
    [".bd .app:not(.phn)>.col .cpw>.cpr", ".bd .cpw:focus-within>.cpr"],
    [".bd .app:not(.phn)>.col .cpw>.cpr", ".bd .cpw:hover>.cpr"],
    [".bd .app:not(.phn)>.col .cpw:hover>.cpr", ".bd .app:not(.phn)>.col .cpw>.cpr"],
    [".bd .app:not(.phn)>.col .cpw:has(:focus-visible)>.cpr", ".bd .app:not(.phn)>.col .cpw>.cpr"],
    [`${D}:is(ol.ord li.og,.tfl li).cpw>.cpr`, ".bd .app:not(.phn) .cpw>.cpr"],
    [".bd .app:not(.phn)>.col .cpw>.cpr", ".bd .app:not(.phn) .cpw>.cpr"],
    [`${D}ol.ord li.og.og-later.cpw>.cpr`, `${D}ol.ord li.og.cpw>.cpr`],
    [`${D}:is(ol.ord li.og,.tfl li.cpw)>.row`, ":is(.col,.srl) li>.row:has(>.one)"],
  ])
    assert.ok(heavier(weigh(mine), weigh(theirs)), `${mine} (${weigh(mine)}) outweighs ${theirs} (${weigh(theirs)})`);
  // The ranks' room stays as it was: one, two or three digits.
  for (const [digits, px] of [["", 56], ['[data-digits="2"]', 62], ['[data-digits="3"]', 70]]) assert.ok(w1.includes(`${P}ol.ord${digits}{--rank:${px}px}`));
});

test("S1: an Outcome opens its tasks, moves by drag and the keys, and a running discussion keeps its mark where the time would be", () => {
  const sb = source("shell/Sidebar.tsx");
  assert.match(sb, /onClick=\{\(\) => go\(\{ project: props\.project, screen: \{ kind: "outcome", id: str\(o\(\)\.id\) \} \}\)\}/);
  assert.match(sb, /aria-keyshortcuts="ArrowUp ArrowDown"/, "Up and Down keep moving an Outcome");
  assert.match(sb, /send(?:Said)?\("outcome\.reorder"/, "and a drag");
  assert.doesNotMatch(sb, /tr-run|runWord/, "the owner's R2 took the word \"Running\" out: the mark stands where the time would");
  assert.match(sb, /<Show when=\{!props\.wake && props\.mark !== "running" && props\.mark !== "updating" && lastTurnAt\(props\.row\)\}>/, "a running row shows no time, nor one whose sandbox is being updated");
  assert.match(sb, /<Show when=\{props\.mark === "running"\}>\s*<span class="mk" title="Running">/, "and its running mark");
  // Order stays as shipped: name, nav rows, Outcomes, Discussions, Working, Settled.
  const col = sb.slice(sb.indexOf("export function Column("));
  assert.ok(col.indexOf("<Outcomes ") < col.indexOf("<Threads "), "Outcomes above Discussions");
});

test("S2: the Compact frame: no card, the pane to the window's edge with a rule, the head as tall as the bar", () => {
  const css = source("design/sidebar-ux.css");
  // Its top is the status bar's room (0 but on an iPad's app or Home Screen web app): S2b. Its sides are a phone's notch
  // on its side (0 on a desktop and an iPad): #24805 N5.
  assert.match(css, /\.bd \.app\.r27:not\(\.phn\)\{--side-end:max\(0px,8px - var\(--sb-gap,0px\)\);box-sizing:border-box;padding-top:var\(--u-safe-t\);padding-inline-end:var\(--u-safe-end\);padding-bottom:0\}/);
  assert.match(css, /\.bd \.app\.r27:not\(\.phn,\.sb-off\)\{padding-inline-start:var\(--u-safe-start\)\}/);
  assert.match(css, /\.bd \.app\.r27:not\(\.phn,\.sb-off\)>:is\(\.main,\.th\)\{border-inline-start:1px solid var\(--u-rule\)\}/);
  assert.match(css, /\.bd \.app\.r27:not\(\.phn\)>\.sh\{box-sizing:border-box;height:calc\(var\(--u-bar\) \+ 1px\)/);
  assert.match(css, /\.bd \.app\.r27:not\(\.phn\)>:is\(\.col,\.sft\)\{padding-inline-end:var\(--side-end\)\}/, "the sidebar's 8px end inset");
  // #38434: the column's start inset mirrors its end's, so the rail's tile and the column's headings and rows are 8px
  // further apart with no gap (a desktop, an iPad on its side) and no further at 768 to 1199 (the tablet's 20px gap).
  assert.match(css, /\.bd \.app\.r27:not\(\.phn\)\{--side-start:max\(0px,8px - var\(--sb-gap,0px\)\)\}/, "the sidebar's 8px start inset, 0 with the tablet's gap");
  assert.match(css, /\.bd \.app\.r27:not\(\.phn\)>\.col\{padding-inline-start:var\(--side-start\)\}/, "the column keeps the start inset off the rail, by the words' direction as its end inset and the strip are");
  // The phone's drawer column keeps its own insets: S1 above pins `.phn>.col{margin-inline:-12px;padding-inline:0}`.
  assert.doesNotMatch(css.replace(/\/\*[\s\S]*?\*\//g, ""), />(?:\.(?:sh|sft)|:is\([^)]*\b(?:sh|sft)\b[^)]*\))\{[^}]*--side-start/, "the start inset is the column's alone, not the head's or the foot's");
  assert.doesNotMatch(css, /\.updr|>\.upd\b/, "the update notice is a toast now (#12952), not a row in the sidebar's foot");
  assert.match(css, /\.bd \.app\.r27>\.main\{container-name:pane mn main\}/, "a screen asks the pane, not the window, and keeps the screens' own names");
  assert.match(source("shell/viewport.ts"), /export function watchPane\(app: HTMLElement\)/);
  assert.match(source("App.tsx"), /watchPane\(frame\)/);
});

// ------------------------------------------------------------------ S5: Agent discussions

const HIVE = "rol_hive";
const T = (id, origin, more = {}) => ({ id, role: HIVE, origin, ...more });
const FROM = { kind: "thread", thread: "thr_0" };
const HUB = { kind: "hub", why: "Stale work" };
const CHECK = { kind: "hub", why: "Hive check-in", hidden: true, scope: { kind: "item" } };

test("S5: every thread an agent or Pill opened, joined or not; never a helper, a member's own or another role's", async () => {
  const a = await load("agents/agents");
  assert.equal(a.isAgentOpened(T("t1", FROM), HIVE), true);
  assert.equal(a.isAgentOpened(T("t2", HUB), HIVE), true);
  assert.equal(a.isAgentOpened(T("t3", CHECK), HIVE), true, "a check-in");
  assert.equal(a.isAgentOpened(T("t4", FROM, { pinned: true, turn_by: { kind: "member" } }), HIVE), true, "joined: in both places");
  assert.equal(a.isAgentOpened(T("t5", FROM, { parent: { as: "helper" } }), HIVE), false, "a helper");
  assert.equal(a.isAgentOpened(T("t6", { kind: "member" }), HIVE), false, "a member's own");
  assert.equal(a.isAgentOpened({ ...T("t7", FROM), role: "rol_other" }, HIVE), false, "another role's");
  assert.equal(a.isAgentOpened(T("t8", FROM), null), false, "nothing before the Hive role is known");
  assert.equal(a.inDiscussions(T("t4", FROM, { pinned: true })), true);
  assert.equal(a.inDiscussions(T("t9", CHECK, { pinned: true })), false, "a hidden check-in is never in Discussions");
});

test("S5: rows from the picked list, each once, last active first; of two at one moment the later opened leads", async () => {
  const a = await load("agents/agents");
  const picked = {
    t1: { role: HIVE, "origin.kind": "thread", last_at: 100, created_rev: 1 },
    t2: { role: HIVE, "origin.kind": "hub", last_at: 300, created_rev: 2 },
    t3: { role: HIVE, "origin.kind": "thread", "last_turn.at": 300, created_rev: 5 },
    t4: { role: HIVE, "origin.kind": "thread", "parent.as": "helper", last_at: 999 },
    t5: { role: HIVE, "origin.kind": "member", last_at: 999 },
  };
  const rows = a.agentsRows(["t1", "t2", "t3", "t4", "t5", "t1"], picked, HIVE);
  assert.deepEqual(rows.map((r) => r.id), ["t3", "t2", "t1"]);
  assert.deepEqual(rows[0].last_turn, { at: 300 }, "dotted fields as the row's own");
});

test("S5: one state word, the first that fits, in 7.5's order; Waiting on you, Stuck and Failed take the fault colour (ruling 46)", async () => {
  const a = await load("agents/agents");
  const needs = new Set(["n"]);
  const w = (row) => a.stateWord({ id: "x", ...row }, needs);
  assert.equal(a.stateWord({ id: "n", state: "running" }, needs), "Waiting on you");
  assert.equal(w({ quiet: { stuck_at: 1 }, state: "running" }), "Stuck");
  assert.equal(w({ state: "queued", turn: "u" }), "Queued");
  assert.equal(w({ state: "running" }), "Running");
  assert.equal(w({ state: "warm", turn: "u" }), "Running", "a turn under way");
  assert.equal(w({ state: "archived", last_turn: { how: "failed" } }), "Settled", "settled before failed (B8)");
  assert.equal(w({ last_turn: { how: "failed" } }), "Failed");
  assert.equal(w({}), "Idle");
  assert.deepEqual(["Waiting on you", "Stuck", "Queued", "Running", "Settled", "Failed", "Idle"].filter(a.faultWord), ["Waiting on you", "Stuck", "Failed"]);
  assert.match(source("agents/agents.ts"), /import \{ runsNow \} from "\.\.\/shell\/grouping";/, "Running is the sidebar's own rule (runsNow)");
});

test("S5: filters, counts and their words", async () => {
  const a = await load("agents/agents");
  const rows = [T("a", FROM, { state: "running" }), T("b", HUB), T("c", CHECK, { state: "running" }), T("d", FROM)];
  const none = new Set();
  assert.deepEqual(a.AGENTS_FILTERS().map(([, w]) => w), ["All", "Running", "Check-ins"]);
  assert.equal(a.filterAgents(rows, "all", none).length, 4);
  assert.deepEqual(a.filterAgents(rows, "running", none).map((r) => r.id), ["a", "c"]);
  assert.deepEqual(a.filterAgents(rows, "checkins", none).map((r) => r.id), ["b", "c"], "what Pill opened");
  assert.equal(a.countWords(12, "all"), "12 discussions");
  assert.equal(a.countWords(1, "all"), "1 discussion");
  assert.equal(a.countWords(3, "running"), "3 running");
  assert.equal(a.countWords(0, "running"), "None running");
  assert.equal(a.countWords(5, "checkins"), "5 check-ins");
  assert.equal(a.countWords(0, "checkins"), "No check-ins");
});

test("S5: 60 rows, then Show 60 more, or the number left; and the empty, filtered and failed words", async () => {
  const a = await load("agents/agents");
  assert.equal(a.AGENTS_PAGE, 60);
  assert.equal(a.AGENTS_TABLE_AT, 640, "a table from 640px of the screen's width");
  assert.equal(a.moreWords(0), null);
  assert.equal(a.moreWords(36), "Show 36 more");
  assert.equal(a.moreWords(200), "Show 60 more");
  assert.deepEqual(a.emptyWords("all"), { title: "No Agent Activity yet", text: "Discussions that agents open in this project show up here, along with Pill's check-ins." });
  assert.deepEqual(a.emptyWords("running"), { title: "None running" });
  assert.deepEqual(a.emptyWords("checkins"), { title: "No check-ins yet", text: "In a check-in, Pill asks Hive to look at a task, an outcome or the project." });
  assert.equal(a.AGENTS_FAILED(), "Agent Activity did not load. Check the connection and try again.");
  assert.equal(a.AGENTS_LOAD_MS, 8000);
});

test("S5: Started by in words, never an id or origin.why", async () => {
  const a = await load("agents/agents");
  assert.equal(a.startedBy(T("x", FROM), { title: "Checkout redesign", role: "Review" }), "Review in Checkout redesign");
  assert.equal(a.startedBy(T("x", FROM), null), "Another discussion");
  assert.equal(a.startedBy(T("x", { kind: "hub", scope: { kind: "item" } }), null), "Pill, for a task");
  assert.equal(a.startedBy(T("x", { kind: "hub", scope: { kind: "outcome" } }), null), "Pill, for an outcome");
  assert.equal(a.startedBy(T("x", { kind: "hub", scope: { kind: "project" } }), null), "Pill, for the project");
  assert.equal(a.startedBy(T("x", { kind: "hub", why: "Stale work in thr_01M9AAAAAAAAAAAAAAAAAAAAAA" }), null), "Pill", "why never shows");
  assert.equal(a.titleOf({ title: "  " }), "Untitled discussion");
});

test("S5: wiring: the menu's first item after Overview, the address, Pin with its toast, the table and the two-line rows", () => {
  const sb = source("shell/Sidebar.tsx");
  const menu = sb.slice(sb.indexOf("<MenuContent", sb.indexOf("function ProjectHead(")));
  assert.match(menu, /^<MenuContent[^>]*>\s*\{\/\*[^*]*\*\/\}\s*<Show when=\{!phone\(\)\}>\s*<MenuItem class="mi" value="overview">\s*Overview\s*<\/MenuItem>\s*<\/Show>\s*\{\/\*[^*]*\*\/\}\s*<MenuItem class="mi" value="agent-discussions">\s*Agent Activity/, "after Overview alone in the project's menu, so first on a phone");
  assert.equal((sb.match(/value="agent-discussions"/g) ?? []).length, 1, "once");
  const tsx = source("agents/AgentDiscussions.tsx");
  assert.match(tsx, /send\("thread\.pin", \{ thread: props\.id, on: next \}\)/, "Pin sends thread.pin");
  assert.match(tsx, /toast\(a\.ok \? pinSaid\(next, wrote, hidden\)/, "and says where the thread went");
  assert.match(tsx, /aria-label=\{`Pin \$\{props\.title\}`\}/, "named Pin and the title");
  assert.match(tsx, /title=\{on\(\) \? "Unpin" : "Pin"\}/);
  assert.match(tsx, /<th scope="col" class="ags-c">\s*<span class="u-sr">Pin<\/span>/, "a fifth head, read and not drawn");
  assert.match(tsx, /openThread\(props\.id, props\.project\)/, "a row opens the thread");
  assert.doesNotMatch(tsx, /thread\.pin[\s\S]{0,40}openThread|openThread[\s\S]{0,80}thread\.pin/, "opening never lists it");
  assert.match(tsx, /<Page title="Agent Activity"/, "the kit's page: no Back on the desktop (ruling 32)");
  // Its own chunk, off the boot path (HC-1C): loaded when opened, or once the app is idle.
  assert.match(source("App.tsx"), /const AgentDiscussions = later\(\(\) => import\("\.\/agents\/AgentDiscussions"\), "AgentDiscussions"\);/);
  assert.equal(existsSync(resolve(SRC, "thread/AgentDiscussions.tsx")), false, "one version of the screen");
  const css = source("agents/agents.css");
  assert.match(css, /grid-template-columns: minmax\(0, 1fr\) clamp\(128px, 22cqi, 264px\) 108px 88px var\(--u-tap\);/, "the name, Started by 128 to 264px, State 108 (Waiting on you whole), 88 and Pin");
  assert.match(css, /column-gap: 16px;/);
  // Two-line rows: the kit's row, the state word at the end; Pin on a narrow desktop pane, none on the phone.
  assert.match(tsx, /<\/a>\s*<span class=\{faultWord\(word\(\)\) \? "ags-w fault" : "ags-w"\}>\{word\(\)\}<\/span>\s*<Show when=\{!phone\(\)\}>\s*<PinButton/);
  assert.match(css, /html\[data-u-at="phone"\] \.ags \.ags-r2 \{\s*grid-template-columns: minmax\(0, 1fr\) max-content;/, "the phone's row ends in its state word");
  // A lag in the copy's catching up never takes away rows already drawn.
  assert.match(tsx, /const failed = \(\) => late\(\) && !loaded\(\) && rows\(\)\.length === 0;/);
});

// ------------------------------------------------------------------ S6: the Discussions rule

test("S6: an agent's or Pill's thread stays out of Discussions until a person writes in it or pins it", async () => {
  const { listedThread, noteJoined, joinedHere, wroteIn, pinSaid, LISTED_BY } = await load("thread/messageable");
  const roles = { hive: new Set([HIVE]), workspace: new Set() };
  const row = (more = {}) => ({ "origin.kind": "thread", role: HIVE, project: "prj_a", ...more });
  assert.ok(LISTED_BY.includes("joined_at"), "the hub's field, read as soon as it lands (G15)");
  assert.equal(listedThread(row(), roles, "thr_a"), false, "opened by an agent: Agent discussions only");
  assert.equal(listedThread(row({ "origin.kind": "hub" }), roles, "thr_a"), false, "opened by Pill");
  assert.equal(listedThread(row({ pinned: true }), roles, "thr_a"), true, "pinned");
  assert.equal(listedThread(row({ joined_at: 1700 }), roles, "thr_a"), true, "a person wrote in it (joined_at)");
  assert.equal(listedThread(row({ "turn_by.kind": "member" }), roles, "thr_a"), true, "the last turn was a member's");
  assert.equal(listedThread(row({ "origin.kind": "hub", "origin.hidden": true, pinned: true }), roles, "thr_a"), false, "a hidden check-in never");
  assert.equal(listedThread(row({ "origin.kind": "member" }), roles, "thr_a"), true, "a member's own, always");
  // A reply on this device lists it at once, and keeps it listed once unpinned.
  assert.equal(joinedHere("thr_b"), false);
  noteJoined("thr_b");
  noteJoined("thr_c");
  assert.equal(joinedHere("thr_b"), true, "two replies in one task are both kept");
  assert.equal(joinedHere("thr_c"), true);
  assert.equal(listedThread(row(), roles, "thr_b"), true, "replied in on this device");
  assert.equal(listedThread(row({ pinned: false }), roles, "thr_b"), true, "unpinned, still listed: a person wrote in it");
  assert.equal(listedThread(row({ pinned: false }), roles, "thr_a"), false, "unpinned and nobody wrote in it: out again");
  assert.equal(wroteIn({ id: "thr_c" }), true, "a whole row by its id");
  assert.equal(wroteIn({ turn_by: { kind: "member" } }), true, "a whole row's turn");
  // The toast's words.
  assert.equal(pinSaid(true, false), "Added to Discussions");
  assert.equal(pinSaid(false, false), "Removed from Discussions");
  assert.equal(pinSaid(true, true), "Pinned");
  assert.equal(pinSaid(false, true), "Unpinned");
  assert.equal(pinSaid(true, false, true), "Pinned", "a hidden check-in is never in Discussions: only pinned");
});

test("S6: the sidebar's groups pass each thread's id to the rule, so a reply here lists it", () => {
  assert.match(source("shell/grouping.ts"), /keep\?: \(t: Row, key: string\) => boolean/);
  assert.match(source("shell/grouping.ts"), /keep && !keep\(t, k\)/);
  assert.match(source("shell/settle.tsx"), /\(t, k\) => listedThread\(t, r, k\)/);
});

test("S6: no Hive activity in the sidebar or on the project's page; the Outcome page's became its check-ins (Task 5)", () => {
  assert.doesNotMatch(source("shell/Sidebar.tsx"), /HiveActivity|useHiveWorkers|hva/);
  assert.doesNotMatch(source("project/Project.tsx"), /HiveActivity|useHiveWorkers|hva/);
  assert.match(source("outcome/Outcome.tsx"), /<CheckIns /);
  assert.ok(!existsSync(resolve(SRC, "thread/HiveActivity.tsx")), "retired with Task 5");
});

// ------------------------------------------------------------------ onLeave: what a move to another screen stops

/** `route.ts` with the page stood in for and kept in place: the address, the history and the window's listeners. */
async function liveRoute() {
  const g = globalThis;
  const on = {};
  const went = [];
  g.location = { hash: "#/inbox" };
  g.history = {
    state: null,
    replaceState(state, _t, at) {
      this.state = state;
      g.location.hash = at;
    },
    pushState(state, _t, at) {
      this.state = state;
      g.location.hash = at;
    },
    back() {},
    go: (by) => went.push(by),
  };
  g.window = { matchMedia: () => ({ matches: false, addEventListener() {} }), addEventListener: (type, fn) => ((on[type] ??= []).push(fn)) };
  const R = await load("route", { "./sync": "const the = () => ({ view() {} }); const warm = () => {};" });
  /** Back or Forward to `hash`: the address changes, then its hashchange. */
  const browse = (hash) => {
    g.location.hash = hash;
    (on.hashchange ?? []).forEach((fn) => fn());
  };
  return { R, browse, went };
}
const settle = () => new Promise((done) => setTimeout(done, 0));

test("onLeave: a press or Back/Forward to another address tells each listener once; the same address tells none", async () => {
  const { R, browse } = await liveRoute();
  const left = [];
  const stop = R.onLeave((next) => left.push(R.hashOf(next)));
  R.go({ project: null, screen: { kind: "board" } });
  await settle();
  assert.deepEqual(left, ["#/board"], "a press to another screen");
  R.go({ project: null, screen: { kind: "board" } });
  await settle();
  assert.deepEqual(left, ["#/board"], "the same address again: nothing left");
  browse("#/inbox");
  await settle();
  assert.deepEqual(left, ["#/board", "#/inbox"], "Back or Forward to another screen");
  browse("#/inbox");
  await settle();
  assert.equal(left.length, 2, "a hashchange to where it already is: nothing");
  stop();
  R.go({ project: null, screen: { kind: "queue" } });
  assert.equal(left.length, 2, "a listener stopped hears no more");
});

test("onLeave: once for a move whose step back is in flight, however often it is asked before it lands", async () => {
  const { R, browse, went } = await liveRoute();
  R.go({ project: null, screen: { kind: "board" } });
  await settle();
  const left = [];
  R.onLeave((next) => left.push(R.hashOf(next)));
  // Back (goBack) to the screen this one was opened from: a step back through the history, in flight until its
  // hashchange. A press to where it goes meanwhile tells once, and never again, nor when the step lands.
  assert.equal(R.goBack(), true);
  assert.deepEqual(went, [-1], "stepped back, as Back does");
  R.go({ project: null, screen: { kind: "needs" } });
  R.go({ project: null, screen: { kind: "needs" } });
  await settle();
  assert.deepEqual(left, ["#/inbox"], "told once, not again while the step is in flight");
  browse("#/inbox");
  await settle();
  assert.deepEqual(left, ["#/inbox"], "nor when it lands");
  // A second Back while the first is in flight is absorbed: never two steps.
  R.go({ project: null, screen: { kind: "board" } });
  await settle();
  went.length = 0;
  R.goBack();
  R.goBack();
  assert.deepEqual(went, [-1], "one step, however often Back is asked before it lands");
});

test("onLeave: a listener that throws never stops the move, nor the listeners after it", async () => {
  const { R } = await liveRoute();
  const logged = [];
  const error = console.error;
  console.error = (...a) => logged.push(a);
  try {
    const after = [];
    R.onLeave(() => {
      throw new Error("boom");
    });
    R.onLeave((next) => after.push(R.hashOf(next)));
    R.go({ project: null, screen: { kind: "board" } });
    await settle();
    assert.equal(globalThis.location.hash, "#/board", "the move went through");
    assert.equal(R.hashOf(R.place()), "#/board");
    assert.deepEqual(after, ["#/board"], "the next listener still told");
    assert.equal(logged.length, 1, "the failure said");
  } finally {
    console.error = error;
  }
});

test("onLeave: threadFile stops its open on any move, registered with no silent catch around it", () => {
  const tf = source("files/threadFile.ts");
  assert.match(tf, /\nonLeave\(\(\) => stopOpening\(\)\);\n/);
  assert.doesNotMatch(tf, /try \{\s*onLeave/);
});
