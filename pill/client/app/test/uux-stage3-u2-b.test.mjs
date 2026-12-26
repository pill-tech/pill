// Unified Web UX Stage 3, wave U2-B (UNIFIED_SPEC 7.2 and 7.3; slices T6 to T9, C1 to C8, N5, and U3-N1's note 1): the
// lineage's rows, its sentence, its fold and the panel's one saved choice; the lineage read; a sub-agent's run opened as
// a thread; the phone's "Lineage" screen; computer use's steps, notes, lease, live frames, forms and short-pane rule; the
// script approval card in a thread; and Dismiss's restore. The rules are pure (thread/lineage.ts, thread/cua.ts) and read
// here as they are; the parts that draw them are held to their words and their wiring by their source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");

const L = await load("thread/lineage");
const C = await load("thread/cua");

const node = (key, kind, state, children = [], more = {}) => ({ key, kind, name: key, who: "Sub-agent", state, at: 1, target: { kind: "none" }, children, under: 0, ...more });

// ── T6: one row for every kind, the sentence, the fold, what is in sight ──────────────────────────────────────────────

test("T6: one icon a kind, and only Failed, Stuck and Timed out take the fault colour", () => {
  for (const k of ["subagent", "helper", "made"]) assert.equal(L.LINEAGE_ICON[k], "i-fork", k);
  assert.equal(L.LINEAGE_ICON.screen, "i-laptop", "a sub-agent that uses the screen");
  for (const k of ["discussion", "up"]) assert.equal(L.LINEAGE_ICON[k], "i-bubble", k);
  for (const k of ["consult", "peer"]) assert.equal(L.LINEAGE_ICON[k], "i-users", k);
  assert.equal(L.LINEAGE_ICON.job, "i-term");
  assert.deepEqual([...L.FAULT_STATES].sort(), ["failed", "stuck", "timed_out"]);
  for (const [k, w] of Object.entries({ running: "Running", queued: "Queued", starting: "Starting", done: "Done", failed: "Failed", stuck: "Stuck", stopped: "Stopped", stopping: "Stopping", timed_out: "Timed out", waiting: "No reply yet", answered: "Answered", sent: "Sent", ended: "Ended", idle: "Idle", settled: "Settled" })) assert.equal(L.ROW_STATE[k], w, k);
});

test("T6: a row is read out as one name, and the control names what the thread started without drawing it", () => {
  assert.equal(L.rowName({ name: "Run the tests", who: "Sub-agent, Builder", state: "running" }), "Run the tests, Sub-agent, Builder, Running");
  assert.equal(L.controlName(0), "Lineage");
  assert.equal(L.controlName(6), "Lineage, 6 started");
});

test("T6: a branch with something live in it starts open, a settled one closed", () => {
  assert.equal(L.startsOpen(node("a", "helper", "done", [node("b", "made", "running")])), true);
  assert.equal(L.startsOpen(node("a", "helper", "running", [node("b", "made", "done")])), false);
  assert.equal(L.startsOpen(node("a", "helper", "done", [node("b", "made", "done", [node("c", "made", "stuck")])])), true);
});

test("T6: a level shows 8 rows at the top and 4 inside; what failed, then what runs, stays in sight up to 12 and 6", () => {
  const many = Array.from({ length: 40 }, (_, i) => node(`r${i}`, "subagent", i >= 30 && i < 33 ? "failed" : i >= 20 && i < 30 ? "running" : "done"));
  const top = L.shownRows(many, true);
  assert.equal(top.rows.length, 12);
  assert.equal(top.hidden, 28);
  assert.equal(top.rows.filter((r) => r.state === "failed").length, 3, "every failed row first");
  assert.equal(top.rows.filter((r) => r.state === "running").length, 9);
  const quiet = Array.from({ length: 10 }, (_, i) => node(`q${i}`, "subagent", "done"));
  assert.deepEqual(L.shownRows(quiet, true).rows.map((r) => r.key), quiet.slice(0, 8).map((r) => r.key));
  assert.equal(L.shownRows(quiet, false).rows.length, 4);
  assert.equal(L.shownRows(quiet, false, true).rows.length, 10, "Show N more shows them all");
  assert.equal(L.shownRows(quiet.slice(0, 8), true).hidden, 0);
});

test("T6: Started by of more than four rows shows the first, Show N more and the last two", () => {
  assert.deepEqual(L.chainShown([1, 2, 3, 4]), { first: [1, 2, 3, 4], hidden: 0, last: [] });
  assert.deepEqual(L.chainShown([1, 2, 3, 4, 5, 6]), { first: [1], hidden: 3, last: [5, 6] });
  assert.deepEqual(L.chainShown([1, 2, 3, 4, 5, 6], true).first, [1, 2, 3, 4, 5, 6]);
});

test("T6: three levels are drawn, and a third-level row that started something says N more inside", () => {
  assert.equal(L.LINEAGE_DEPTH, 3);
  assert.equal(L.moreInside(12), "12 more inside");
  const run = { id: "r1", task: "Top", model: null, state: "running", children: [{ id: "r2", task: "Two", model: null, children: [{ id: "r3", task: "Three", model: null, children: [{ id: "r4", task: "Four", model: null, children: [{ id: "r5", task: "Five", model: null }] }] }] }] };
  const n = L.runNode(run, "run:b1", "thr_1", null, 5, "running", 1);
  assert.deepEqual(n.target, { kind: "run", thread: "thr_1", project: null, run: "r1" });
  assert.equal(n.under, 4);
  const third = n.children[0].children[0];
  assert.equal(third.name, "Three");
  assert.deepEqual(third.children, [], "no fourth indent");
  assert.equal(L.underCount(third), 2, "what is under it is counted for its link");
});

// ── T6: the panel's one saved choice (ruling 10) ───────────────────────────────────────────────────────────────────────

test("T6: the panel is closed until opened; beside from 900px of host; over the pane under that only for that moment", () => {
  assert.equal(L.BESIDE, 900);
  assert.equal(L.PANEL_WIDTH, 320);
  const mode = (host, saved, visit, more = {}) => L.panelMode({ phone: false, host, saved, visit, ...more });
  assert.equal(mode(1440, false, false), "closed", "no width opens it");
  assert.equal(mode(1440, true, false), "beside", "a saved choice opens it in every thread");
  assert.equal(mode(899, true, false), "closed", "under 900 a saved choice waits, stepped aside");
  assert.equal(mode(899, true, false, { held: true }), "over", "with the focus in it, it stays over the pane");
  assert.equal(mode(899, false, true), "over");
  assert.equal(L.panelMode({ phone: true, host: 1440, saved: true, visit: true }), "closed", "the phone has no panel");
});

test("T6: only a person's own press saves or clears; a press without room or over the pane saves and clears nothing", () => {
  assert.deepEqual(L.pressPanel({ mode: "closed", host: 1200, saved: false, trusted: true }), { saved: true, visit: false });
  assert.deepEqual(L.pressPanel({ mode: "closed", host: 1200, saved: false, trusted: false }), { saved: false, visit: true }, "a script's press holds for that sample");
  assert.deepEqual(L.pressPanel({ mode: "closed", host: 899, saved: false, trusted: true }), { saved: false, visit: true });
  assert.deepEqual(L.pressPanel({ mode: "beside", host: 1200, saved: true, trusted: true }), { saved: false, visit: false }, "Hide lineage clears the choice");
  assert.deepEqual(L.pressPanel({ mode: "beside", host: 1200, saved: true, trusted: false }), { saved: true, visit: false });
  assert.deepEqual(L.pressPanel({ mode: "over", host: 899, saved: true, trusted: true }), { saved: true, visit: false }, "closing over the pane clears nothing");
});

test("T6: the host keeps the choice in the device's own store, and the address's /lineage saves nothing", () => {
  const lay = source("thread/ThreadLayout.tsx");
  assert.match(lay, /localStorage/);
  assert.match(lay, /PANEL_KEY/);
  assert.match(lay, /e\.isTrusted/);
  assert.match(lay, /addEventListener\("storage"/, "in any tab");
  assert.match(lay, /ResizeObserver/, "the host is measured, never the window");
  assert.match(lay, /setAttribute\("inert", ""\)/, "over the pane the pane is inert");
  assert.match(lay, /lnp-scrim/);
  assert.match(lay, /e\.key !== "Escape"/);
  assert.match(lay, /\[role="menu"\]/, "a menu or a sheet takes Escape first");
  const th = source("thread/Thread.tsx");
  assert.match(th, /visitOpen: \(\) => !phone\(\) && lineageAddr\(\)/);
  assert.match(th, /onVisitClosed: \(\) => void \(addressed\(\) && replacePlace\(withoutLineage\(\)\)\)/, "closing by hand takes /lineage off the address");
});

test("T6: the head keeps the title, the state word, the place badge, the Lineage control and More; no trail, list or outcome", () => {
  const th = source("thread/Thread.tsx");
  assert.doesNotMatch(th, /class="lin"|"lin kids"|aria-label="Started from here"|aria-label="Started from"/);
  assert.doesNotMatch(th, /function Started\(|function StartedLink\(|<Started |<Lineage id=/);
  assert.doesNotMatch(th, /screen: \{ kind: "outcome", id: str\(outcome\(\)!\.id\) \}/, "no outcome link in the head");
  assert.match(th, /<ExecWhere thread=\{row\(\)\}/);
  assert.match(th, /\{lineageControl\(\)\}\s*<Menu/, "the Lineage control, then More");
  assert.match(th, /aria-label=\{controlName\(shownLineage\(\)\.started\(\)\)\}/);
  assert.match(th, /aria-pressed=\{layout\.mode\(\) !== "closed" \? "true" : "false"\}/, "a toggle on the desktop");
  assert.match(th, /screen: \{ \.\.\.withoutLineage\(\)\.screen, lineage: true \}/, "the phone's control pushes the screen");
});

test("T6: a row is one target (a link to a thread, a button inside it) with one quiet disclosure, and nothing under it", () => {
  const row = source("thread/LineageRow.tsx");
  assert.match(row, /<a class="lnr-b" href=\{h\(\)\}/);
  assert.match(row, /<button\s+type="button"\s+class="lnr-b"/);
  assert.match(row, /aria-current=\{current\(\) \? "location" : undefined\}/);
  assert.match(row, /open\(\) \? "Hide what it started" : "Show what it started"/);
  assert.match(row, /aria-expanded=\{open\(\) \? "true" : "false"\}/);
  assert.match(row, /<span class="lnr-x" aria-hidden="true" \/>/, "a row without a disclosure keeps its room");
  assert.match(row, /moreInside\(underCount\(n\(\)\)\)/);
  assert.doesNotMatch(row.replace(/^\s*\/\/.*$/gm, ""), /Inspect|Focus|>\s*Stop\s*</);
  const lin = source("thread/Lineage.tsx");
  assert.match(lin, /Nothing started from here yet\./);
  assert.match(lin, /Started by/);
  assert.match(lin, />\s*Hide lineage\s*</);
  assert.match(lin, /<p class="lnb-pill q">Pill<\/p>/, "a thread Pill opened");
  assert.doesNotMatch(lin, /kind: "ask"/, "an ask has no row");
});

// ── T7: the lineage read ─────────────────────────────────────────────────────────────────────────────────────────────

test("T7: threads.index with descendant_of follows next_cursor, and the read gives deep counts", () => {
  const sync = source("sync.ts");
  assert.match(sync, /return threadsIndexed\(\{ descendant_of: thread \}\);/);
  assert.match(sync, /read<\{ threads\?: unknown\[\]; next_cursor\?: string \| null \}>\("threads\.index", \{ \.\.\.filter, limit: UNDER_PAGE/);
  assert.match(sync, /cursor = a\.next_cursor;/);
  const entry = (thread, parent, depth, more = {}) => ({ thread, project: null, state: "warm", status: "idle", registered_at: depth, lineage: { root: "A", parent, depth }, current: { title: thread }, role: { name: "builder" }, ...more });
  const under = ["B:A:1", "C:B:2", "D:C:3", "E:D:4", "F:E:5", "G:A:1"].map((s) => s.split(":")).map(([t, p, d]) => L.indexThread(entry(t, p, Number(d))));
  const kids = L.childrenByParent(under);
  assert.equal(L.countUnder("A", kids), 6);
  assert.equal(L.countUnder("B", kids), 4);
  const b = L.threadNode(under[0], kids, 1);
  assert.equal(b.under, 4);
  assert.equal(b.children[0].children[0].key, "thr:D", "three levels");
  assert.deepEqual(b.children[0].children[0].children, []);
  assert.equal(L.underCount(b.children[0].children[0]), 2, "counts are right for levels never opened");
  assert.equal(L.indexState({ state: "archived", status: "finished" }), "settled");
  assert.equal(L.indexState({ state: "running", status: "working" }), "running");
  assert.equal(L.indexThread({}), null);
});

test("T7: the read goes out when the lineage opens and again at most once a second on a watched change", () => {
  assert.equal(L.READ_EVERY_MS, 1000);
  const lin = source("thread/Lineage.tsx");
  assert.match(lin, /threadsUnder\(id\)/);
  assert.match(lin, /i\.open\(\) \?/);
  assert.match(lin, /READ_EVERY_MS - since/);
});

// ── T8: a sub-agent's run, opened as a thread ─────────────────────────────────────────────────────────────────────────

test("T8: the inspector dialog is gone, and Open thread opens the run at …/in/<run>", () => {
  assert.equal(existsSync(resolve(SRC, "thread/SubagentInspector.tsx")), false);
  const th = source("thread/Thread.tsx");
  assert.doesNotMatch(th, /SubagentInspector|inspectedNow|setInspecting/);
  assert.match(th, /onInspect=\{openRun\}/);
  assert.match(th, /screen: \{ kind: "thread", id: props\.id, run: runAddress\(at, i\.target\) \}/);
  assert.doesNotMatch(source("thread/SubagentCard.tsx"), /opensDialog\n/, "no card says a dialog opens");
});

test("T8: the run's screen: Back to what started it, its task as the title, Asked by first, no Try again, Stop or composer", () => {
  const th = source("thread/Thread.tsx");
  const view = th.slice(th.indexOf("function RunView("), th.indexOf("export function ThreadPane("));
  // Back says where it goes: the screen the run was opened from, else what started it (spec #31374).
  assert.match(view, /aria-label=\{backSays\(\)\}/);
  assert.match(view, /return !prev \|\| isParentRun\(prev\) \? `Back to \$\{parentName\(\)\}` : backLabelFor\(prev, liveNames\);/);
  assert.match(view, /\{run\(\)\.task \|\| "Sub-agent"\}/);
  assert.match(view, /`Asked by \$\{parentName\(\)\}`/);
  assert.match(view, /The start of this trace was not kept\./);
  assert.match(view, /This turn failed\./);
  assert.match(view, /It was stopped\./);
  assert.doesNotMatch(view, /Try again|<Composer|Stop this turn|>\s*Stop\s*</);
  assert.doesNotMatch(view, /<Menu\b/, "no More: it would hold nothing");
  assert.match(th, /export const RUN_REFRESH_MS = 800;/);
  assert.match(view, /setInterval\(load, RUN_REFRESH_MS\)/, "read again every 800 ms while it runs");
  // An address the thread does not hold opens the thread itself, once older pieces are read to its start (P2-4).
  assert.match(th, /return w\.more \? `more:\$\{w\.after\}` : "none";/);
  assert.match(th, /if \(look\.startsWith\("more:"\)\) more\(\);\s*else if \(look === "none"\) replacePlace\(/);
});

test("T8: the run an address names is found in the turns, the card's own or one in its tree", async () => {
  // runAt and runAddress are the pane's: read by their source, as the pure parts of a .tsx are not loaded here.
  const th = source("thread/Thread.tsx");
  assert.match(th, /return target \?\? block\.run\.id \?\? `blk:\$\{block\.key\}`;/);
  assert.match(th, /const f = findRun\(b\.run, address\);/);
});

// ── T9: the phone's Lineage screen ───────────────────────────────────────────────────────────────────────────────────

test("T9: one pushed screen, Lineage, its Back named Back to and the thread's title; a row inside steps back first", () => {
  const scr = source("thread/LineageScreen.tsx");
  assert.match(scr, /aria-label=\{`Back to \$\{props\.title\}`\}/);
  assert.match(scr, />\s*Lineage\s*</);
  assert.match(scr, /onShow=\{props\.onShow\}/);
  assert.doesNotMatch(scr, /localStorage|PANEL_KEY/, "the phone saves no choice");
  const th = source("thread/Thread.tsx");
  assert.match(th, /<Show when=\{phone\(\) && lineageAddr\(\)\}>\s*<LineageScreen/);
  // The thread steps back, and shows what the row names only once the address no longer names the lineage, a task
  // and a frame on (P1-1 RC-2): a sheet it opens never sees that step back as an address change that closes it.
  assert.match(th, /onShow=\{showFromLineageScreen\}/);
  assert.match(th, /fromLineageScreen = \{ target, from \};\s*goBack\(/);
  assert.match(th, /createEffect\(lineageAddr, \(open\) => \{[\s\S]*?if \(open \|\| !next\) return;[\s\S]*?setTimeout\(\(\) => requestAnimationFrame\(\(\) => showFromLineage\(next\.target, next\.from\)\), 0\);/);
});

// ── C1, C2: steps and notes ──────────────────────────────────────────────────────────────────────────────────────────

const T = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const act = (seq, id, status, more = {}) => ({ seq, at: seq, entry: { kind: "cua_action", action: { action_id: id, thread_id: T, tool: "click", kind: "click", summary: `Clicked ${id}`, app_name: "Atlas", status, started_at: seq, ...more } } });
const lease = (seq, state, more = {}) => ({ seq, at: seq, entry: { kind: "cua_lease", lease: { thread_id: T, state, at: seq, ...more } } });

test("C1: each step is read once, as its newest entry says it; another thread's never", () => {
  const r = C.readCua([act(1, "a", "running"), act(2, "a", "completed", { duration_ms: 400 }), act(3, "b", "failed", { error: "Not allowed", error_kind: "missing_permission" }), act(4, "x", "running", { thread_id: "thr_other" })], T);
  assert.deepEqual(r.steps.map((s) => [s.id, s.status]), [["a", "completed"], ["b", "failed"]]);
  assert.equal(r.steps[0].end, 401);
  const item = C.stepItem(r.steps[0]);
  assert.equal(item.kind, "action");
  assert.equal(item.state, "done");
  assert.equal(item.key, "cua:a");
  assert.equal(C.isCuaItem(item), true);
  assert.equal(r.steps[r.steps.length - 1].status, "failed", "the newest step, failed: the recovery card's (Thread.tsx)");
});

test("C1: steps are laid into their turn by time as one work fold; a step before any turn of the agent's has no place", () => {
  const turn = (at, live = false) => ({ kind: "ag", key: `s${at}`, at, live, blocks: [{ kind: "text", key: `t${at}`, text: "hi", open: false, at, end: at }] });
  const steps = C.readCua([act(12, "a", "completed"), act(13, "b", "completed"), act(1, "z", "completed")], T).steps;
  const out = C.withCua([turn(10)], steps, []);
  const work = out[0].blocks.filter((b) => b.kind === "work");
  assert.equal(work.length, 1);
  assert.deepEqual(work[0].items.map((i) => i.key), ["cua:a", "cua:b"]);
  assert.equal(work[0].open, false, "a finished turn folds its steps");
  assert.equal(out[0].blocks[0].kind, "text", "after what came before it");
});

test("C2: a stop for this turn and a driver that did not start are notes in the flow", () => {
  const r = C.readCua([lease(1, "active"), lease(2, "stopped_by_user"), act(3, "d", "failed", { error_kind: "unavailable" })], T);
  assert.deepEqual(r.notes.map((n) => n.text), ["Computer use stopped for this turn", "Computer use couldn't start"]);
  assert.equal(r.lease.state, "stopped_by_user");
  const turn = { kind: "ag", key: "s0", at: 0, live: false, blocks: [] };
  assert.deepEqual(C.withCua([turn], [], r.notes)[0].blocks.map((b) => [b.kind, b.text]), [["note", "Computer use stopped for this turn"], ["note", "Computer use couldn't start"]]);
});

test("C1: a computer step is a work line with a laptop, opened for its kept picture and why it failed", () => {
  const th = source("thread/Thread.tsx");
  assert.match(th, /step\(\) \? "i-laptop"/);
  assert.match(th, /<Show when=\{props\.step\.thumb\}>/);
  assert.match(th, /return keepTurns\(was, withCua\(withOwnModels\(read\([^;]*\), cuaRead\(\)\.steps, cuaRead\(\)\.notes\)\);/);
});

// ── C3: the wait line, the screen line and the stop for this turn ────────────────────────────────────────────────────

test("C3: the wait line, the screen line, and the two stops never mixed", () => {
  const r = C.readCua([lease(1, "queued", { position: 2, holder_thread_id: "thr_h" })], T);
  assert.deepEqual(r.lease, { state: "queued", position: 2, holder: "thr_h", at: 1 });
  assert.equal(C.waitLine("Checkout redesign", 2), "Checkout redesign is using it, #2 in queue");
  assert.equal(C.screenLine("Mac Studio", false), "Using the screen on Mac Studio");
  assert.equal(C.screenLine("Mac Studio", true), "Using the screen");
  assert.equal(C.STOP_CUA, "Stop computer use");
  const th = source("thread/Thread.tsx");
  assert.match(th, /send\("thread\.cua_stop", \{ thread: props\.id \}\)/);
  assert.match(th, />\s*Cancel wait\s*</);
  // "Stop" at the live end still ends the turn.
  assert.match(th, /aria-label="Stop this turn"/);
  assert.match(source("thread/stopping.ts"), /sendFn\("thread\.interrupt", \{ thread \}\)/);
  // The wait line's words are its live region, never the line that holds "Cancel wait".
  assert.match(th, /<span class="cua-wl-t" role="status">/);
  assert.doesNotMatch(th, /<p class="cua-wl" role=/);
});

test("C3, C5: a stop kept for a machine that is away reads Stopping, with CU's line under it, and does not come back", () => {
  assert.equal(C.stopWaitLine("Mac Studio"), "Mac Studio is offline. Computer use stops when it reconnects.");
  const th = source("thread/Thread.tsx");
  assert.match(th, /\(a\.output as Row \| undefined\)\?\.queued_offline\) return void setStopWaits\(true\)/);
  assert.match(th, /setTimeout\(\(\) => !stopWaits\(\) && setCuaStopping\(false\), RETRY_MS\)/);
});

// ── C4: the recovery card ────────────────────────────────────────────────────────────────────────────────────────────

test("C4: the recovery card names the driven machine and draws the shipped permission rows", () => {
  // Slice 6B: the card is the shared access panel, drawn for the driven machine; the panel draws the shared rows and
  // names that machine (`cua/access.ts` `phaseHead`, test/cua-ask-ui.test.mjs).
  const th = source("thread/Thread.tsx");
  assert.match(th, /import \{ CuaAccessPanel \} from "\.\.\/cua\/CuaAccessPanel";/);
  assert.match(th, /<CuaAccessPanel\s+id=\{`cua-rc-\$\{props\.id\}`\}\s+node=\{str\(node\(\)\?\.id\) \|\| cuaNodeId\(\)\}\s+mode="recovery"\s+here=\{hereMachine\(\)\}/);
  const panel = source("cua/CuaAccessPanel.tsx");
  assert.match(panel, /import \{ PermissionList \} from "\.\.\/settings\/PermissionRow";/);
  assert.match(source("cua/access.ts"), /export function permissionPress\(p: Rec\)/);
  assert.match(panel, /go\(settingsAt\("places", str\(props\.node\), "computer-use"\)\)/);
  assert.match(source("cua/access.ts"), /settings: "Computer use settings"/);
});

// ── C5: the live frame ───────────────────────────────────────────────────────────────────────────────────────────────

test("C5: the newest frame is drawn, an older seq is dropped, and no frame's age comes from the machine's clock", () => {
  const f = (seq, more = {}) => ({ thread_id: T, seq, timestamp_ms: 9e12, mime_type: "image/jpeg", data_base64: "AAAA", width: 10, height: 6, active_app: "Atlas", ...more });
  const one = C.nextFrame(null, f(3), T);
  assert.equal(one.seq, 3);
  assert.equal(one.src, "data:image/jpeg;base64,AAAA");
  assert.equal(C.nextFrame(one, f(3), T), null);
  assert.equal(C.nextFrame(one, f(2, { timestamp_ms: 9e13 }), T), null, "a later clock does not make an older frame newer");
  assert.equal(C.nextFrame(one, f(4), T).seq, 4);
  assert.equal(C.nextFrame(one, f(5, { thread_id: "thr_other" }), T), null);
  assert.doesNotMatch(source("thread/cua.ts").replace(/\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, ""), /timestamp_ms(?!:)/, "never read");
});

test("C5: the head keeps CU's words on every machine: the app in the head, Offline in the pill (A13)", () => {
  assert.equal(C.headOf("Atlas", "Mac Studio"), "Atlas");
  assert.equal(C.headOf("", "Mac Studio"), "Mac Studio");
  assert.equal(C.screenName("Mac Studio", false), "Mac Studio's screen");
  const pv = source("thread/CuaPreview.tsx");
  assert.match(pv, /props\.reconnecting \? "Reconnecting" : props\.offline \? "Offline" : ""/);
  assert.doesNotMatch(pv, /is offline"|` on \$\{props\.machine\}`/, "no head or pill names the machine");
  assert.match(pv, /onCuaPip\(/);
  assert.match(source("sync.ts"), /export function onCuaPip\(/);
  assert.match(readFileSync(resolve(SRC, "../../sync/src/engine.ts"), "utf8"), /case "cua_pip":/, "the worker hands the frame to the page");
  assert.match(source("thread/cua-preview.css"), /\.th\.pane\{isolation:isolate\}/);
});

// ── C6: forms and the short pane ─────────────────────────────────────────────────────────────────────────────────────

test("C6: the form is the pane's, and the short-pane rule counts 262px for a Tile, 316px while a stop waits", () => {
  // Without a measured gutter: the pane that gives a 768px column its 248px end gutter (216 + 16 + 16).
  assert.equal(C.TILE_GUTTER, 248);
  assert.equal(C.formFor({ pane: 1264, coarse: false, phone: false }), "tile");
  assert.equal(C.formFor({ pane: 1263, coarse: false, phone: false }), "wide");
  assert.equal(C.formFor({ pane: 1072, coarse: false, phone: false }), "wide", "1072px of pane leaves a 152px gutter: no Tile");
  assert.equal(C.formFor({ pane: 1400, coarse: true, phone: false }), "wide", "a coarse pointer has no Tile");
  assert.equal(C.formFor({ pane: 519, coarse: false, phone: false }), "narrow");
  assert.equal(C.formFor({ pane: 1400, coarse: false, phone: true }), "fold");
  // The stacked foot (two lines of the step over the stop) makes the Tile taller: 262px of room, 316px while a stop
  // waits, the Tile's exact height as drawn (#15755).
  assert.equal(C.TILE_ROOM, 262);
  assert.equal(C.TILE_ROOM_WAITING, 316);
  assert.equal(C.fits({ form: "tile", room: 262, stopWaits: false, coarse: false }), true);
  assert.equal(C.fits({ form: "tile", room: 261, stopWaits: false, coarse: false }), false);
  assert.equal(C.fits({ form: "tile", room: 315, stopWaits: true, coarse: false }), false);
  assert.equal(C.fits({ form: "tile", room: 316, stopWaits: true, coarse: false }), true);
  const narrow = C.NARROW_H + C.FOLD_MESSAGES;
  assert.equal(C.fits({ form: "narrow", room: narrow, stopWaits: false, coarse: false }), true);
  assert.equal(C.fits({ form: "narrow", room: narrow + 37, stopWaits: true, coarse: false }), false, "38px taller while a stop waits");
  assert.equal(C.fits({ form: "narrow", room: narrow + 41, stopWaits: true, coarse: true }), false, "42px on a coarse pointer");
  assert.equal(C.fits({ form: "fold", room: 240 + 200 + 39, stopWaits: true, coarse: true, foldH: 200 }), false, "a fold that leaves under 240px stays closed");
  // A session's bar under computer use's preview (Review 1 M4, #41005): 68px under the phone's fold (a 44px tap, its
  // 4px above and below and 8px under the rule and over the messages), the bar and the slot row's 8px gap elsewhere.
  assert.equal(C.liveBarH({ coarse: true, phone: true }), 68);
  assert.equal(C.liveBarH({ coarse: true, phone: false }), 60);
  assert.equal(C.liveBarH({ coarse: false, phone: false }), 48);
  // The session switch over the fold's picture: 8px and a tap.
  assert.equal(C.switchH({ coarse: true, phone: true }), 52);
  assert.equal(C.switchH({ coarse: false, phone: false }), 40);
  const pv = source("thread/CuaPreview.tsx");
  assert.match(pv, /aria-label="Minimize preview"/);
  assert.match(pv, /aria-label="Show preview"/);
});

test("C6 (Slice 5 QA): the Tile only where the end gutter holds it, 16px from the column and the edge; else Wide", () => {
  // 1440×900 Desktop Compact: a 220 to 284px sidebar leaves a 1156 to 1220px pane, a 194 to 226px gutter.
  for (const sidebar of [220, 252, 284]) {
    const pane = 1440 - sidebar;
    const gutter = (pane - 768) / 2;
    assert.equal(C.formFor({ pane, coarse: false, phone: false, gutter }), "wide", `1440×900, sidebar ${sidebar}px`);
  }
  // 1440×900 with the sidebar folded: the whole window gives the Tile its pane beside the 768 column (a 336px gutter).
  assert.equal(C.formFor({ pane: 1440, coarse: false, phone: false, gutter: (1440 - 768) / 2 }), "tile", "1440×900, sidebar folded");
  assert.equal(C.formFor({ pane: 1500, coarse: false, phone: false, gutter: 247 }), "wide", "a gutter under 248px");
  assert.equal(C.formFor({ pane: 1500, coarse: false, phone: false, gutter: 248 }), "tile");
  // The pane floor holds with a gutter too (Review 1, P1-1): 1264px is the first pane that gives a 768px column 248px.
  assert.equal(C.TILE_PANE, 1264);
  assert.equal(C.formFor({ pane: 1263, coarse: false, phone: false, gutter: 248 }), "wide", "1263px of pane");
  assert.equal(C.formFor({ pane: 1264, coarse: false, phone: false, gutter: 248 }), "tile", "1264px of pane");
  // Beside: 1440×900, a 284px sidebar, the lineage panel open (320px inside the thread). The gutter was measured while
  // the slot row was empty (half the 836px pane), and the window's edge lies past the panel (354px): never a Tile.
  assert.equal(C.formFor({ pane: 836, coarse: false, phone: false, gutter: C.usableGutter(418, 354) }), "wide", "beside the lineage panel");
  // Read in full: the thread at most 640px, the page's column beside it, the window's edge 616px away.
  assert.equal(C.formFor({ pane: 640, coarse: false, phone: false, gutter: C.usableGutter(320, 616) }), "wide", "beside a page read in full");
  assert.equal(C.formFor({ pane: 1400, coarse: true, phone: false, gutter: 316 }), "wide", "never on a coarse pointer");
  // A pane whose own box says more room than the window has: held to the room left to the viewport's end edge.
  assert.equal(C.usableGutter(260, 230), 230);
  assert.equal(C.usableGutter(260, undefined), 260);
  assert.equal(C.usableGutter(undefined, 300), 300);
  assert.equal(C.formFor({ pane: 1300, coarse: false, phone: false, gutter: C.usableGutter(266, 1.5) }), "wide", "the live 1.5px edge falls back");
  // Wide desktop (1920×1080 and up): the Tile's offset keeps 16px to the column and at least 16px to the edge.
  for (const [pane, sidebar] of [[1920 - 252, 252], [1920 - 284, 284], [2560 - 284, 284], [1264, 0]]) {
    const gutter = (pane - 768) / 2;
    assert.equal(C.formFor({ pane, coarse: false, phone: false, gutter }), "tile", `${pane}px pane beside a ${sidebar}px sidebar`);
    const end = C.tileEnd(gutter);
    assert.ok(end <= 0, "out past the column's end edge, never in");
    assert.equal(end, -232, "16px past the column: the Tile's 216px and the 16px gap");
    assert.equal(-end - C.TILE_W, 16, "16px to the reading column");
    const toEdge = gutter + end;
    assert.equal(toEdge, gutter - 232, "the rest of the gutter to the edge");
    assert.ok(toEdge >= 16, `${toEdge}px to the edge`);
  }
  assert.equal(C.tileEnd(248), -232);
  assert.equal(C.tileEnd(400), -232, "a wide gutter keeps the Tile by the column, never further out");
  assert.equal(C.tileEnd(100), -84, "a narrow gutter (never chosen) still keeps 16px to the edge");
  assert.equal(C.tileEnd(0), -0, "never a negative overlap");
  // The room to the viewport's end edge, as measureEnd reads it: the right edge, or the left in a right-to-left page.
  assert.equal(C.viewportEndRoom({ left: 479, right: 1246, width: 767 }, 1440, false), 194);
  assert.equal(C.viewportEndRoom({ left: 479, right: 1246, width: 767 }, 1440, true), 479);
  assert.equal(C.viewportEndRoom({ left: 194.6, right: 961.6, width: 767 }, 1440, false), 478, "whole pixels, floored");
  assert.equal(C.viewportEndRoom({ left: 0, right: 1500, width: 1500 }, 1440, false), 0, "never negative");
  assert.equal(C.viewportEndRoom({ left: 0, right: 0, width: 0 }, 1440, false), undefined, "a box not laid out says nothing");
  const pv = source("thread/CuaPreview.tsx");
  assert.match(pv, /formFor\(\{ pane: props\.pane, coarse: props\.coarse, phone: props\.phone, gutter: gutter\(\) \}\)/, "the measured gutter chooses the form");
  assert.match(pv, /usableGutter\(props\.gutter, toEnd\(\)\)/, "held to the viewport's end edge");
  assert.match(pv, /viewportEndRoom\(slot\.getBoundingClientRect\(\), vw, getComputedStyle\(slot\)\.direction === "rtl"\)/, "measured by the tested helper");
  assert.match(pv, /"inset-inline-end": `\$\{tileEnd\(gutter\(\) \?\? 0\)\}px`/);
  // The Tile's box holds its padding, and its foot stacks the step's line over the stop so the line reads whole.
  const css = source("thread/cua-preview.css");
  const rule = (sel) => {
    const at = css.indexOf(`${sel}{`);
    assert.ok(at >= 0, sel);
    return css.slice(at + sel.length + 1, css.indexOf("}", at));
  };
  assert.match(rule('.cua-pv[data-form="tile"]'), /box-sizing:border-box/);
  assert.match(rule('.cua-pv[data-form="tile"]'), /width:216px/);
  assert.match(rule('.cua-pv[data-form="tile"] .cua-ft2'), /flex-direction:column/);
  assert.match(rule('.cua-pv[data-form="tile"] .cua-ft2'), /align-items:stretch/);
  assert.match(rule('.cua-pv[data-form="tile"] .cua-ft2'), /gap:6px/);
  assert.match(rule('.cua-pv[data-form="tile"] .cua-line'), /white-space:normal/, "never cut to \"Used r…\"");
  assert.match(rule('.cua-pv[data-form="tile"] .cua-line'), /-webkit-line-clamp:2/, "two lines at most, so the short-pane rule holds");
  assert.match(pv, /<span class="cua-line one q" title=\{line\(\)\}>/, "the whole step in its title");
  assert.doesNotMatch(rule('.cua-pv[data-form="tile"]'), /max-width/);
  // The slot row stands on the thread's one reading rail (--th-x, #40067: no inset of its own, so a tablet or desktop
  // strip's edges are the transcript cards', the band's and the composer's, and its gutters are the column's); on the
  // phone the row runs edge to edge with no padding of its own, and the fold keeps the page's gutters and its 8px above
  // and below inside its rule, 12px over it opened (#15755, #41005: a 44px Stop never sits flush on the rule). A
  // session bar under computer use's fold keeps 8px under the rule and the page's gutters. The Tile's slot row still
  // collapses.
  assert.match(rule(".th>.th-slot"), /padding:8px 0(;|$)/);
  // Computer use's preview and a session's bar stacked in it keep 8px between them (never flush, #42152); the phone's
  // row keeps no gap of its own (the bar's own margins space it under the fold's rule).
  assert.match(rule(".th>.th-slot"), /row-gap:8px/);
  assert.match(rule(".phn .th>.th-slot"), /^padding:0;row-gap:0$/);
  assert.match(rule(".cua-fold"), /padding:8px var\(--phx,16px\)/);
  assert.match(rule(".cua-fold[data-open]"), /^padding-bottom:12px$/);
  assert.match(rule(".phn .th>.th-slot>.cua-bar.lsp"), /^margin:8px var\(--phx,16px\)$/);
  assert.match(rule('.th>.th-slot:has(>.cua-pv[data-form="tile"]):not(:has(>.cua-bar))'), /padding:0;min-height:0/, "collapses, unless a session's bar stands under the Tile");
  assert.match(rule('.cua-pv[data-form="tile"] .cua-stop'), /width:100%/);
});

test("C5 (Slice 5 QA): the phone fold names the machine once while no app is known", () => {
  // No frame yet: the head is the machine, so there is no second line, and the fold's name says it once.
  assert.equal(C.foldSecond(C.headOf("", "Studio Mac"), "Studio Mac", false), "");
  // An app is known: the machine is the second line.
  assert.equal(C.foldSecond(C.headOf("Safari", "Studio Mac"), "Studio Mac", false), "Studio Mac");
  // This computer, or no machine known: no second line.
  assert.equal(C.foldSecond("Safari", "Studio Mac", true), "");
  assert.equal(C.foldSecond("Computer use", "", false), "");
  const pv = source("thread/CuaPreview.tsx");
  assert.match(pv, /const second = \(\) => foldSecond\(head\(\), props\.machine, props\.here\)/);
  assert.match(pv, /<Show when=\{second\(\)\}>\s*<span class="one q">\{second\(\)\}<\/span>/, "the second line is the helper's");
  assert.match(pv, /aria-label=\{`\$\{head\(\)\}\$\{second\(\) \? `, \$\{second\(\)\}` : ""\}\./, "and so is the fold's name");
  assert.doesNotMatch(pv, /<Show when=\{!props\.here && props\.machine\}>/, "never the machine under a head that already names it");
});

// ── C7: the enlarged view ────────────────────────────────────────────────────────────────────────────────────────────

test("C7: the enlarged view is a plain dialog, not modal, that opens and closes by keyboard and gives the focus back", () => {
  const pv = source("thread/CuaPreview.tsx");
  assert.match(pv, /role="dialog"\s+aria-modal="false"/);
  assert.match(pv, /e\.key === "Escape" && big\(\)/);
  assert.match(pv, /opener\?\.isConnected && opener\.focus/);
  assert.match(pv, /aria-label=\{`Expand \$\{name\(\)\}`\}/);
});

// ── C8: "Hide preview", on this device only ──────────────────────────────────────────────────────────────────────────

test("C8: the choice to hide a thread's preview holds on this device and never reaches another", () => {
  const raw = C.withHidden(null, T, true);
  assert.equal(C.hiddenSet(raw).has(T), true);
  assert.equal(C.hiddenSet(C.withHidden(raw, T, false)).has(T), false);
  assert.equal(C.hiddenSet("not json").size, 0);
  const th = source("thread/Thread.tsx");
  assert.match(th, /localStorage\.setItem\(HIDDEN_KEY, next\)/);
  assert.match(th, /previewHidden\(\) \? "Show preview" : "Hide preview"/);
  assert.match(th, /<Show when=\{cuaActive\(\) && pipOn\(\)\}>\s*<MenuItem/, "only while this thread has the screen and the setting is on");
  assert.doesNotMatch(th, /send\("[a-z_.]*",[^)]*hidden/, "nothing on the wire");
});

// ── N5 and U3-N1 note 1 ──────────────────────────────────────────────────────────────────────────────────────────────

test("N5: a script approval in a thread answers through N4's card, the same answer as Needs you sends", () => {
  const card = source("asks/AskCard.tsx");
  assert.match(card, /scriptApproval\(ask\(\)\)/);
  assert.match(card, /<ScriptCard routine=\{props\.routine\} programs=\{props\.programs\}/);
  // #17930: the label gives way to the comment's upload while a file of it is on its way up.
  assert.match(card, /\{going\(\) \? NOTE_UPLOADING : "Approve and turn on"\}/);
  assert.match(card, />\s*Decline\s*</);
  const part = card.slice(card.indexOf("function ScriptPart("), card.indexOf("export function AskCard("));
  assert.match(part, /<button type="button" class="btn pri" disabled=\{busy\(\) \|\| going\(\)\} onClick=\{\(\) => void submit\("yes"\)\}>\s*\{going\(\) \? NOTE_UPLOADING : "Approve and turn on"\}/, "on from the start: only off while sending or a comment's file is going up");
  assert.match(part, /if \(busy\(\) \|\| going\(\)\) return;/);
  for (const gone of ["readingReason", "aria-disabled", "notRead", "readKey", "akv-scr", "Read the script to answer"]) assert.ok(!part.includes(gone), gone);
  assert.match(part, /\{question\(props\.part\) \|\| "Approve routine"\}/, "the heading's fallback");
  assert.match(part, /await answered\(props\.ask, pid\(\), \{ kind: verdict \}\);/);
  assert.match(part, /<Show when=\{why\(\)\}>\s*<p class="akq-er" role="alert">/, "a refusal (G14 and all) is still said");
});

test("U3-N1 note 1: Restore thread is sent whether or not anyone listens for its answer", () => {
  const d = source("asks/DismissAsk.tsx");
  assert.match(d, /const sent = restore\(props\.restore\);\s*props\.onRestore\?\.\(sent\.answer\);/);
  assert.doesNotMatch(d, /props\.onRestore\?\.\(restore\(/);
});

// ── Step 4: Review 1 (#10635) and Hive's audit (#10649) ─────────────────────────────────────────────────────────────

const css = (path) => readFileSync(resolve(SRC, path), "utf8");

test("P1-1: the frame's subscription and the stop's reset are keyed on memos, so a row or a step never clears them", () => {
  const pv = source("thread/CuaPreview.tsx");
  assert.match(pv, /const key = createMemo\(\(\) => \(active\(\) \? thread\(\) : null\)\);\s*createEffect\(\s*key,/);
  assert.doesNotMatch(pv, /createEffect\(\s*\(\) => \(active\(\) \? thread\(\) : null\)/, "never an effect on the raw getter");
  const th = source("thread/Thread.tsx");
  assert.match(th, /const stopKey = createMemo\(\(\) => `\$\{props\.id\}\|\$\{lease\(\)\?\.state \?\? ""\}`\);\s*createEffect\(stopKey,/);
  assert.doesNotMatch(th, /createEffect\(\s*\(\) => `\$\{props\.id\}\|\$\{lease\(\)/);
  // The hold itself is a memo compared by its words: a row that moves on without changing it wakes nothing.
  assert.match(th, /const lease = createMemo\(\(\) => \(settled\(\) \? null : holdOf\(leaseFromNode\(node\(\)\?\.computer_use, props\.id\), cuaRead\(\)\.lease\)\), \{ equals: \(a, b\) => JSON\.stringify\(a\) === JSON\.stringify\(b\) \}\);/);
  assert.match(th, /const cuaActive = createMemo\(\(\) => lease\(\)\?\.state === "active"\);/);
});

test("P1-2: the hold is read from the node row's lease, and from the window only where the row says nothing", () => {
  const T2 = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
  const cu = (lease) => ({ available: true, running: true, lease, permissions: {}, settings: {} });
  assert.deepEqual(C.leaseFromNode(cu({ holder: T2, since: 7, queued: [] }), T2), { state: "active", at: 7 });
  assert.deepEqual(C.leaseFromNode(cu({ holder: "thr_other", queued: ["thr_x", T2] }), T2), { state: "queued", position: 2, holder: "thr_other", at: 0 });
  assert.equal(C.leaseFromNode(cu({ holder: "thr_other", queued: [] }), T2), null, "the row says another holds it");
  assert.equal(C.leaseFromNode(cu({}), T2), null, "nobody holds it");
  assert.equal(C.leaseFromNode(undefined, T2), undefined, "a node row that says nothing");
  assert.equal(C.leaseFromNode({ available: true }, T2), undefined);
  // A session past the window: no lease entry in the pieces, and the row still says it holds the screen.
  const noEntry = C.readCua([], T2).lease;
  assert.equal(noEntry, null);
  assert.deepEqual(C.holdOf(C.leaseFromNode(cu({ holder: T2 }), T2), noEntry), { state: "active", at: 0 });
  assert.deepEqual(C.holdOf(undefined, { state: "active", at: 3 }), { state: "active", at: 3 }, "the window where the row says nothing");
  assert.deepEqual(C.holdOf(null, { state: "stopped_by_user", at: 4 }), { state: "stopped_by_user", at: 4 }, "a stop for this turn stays said");
  assert.equal(C.holdOf(null, { state: "active", at: 4 }), null, "the row's let-go wins over an old entry");
  // P2-A: a wait the node has not published yet (it publishes on an acquire, a release or a stop, never on entering
  // the queue): the transcript's queued stands over a row that does not list it yet, its place and holder kept.
  const waits = { state: "queued", position: 1, holder: "thr_other", at: 5 };
  assert.deepEqual(C.holdOf(C.leaseFromNode(cu({ holder: "thr_other", queued: [] }), T2), waits), waits, "a fresh wait before the row lists it");
  assert.deepEqual(C.holdOf(null, waits), waits);
  // Once the row lists it, the row's place wins (positions move as others leave).
  assert.deepEqual(C.holdOf(C.leaseFromNode(cu({ holder: "thr_other", queued: ["thr_x", T2] }), T2), waits), { state: "queued", position: 2, holder: "thr_other", at: 0 });
});

test("P1-3: the enlarged view lies over the slot row and the band only, measured from the slot row to the foot", () => {
  const c = css("thread/cua-preview.css");
  assert.match(c, /\.cua-big\{position:absolute;top:0;left:0;box-sizing:border-box;width:100%;/);
  assert.doesNotMatch(c, /\.cua-big\{[^}]*inset:44px 0 0/, "no fixed box that the slot row traps");
  const th = source("thread/Thread.tsx");
  // Review 2, P2-B: a hidden foot (no background group) has no offsetTop; the band ends at the scroller's foot.
  assert.match(th, /const footTop = foot\?\.offsetParent \? foot\.offsetTop : scroller\.offsetTop \+ scroller\.offsetHeight;/);
  assert.match(th, /const band = \{ left: -\(slotEl\?\.offsetLeft \?\? 0\), width, height: Math\.max\(0, footTop - slotTop\) \};/);
  assert.match(th, /band=\{paneRoom\(\)\.band\}/);
  assert.match(source("thread/CuaPreview.tsx"), /style=\{bigBox\(\) \? \{ left: `\$\{bigBox\(\)!\.left\}px`, width: `\$\{bigBox\(\)!\.width\}px`, height: `\$\{bigBox\(\)!\.height\}px` \} : undefined\}/);
});

test("P1 (owner, #15422): the enlarged view never opens on a band measured while the slot row was empty", () => {
  // The slot row measured on mount, empty (`:empty` hides it: offsetLeft 0), then the preview mounts as a Tile out of
  // flow at the centred reading column of a 1440px pane: the band kept from mount says left 0 and the pane's width.
  const pane = 1440;
  const column = 768;
  const slotLeft = (pane - column) / 2;
  const stale = { left: 0, width: pane, height: 640 };
  const box = (b) => ({ start: slotLeft + b.left, end: slotLeft + b.left + b.width });
  assert.ok(box(stale).end > pane, "the stale band runs past the pane's end edge: its head's Stop and close off screen");
  const fit = C.fitBand(stale, { slotLeft, pane });
  assert.deepEqual(fit, { left: -slotLeft, width: pane, height: 640 }, "left === -slotEl.offsetLeft");
  assert.deepEqual(box(fit), { start: 0, end: pane }, "zero horizontal overflow: from the pane's start edge to its end");
  // Beside a side panel: the pane is the width left of it, and the view never reaches over it.
  const beside = C.fitBand({ left: 0, width: 1440, height: 500 }, { slotLeft: 176, pane: 1120 });
  assert.deepEqual(beside, { left: -176, width: 1120, height: 500 });
  // A band measured right is kept as it is; none measured (no height) is none, and the slot row's box stands.
  assert.deepEqual(C.fitBand({ left: -336, width: 1440, height: 600 }, { slotLeft: 336, pane: 1440 }), { left: -336, width: 1440, height: 600 });
  assert.equal(C.fitBand({ left: 0, width: 1440, height: 0 }, { slotLeft: 336, pane: 1440 }), undefined);
  assert.equal(C.fitBand(undefined, { slotLeft: 336, pane: 1440 }), undefined);
  assert.deepEqual(C.fitBand(stale, undefined), stale, "the slot row not laid out yet: the band as measured");
  assert.ok(Object.is(C.fitBand({ left: 0, width: 390, height: 300 }, { slotLeft: 0, pane: 390 }).left, 0), "a slot row at the pane's edge starts at 0, never -0");
  assert.deepEqual(C.fitBand({ left: 0, width: 900, height: 300 }, { slotLeft: 2000, pane: 1440 }), { left: -1440, width: 900, height: 300 }, "never more than the pane to its start");

  // Wired: the thread measures again when the slot row resizes or the preview comes or goes, and as the view opens.
  const th = source("thread/Thread.tsx");
  assert.match(th, /if \(slotEl\) ro\.observe\(slotEl\);/, "the slot row is watched as the pane and the scroller are");
  assert.match(th, /const slotShown = createMemo\(\(\) => cuaActive\(\) && pipOn\(\) && !previewHidden\(\) && !covered\(\)\);\n\s*createEffect\(slotShown, \(\) => void queueMicrotask\(measurePane\)\);/);
  assert.match(th, /onBeforeExpand=\{measurePane\}/);
  const pv = source("thread/CuaPreview.tsx");
  assert.match(pv, /opener = from;\n(?:\s*\/\/.*\n)*\s*props\.onBeforeExpand\?\.\(\);\n\s*measureEnd\(\);\n\s*setBig\(true\);/, "measured before the view opens");
  assert.match(pv, /if \(slot\.offsetParent && slot\.offsetLeft !== slotLeft\(\)\) setSlotLeft\(slot\.offsetLeft\);/, "the slot row's place read live");
  // A finger: the preview under the open view is inert (covered, never tapped or focused), and its icon buttons take
  // the kit's tap size, so the view's close never shares its tap area with the stop beside it.
  assert.match(pv, /class="cua cua-pv"[^>]*inert=\{big\(\) \? true : undefined\}/);
  assert.match(pv, /setBig\(false\);\n\s*if \(byHand\) flush\(\);/, "drawn again before the focus goes back, from the member's own close alone");
  assert.match(pv, /createEffect\(holding, \(on\) => void \(!on && big\(\) && closeBig\(false\)\)\);/, "never flushed from the lease's end (an effect)");
  assert.match(css("thread/cua-preview.css"), /@media \(pointer:coarse\)\{[^\n]*\.cua \.ib,\.cua-big \.ib\{width:var\(--u-tap,44px\);height:var\(--u-tap,44px\)/);
  assert.match(pv, /const bigBox = \(\) => fitBand\(props\.band, slotLeft\(\) === undefined \? undefined : \{ slotLeft: slotLeft\(\)!, pane: props\.pane \}\);/);
});

test("P1-4: a run's screen draws its Back on both frames", () => {
  // Where the sidebar's own Back is not beside it (`detailBack`'s `.bk-on`, #38479).
  assert.match(css("design/app.css"), /\.th \.bk\.bk-on\{display:inline-grid\}/);
  assert.doesNotMatch(css("thread/thread-lineage.css"), /\.th-run>\.bk/, "never forced on");
  assert.match(css("design/app.css"), /\.th \.bk\{display:none\}/, "the rule it answers");
});

test("P2-1: the head holds two tools; Copy thread ID, Terminal, Snooze and Settle are in More on both frames", () => {
  const th = source("thread/Thread.tsx");
  assert.doesNotMatch(th, /<CopyIdButton|<SnoozeMenu|aria-label="Settle"|aria-label="Terminal"/);
  assert.match(th, /<Show when=\{!isolated\(\) && !terminalOffered\(\)\}>\s*<MenuItem class="mi" value="terminal">/, "Terminal only where the hub has no Terminal screen");
  assert.match(th, /<Show when=\{!settled\(\)\}>\s*<Show when=\{wake\(\)\}>/);
  assert.match(th, /value="copy">\s*Copy thread ID/);
});

test("P2-2: the room going with the focus in the panel keeps it over the pane, read before the width is written", () => {
  const lay = source("thread/ThreadLayout.tsx");
  assert.match(lay, /const measured = \(width: number\) => \{\s*if \(width < BESIDE && untrack\(mode\) === "beside" && focusIn\(\)\) setHeld\(true\);\s*setHost\(width\);/);
  assert.match(lay, /new ResizeObserver\(\(\) => measured\(el\.clientWidth\)\)/);
  assert.equal(L.panelMode({ phone: false, host: 800, saved: true, visit: false, held: true }), "over");
});

test("P2-3: rows are ordered and timed by when each thread was started, never by when it last worked", () => {
  const lin = source("thread/Lineage.tsx");
  assert.match(lin, /at: read\?\.at \|\| 0,/);
  assert.doesNotMatch(lin, /running_since|last_at/);
  assert.match(lin, /at: above\(\)\.get\(a\.id\) \?\? 0,/, "Started by, from the ancestors' read");
  assert.match(source("sync.ts"), /threadsIndexed\(\{ ancestor_of: thread \}\)/);
});

test("P2-5: no lineage or computer use target writes 32px; each takes the kit's tap size", () => {
  for (const f of ["thread/thread-lineage.css", "thread/cua-preview.css"]) assert.doesNotMatch(css(f).replace(/var\(--u-tap,32px\)/g, ""), /\b32px\b/, f);
  assert.match(css("thread/thread-lineage.css"), /\.lnr-x\{display:grid;place-items:center;width:var\(--u-tap,32px\);height:var\(--u-tap,32px\)/);
});

test("P2-6: a browser and a phone are never this computer; the desktop app on the hub's machine is", () => {
  const at = { node: "nod_a", localNode: "nod_a" };
  assert.equal(C.isThisComputer({ phone: false, desktop: false, ...at }), false, "a browser runs no node");
  assert.equal(C.isThisComputer({ phone: true, desktop: true, ...at }), false);
  assert.equal(C.isThisComputer({ phone: false, desktop: true, ...at }), true);
  assert.equal(C.isThisComputer({ phone: false, desktop: true, node: "nod_b", localNode: "nod_a" }), false);
  assert.equal(C.isThisComputer({ phone: false, desktop: true, node: "", localNode: "" }), false);
  // One live read for every place that asks (`thread/thisComputer.ts`): the thread's card passes its node.
  assert.match(source("thread/Thread.tsx"), /const hereMachine = useThisComputer\(\(\) => str\(node\(\)\?\.id\)\);/);
  assert.match(source("thread/thisComputer.ts"), /isThisComputer\(\{ phone: phone\(\), desktop, node: node\(\), localNode: str\(workspaces\(\)\[0\]\?\.local_node\) \}\)/);
});

test("Minors: memos for the T7 read, the inert pane and the run's interval; one control each; Back steps back; keyed run", () => {
  assert.match(source("thread/Lineage.tsx"), /const readKey = createMemo\(/);
  const lay = source("thread/ThreadLayout.tsx");
  assert.match(lay, /const over = createMemo\(\(\) => props\.layout\.mode\(\) === "over"\);/);
  assert.match(lay, /control: \(el, run\) => void \(run \? \(controls\.run = el\) : \(controls\.head = el\)\)/);
  assert.match(lay, /c\?\.isConnected && c\.offsetParent !== null/);
  const th = source("thread/Thread.tsx");
  assert.match(th, /const running = createMemo\(live\);\s*createEffect\(running,/);
  // Unified Back (#31374): a run's Back goes where it was opened from (origin first), else up to its parent, written
  // over its entry; its words say which.
  assert.match(th, /\(\{ project, screen: \{ kind: "thread", id: props\.thread, \.\.\.\(up \? \{ run: up \} : \{\}\) \} \}\);/);
  // Off the phone the lineage panel is latched by its visit, so the header's Back goes straight up with it open (#36323 M2).
  assert.match(th, /const back = \(\) => void goBack\(parentPlace\(\)\);/);
  assert.doesNotMatch(th, /lineageOpen\(\) \? ownPlace\(\)/);
  assert.match(th, /!prev \|\| isParentRun\(prev\) \? `Back to \$\{parentName\(\)\}` : backLabelFor\(prev, liveNames\)/);
  assert.match(th, /<Show when=\{runNow\(\) && !\(phone\(\) && lineageAddr\(\)\) \? runParam\(\) : null\} keyed>/);
  assert.match(th, /control=\{lineageControl\(true\)\}/);
  // RunView's up-place (#36323 M1): said again only when what it says changes, a memo kept by its four values.
  assert.match(th, /\{ equals: \(a, b\) => a === b \|\| \(!!a && !!b && a\.project === b\.project && a\.lineage === b\.lineage && a\.run === b\.run && a\.name === b\.name\) \}/);
  assert.match(th, /createEffect\(upSaid, \(up\) => \{/);
  // Every Back with nothing behind it climbs straight up from the run's screen, `/lineage` in the address or not (#49607):
  // said while shown, its parent run named by its task, both taken back on its way out.
  assert.match(th, /createEffect\(upSaid, \(up\) => \{\s*if \(!up\) return;\s*const at: Place = [^\n]*;\s*setUpPlace\(parentIn\(up\.project, up\.run\), at\);\s*const unname = up\.run \? nameRun\(props\.thread, up\.run, up\.name\) : undefined;\s*return \(\) => \{\s*setUpPlace\(null, at\);\s*unname\?\.\(\);\s*\};\s*\}\);/);
  assert.doesNotMatch(th, /if \(!up\.lineage\) setUpPlace/);
  // A thread's `/lineage` off the phone (#49607): ThreadPane says its project (or Home) is above it, never from the
  // second pane, and takes it back on its way out.
  assert.match(th, /const threadLineageUp = createMemo\(\s*\(\) => \{\s*if \(secondPane\(\) \|\| phone\(\)\) return null;/);
  // Its own thread's lineage with no run, kept by the project alone: dropping `!s.run` or the equality fails here (#49726 m-1).
  assert.match(th, /if \(secondPane\(\) \|\| phone\(\)\) return null;\s*const \{ project, screen: s \} = shownPlace\(\);\s*return s\.kind === "thread" && s\.id === props\.id && !!s\.lineage && !s\.run \? \{ project \} : null;/);
  assert.match(th, /\{ equals: \(a, b\) => a === b \|\| \(!!a && !!b && a\.project === b\.project\) \}/);
  assert.match(th, /createEffect\(threadLineageUp, \(up\) => \{\s*if \(!up\) return;\s*const at: Place = \{ project: up\.project, screen: \{ kind: "thread", id: props\.id, lineage: true \} \};\s*setUpPlace\(\{ project: up\.project, screen: \{ kind: "none" \} \}, at\);\s*return \(\) => \{\s*setUpPlace\(null, at\);\s*\};\s*\}\);/);
  // Only this screen's own run (#36323 M3): the keyed Show's address, never any run of the thread.
  assert.match(th, /s\.kind === "thread" && s\.id === props\.thread && s\.run === props\.address \? s : null/);
  assert.match(th, /\{\(address\) => <RunView thread=\{props\.id\} address=\{address\}/);
  assert.match(th, /str\(run\(\)\.state\) === "stopped"\) return \{ bad: false, text: "It was stopped\."/);
  // Slice 6B: the recovery card's rows are the shared access panel's (`cua/access.ts`, `cua/CuaAccessPanel.tsx`).
  assert.match(source("cua/access.ts"), /CUA_PERMISSIONS\[kitId\]\?\.name \?\? wireName\(id\)/, "Screen Recording, as the row's own words");
  assert.match(source("cua/CuaAccessPanel.tsx"), /\(\) => say\(fallback\)/, "a send that throws is said, never lost");
  assert.match(th, /aria-disabled=\{cuaStopping\(\) \? "true" : undefined\}[^>]*onClick=\{\(\) => !cuaStopping\(\) && cuaStop\(\)\}>\s*Cancel wait/, "Cancel wait keeps the focus");
});

test("T5 residual (#10591): an opened line reads words, tags, files; its time describes the fold and is no part of its name", () => {
  const th = source("thread/Thread.tsx");
  assert.match(th, /<Show when=\{!props\.filesLast\}>\{carried\(\)\}<\/Show>/);
  assert.match(th, /<Show when=\{props\.filesLast\}>\{carried\(\)\}<\/Show>/);
  assert.match(th, /files=\{props\.turn\.files\} filesLast \/>/);
  assert.equal((th.match(/aria-describedby=\{`\$\{body\(\)\}-at`\}/g) ?? []).length, 2, "the hub's line and another thread's");
  const tools = css("design/thread-tools.css");
  assert.match(tools, /\.th \.sys\.act \.sys-at\{display:contents\}/);
  assert.match(tools, /@media \(pointer:coarse\)\{\.th \.sys-body :is\(\.acb,\.mnt\)\{display:inline-flex;align-items:center;min-height:var\(--u-tap,44px\)\}\}/);
  assert.match(css("design/thread-unified.css"), /@container \(max-width:520px\)\{\.th \.sys\.act \.sys-ts\{display:none\}\}/, "520px or less");
});
