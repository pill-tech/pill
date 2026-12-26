// The main pane's screens read their own part of the address, and their Back, from the place they are shown in
// (`shell/shownPlace`), never the place being moved to (#48331 Minor 1, waves/active #48458). `useShown` keeps the screen
// that was there while a thread the device does not hold yet loads (until its first window, at most 150ms); a screen
// reading `place().screen` meanwhile redrew itself for the thread: an open task's panel slammed shut, a Board went back
// to All channels, a wiki doc to the wiki's top, a routine to the list, a Settings page to the areas, the Usage range to
// 30 days, the Assistant to its first tab, and a list's Back flashed on. The source first, then each move on a hub and a
// headless Chrome, each proving the move was really held back (the address already the thread's, the old screen still
// drawn as it was).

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
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());

/** One function's body in `rel`: from its declaration to the first top-level `}`. */
function body(rel, decl) {
  const s = source(rel);
  const from = s.indexOf(decl);
  assert.ok(from >= 0, `${rel} has ${decl}`);
  return s.slice(from, s.indexOf("\n}\n", from));
}
/** The block arrow `const name = (…) => {…}` (two spaces in) in `rel`: the first with a body of its own. */
function arrow(rel, name) {
  const s = source(rel);
  const m = new RegExp(`\\n  const ${name} = \\([^)]*\\)(?:: [^=]+)? => \\{\\n`).exec(s);
  assert.ok(m, `${rel} has ${name}`);
  return s.slice(m.index + 1, s.indexOf("\n  };\n", m.index));
}

test("useShown publishes the shown frame with the screen, and keeps its contract", () => {
  const app = source("App.tsx");
  const fn = body("App.tsx", "function useShown()");
  // What is behind is read from the place's own entry, a close's step back still on its way included (#54540 M1).
  assert.match(fn, /const now = \(\): ShownFrame => \(\{ place: place\(\), \.\.\.shownEntry\(\) \}\);/);
  assert.match(fn, /const live = createMemo\(now, \{ equals: sameShownFrame \}\);/);
  // Worked out as the address moves (a memo, never a step after it): only a move to a thread not held yet, whose wait
  // is not over, keeps what was shown; on a phone none does, the pane sliding in as its window comes (RC2).
  assert.match(fn, /const frame = createMemo<ShownFrame>\(\(was\) => \{\s*const v = live\(\);\s*const s = v\.place\.screen;\s*if \(!was \|\| s\.kind !== "thread" \|\| untrack\(phone\) \|\| released\(\) === v \|\| untrack\(\(\) => !!the\(\)\.thread\(s\.id\)\)\) return v;\s*return was;\s*\}\);/);
  // The main pane's screen and the frame its screens read are one value, and whether the Inbox's list is behind it
  // (`under`, `shell/inboxSplit`) is read from that frame's own entry behind, never the live one. The Terminal's address
  // on a hub that does not offer it is Home's screen, worked out here with the rest.
  assert.match(fn, /const view = createMemo<\{ project: string \| null; screen: Screen; under: boolean \}>\(\(was\) => \{\s*const f = frame\(\);\s*(?:\/\/[^\n]*\s*)*return \{ project: f\.place\.project, screen: terminalAway\(f\.place\.screen\) \? \{ kind: "none" \} : f\.place\.screen, under: underOf\(f, was\?\.under \?\? true\) \};\s*\}\);/);
  assert.match(fn, /const underOf = \(f: ShownFrame, was: boolean\): boolean => \{\s*const s = f\.previous\?\.screen;\s*if \(!s\) return true;\s*if \(s\.kind !== "needs" \|\| untrack\(\(\) => inboxHistoryActive\(s\)\)\) return false;\s*return s\.ask \|\| s\.notice \? was : true;\s*\};/);
  assert.match(fn, /publishShownFrame\(owner, frame\);\s*onCleanup\(\(\) => clearShownFrame\(owner\)\);/);
  // The effect only waits: it releases the move when the thread comes or 150ms go by, and draws nothing itself.
  // Keyed on the move alone: ended with the wait, its watch was let go before the thread's pane had its own, and the
  // window that had just come was dropped.
  assert.match(fn, /createEffect\(live, \(v\) => \{\s*if \(untrack\(frame\) === v\) return;/);
  assert.doesNotMatch(fn, /frame\(\) === live\(\)/);
  assert.match(fn, /const finish = \(\) => \{\s*if \(done\) return;\s*done = true;\s*setReleased\(v\);\s*\};/);
  assert.match(fn, /const timer = setTimeout\(finish, 150\);/);
  assert.doesNotMatch(fn, /setView\(/, "no screen set a step after the address");
  assert.match(app, /return \{ shown: \(\) => view\(\)\.screen, shownProject: \(\) => view\(\)\.project, underInbox: \(\) => view\(\)\.under \};/);
  // The leaf module: its readers fall back to the live ones with no main pane mounted.
  const m = source("shell/shownPlace.ts");
  assert.deepEqual([...m.matchAll(/^import [^\n]* from "([^"]+)";$/gm)].map((x) => x[1]), ["solid-js", "../route"]);
  assert.match(m, /export function shownPlace\(\): Place \{\s*return held\(\)\?\.frame\.place \?\? place\(\);\s*\}/);
  assert.match(m, /export function shownPreviousPlace\(\): Place \| null \{\s*const h = held\(\);\s*return h \? h\.frame\.previous : previousPlace\(\);\s*\}/);
  assert.match(m, /export function shownEntryIsJump\(\): boolean \{\s*const h = held\(\);\s*return h \? h\.frame\.jump : currentEntryIsJump\(\);\s*\}/);
  assert.match(m, /export function clearShownFrame\(owner: object\): void \{\s*setHost\(\(h\) => \(h && h\.owner !== owner \? h : null\)\);\s*\}/);
  assert.match(m, /export function publishShownFrame\(owner: object, frame: Accessor<ShownFrame>\): void \{\s*setHost\(\{ owner, frame \}\);\s*\}/);
});

test("every screen reads its own part of the address from the screen shown, never place().screen", () => {
  const SCREENS = [
    ["board/Board.tsx", [body("board/Board.tsx", "function routeScope()"), body("board/Board.tsx", "function routeSeq()")]],
    ["wiki/Wiki.tsx", [arrow("wiki/Wiki.tsx", "slug"), arrow("wiki/Wiki.tsx", "folder")]],
    ["usage/Usage.tsx", [arrow("usage/Usage.tsx", "range")]],
    ["runs/Runs.tsx", [arrow("runs/Runs.tsx", "opened")]],
    ["views/ViewScreen.tsx", [arrow("views/ViewScreen.tsx", "routeNow")]],
  ];
  for (const [rel, parts] of SCREENS)
    for (const p of parts) {
      assert.match(p, /shownScreen\(\)/, `${rel}: ${p.split("\n")[0]}`);
      assert.doesNotMatch(p, /place\(\)/, `${rel}: ${p.split("\n")[0]}`);
    }
  assert.match(source("assistant/Assistant.tsx"), /const screen = \(\) => shownScreen\(\) as \{ kind: string; tab\?: AssistantTab;/);
  const oc = source("outcome/Outcome.tsx");
  assert.match(oc, /const opened = \(\) => \{\s*const s = shownScreen\(\);/);
  assert.match(oc, /function placeKey\(\): string \{\s*const p = shownPlace\(\);/);
  // Files: what it draws from the shown screen; what it writes still checks the live place (never over a move).
  const files = source("files/Files.tsx");
  assert.match(files, /const screen = \(\) => \{\s*const s = shownScreen\(\);\s*return s\.kind === "files"/);
  assert.match(files, /const fileView = \(\) => \{\s*const sc = shownScreen\(\);/);
  assert.match(files, /note=\{\(shownScreen\(\) as \{ note\?: string \}\)\.note \?\? null\}/);
  assert.match(files, /notesOpen=\{!!\(shownScreen\(\) as \{ note\?: string \}\)\.note\}/);
  assert.match(files, /\(\) => \(\{ up: upPlace\(\), at: shownPlace\(\) \}\),/);
  assert.match(files, /if \(untrack\(place\)\.screen\.kind !== "files"\) return;[\s\S]{0,500}?return closeTo\(from, gone\);\s*\}\s*replacePlace\(/, "neither the way back nor the swap once the live place has left Files");
  assert.match(files, /const now = untrack\(place\)\.screen;\s*if \(closed \|\| now\.kind !== "files"/);
  assert.match(files, /const setFileView = \(v: "expanded" \| "compare" \| null\) => \{\s*const sc = place\(\)\.screen;\s*if \(sc\.kind !== "files"\) return;/);
  // Settings: the page from the shown screen; the sidebar's list of areas stays on the live place, as the sidebar does.
  const settings = source("settings/Settings.tsx");
  assert.match(body("settings/Settings.tsx", "export function SettingsPlace()"), /const path = \(\) => settingsPath\(shownScreen\(\)\);/);
  assert.match(body("settings/Settings.tsx", "export function SettingsSide()"), /settingsPath\(place\(\)\.screen\)/);
  assert.match(settings, /createEffect\(adding, \(add\) => \{\s*(?:\/\/[^\n]*\s*)*if \(!add \|\| untrack\(place\)\.screen\.kind !== "settings-page"\) return;\s*replacePlace\(settingsAt\(\)\);/);
  // The Back of a desktop or an iPad: from the frame shown.
  assert.match(source("shell/wideBack.ts"), /const behind = \(\): boolean => !!shownPreviousPlace\(\);[\s\S]*const somewhere = \(\): boolean => behind\(\) \|\| !!shownUpOf\(\);/);
});

test("a Back's words, a list's Back and the Inbox's open row are read from the screen shown (#53621 M3, #54540 M2)", () => {
  const label = source("shell/backLabel.ts");
  assert.match(label, /export function backTarget\(\): Place \| null \{\s*return shownPreviousPlace\(\) \?\? shownUpOf\(\);\s*\}/);
  assert.match(label, /^import type \{ Place \} from "\.\.\/route";$/m, "nothing live read for a label");
  assert.match(source("shell/wideBack.ts"), /export function listBack\(\): boolean \{\s*return !phone\(\) && \(sidebarOff\(\) \|\| wentOn\(\)\) && !!backTarget\(\);\s*\}/);
  const says = (rel, ...words) => {
    const s = source(rel);
    for (const w of words) assert.ok(s.includes(w), `${rel}: ${w}`);
  };
  says("runs/Runs.tsx", "placeLabel(shownPreviousPlace() ?? listPlace(), liveNames)");
  says("runs/RoutineList.tsx", "placeLabel(shownPreviousPlace() ?? props.home, liveNames)");
  says("outcome/Outcome.tsx", "backLabelFor(shownPreviousPlace() ?? upPlace(), liveNames)", "backLabelFor(shownPreviousPlace() ?? listPlace(), liveNames)");
  says("assistant/Assistant.tsx", "backLabelFor(shownPreviousPlace() ?? listPlace(), liveNames)");
  says("agents/AgentDiscussions.tsx", "placeLabel(shownPreviousPlace() ?? up(), liveNames)");
  says("wiki/Wiki.tsx", "const prev = shownPreviousPlace();", "placeLabel(shownPreviousPlace() ?? projectHome(shownPlace()), liveNames)");
  says("files/Files.tsx", "const prev = shownPreviousPlace();");
  says("settings/Settings.tsx", "const prev = props.routed ? shownPreviousPlace() : null;", "const backWhere = () => placeLabel(shownPreviousPlace() ?? settingsAt(), liveNames);");
  for (const rel of ["runs/Runs.tsx", "outcome/Outcome.tsx", "assistant/Assistant.tsx", "agents/AgentDiscussions.tsx", "settings/Settings.tsx"]) assert.doesNotMatch(source(rel), /\bpreviousPlace\(\)/, `${rel}: no live entry behind`);
  // What moves still reads the live one: a file closed to its folder, the contact's page a wiki was opened from.
  assert.match(source("files/Files.tsx"), /const back = previousPlace\(\);/);
  assert.match(source("wiki/Wiki.tsx"), /const p = previousPlace\(\);/);
  const needs = source("asks/NeedsYou.tsx");
  assert.match(needs, /const openBeside = \(\): string \| null => \{\s*const s = shownScreen\(\);/);
  assert.match(needs, /go\(\{ project: place\(\)\.project, screen: \{ kind: "needs", notice: id\(\) \} \}/, "a press still goes from the live place");
});

test("the phone's Lineage steps back for a row only while the address is still its own (#53815)", () => {
  assert.match(source("thread/Thread.tsx"), /const showFromLineageScreen = \(target: LineageTarget, from: HTMLElement\) => \{\s*(?:\/\/[^\n]*\s*)*if \(!addressed\(\)\) return;\s*fromLineageScreen = \{ target, from \};\s*goBack\(/);
});

test("a thread's run and lineage are read from the screen shown; what its pane writes checks the live address", () => {
  const th = source("thread/Thread.tsx");
  assert.match(th, /const ownScreen = \(\) => \{\s*const s = shownScreen\(\);\s*return s\.kind === "thread" && s\.id === props\.thread && s\.run === props\.address \? s : null;/);
  assert.match(th, /return s \? \{ project: shownPlace\(\)\.project, lineage: !!s\.lineage, run: parentRun\(\), name: parentName\(\) \} : null;/);
  assert.match(th, /const here = \(\) => \{\s*const s = shownScreen\(\);\s*return s\.kind === "thread" && s\.id === props\.id \? s : null;\s*\};/);
  assert.match(th, /const addressed = \(\) => \{\s*const s = place\(\)\.screen;\s*return s\.kind === "thread" && s\.id === props\.id;\s*\};/);
  // Its two writes over the address (the panel closed by hand, a run the thread does not hold): never over a move.
  assert.match(th, /onVisitClosed: \(\) => void \(addressed\(\) && replacePlace\(withoutLineage\(\)\)\),/);
  assert.match(th, /if \(!runParam\(\) \|\| !addressed\(\) \|\| runNow\(\) \|\| !w \|\| w\.loading\) return "";/);
  assert.equal(th.split("replacePlace(").length - 1, 2, "no other write over the address");
});

test("a Deliverable's page says what is above it for the screen shown, never for the thread being moved to", () => {
  const page = source("deliverables/DeliverablePage.tsx");
  assert.match(page, /return t \? \{ project: shownPlace\(\)\.project, screen: \{ kind: "thread", id: t \} \} : parentOf\(shownPlace\(\)\);/);
  assert.match(page, /\(\) => \(\{ up: up\(\), at: shownPlace\(\) \}\),/);
});

test("a View's route.set writes the address only while it is still the View's own", () => {
  const v = source("views/ViewScreen.tsx");
  assert.match(v, /set: \(p\) => \{\s*(?:\/\/[^\n]*\s*)*if \(gone \|\| !onThisView\(\)\) return;\s*replacePlace\(viewPlace\(v\(\), p\)\);\s*\},/);
  assert.match(v, /const onThisView = \(\): boolean => \{\s*const here = untrack\(place\);\s*const view = untrack\(v\);\s*return here\.screen\.kind === "view" && here\.screen\.slug === view\.slug && here\.project === \(view\.project \?\? null\);\s*\};/);
  assert.doesNotMatch(v, /set: \(p\) => replacePlace\(/);
});

test("a new routine's form is made in the project its Routines are shown in, never the place", () => {
  const runs = source("runs/Runs.tsx");
  assert.match(runs, /<RoutineForm project=\{project\(\)\} [^\n]*done=\{\(\) => setForming\(null\)\} \/>/);
  const form = body("runs/Runs.tsx", "function RoutineForm(");
  assert.match(form, /^function RoutineForm\(props: \{ r\?: Row; from\?: Row; at\?: string; project\?: string \| null; done: \(\) => void \}\)/);
  // A changed one's own project, or that of the one it is made as.
  assert.match(form, /const base = r \?\? untrack\(\(\) => props\.from\);/);
  assert.match(form, /const project = \(\) => \(base \? str\(\(\(base\.scope \?\? \{\}\) as Row\)\.project\) : props\.project === undefined \? place\(\)\.project : props\.project\) \|\| null;/);
  assert.equal(form.split("place()").length, 2, "place() read only as the fallback");
});

// ------------------------------------------------------------------------------------------------- in a browser

/**
 * Watches the page on every frame and every change of it for `ms`, then hands back each distinct observation, in
 * order: whether the address names `thread` yet ("at" or "before") and what `read` says, as `at|value`.
 */
const watch = (read, thread, ms) => `(() => {
  const seen = [];
  const note = () => { let r; try { r = ${read}; } catch (e) { r = "error:" + e.message; } const v = (location.hash.includes(${J(thread)}) ? "at" : "before") + "|" + r; if (seen[seen.length - 1] !== v) seen.push(v); };
  note();
  const mo = new MutationObserver(note);
  mo.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true });
  let on = true;
  const tick = () => { if (!on) return; note(); requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
  window.__seen = new Promise((r) => setTimeout(() => { on = false; mo.disconnect(); note(); r(seen); }, ${ms}));
  return true;
})()`;

/** A thread id no device holds and the page never opened before, one per move (`go` warms what it opens). */
let unheldN = 0;
const unheld = () => `thr_01M${"Z".repeat(21)}${String(unheldN++).padStart(2, "0")}`;

async function withApp(t, run, opts = {}) {
  const app = await openApp({ ...opts, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined'`, 30_000);
    // The project the demo seeds its wiki, its routines and its tasks in.
    const projects = rows(app.hub, "project").filter((p) => p.state !== "archived");
    const routines = rows(app.hub, "routine");
    const pid = projects.find((p) => routines.some((r) => r.scope?.project === p.id))?.id ?? projects[0]?.id;
    assert.ok(pid, "a project to start in");
    await run(app, pid);
  } finally {
    await app.close();
  }
}

/**
 * Opens `to`, waits for `read` to say what it should (`ok`), then moves to a thread of `project` no device holds and
 * watches. The move was held back (a sample with the thread's address and the old screen still as it was), and until
 * the old screen went (`none`) it never said anything else. `gone`: a phone's move, never held back (RC2): the old
 * screen goes in the move's own turn, and says nothing else on its way either.
 */
async function heldAsItWas(app, { to, read, ok, project, prepare, gone = false }) {
  await app.run(`__pill.go(${J(to)})`);
  if (prepare) await prepare();
  const was = await app.until(`(() => { const v = ${read}; return ${ok}(v) ? v : null; })()`, 20_000);
  await new Promise((r) => setTimeout(r, 400));
  assert.equal(await app.run(read), was, "settled before the move");
  const thread = unheld();
  await app.run(watch(read, thread, 700));
  await app.run(`__pill.go(${J({ project, screen: { kind: "thread", id: thread } })})`);
  const seen = await app.run(`window.__seen`);
  assert.equal(seen[0], `before|${was}`, J(seen));
  if (gone) assert.ok(!seen.includes(`at|${was}`), `a phone never holds the screen left: ${J(seen)}`);
  else assert.ok(seen.includes(`at|${was}`), `the move was held back (the thread's address, the old screen still drawn): ${J(seen)}`);
  const other = seen.filter((v) => v.startsWith("at|") && v !== `at|${was}` && v !== "at|none");
  assert.deepEqual(other, [], `the old screen never redrew for the thread while it loaded: ${J(seen)}`);
  assert.equal(seen[seen.length - 1], "at|none", `the thread's screen took its place: ${J(seen)}`);
  return seen;
}

const skip = { skip: !live && "CHROME is not set" };

test("the shown frame (place, the entry behind, the jump) holds while a thread not held yet loads, then swaps whole", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    await app.run(`__pill.go({ project: ${J(pid)}, screen: { kind: "none" } })`);
    await app.run(`__pill.go({ project: ${J(pid)}, screen: { kind: "queue" } })`);
    const read = `(() => { const s = __pillShown; const p = s.shownPlace(); const b = s.shownPreviousPlace(); return p.screen.kind + "/" + (b ? b.screen.kind : "-") + "/" + s.shownEntryIsJump(); })()`;
    await app.until(`${read} === "queue/none/false"`, 15_000);
    await new Promise((r) => setTimeout(r, 300));
    const thread = unheld();
    await app.run(watch(read, thread, 600));
    await app.run(`__pill.go({ project: ${J(pid)}, screen: { kind: "thread", id: ${J(thread)} } }, { via: "jump" })`);
    const seen = await app.run(`window.__seen`);
    assert.equal(seen[0], "before|queue/none/false", J(seen));
    assert.ok(seen.includes("at|queue/none/false"), `held back whole: ${J(seen)}`);
    assert.deepEqual(seen.slice(seen.indexOf("at|queue/none/false") + 1), ["at|thread/queue/true"], `then swapped whole, never in part: ${J(seen)}`);
  });
});

test("an open task's panel stays open while a thread of its project not held yet loads", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    const filed = cmd(app.hub, "item.file", { project: pid, title: "Freeze the shown screen", closes_on: { kind: "manual" } });
    const item = filed?.result?.output?.item ?? rows(app.hub, "item").find((i) => i.title === "Freeze the shown screen")?.id;
    assert.ok(item, J(filed));
    const root = `document.querySelector('.main.s10e')`;
    const read = `(() => { const r = ${root}; if (!r) return "none"; return r.classList.contains("tko") ? "open" : "list"; })()`;
    await heldAsItWas(app, { to: { project: pid, screen: { kind: "outcome", id: "other", item } }, read, ok: `((v) => v === "open")`, project: pid });
  });
});

test("a Board's channel stays while a thread not held yet loads", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    cmd(app.hub, "board.create_channel", { project: pid, path: "qa/freeze", topic: "Held while a thread loads" });
    const read = `(document.querySelector('.main.s10m #ab-title')?.textContent.trim() ?? "none")`;
    await heldAsItWas(app, { to: { project: pid, screen: { kind: "board", channel: "qa/freeze" } }, read, ok: `((v) => v === "#qa/freeze")`, project: pid });
  });
});

test("a wiki doc stays while a thread not held yet loads", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    const w = cmd(app.hub, "wiki.write", { project: pid, slug: "freeze-doc", title: "Freeze doc", summary: "Held while a thread loads", body: "# Freeze doc\n\nHeld while a thread loads.\n", expected_version: 0, change_summary: "New doc" });
    assert.ok(w, "written");
    const read = `(() => { const r = document.querySelector('.main.wk'); if (!r) return "none"; const h = r.querySelector('#wk-dt, #wk-ovt'); return h ? h.id + ":" + h.textContent.trim() : "top:" + (r.querySelector('h1')?.textContent.trim() ?? ""); })()`;
    await heldAsItWas(app, { to: { project: pid, screen: { kind: "wiki", slug: "freeze-doc" } }, read, ok: `((v) => /^wk-dt:.*Freeze doc/.test(v))`, project: pid });
  });
});

test("an open routine stays while a thread not held yet loads", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    const routine = rows(app.hub, "routine").find((r) => r.scope?.project === pid)?.id;
    assert.ok(routine, "a routine of the project");
    const read = `(() => { const r = document.querySelector('.main.rt-host'); if (!r) return "none"; return r.querySelector('.rt-formpg') ? "form" : r.querySelector('.rt-listpg') ? "list" : r.querySelector('.rt-pane') ? "routine" : "-"; })()`;
    await heldAsItWas(app, { to: { project: pid, screen: { kind: "runs", id: routine } }, read, ok: `((v) => v === "routine")`, project: pid });
  });
});

test("a project's New routine form stays the project's while a Home thread not held yet loads (#50615 M1)", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    // What the form asks: its fields and its choices, which a form made at Home asks otherwise (no project section).
    const read = `(() => { const r = document.querySelector('.main.rt-host'); const f = r?.querySelector('.rt-formpg'); if (!f) return r ? "list" : "none"; return [...f.querySelectorAll('[data-field]')].map((e) => e.dataset.field).join(",") + "|" + [...f.querySelectorAll('[role=radio]')].map((b) => b.textContent.trim()).join(","); })()`;
    const prepare = async () => {
      await app.until(`!!document.querySelector('.main.rt-host') && [...document.querySelectorAll('.main.rt-host button')].some((b) => b.textContent.trim() === "New routine")`, 15_000);
      await app.run(`[...document.querySelectorAll('.main.rt-host button')].find((b) => b.textContent.trim() === "New routine").click()`);
      await app.until(`!!document.querySelector('.main.rt-host .rt-formpg')`, 10_000);
      await new Promise((r) => setTimeout(r, 800));
    };
    await heldAsItWas(app, { to: { project: pid, screen: { kind: "runs" } }, read, ok: `((v) => v !== "none" && v !== "list")`, project: null, prepare });
  });
});

test("a Settings page stays while a thread not held yet loads", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    const read = `(() => { const r = document.querySelector('.main.us-main'); if (!r) return "none"; return [...r.querySelectorAll('h1')].map((h) => h.textContent.trim()).join("/") || "-"; })()`;
    await heldAsItWas(app, { to: { project: null, screen: { kind: "settings-page", area: "notifications" } }, read, ok: `((v) => /Notifications/.test(v))`, project: pid });
  });
});

test("the Usage range stays while a thread not held yet loads", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    // The range control's state, whatever the control marks its choice with.
    const read = `(() => { const r = document.querySelector('.main.uu-host'); if (!r) return "none"; const seg = r.querySelector('[aria-label="Range"]'); if (!seg) return "-"; return [...seg.querySelectorAll('button')].map((b) => b.textContent.trim() + "=" + [...b.attributes].filter((a) => /^(aria-(checked|pressed|selected)|data-(state|selected|checked|active))$/.test(a.name)).map((a) => a.name + ":" + a.value).join(";")).join(","); })()`;
    await heldAsItWas(app, { to: { project: null, screen: { kind: "usage", range: "7d" } }, read, ok: `((v) => v !== "none" && v !== "-")`, project: pid });
  });
});

test("the Assistant's tab stays while a thread not held yet loads", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    const read = `(() => { const r = document.querySelector('.main.asx'); if (!r) return "none"; return r.querySelector('.atabs [aria-selected=true]')?.textContent.trim() ?? "-"; })()`;
    await heldAsItWas(app, { to: { project: null, screen: { kind: "assistant", tab: "lines" } }, read, ok: `((v) => v !== "none" && v !== "-" && !/approved/i.test(v))`, project: pid });
  });
});

test("a list's desktop Back never flashes on while a thread not held yet loads (wideBack)", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    // Picked in the sidebar from the project's own page: no Back beside the sidebar. A thread after it is another kind
    // of screen: read from the live place, the list still drawn once showed its Back until the thread came.
    await app.run(`__pill.go({ project: ${J(pid)}, screen: { kind: "none" } })`);
    await new Promise((r) => setTimeout(r, 300));
    const read = `(() => { const r = document.querySelector('.main.s10e.ocl'); if (!r) return "none"; return r.querySelector('.omh .bk') ? "back" : "no-back"; })()`;
    await heldAsItWas(app, { to: { project: pid, screen: { kind: "outcome", id: "other" } }, read, ok: `((v) => v === "no-back")`, project: pid });
  });
});

/** Publishes a View of `project` whose own code is `script`, and hands back its slug. */
function publishView(app, project, slug, title, script) {
  const html = `<main class="u-page"><p>${title}</p></main><script>${script}</script>`;
  cmd(app.hub, "sidebar_page.upsert", { project, slug, title, icon: "bug", html });
  assert.ok(rows(app.hub, "sidebar_page").some((r) => r.slug === slug && r.project === project), `${slug} published`);
  return slug;
}
/**
 * A hub slow to answer: a thread no device holds says nothing for `ms`, so a move to one waits its whole 150ms. The demo's
 * hub answers in a few, before a word from a View's frame (another process) could land inside the wait. Also keeps every
 * toast said from here on (`__toasts`), and how long the old screen stood under the thread's address (`__held`).
 */
const slowHub = (ms) => `(() => {
  const p = __pill.the();
  const watch = p.watchThread.bind(p);
  p.watchThread = (id, fn, limit) => watch(id, id.startsWith("thr_01MZZZ") ? (w) => void setTimeout(() => fn(w), ${ms}) : fn, limit);
  window.__toasts = [];
  window.__held = 0;
  let from = 0;
  const note = () => {
    for (const t of document.querySelectorAll('.u-toast-t')) if (!__toasts.includes(t.textContent.trim())) __toasts.push(t.textContent.trim());
    if (!location.hash.includes("/t/thr_01MZZZ") || !document.querySelector('.vw-stage')) return;
    from ||= performance.now();
    __held = performance.now() - from;
  };
  new MutationObserver(note).observe(document.body, { subtree: true, childList: true, characterData: true });
  const tick = () => { note(); requestAnimationFrame(tick); };
  tick();
  return true;
})()`;
/** The move waited long enough for the View's own words to cross into the app: else a pass would prove nothing. */
const waitedLong = async (app) => {
  const held = await app.run(`Math.round(__held)`);
  assert.ok(held >= 90, `the View stood under the thread's address for ${held}ms of the 150`);
};
const VIEW_SHOWN = `(document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe') ? "view" : document.querySelector('.vw-stage') ? "loading" : "none")`;

test("a View keeps its route while a thread not held yet loads: it never hears its params emptied", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    // The View says it itself, in the app's own toast: heard inside its frame, where only its bridge reaches.
    const slug = publishView(app, pid, "freeze-route", "Freeze route", `pill.route.subscribe((p) => { if (p.tab !== "open") pill.toast("Route emptied"); else if (p.n === "2") pill.toast("Route heard"); }); pill.ready();`);
    const view = (n) => ({ project: pid, screen: { kind: "view", slug, params: { tab: "open", n } } });
    await heldAsItWas(app, {
      to: view("1"),
      read: VIEW_SHOWN,
      ok: `((v) => v === "view")`,
      project: pid,
      // The View does hear its route: a change of its params reaches it (else hearing nothing would prove nothing).
      prepare: async () => {
        await app.until(`${VIEW_SHOWN} === "view"`, 30_000);
        await new Promise((r) => setTimeout(r, 500));
        await app.run(slowHub(1500));
        await app.run(`__pill.go(${J(view("2"))}, { replace: true })`);
        await app.until(`__toasts.includes("Route heard")`, 10_000);
      },
    });
    await waitedLong(app);
    assert.deepEqual(await app.run(`__toasts`), ["Route heard"], "the View never heard the thread's address as its own route");
  });
});

test("a View writing its route while a thread not held yet loads never takes the move back", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    // Written on a clock, so some writes land inside the wait; slow enough to stay under Chrome's limit on replaceState.
    const slug = publishView(app, pid, "freeze-writes", "Freeze writes", `let n = 0; setInterval(() => pill.route.set({ n: String(++n) }), 40); pill.ready();`);
    const seen = await heldAsItWas(app, {
      to: { project: pid, screen: { kind: "view", slug } },
      read: VIEW_SHOWN,
      ok: `((v) => v === "view" && /[?&]n=/.test(location.hash))`,
      project: pid,
      prepare: () => app.run(slowHub(1500)),
    });
    await waitedLong(app);
    const at = seen.findIndex((v) => v.startsWith("at|"));
    assert.ok(!seen.slice(at).some((v) => v.startsWith("before|")), `the address never went back to the View: ${J(seen)}`);
    assert.ok(await app.run(`location.hash.includes("/t/thr_01MZ")`), "and stays the thread's");
  });
});

/** A thread of `pid` with something said in it, opened and drawn: its id. */
async function openSpoken(app, pid) {
  for (const t of rows(app.hub, "thread").filter((t) => t.project === pid && t.state !== "archived")) {
    await app.run(`__pill.go(${J({ project: pid, screen: { kind: "thread", id: t.id } })})`);
    if (await app.until(`document.querySelectorAll('.th .msgs > article').length > 0`, 5_000).catch(() => false)) return t.id;
  }
  assert.fail("no thread with anything said in it");
}

test("the phone's Lineage gives way at once to another thread not held yet, never first to its own thread", skip, async (t) => {
  await withApp(t,
    async (app, pid) => {
      const id = await openSpoken(app, pid);
      const read = `(document.querySelector('#lns-t') ? "lineage" : __pillShown.shownPlace().screen.id === ${J(id)} ? "thread" : "none")`;
      await app.run(`__pill.go(${J({ project: pid, screen: { kind: "thread", id, lineage: true } })})`);
      await app.until(`${read} === "lineage"`, 20_000);
      await new Promise((r) => setTimeout(r, 400));
      const thread = unheld();
      await app.run(watch(read, thread, 700));
      await app.run(`__pill.go(${J({ project: pid, screen: { kind: "thread", id: thread } })})`);
      // A phone holds no screen back (RC2): the next one is up in the move's own turn.
      assert.deepEqual(await app.run(`window.__seen`), ["before|lineage", "at|none"]);
    },
    { width: 390, height: 844 },
  );
});

/**
 * The page's asks for one thread, each held back `ms` on its way to the worker, and what it painted meanwhile. `opens`
 * and `closes`: how often the thread was subscribed to and let go. `seen`: each distinct state, in order: "held" (its
 * address, the screen before it still drawn), then its pane "with" its window or "without", "said" or "blank" as painted.
 */
const watchBack = (id, ms) => `(() => {
  const p = __pill.the();
  const port = p.port;
  const real = (window.__post ??= port.postMessage.bind(port));
  const log = (window.__back = { opens: 0, closes: 0, seen: [] });
  const subs = new Set();
  port.postMessage = (m, ...rest) => {
    const made = m.op === "sub" ? [m] : m.op === "subs" ? m.subs : [];
    const gone = m.op === "unsub" ? [m.sub] : m.op === "subs" ? m.unsubs : [];
    log.closes += gone.filter((s) => subs.has(s)).length;
    const mine = made.filter((s) => s.what?.thread === ${J(id)});
    for (const s of mine) subs.add(s.sub);
    log.opens += mine.length;
    if (mine.length) setTimeout(() => real(m, ...rest), ${ms});
    else real(m, ...rest);
  };
  const until = performance.now() + 1500;
  const painted = () => {
    if (location.hash.includes(${J(id)})) {
      const said = document.querySelectorAll('.th .msgs > article').length > 0;
      const v = document.querySelector('.main.s10m') ? "held" : !document.querySelector('.th .msgs') ? "none" : (p.thread(${J(id)}) ? "with" : "without") + "/" + (said ? "said" : "blank");
      if (log.seen[log.seen.length - 1] !== v) log.seen.push(v);
    }
    if (performance.now() < until) requestAnimationFrame(() => setTimeout(painted, 0));
    else log.done = true;
  };
  painted();
  return true;
})()`;

test("Back to a thread no longer held asks for it once, and never draws it without its window", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    const id = await openSpoken(app, pid);
    const back = async (ms) => {
      await app.run(`__pill.go(${J({ project: pid, screen: { kind: "board" } })})`);
      await app.until(`!!document.querySelector('.main.s10m')`, 15_000);
      // Its warmth gone, as 20 seconds after it was opened: six others warmed since push it out.
      for (const other of Array.from({ length: 6 }, unheld)) await app.run(`(__pill.warm(${J(other)}), true)`);
      await app.until(`__pill.the().thread(${J(id)}) === undefined`, 10_000);
      await app.run(watchBack(id, ms));
      await app.run(`(history.back(), true)`);
      await app.until(`__back.done === true`, 10_000);
      return app.run(`({ opens: __back.opens, closes: __back.closes, seen: __back.seen })`);
    };
    // Its window comes inside the wait: the Board stands until it does, then the thread is drawn with it at once.
    const soon = await back(60);
    assert.deepEqual(soon, { opens: 1, closes: 0, seen: ["held", "with/said"] }, J(soon));
    // Its window comes after the wait: the pane takes over the same ask, never starting it again.
    const late = await back(400);
    assert.deepEqual([late.opens, late.closes, late.seen[0], late.seen.at(-1)], [1, 0, "held", "with/said"], J(late));
  });
});

test("the phone's Lineage goes with the move to another thread not held yet: no row of it is left to take that move back (#53815, RC2)", skip, async (t) => {
  await withApp(t,
    async (app) => {
      // A thread with commands of its own in the background: rows that open in place, not links.
      const t = rows(app.hub, "thread").find((r) => r.title === "Home server checks");
      assert.ok(t && rows(app.hub, "job").some((j) => j.thread === t.id), "a thread with jobs");
      const row = `document.querySelector('.lns .lnr[data-kind=job] button.lnr-b')`;
      await app.run(`__pill.go(${J({ project: t.project, screen: { kind: "thread", id: t.id } })})`);
      await app.until(`location.hash.includes(${J(t.id)}) && !!document.querySelector('.th .thh')`, 15_000);
      await app.run(`__pill.go(${J({ project: t.project, screen: { kind: "thread", id: t.id, lineage: true } })})`);
      await app.until(`!!${row}`, 15_000);
      await new Promise((r) => setTimeout(r, 400));
      const press = async (other) => {
        await app.run(slowHub(1500));
        // Two quick taps: a thread's row, then one where a job's row was. A phone holds no screen left, so it is gone.
        await app.run(`(() => {
          __pill.go(${J({ project: t.project, screen: { kind: "thread", id: other } })});
          window.__tap = new Promise((r) => setTimeout(() => {
            const el = ${row};
            const at = location.hash.includes(${J(other)});
            el?.click();
            r({ drawn: !!el, at });
          }, 40));
          return true;
        })()`);
        assert.deepEqual(await app.run(`__tap`), { drawn: false, at: true }, "the Lineage left with the move");
      };
      const other = unheld();
      await press(other);
      await new Promise((r) => setTimeout(r, 1000));
      const after = await app.run(`({ at: location.hash.includes(${J(other)}), lineage: !!document.querySelector('.lns'), shown: __pillShown.shownPlace().screen.id, sheet: !!document.querySelector('[role=dialog][data-open]') })`);
      assert.deepEqual(after, { at: true, lineage: false, shown: other, sheet: false }, J(after));
      // Back to the Lineage: nothing kept from the tap opens there, and a row pressed there still opens its own.
      await app.run(`(history.back(), true)`);
      await app.until(`!!${row}`, 10_000);
      await new Promise((r) => setTimeout(r, 500));
      assert.equal(await app.run(`!!document.querySelector('.lns')`), true, "the Lineage stays");
      await app.run(`${row}.click()`);
      await app.until(`!document.querySelector('.lns') && location.hash.includes(${J(t.id)}) && !!document.querySelector('[role=dialog]')`, 10_000);
    },
    { width: 390, height: 844, remoteCommands: true },
  );
});

const label = (kind, root, sel = `button[aria-label^="Back to"]`) => `(() => { if (__pillShown.shownPlace().screen.kind !== ${J(kind)}) return "none"; const r = document.querySelector(${J(root)}); return r?.querySelector(${J(sel)})?.getAttribute("aria-label") ?? "-"; })()`;

test("with the sidebar folded, a list's Back neither flashes on nor changes its words while a thread not held yet loads (listBack)", skip, async (t) => {
  await withApp(t, async (app, pid) => {
    await app.run(`(localStorage.setItem("pill.sidebar.collapsed.v1", "1"), sessionStorage.removeItem("pill.nav.stack.v1"), location.hash = "#/", window.__before = true, setTimeout(() => location.reload(), 0), true)`);
    await app.until(`!window.__before && typeof __pill !== 'undefined' && typeof __pillShown !== 'undefined' && !!document.querySelector('.app.sb-off')`, 30_000);
    // Home's All views as the first screen of the session: nowhere to go back to, so no Back.
    await app.run(`__pill.go({ project: null, screen: { kind: "views" } }, { replace: true })`);
    await app.until(`!!document.querySelector('.main.vw-host .vw-index') && __pillRoute.previousPlace() === null`, 15_000);
    await heldAsItWas(app, { to: { project: null, screen: { kind: "views" } }, read: label("views", ".main.vw-host", ".u-bar-back"), ok: `((v) => v === "-")`, project: pid });
    // Agent Activity opened from the Queue: its Back says so until the thread is drawn.
    await app.run(`__pill.go({ project: ${J(pid)}, screen: { kind: "queue" } })`);
    await heldAsItWas(app, { to: { project: pid, screen: { kind: "agent-discussions" } }, read: label("agent-discussions", ".main.ags", ".u-bar-back"), ok: `((v) => v === "Back to Queue")`, project: pid });
  });
});

for (const phone of [false, true]) test(`a Back keeps its words while a thread not held yet loads: a routine, an outcome's list and task, a wiki doc${phone ? ", Settings, the Assistant, Files (a phone)" : " (a desktop, its sidebar folded)"}`, skip, async (t) => {
  await withApp(t,
    async (app, pid) => {
      if (!phone) {
        await app.run(`(localStorage.setItem("pill.sidebar.collapsed.v1", "1"), window.__before = true, setTimeout(() => location.reload(), 0), true)`);
        await app.until(`!window.__before && typeof __pill !== 'undefined' && typeof __pillShown !== 'undefined' && !!document.querySelector('.app.sb-off')`, 30_000);
      }
      const filed = cmd(app.hub, "item.file", { project: pid, title: "Keep Back's words", closes_on: { kind: "manual" } });
      const item = filed?.result?.output?.item ?? rows(app.hub, "item").find((i) => i.title === "Keep Back's words")?.id;
      cmd(app.hub, "wiki.write", { project: pid, slug: "back-doc", title: "Back doc", summary: "Its Back", body: "# Back doc\n\nIts Back.\n", expected_version: 0, change_summary: "New doc" });
      const routine = rows(app.hub, "routine").find((r) => r.scope?.project === pid)?.id;
      const contact = rows(app.hub, "contact").find((c) => c.access?.tier && c.access.tier !== "owner" && c.access.tier !== "blocked")?.id;
      const node = rows(app.hub, "node")[0]?.id;
      assert.ok(item && routine && contact && node, J({ item, routine, contact, node }));
      const screens = [
        [pid, { kind: "runs", id: routine }, ".main.rt-host"],
        [pid, { kind: "outcome", id: "other" }, ".main.s10e"],
        [pid, { kind: "outcome", id: "other", item }, ".main.s10e"],
        [pid, { kind: "wiki", slug: "back-doc" }, ".main.wk"],
        // These three draw a Back of their own on a phone alone.
        ...(phone
          ? [
              [null, { kind: "settings-page", area: "notifications" }, ".main.us-main"],
              [null, { kind: "assistant", tab: "approved", sel: contact }, ".main.asx"],
              // A folder: a machine's top level is a root of its own, with no Back.
              [null, { kind: "files", node, path: "/srv/app" }, ".main.fx"],
            ]
          : []),
      ];
      // Each screen on its own, so one that moves never hides another.
      const moved = [];
      for (const [project, screen, root] of screens) {
        // Each opened from the Queue, which its Back names.
        await app.run(`__pill.go({ project: ${J(pid)}, screen: { kind: "queue" } })`);
        await app.until(`__pillShown.shownPlace().screen.kind === "queue"`, 10_000);
        await heldAsItWas(app, { to: { project, screen }, read: label(screen.kind, root), ok: `((v) => v === "Back to Queue")`, project: pid, gone: phone }).catch((e) => moved.push(`${screen.kind}${screen.item ? " task" : ""}: ${e.message}`));
      }
      assert.deepEqual(moved, []);
    },
    phone ? { width: 390, height: 844 } : undefined,
  );
});

test("a phone never holds the screen left: a thread not held yet is up in the move's own turn, its header and composer drawn (RC2)", skip, async (t) => {
  await withApp(t,
    async (app, pid) => {
      const thread = cmd(app.hub, "thread.create", { project: pid, title: "Opened cold", harness: "claude-code" }).result.output.row.id;
      await app.run(`__pill.go({ project: ${J(pid)}, screen: { kind: "queue" } })`);
      await app.until(`document.querySelector('.app.r27.phn')?.dataset.screen?.includes('/queue') && __pillShown.shownPlace().screen.kind === "queue"`, 15_000);
      // The row is here (the list has it), its window is not, and the hub is slow with it.
      await app.until(`__pill.the().row("thread", ${J(thread)})?.title === "Opened cold"`, 15_000);
      await app.run(`(() => { const p = __pill.the(); const watch = p.watchThread.bind(p); p.watchThread = (id, fn, limit) => watch(id, id === ${J(thread)} ? (w) => void setTimeout(() => fn(w), 700) : fn, limit); return true; })()`);
      const got = await app.run(`(async () => {
        const held = !!__pill.the().thread(${J(thread)});
        __pill.go({ project: ${J(pid)}, screen: { kind: "thread", id: ${J(thread)} } });
        for (let i = 0; i < 3; i++) await null;
        const th = document.querySelector('.app.r27.phn > .th');
        return { held, shown: __pillShown.shownPlace().screen.kind, pane: !!th, title: th?.querySelector('#th-title')?.textContent ?? null, composer: !!th?.querySelector('textarea, [contenteditable]') };
      })()`);
      assert.deepEqual(got, { held: false, shown: "thread", pane: true, title: "Opened cold", composer: true });
    },
    { width: 390, height: 844 },
  );
});

/** A project of its own with two asks and a notice, its Inbox shown with the list and room beside it (1440 wide). */
async function askBeside(app) {
  const id = (out, kind) => J(out).match(new RegExp(`${kind}_[0-9A-HJKMNP-TV-Z]{26}`))?.[0];
  const as = (thread, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--as-thread-id", thread, "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  const project = id(cmd(app.hub, "project.create", { name: "Held beside" }), "prj");
  const thread = id(cmd(app.hub, "thread.create", { project, title: "Plan the move" }), "thr");
  const ask = id(as(thread, "ask.raise", { title: "Book the van", context: "The move is on Friday and this has to be settled before the van is booked.", parts: [{ kind: "approve", action: "Book the van", does: "Books it.", where: "The booking page", undo: "Cancel within a day." }] }), "ask");
  const notice = id(as(thread, "notice.post", { project, thread, text: "The keys are ready\n\nPick them up at the desk.", key: "held-1" }), "ntc");
  assert.ok(project && thread && ask && notice, J({ project, thread, ask, notice }));
  await app.run(`__pill.go(${J({ project, screen: { kind: "needs" } })})`);
  await app.until(`!!document.querySelector('.main.akn li[data-ask-id="${ask}"] > .ar') && !!document.querySelector('.main.akn li[data-notice-id="${notice}"] > .ar')`, 20_000);
  return { project, thread, ask, notice };
}
/** What stands in the pane: the list with its marked row, and the ask or the notice open. */
const BESIDE = `(() => {
  const list = document.querySelector('.main.akn'), open = document.querySelector('.main.akv');
  if (!list && !open) return "none";
  const row = list?.querySelector('.akr-op');
  return (list ? "list" : "-") + "/" + (row ? row.dataset.askId ?? row.dataset.noticeId : "-") + "/" + (open ? open.dataset.ask ?? open.dataset.notice : "-");
})()`;

test("an ask or a notice beside the Inbox's list keeps its place and its row's mark while a thread not held yet loads (#54540 M2)", skip, async (t) => {
  await withApp(t,
    async (app) => {
      const s = await askBeside(app);
      for (const [field, id] of [["ask", s.ask], ["notice", s.notice]]) {
        await app.run(`__pill.go(${J({ project: s.project, screen: { kind: "needs" } })})`);
        await app.until(`${BESIDE} === "list/-/-"`, 10_000);
        await heldAsItWas(app, { to: { project: s.project, screen: { kind: "needs", [field]: id } }, read: BESIDE, ok: `((v) => v === ${J(`list/${id}/${id}`)})`, project: s.project });
      }
    },
    { width: 1440, height: 900 },
  );
});

test("an ask beside the list, two Settings pages, then Settings closed: the ask is made once, beside the list at once (#54540 M1)", skip, async (t) => {
  await withApp(t,
    async (app) => {
      // One Back at a time: Settings' own list draws the one that closes it only while the sidebar header's is off
      // screen (`headerBackShown`). Put off screen here, so the close is pressed as drawn, whatever width hides it.
      await app.run(`(document.head.append(Object.assign(document.createElement("style"), { textContent: "header.sh > .sh-back { display: none !important }" })), true)`);
      const s = await askBeside(app);
      await app.run(`document.querySelector('.main.akn li[data-ask-id="${s.ask}"] > .ar').click()`);
      const beside = `list/${s.ask}/${s.ask}`;
      await app.until(`${BESIDE} === ${J(beside)}`, 15_000);
      for (const area of ["notifications", "models"]) {
        await app.run(`__pill.go(${J({ project: null, screen: { kind: "settings-page", area } })})`);
        await app.until(`location.hash.includes(${J(area)}) && !!document.querySelector('.main.us-main') && !document.querySelector('.main.akv')`, 15_000);
      }
      const close = `document.querySelector('.us-side .us-side-name button.u-ib')`;
      await app.until(`${close}?.getAttribute("aria-label") === "Back to Book the van"`, 10_000);
      await new Promise((r) => setTimeout(r, 400));
      // Every ask and list made from here on, and every state the pane is left in by a change of the page.
      await app.run(`(() => {
        const made = window.__made = { asks: 0, lists: 0, seen: [] };
        const have = new WeakSet();
        const note = () => {
          for (const [sel, k] of [['.main.akv', 'asks'], ['.main.akn', 'lists']]) for (const el of document.querySelectorAll(sel)) if (!have.has(el)) { have.add(el); made[k]++; }
          const v = ${BESIDE};
          if (made.seen[made.seen.length - 1] !== v) made.seen.push(v);
        };
        note();
        new MutationObserver(note).observe(document.body, { subtree: true, childList: true, attributes: true });
        return true;
      })()`);
      await app.run(`${close}.click()`);
      await app.until(`${BESIDE} === ${J(beside)}`, 10_000);
      await new Promise((r) => setTimeout(r, 800));
      const made = await app.run(`__made`);
      assert.deepEqual(made, { asks: 1, lists: 1, seen: ["none", beside] }, J(made));
      // Settled where it was: the ask's own entry, the Inbox behind it.
      const at = await app.run(`({ hash: location.hash.includes(${J(s.ask)}), behind: __pillRoute.previousPlace()?.screen, shown: __pillShown.shownPreviousPlace()?.screen })`);
      assert.deepEqual(at, { hash: true, behind: { kind: "needs" }, shown: { kind: "needs" } }, J(at));
    },
    { width: 1440, height: 900 },
  );
});
