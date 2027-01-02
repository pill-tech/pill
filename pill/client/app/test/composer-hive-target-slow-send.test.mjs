// A project's new discussion shows where it will really run, and a slow send over an open line is not called a fault.
//
// Fix A (thread/execLocation.ts `projectHiveRole`, thread/Composer.tsx `where`): every member-started discussion in a
// project runs as the project's Hive (record/src/may.rs `project_role`, reduce/run.rs), so a new discussion inherits
// Hive's target before the project's; where the project's discussions are set to start (`discussion_target`, the
// picker's `home`) still comes first. An open thread keeps its own role; Home has no Hive.
//
// Fix B (thread/slowSend.ts, thread/Composer.tsx): a new thread's first message with no answer after 10s says
// "still sending" calmly while the line is open, and that it cannot reach the hub once the line drops or 45s pass.

import { test, mock } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const targetsJs = ts
  .transpileModule(readFileSync(resolve(here, "../../sync/src/targets.ts"), "utf8"), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } })
  .outputText.replace(/^export /gm, "")
  .replace(/^import .*$/gm, "");
const X = await load("thread/execLocation", { "@pill/sync": targetsJs });
const S = await load("thread/slowSend");
const P = await load("thread/pendingCreate");
const composer = readFileSync(resolve(here, "../src/thread/Composer.tsx"), "utf8");

const PRJ = "prj_01JD0000000000000000000001";
const OTHER = "prj_01JD0000000000000000000002";
const MAC = "node:nod_01JD0000000000000000000001";
const role = (id, project, more = {}) => ({ id, name: "Hive", scope: { kind: "project", project }, ...more });
const hive = role("rol_hive", PRJ, { project_role: "hive", target: MAC });
const workhorse = role("rol_work", PRJ, { name: "workhorse", target: "sandbox:sbx_boat" });
const otherHive = role("rol_other", OTHER, { project_role: "hive", target: "vm:nod_x" });
const workspaceHive = { id: "rol_ws", name: "Hive", scope: { kind: "workspace" }, target: "node:nod_ws" };
const roles = [workspaceHive, otherHive, workhorse, hive];
const workspace = { default_target: "sandbox:auto-ws" };

// ------------------------------------------------------------ Fix A

test("projectHiveRole: the project's own Hive, by its project role and scope", () => {
  assert.equal(X.projectHiveRole(roles, PRJ)?.id, "rol_hive");
  assert.equal(X.projectHiveRole(roles, OTHER)?.id, "rol_other");
  assert.equal(X.projectHiveRole(roles, "prj_none"), null, "a project with no roles read has none");
  assert.equal(X.projectHiveRole(roles, null), null, "Home has no Hive");
  assert.equal(X.projectHiveRole(roles, ""), null);
  assert.equal(X.projectHiveRole([], PRJ), null, "roles not read yet: none");
});

test("projectHiveRole: only its project role says it, as the hub reads it (record/src/may.rs project_role)", () => {
  // Minor 1 (hub parity): a role merely named Hive, with no project role, is not the project's Hive.
  const named = role("rol_named", PRJ, { name: "hive", target: "vm:nod_named" });
  assert.equal(X.projectHiveRole([named], PRJ), null, "named Hive, no project role: none");
  assert.equal(X.projectHiveRole([named, workhorse], PRJ), null);
  assert.equal(X.projectHiveRole([role("rol_cap", PRJ, { name: "Hive" })], PRJ), null, "whatever its case");
  const lead = role("rol_lead", PRJ, { name: "lead", project_role: "lead" });
  assert.equal(X.projectHiveRole([named, lead], PRJ), null);
  // The one with the project role is, whatever its name.
  assert.equal(X.projectHiveRole([named, role("rol_coord", PRJ, { name: "coordinator", project_role: "hive" })], PRJ)?.id, "rol_coord");
  // Never another project's or the workspace's, whatever the name or project role.
  assert.equal(X.projectHiveRole([workspaceHive, role("rol_o", OTHER), { ...workspaceHive, id: "rol_wsh", project_role: "hive" }], PRJ), null);
  // So a new discussion in a project with only a role named Hive inherits the project's target.
  const project = { id: PRJ, target: "sandbox:auto" };
  assert.equal(X.inheritedTarget({ role: X.projectHiveRole([named], PRJ), project, workspace }), "sandbox:auto");
});

test("new discussion: Hive's local node, not the project's sandbox", () => {
  const project = { id: PRJ, target: "sandbox:auto", discussion_target: null };
  const got = X.inheritedTarget({ role: X.projectHiveRole(roles, PRJ), project, workspace });
  assert.equal(got, MAC);
});

test("new discussion: Hive with no target falls back to the project's, then the workspace's", () => {
  const bare = role("rol_hive", PRJ, { project_role: "hive" });
  assert.equal(X.inheritedTarget({ role: X.projectHiveRole([bare], PRJ), project: { id: PRJ, target: "sandbox:auto" }, workspace }), "sandbox:auto");
  assert.equal(X.inheritedTarget({ role: X.projectHiveRole([bare], PRJ), project: { id: PRJ }, workspace }), "sandbox:auto-ws");
  assert.equal(X.inheritedTarget({ role: null, project: { id: PRJ }, workspace: {} }), "");
});

test("Composer: the project's discussion target (home) still comes before Hive's, and an open thread keeps its role", () => {
  // `where()`: Hive's target is inherited only by a new discussion; `home` (the project's discussion target) is
  // passed beside it, and the picker shows `home` first while nothing is picked.
  assert.match(composer, /inheritedTarget\(\{\s*role: runsAs\(\),/);
  assert.match(composer, /if \(!props\.thread\) return hiveRole\(\);/);
  // `home` for a new discussion until something is picked (an open thread's, just sent too, is on its drawn row:
  // predict.ts draws the project's discussion target).
  assert.match(composer, /fresh: started, inherited, home: picked\(\) \? null : discussionTarget\(\) \};/);
  assert.match(composer, /const hiveRole = \(\) => \(!props\.thread && props\.project \? projectHiveRole\(roles\(\), props\.project\) : null\);/);
  // An open thread as a worker (not Hive): its own role's target, never the project's Hive's.
  assert.equal(X.inheritedTarget({ role: workhorse, project: { id: PRJ, target: "sandbox:auto" }, workspace }), "sandbox:sbx_boat");
  // Home: no project, no Hive; the workspace's.
  assert.equal(X.inheritedTarget({ role: X.projectHiveRole(roles, null), project: undefined, workspace }), "sandbox:auto-ws");
});

// ------------------------------------------------------------ Wave LAT-B: no wrong place flashed on Send

// A project whose tasks run in a cloud sandbox and whose Hive is pinned to a machine (as live on hub.tail).
const NODES = [{ id: "nod_01JD0000000000000000000001", name: "Mac" }];
const PROJECT = { id: PRJ, target: "sandbox:auto", discussion_target: null };
const WS = { sandbox_providers: [{ id: "sbx_boat", kind: "integrated", plugin: "boat.dev", name: "boat.dev" }] };
const badge = (thread) =>
  X.resolveExecLocation({ thread, role: X.effectiveThreadRole(thread, PRJ, roles), project: PROJECT, workspace: WS, nodes: NODES, places: [] });
/** As `predict.ts` draws a member's new discussion before the hub answers (`rev` 0, no role named). */
const predicted = (more = {}) => ({ id: "thr_new", project: PRJ, role: null, target: null, place: null, node: null, state: "asleep", origin: { kind: "member", member: "mem_me" }, parent: null, rev: 0, created_rev: 0, ...more });

test("effectiveThreadRole: a member's predicted discussion runs as its project's Hive", () => {
  assert.equal(X.isPredictedMemberDiscussion(predicted()), true);
  assert.equal(X.effectiveThreadRole(predicted(), PRJ, roles)?.id, "rol_hive");
  assert.equal(X.effectiveThreadRole(predicted(), null, roles)?.id, "rol_hive", "its own project, when none is passed");
  assert.equal(X.effectiveThreadRole(predicted({ project: OTHER }), null, roles)?.id, "rol_other");
  assert.equal(X.effectiveThreadRole(predicted({ project: null }), null, roles), null, "Home has no Hive");
  // Review 1 M1: a just-sent Home thread is not a project discussion (its composer's model chip is never held back).
  assert.equal(X.isPredictedMemberDiscussion(predicted({ project: null })), false);
  assert.equal(X.isPredictedMemberDiscussion(predicted({ project: "" })), false);
  assert.equal(X.effectiveThreadRole(predicted(), PRJ, []), null, "roles not read yet: none");
});

test("effectiveThreadRole: never Hive for a thread the hub keeps with no role, a sub-agent, or one a thread started", () => {
  assert.equal(X.effectiveThreadRole(predicted({ rev: 12, created_rev: 9 }), PRJ, roles), null, "hub-confirmed role-less worker");
  assert.equal(X.effectiveThreadRole(predicted({ rev: 12, created_rev: 0 }), PRJ, roles), null);
  assert.equal(X.effectiveThreadRole(predicted({ rev: "7" }), PRJ, roles), null, "a rev read as text still counts");
  assert.equal(X.effectiveThreadRole(predicted({ parent: { thread: "thr_p" } }), PRJ, roles), null, "a sub-agent run");
  assert.equal(X.effectiveThreadRole(predicted({ origin: { kind: "thread", thread: "thr_p" } }), PRJ, roles), null);
  assert.equal(X.effectiveThreadRole(predicted({ origin: undefined }), PRJ, roles), null);
  assert.equal(X.effectiveThreadRole(null, PRJ, roles), null);
  // Its own role always wins, predicted or not; one not read yet is none (never Hive in its stead).
  assert.equal(X.effectiveThreadRole(predicted({ role: "rol_work" }), PRJ, roles)?.id, "rol_work");
  assert.equal(X.effectiveThreadRole(predicted({ role: "rol_work", rev: 5 }), PRJ, roles)?.id, "rol_work");
  assert.equal(X.effectiveThreadRole(predicted({ role: "rol_unread" }), PRJ, roles), null);
});

test("ExecWhere: a predicted discussion says Hive's machine, not the project's Cloud sandbox", () => {
  const was = X.resolveExecLocation({ thread: predicted(), role: null, project: PROJECT, workspace: WS, nodes: NODES, places: [] });
  assert.equal(was?.label, "Cloud sandbox", "the flash this fixes: role null fell back to the project's sandbox:auto");
  assert.deepEqual([badge(predicted())?.kind, badge(predicted())?.label], ["node", "Mac"]);
  // The hub's row with the Hive role: the same words, so nothing moves when it comes.
  assert.equal(X.sameLocation(badge(predicted()), badge(predicted({ role: "rol_hive", rev: 40, created_rev: 40 }))), true);
  // A target sent with it (kept by predict.ts) comes first.
  assert.deepEqual([badge(predicted({ target: "sandbox:sbx_boat" }))?.kind, badge(predicted({ target: "sandbox:sbx_boat" }))?.label], ["sandbox", "boat.dev"]);
  // A confirmed role-less worker keeps the project's target, as the hub runs it.
  assert.equal(badge(predicted({ rev: 9, created_rev: 9 }))?.label, "Cloud sandbox");
});

// Review 1 M3: only a thread whose place comes from its role waits for the roles; one that names its own draws at once.
test("placeWaitsOnRole: a role decides where it runs, unless it names its own place", () => {
  const amNode = { id: "nod_am", name: "srv", agent_managed: { integration_id: "int_x" } };
  assert.equal(X.placeWaitsOnRole(predicted()), true, "just sent: Hive's");
  assert.equal(X.placeWaitsOnRole(predicted({ role: "rol_work", rev: 9, created_rev: 9 })), true, "its own role");
  assert.equal(X.placeWaitsOnRole(predicted({ role: "rol_work", rev: 9, node: "nod_mac" })), true, "on a machine: machine or its VM, by its role");
  assert.equal(X.placeWaitsOnRole(predicted({ target: "vm:nod_x" })), false, "a target of its own");
  assert.equal(X.placeWaitsOnRole(predicted({ role: "rol_work", rev: 9, target: "node:nod_y" })), false);
  assert.equal(X.placeWaitsOnRole(predicted({ role: "rol_work", rev: 9, node: "nod_am" }), [amNode]), false, "an Agent-Managed server");
  assert.equal(X.placeWaitsOnRole(predicted({ role: "rol_work", rev: 9, assistant: { contact_tier: "guest" } })), false, "a contact's conversation");
  assert.equal(X.placeWaitsOnRole(predicted({ role: "rol_work", rev: 9, assistant: { contact_tier: "owner" } })), true, "the owner's own");
  assert.equal(X.placeWaitsOnRole(predicted({ rev: 9, created_rev: 9 })), false, "a confirmed role-less thread: no role to wait on");
  assert.equal(X.placeWaitsOnRole(predicted({ project: null })), false, "Home");
  assert.equal(X.placeWaitsOnRole(null), false);
});

// Step 4 (shots, discussion target sandbox:auto): a cloud sandbox target Places does not list (`sandbox:auto` with one
// provider that runs threads) is named on the chip as the header names it, never "Any place" nor Hive's machine.
test("sandboxTargetName: a cloud sandbox target named as the header says it; the picker falls back to it", () => {
  assert.equal(X.sandboxTargetName("sandbox:auto", WS), "Cloud sandbox");
  assert.equal(X.sandboxTargetName("sandbox:sbx_boat", WS), "boat.dev");
  assert.equal(X.sandboxTargetName("sandbox:sbx_boat,sbx_other", WS), "Cloud sandbox", "a list");
  assert.equal(X.sandboxTargetName("node:nod_x", WS), "");
  assert.equal(X.sandboxTargetName(null, WS), "");
  assert.equal(X.sandboxTargetName("sandbox:auto", WS), X.resolveExecLocation({ thread: predicted({ target: "sandbox:auto" }), role: null, project: PROJECT, workspace: WS, nodes: NODES, places: [] })?.label, "the header's words");
  const picker = readFileSync(resolve(here, "../src/thread/Picker.tsx"), "utf8");
  assert.match(picker, /const named = \(target: string \| null \| undefined\) => \{\n\s+const t = naming\(\);\n\s+return t && target \? targetLabel\(t, target\) \|\| sandboxTargetName\(target, m\.workspace\(\), t\) : "";\n\s+\};/);
  assert.match(picker, /const targetName = \(\) => named\(shown\(\)\);\n\s+const inheritedName = \(\) => named\(props\.where\?\.inherited\);/);
  assert.match(picker, /return h\.startsWith\("sandbox:"\) && \(\(m\.workspace\(\)\?\.sandbox_providers as Row\[\] \| undefined\) \?\? \[\]\)\.some\(sandboxRunsThreads\) \? h : null;/);
});

test("pendingCreate: kept from Send until the hub's row comes, forgotten on refusal, never more than a few", () => {
  const sent = { project: PRJ };
  assert.equal(P.pendingCreate("thr_a", undefined), null, "a thread this page did not start: nothing");
  P.notePendingCreate("thr_a", sent);
  assert.deepEqual(P.pendingCreate("thr_a", undefined), sent, "before the drawn row comes");
  assert.deepEqual(P.pendingCreate("thr_a", { id: "thr_a", rev: 0 }), sent, "while the drawn row stands");
  assert.equal(P.pendingCreate("thr_a", { id: "thr_a", rev: 3 }), null, "the hub's row is in");
  assert.equal(P.pendingCreate("thr_a", undefined), null, "and it is forgotten");
  assert.equal(P.pendingHome, undefined, "where it was sent to run is on its drawn row, not kept here");
  P.notePendingCreate("thr_b", sent);
  P.forgetPendingCreate("thr_b");
  assert.equal(P.pendingCreate("thr_b", undefined), null, "refused or rolled back");
  P.forgetPendingCreate(null);
  for (let i = 0; i < P.PENDING_MAX + 5; i++) P.notePendingCreate(`thr_${i}`, sent);
  assert.equal(P.pendingSize(), P.PENDING_MAX, "the oldest go");
  assert.equal(P.pendingCreate("thr_0", undefined), null);
  assert.ok(P.pendingCreate(`thr_${P.PENDING_MAX + 4}`, undefined));
  for (let i = 0; i < P.PENDING_MAX + 5; i++) P.forgetPendingCreate(`thr_${i}`);
});

test("Composer and ExecWhere read the same role: Hive for a just-sent discussion, its own otherwise", () => {
  const badgeSrc = readFileSync(resolve(here, "../src/thread/ExecBadge.tsx"), "utf8");
  // An unclaimed task reads the role it is held for (`holder`), passed as the helper's fourth argument.
  assert.match(badgeSrc, /const role = \(\) => effectiveThreadRole\(props\.thread, .*, props\.item\);/);
  // The thread's composer: its own role, else the helper on its drawn row, else (no row yet) Hive of what was sent.
  // Review 1 M5: one source for every row, as ExecWhere reads it (no `useRow` one effect behind).
  assert.doesNotMatch(composer, /threadRole/);
  assert.match(composer, /if \(props\.row\) return effectiveThreadRole\(props\.row, projectId\(\), roles\(\)\);/);
  assert.match(composer, /return sent \? projectHiveRole\(roles\(\), sent\.project\) : null;/);
  // Noted before thread.create goes, with the row it was sent as; forgotten on refusal, rollback, or leaving, and read no
  // more once the hub's row is in (pending-create.test.mjs).
  const noted = composer.indexOf("notePendingCreate(id, { project, row: rowSent(createArgs, c,");
  assert.ok(noted > 0 && noted < composer.indexOf('const created = p.send("thread.create", createArgs);'));
  assert.doesNotMatch(composer, /pendingHome|place: c\.place \?\? null,/);
  assert.match(composer, /void created\.answer\.then\(\(a\) => void \(!a\.ok && forgetPendingCreate\(id\)\), \(\) => \{\}\);/);
  assert.match(composer, /rolledBack = true;\n\s+forgetPendingCreate\(id\);/);
  assert.match(composer, /Number\(props\.row\?\.rev\) > 0 \? props\.thread : null/);
  assert.match(composer, /onCleanup\(\(\) => forgetPendingCreate\(untrack\(\(\) => props\.thread\)\)\);/);
});

test("no Any place or project place while the hub has not answered: the picker reads the project's places, then keeps them", () => {
  // The hub answers `places.targets` for a thread it does not know yet with "no such thread" (no targets: "Any place",
  // read again only when something else moves): until the hub's row is in, the composer asks for the project's work.
  assert.match(composer, /const confirmed = \(\) => !!props\.thread && Number\(props\.row\?\.rev\) > 0;/);
  assert.match(composer, /thread: confirmed\(\) \? props\.thread! : null, fresh: started,/);
  // Review 1 M2 + P2-2: started is read once as the thread's composer opens, and stays while a node takes its first
  // turn (the thread's own answer, once in, wins: useTargets reads `got` first).
  assert.match(composer, /const started = untrack\(\(\) => !!props\.thread && !!pendingCreate\(props\.thread, props\.row\)\);/);
  assert.doesNotMatch(composer, /started === props\.thread|!str\(props\.row\?\.node\);/);
  const picker = readFileSync(resolve(here, "../src/thread/Picker.tsx"), "utf8");
  assert.match(picker, /useTargets\(\(\) => \(\{ project: props\.where\?\.project \?\? null, thread: props\.where\?\.thread \?\? null, fresh: props\.where\?\.fresh === true \}\)\)/);
  // useTargets: a `fresh` thread's picker reads the last answer for it, else its project's, while its own comes; no
  // other picker reads another work's answer, and a refusal (NONE) is never kept.
  const targets = readFileSync(resolve(here, "../src/settings/useTargets.ts"), "utf8");
  assert.match(targets, /if \(k === null \|\| !s\?\.fresh\) return null;\n\s+return answers\.get\(k\) \?\? answers\.get\(scopeOf\(s\.project \?\? null, null\)\) \?\? null;/);
  assert.match(targets, /const targets = targetsOf\(a\);\n\s+kept\(scope, targets\);/);
  assert.doesNotMatch(targets, /kept\(scope, NONE\)/);
  assert.match(targets, /while \(answers\.size > ANSWERS_MAX\)/);
});

test("roles not read yet: neither the header nor the composer says where its project runs for a moment", () => {
  // A screen that has just opened reads its roles anew: the header's ExecWhere draws nothing until they are in (for a
  // thread with a role, or a just-sent discussion), never the project's place in Hive's stead.
  const badgeSrc = readFileSync(resolve(here, "../src/thread/ExecBadge.tsx"), "utf8");
  assert.match(badgeSrc, /const \{ rows: roles, loaded: rolesLoaded \} = useSharedRows\("role"\);/);
  // Residual M1: one rule for what is not read yet (`execWhereLocation`), the roles and a row still held cut alike.
  assert.match(badgeSrc, /execWhereLocation\(\{ thread: props\.thread, role: role\(\), item: props\.item, .*rolesLoaded: env\.rolesLoaded\?\.\(\) \}\)/);
  const locSrc = readFileSync(resolve(here, "../src/thread/execLocation.ts"), "utf8");
  assert.match(locSrc, /if \(i\.rolesLoaded === false && !i\.role && placeWaitsOnRole\(i\.thread, i\.nodes, i\.item\)\) return null;\n\s+return resolveExecLocation\(i\);/);
  // The composer: the place chip waits the same way, for a just-sent discussion only.
  assert.match(composer, /const rolesRead = useSharedRows\("role"\);/);
  // Review 2 P1-1: a role already in the list keeps the chip while the roles read again (`loaded()` false on a
  // reconnect, a phone resumed, an offline launch): only a role not read yet holds it back.
  assert.match(composer, /const runsAsKnown = \(\) => !props\.thread \|\| !props\.row \|\| !!runsAs\(\) \|\| rolesRead\.loaded\(\) \|\| !placeWaitsOnRole\(props\.row, boundRow\(\) \? \[boundRow\(\)!\] : undefined\);/);
  assert.ok(composer.indexOf("!!runsAs() ||") < composer.indexOf("rolesRead.loaded() ||"), "the known role is read before the list's loaded flag");
  assert.match(composer, /<Show when=\{!props\.thread \|\| \(props\.row && runsAsKnown\(\)\)\}>/);
});

// ------------------------------------------------------------ Fix B

/** A watch with a line the test opens and drops, and what it says. */
function watch(open = true) {
  const line = { open };
  let shown = "";
  const said = [];
  const w = S.watchSlowSend({ open: () => line.open, say: (t) => (said.push(t), (shown = t)), shown: () => shown });
  return { w, line, said, shown: () => shown, set: (t) => (shown = t) };
}

test("slow send over an open line: still sending at 10s, cleared at once on its answer", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const s = watch(true);
  t.mock.timers.tick(S.SLOW_MS - 1);
  assert.equal(s.shown(), "", "nothing before 10s");
  t.mock.timers.tick(1);
  assert.equal(s.shown(), S.STILL_SENDING);
  assert.notEqual(s.shown(), S.UNREACHED);
  s.w.done();
  assert.equal(s.shown(), "", "answered: taken back");
  t.mock.timers.tick(S.GIVE_UP_MS);
  assert.equal(s.shown(), "", "no timer left to say more");
});

test("slow send with the line down at 10s: the hub can't be reached", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const s = watch(false);
  t.mock.timers.tick(S.SLOW_MS);
  assert.equal(s.shown(), S.UNREACHED);
  s.w.done();
  assert.equal(s.shown(), "");
});

test("the line drops at 15s while it waits: unreachable at once; back before 45s: still sending", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const s = watch(true);
  t.mock.timers.tick(S.SLOW_MS);
  assert.equal(s.shown(), S.STILL_SENDING);
  t.mock.timers.tick(5_000);
  s.line.open = false;
  s.w.line(false);
  assert.equal(s.shown(), S.UNREACHED);
  s.line.open = true;
  s.w.line(true);
  assert.equal(s.shown(), S.STILL_SENDING, "the line back, the send still on its way");
});

test("a short drop before 10s says nothing", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const s = watch(true);
  t.mock.timers.tick(2_000);
  s.w.line(false);
  s.w.line(true);
  assert.deepEqual(s.said, []);
  t.mock.timers.tick(S.SLOW_MS);
  assert.equal(s.shown(), S.STILL_SENDING);
});

test("still unanswered at 45s over an open line: unreachable, and a late answer clears it", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const s = watch(true);
  t.mock.timers.tick(S.SLOW_MS);
  assert.equal(s.shown(), S.STILL_SENDING);
  t.mock.timers.tick(S.GIVE_UP_MS - S.SLOW_MS);
  assert.equal(s.shown(), S.UNREACHED);
  s.w.line(true);
  assert.equal(s.shown(), S.UNREACHED, "after 45s the line opening again does not take it back");
  s.w.done();
  assert.equal(s.shown(), "");
});

test("an answer's own reason, said after, stays; stop takes nothing back", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const s = watch(true);
  t.mock.timers.tick(S.SLOW_MS);
  s.set("Not sent");
  s.w.done();
  assert.equal(s.shown(), "Not sent", "only the watch's own words are taken back");
  const g = watch(true);
  t.mock.timers.tick(S.SLOW_MS);
  g.w.stop();
  assert.equal(g.shown(), S.STILL_SENDING, "gone from the page: nothing is said or taken back");
  t.mock.timers.tick(S.GIVE_UP_MS);
  assert.equal(g.said.length, 1, "no timer outlives the page");
});

// Minor 4 + Review 1 P2-1: never said over another message being shown; said again once it clears.
test("another message shown (an upload's refusal) is never said over, before or after the watch spoke; said again once cleared", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  // Before the watch spoke: shown at 5s, the 10s and 45s timers say nothing over it.
  const s = watch(true);
  t.mock.timers.tick(5_000);
  s.set("Upload failed");
  t.mock.timers.tick(S.SLOW_MS);
  assert.equal(s.shown(), "Upload failed", "10s: not said over");
  s.w.line(false);
  s.w.line(true);
  assert.equal(s.shown(), "Upload failed", "the line moving: not said over");
  assert.deepEqual(s.said, [], "nothing said at all");
  s.set("");
  s.w.line(true);
  assert.equal(s.shown(), S.STILL_SENDING, "cleared: still sending at once");
  s.w.done();
  assert.equal(s.shown(), "");

  // After the watch spoke: another message replaces its words; neither the line nor 45s says over it.
  const a = watch(true);
  t.mock.timers.tick(S.SLOW_MS);
  assert.equal(a.shown(), S.STILL_SENDING);
  a.set("Upload failed");
  a.line.open = false;
  a.w.line(false);
  assert.equal(a.shown(), "Upload failed", "the line dropping: not said over");
  a.set("");
  a.w.line(false);
  assert.equal(a.shown(), S.UNREACHED, "cleared with the line down: out of reach at once");
  a.set("Upload failed");
  a.w.done();
  assert.equal(a.shown(), "Upload failed", "answered: another's words stay");
});

// Review 2 residual P2: a message shown across the 45s mark, then cleared, brings back the hub out of reach.
test("another message spans 45s, then clears: out of reach again (not still sending), kept on reconnect, cleared on its answer", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const s = watch(true);
  t.mock.timers.tick(S.SLOW_MS);
  assert.equal(s.shown(), S.STILL_SENDING);
  t.mock.timers.tick(10_000);
  s.set("Upload failed");
  t.mock.timers.tick(S.GIVE_UP_MS - S.SLOW_MS - 10_000);
  assert.equal(s.shown(), "Upload failed", "45s: not said over");
  s.set("");
  s.w.line(true);
  assert.equal(s.shown(), S.UNREACHED, "past 45s an open line still says out of reach, never still sending");
  s.w.line(true);
  assert.equal(s.shown(), S.UNREACHED, "a reconnect keeps it");
  s.set("");
  s.w.line(false);
  assert.equal(s.shown(), S.UNREACHED, "cleared again with the line down: out of reach");
  s.w.done();
  assert.equal(s.shown(), "", "answered: cleared");

  // The same with the watch never having spoken before 45s (shown from 5s to past 45s).
  const q = watch(true);
  t.mock.timers.tick(5_000);
  q.set("Upload failed");
  t.mock.timers.tick(S.GIVE_UP_MS);
  q.set("");
  q.w.line(true);
  assert.equal(q.shown(), S.UNREACHED);
  q.w.done();
  assert.equal(q.shown(), "");
});

test("a blank gap: another message clears at 20s on an open line, still sending at once", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const s = watch(true);
  t.mock.timers.tick(S.SLOW_MS);
  s.set("Upload failed");
  t.mock.timers.tick(10_000);
  s.set("");
  s.w.line(true);
  assert.equal(s.shown(), S.STILL_SENDING);
  assert.deepEqual(s.said, [S.STILL_SENDING, S.STILL_SENDING]);
  // Its own words already shown: said once, not again.
  s.w.line(true);
  assert.equal(s.said.length, 2);
  s.w.done();
});

test("stop leaves its words shown and says no more; a later done still takes back its own words", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const s = watch(true);
  t.mock.timers.tick(S.SLOW_MS);
  s.w.stop();
  assert.equal(s.shown(), S.STILL_SENDING, "stop: nothing taken back");
  s.set("");
  s.w.line(true);
  assert.equal(s.shown(), "", "stopped: line says nothing");
  s.set(S.STILL_SENDING);
  t.mock.timers.tick(S.GIVE_UP_MS);
  assert.equal(s.shown(), S.STILL_SENDING, "no timer after stop");
  s.w.done();
  assert.equal(s.shown(), "", "its answer comes: its own words taken back");
  // Stopped, then another's words shown: its answer leaves them.
  const o = watch(false);
  t.mock.timers.tick(S.SLOW_MS);
  assert.equal(o.shown(), S.UNREACHED);
  o.w.stop();
  o.set("Not sent");
  o.w.done();
  assert.equal(o.shown(), "Not sent");
});

test("Composer: both new-thread waits are watched, cleaned up, and still sending is a calm status", () => {
  assert.doesNotMatch(composer, /setTimeout\(\(\) => setWhySent\(UNREACHED\), 10_000\)/, "no unconditional 10s fault");
  assert.equal(composer.match(/const slow = watchSend\(\);/g)?.length, 2, "withAttached and the wait for a Home thread");
  assert.equal(composer.match(/\.finally\(\(\) => \(slow\.done\(\),/g)?.length, 2);
  assert.match(composer, /onCleanup\(\(\) => \{\n\s+mounted = false;\n\s+slowSend\?\.stop\(\);/);
  assert.match(composer, /\(\) => status\(\)\?\.line === "open",\n\s+\(open\) => slowSend\?\.line\(open\)/);
  // Minor 6: the roles are declared before anything reads them (no temporal dead zone for hiveRole, runsAsKnown, runsAs).
  const rolesAt = composer.indexOf('const rolesRead = useSharedRows("role");');
  assert.ok(rolesAt > 0 && composer.indexOf("const roles = rolesRead.rows;") > rolesAt);
  for (const reader of ["const hiveRole = ", "const runsAsKnown = ", "const runsAs = "]) assert.ok(composer.indexOf(reader) > composer.indexOf("const roles = rolesRead.rows;"), reader);
  assert.equal(composer.match(/const rolesRead = /g)?.length, 1);
  // Residual P2: another message cleared while a send waits says the watch's words again, declared after whySent.
  const effect = composer.search(/createEffect\(\n\s+\(\) => whySent\(\) === "",\n\s+\(empty\) => \{\n\s+if \(empty\) slowSend\?\.line\(status\(\)\?\.line === "open"\);\n\s+\},\n\s+\);/);
  assert.ok(effect > 0, "the re-surface effect");
  assert.ok(effect > composer.indexOf('const [whySent, setWhySent] = createSignal("");'), "after whySent is declared");
  assert.ok(effect > composer.indexOf("let slowSend: SlowSend | null = null;"), "after slowSend is declared");
  // Drawn with no live region (the composer goes inert whole behind a modal); said by the app's announcer, a refusal at once.
  assert.match(composer, /<p class="why cmpw cmpi">/);
  assert.match(composer, /<Show when=\{whySent\(\) && whySent\(\) !== STILL_SENDING\}>\n\s+<p class="why cmpw" data-refused="">/);
  assert.match(composer, /sayNote\(whySent, \(w\) => w !== STILL_SENDING\);/);
  const css = readFileSync(resolve(here, "../src/design/app.css"), "utf8");
  assert.match(css, /\.cmp \.cmpw\.cmpi\{color:var\(--text-2\)\}/);
  assert.ok(!/fault/.test(S.STILL_SENDING) && S.STILL_SENDING.length < 48, "short, plain words");
});
