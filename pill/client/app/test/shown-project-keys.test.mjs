// The main pane's screens are keyed on, and read, the project they are shown in (`shownProject`), never the place being
// moved to (#46620 Note 3). `useShown` keeps the screen that was there while a thread the device does not hold yet
// loads (until its first window, at most 150ms); a screen keyed on, or reading, `place().project` meanwhile redrew
// itself for the next project (a project's New discussion turned into Home's New thread, a project's Queue into
// Home's, an outcome's list re-read the next project's tasks). The source first, then each move on a hub and a headless
// Chrome, each proving the move was really held back (the address already the thread's, the old screen still drawn).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const source = (rel) => readFileSync(resolve(here, "../src", rel), "utf8");
const J = JSON.stringify;
const live = !!process.env.CHROME;
const HUB = resolve(here, "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

/** App.tsx's main pane: from the phone's Home list to the last screen of the `<Switch>`. */
function mainPane() {
  const app = source("App.tsx");
  const from = app.indexOf("<GettingStarted compact />");
  const to = app.indexOf("</Switch>", from);
  assert.ok(from > 0 && to > from, "the main pane's Switch");
  return app.slice(app.lastIndexOf("<Show", from), to);
}

/** One exported component's body in `rel`: from its `export function` to the first top-level `}`. */
function body(rel, name) {
  const s = source(rel);
  const from = s.indexOf(`export function ${name}(`);
  assert.ok(from >= 0, `${rel} exports ${name}`);
  return s.slice(from, s.indexOf("\n}\n", from));
}

test("every screen of the main pane keys on and is given shownProject, never place().project", () => {
  const pane = mainPane();
  assert.doesNotMatch(pane, /place\(\)\.project/, "no screen reads the place being moved to");
  assert.match(pane, /<Show when=\{shownProject\(\) \?\? "home"\} keyed>\s*\{\(_where\) => <Files\b/, "Files keyed on shownProject");
  // Those that take their project take it from their key, which never changes under them.
  for (const screen of ["Runs", "Queue", "ViewsIndex", "NewThread"]) {
    assert.match(pane, new RegExp(`<Show when=\\{shownProject\\(\\) \\?\\? "home"\\} keyed>\\s*\\{\\(where\\) => <${screen} project=\\{where === "home" \\? null : where\\} \\/>\\}`), `${screen} keyed on shownProject, given its key`);
  }
  // The Inbox's list and its History, by whose they are: the project shown's, Home's own, or every place's, three keys
  // apart, so one never stands for another (App.tsx `inboxOf`, `inboxList`).
  assert.match(pane, /<Show when=\{inboxOf\(\)\} keyed>\s*\{\(where\) => <InboxHistory project=\{where === "__all" \? null : where\} \/>\}/);
  assert.match(pane, /<Show when=\{inboxList\(\)\} keyed>\s*\{\(where\) => <NeedsYou project=\{where === "__all" \? null : where\} away=/);
  assert.match(source("App.tsx"), /const inboxOf = \(\) => inboxScopeOf\(\{ project: shownProject\(\), screen: shown\(\) \}\) \?\? "__all";/);
  assert.match(source("App.tsx"), /const inboxList = createMemo<string \| null>\(\(\) => \(!inboxOpen\(\) \|\| inboxKept\(\) === inboxOf\(\) \? inboxOf\(\) : null\)\);/);
  assert.match(pane, /\{\(k\) => <ViewRoute project=\{k\.split\("\\u0001"\)\[0\] \|\| null\} /, "a View's project from its key");
  // A project's page, whichever of the two the hub offers: both given the key.
  assert.match(pane, /<Show when=\{shownProject\(\)\} keyed>\s*\{\(id\) => \(\s*<Show when=\{overviewOffered\(\)\} fallback=\{<Project id=\{id\} \/>\}>\s*<ProjectOverview project=\{id\} \/>/, "Project and ProjectOverview keyed on shownProject, given its key");
  for (const screen of ["Board", "RolesScreen", "AgentDiscussions"]) {
    assert.match(pane, new RegExp(`<Show when=\\{shownProject\\(\\)\\} keyed>\\s*\\{\\(id\\) => <${screen}\\b`), `${screen} keyed on shownProject`);
  }
  assert.match(pane, /<Show when=\{shownProject\(\)\} keyed>\s*\{\(id\) => <Wiki scope=\{projectWiki\(id\)\} \/>\}/);
  // The outcome screen: keyed on it already; now given it too.
  assert.match(pane, /<Show when=\{outcomeKey\(shownProject\(\), \(shown\(\) as \{ id: string \}\)\.id\)\} keyed>\s*\{\(key\) => <Outcome id=\{[^}]+\} project=\{shownProject\(\)\} \/>\}/);
});

test("the screens that read their project read the one they are given, never the place", () => {
  const given = /const project = \(\) => \(props\.project === undefined \? place\(\)\.project : props\.project\);/;
  for (const [rel, name] of [["queue/Queue.tsx", "Queue"], ["runs/Runs.tsx", "Runs"], ["outcome/Outcome.tsx", "Outcome"]]) {
    const b = body(rel, name);
    assert.match(b, given, `${name} takes its project`);
    assert.equal(b.split("place().project").length, 2, `${name} reads place().project only as its fallback`);
  }
  // The Routines list draws its trail from the place shown, and each row's address from the routine's own
  // project: Home's list may hold every project's.
  const runs = source("runs/Runs.tsx");
  assert.match(runs, /<RoutineList\s+project=\{project\(\)\}\s/);
  assert.equal(body("runs/Runs.tsx", "Runs").includes("routines.rows().filter((r) => listedRoutine(r, project()))"), true);
  const list = source("runs/RoutineList.tsx");
  assert.match(list, /trail=\{<ScreenTrail \/>\}/);
  assert.match(list, /const addr = \(r: Row\) => hashOf\(\{ project: projectOf\(r\) \|\| null, /);
  assert.doesNotMatch(list, /place\(\)/, "never the place");
  // An outcome's groups and folds keep their state under the key their Outcome gives (its own id and project), and its
  // list its place under the same one.
  const oc = source("outcome/Outcome.tsx");
  assert.match(oc, /const ScreenKey = createContext<\(\) => string>\(placeKey\);\s*const screenKey = \(\): string => useContext\(ScreenKey\)\(\);/);
  assert.match(oc, /const key = \(\) => \(isOther\(\) \? `\$\{project\(\) \?\? ""\}:\$\{props\.id\}` : props\.id\);\s*(?:\/\/[^\n]*\n\s*)*const kept = keepListScroll\(`outcome \$\{untrack\(key\)\}`\);\s*return \(\s*<ScreenKey value=\{key\}>/);
  assert.match(oc, /<Show when=\{project\(\)\}>\{\(p\) => <CheckIns project=\{p\(\)\}/);
  // The Inbox and its History read whose they are from their key once, never the place being moved to.
  for (const rel of ["asks/NeedsYou.tsx", "asks/InboxHistory.tsx"]) {
    assert.match(source(rel), /const where = untrack\(\(\) => \(props\.project === undefined \? inboxScopeOf\(place\(\)\) : props\.project\)\);/, `${rel} reads its key once`);
  }
});

/**
 * Watches the page on every frame and every change of it for `ms`, then hands back each distinct observation, in
 * order: whether the address names `thread` yet ("at" or "before") and what `read` says, as `at|value`.
 */
const watch = (read, thread, ms) => `(() => {
  const seen = [];
  const note = () => { const v = (location.hash.includes(${J(thread)}) ? "at" : "before") + "|" + (${read}); if (seen[seen.length - 1] !== v) seen.push(v); };
  note();
  const mo = new MutationObserver(note);
  mo.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
  let on = true;
  const tick = () => { if (!on) return; note(); requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
  window.__seen = new Promise((r) => setTimeout(() => { on = false; mo.disconnect(); note(); r(seen); }, ${ms}));
  return true;
})()`;

/** Thread ids no device holds and the page never opened before (one per move: `go` warms what it opens). */
const UNHELD_NEW = "thr_01MZZZZZZZZZZZZZZZZZZZZZZZ";
const UNHELD_QUEUE = "thr_01MZZZZZZZZZZZZZZZZZZZZZZY";

async function withApp(t, run) {
  const app = await openApp({ signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined'`, 30_000);
    const pid = rows(app.hub, "project").find((p) => p.state !== "archived")?.id;
    assert.ok(pid, "a project to start in");
    await run(app, pid);
  } finally {
    await app.close();
  }
}

test("a project's New discussion, moved from to a Home thread not held yet, never redraws as Home's New thread", { skip: !live && "CHROME is not set" }, async (t) => {
  await withApp(t, async (app, pid) => {
    await app.run(`__pill.go({ project: ${J(pid)}, screen: { kind: "new" } })`);
    await app.until(`document.querySelector('#nt-t')?.textContent.trim() === 'New discussion'`, 15_000);
    await new Promise((r) => setTimeout(r, 300));
    await app.run(watch(`document.querySelector('#nt-t')?.textContent.trim() ?? "none"`, UNHELD_NEW, 600));
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(UNHELD_NEW)} } })`);
    const seen = await app.run(`window.__seen`);
    assert.equal(seen[0], "before|New discussion", J(seen));
    assert.ok(seen.includes("at|New discussion"), `the move was held back (the thread's address, the old screen still drawn): ${J(seen)}`);
    assert.ok(!seen.some((v) => v.endsWith("|New thread")), `the project's New discussion never became Home's New thread: ${J(seen)}`);
    assert.equal(seen[seen.length - 1], "at|none", `the thread's screen took its place: ${J(seen)}`);

    // The control: the same move again, to the thread `go` has now warmed, is not held back, so the proof above tells
    // a held move from one that is not.
    await app.run(`__pill.go({ project: ${J(pid)}, screen: { kind: "new" } })`);
    await app.until(`document.querySelector('#nt-t')?.textContent.trim() === 'New discussion'`, 15_000);
    await new Promise((r) => setTimeout(r, 300));
    await app.run(watch(`document.querySelector('#nt-t')?.textContent.trim() ?? "none"`, UNHELD_NEW, 600));
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(UNHELD_NEW)} } })`);
    const again = await app.run(`window.__seen`);
    assert.ok(!again.includes("at|New discussion"), `a thread already held swaps at once: ${J(again)}`);
  });
});

test("a project's Queue, moved from to a Home thread not held yet, never redraws as Home's Queue", { skip: !live && "CHROME is not set" }, async (t) => {
  await withApp(t, async (app, pid) => {
    // Home's Queue has an "All projects" switch, which a project's never has; the Queue's own list marks it drawn.
    const read = `(document.querySelector('.main #q-all-l') ? "home" : document.querySelector('.main .q-sec') ? "project" : "none")`;
    await app.run(`__pill.go({ project: ${J(pid)}, screen: { kind: "queue" } })`);
    await app.until(`${read} === "project"`, 15_000);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(read), "project", "a project's Queue has no All projects switch");
    await app.run(watch(read, UNHELD_QUEUE, 600));
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(UNHELD_QUEUE)} } })`);
    const seen = await app.run(`window.__seen`);
    assert.equal(seen[0], "before|project", J(seen));
    assert.ok(seen.includes("at|project"), `the move was held back (the thread's address, the project's Queue still drawn): ${J(seen)}`);
    assert.ok(!seen.some((v) => v.endsWith("|home")), `the project's Queue never redrew as Home's while the thread loaded: ${J(seen)}`);
  });
});

test("a View moved off its sidebar never leaves a screen reading a row that is gone (pin moved to Home)", () => {
  // The row moves before the hub answers the move (sidebar-views-s4-screen P2-1): the View screen keeps the row it was
  // made for until it goes, and Move to reads the View it was asked to move, never the props again after the await.
  const route = source("views/ViewRoute.tsx");
  assert.match(route, /const view = createMemo<ViewRow>\(\(was\) => found\(\) \?\? \(was as ViewRow\)\);/);
  assert.doesNotMatch(route, /const view = \(\) => found\(\) as ViewRow;/);
  const move = source("views/MoveSheet.tsx");
  const fn = move.slice(move.indexOf("const move = async"), move.indexOf("\n  };\n", move.indexOf("const move = async")));
  assert.match(fn, /^const move = async \(to: string \| null, name: string\) => \{[\s\S]*?const view = props\.view;/);
  assert.equal(fn.split("props.view").length, 2, "props.view read once, as the move starts");
  assert.match(fn, /movedSlug\(view, done\.output\)/);
});
