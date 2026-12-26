// The place picker before `places.targets` answers (thread/Picker.tsx `showPlaceChoice`, through
// thread/execLocation.ts `placeChoiceBeforeTargets`): the synced rows say whether there is a choice, counted for the
// same work the hub's answer is for, so the picker rarely flashes in or out once the answer comes. An owner's thread
// moves mid-thread (Thread Mobility S3): where it lives now never narrows its choice. Work held on a node (a contact's
// conversation, `stays_on` in hub/src/targets.rs) is counted with `livesOn`: every machine still listed, only that
// node's own VM, no sandbox; a project's work counts only the machines whose place reaches it. Where new work would start is
// kept when the rows already say it cannot run there. And a turn says Running once a node has taken it, or, in a cloud
// sandbox of its own, once that sandbox is ready.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const transpile = (path) =>
  ts.transpileModule(readFileSync(resolve(here, path), "utf8"), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
// The real `allTargets` and `vmOf` (sync/src/targets.ts), in place of the package import the app's bundler resolves.
const targetsJs = transpile("../../sync/src/targets.ts").replace(/^export /gm, "").replace(/^import .*$/gm, "");
const X = await load("thread/execLocation", { "@pill/sync": targetsJs });
// The real reach rules (sync/src/reach.ts), as the picker's `inReach` reads a place's reach.
const scratch = mkdtempSync(join(tmpdir(), "pill-picker-scope-"));
writeFileSync(join(scratch, "reach.mjs"), transpile("../../sync/src/reach.ts"));
const R = await import(pathToFileURL(join(scratch, "reach.mjs")).href);
rmSync(scratch, { recursive: true, force: true });

const N1 = "nod_01JD0000000000000000000001";
const N2 = "nod_01JD0000000000000000000002";
const SB = "nod_01JD0000000000000000000009";
const P1 = "plc_01JD0000000000000000000001";
const P2 = "plc_01JD0000000000000000000002";
const POOL = "sbx_01JD0000000000000000000002";
const T1 = "thr_01JD0000000000000000000001";
const PRJ = "prj_01JD0000000000000000000001";
const OTHER = "prj_01JD0000000000000000000002";

const node = (id, name, more = {}) => ({ id, name, state: "running", revoked: false, ...more });
const vmOn = { microvm: { available: true }, vm: { enabled: true } };
const place = (id, name, n, reach) => ({ id, name, node: n, kind: "node", ...(reach ? { reach } : {}) });
// A provider whose sandboxes run threads of their own: a thread-capable cloud sandbox, no node row needed.
const poolWs = (more = {}) => ({ hub_state: "running", sandbox_providers: [{ id: POOL, name: "Cloud pool", kind: "custom", capabilities: { endpoint: true } }], ...more });
const ctx = (project) => ({ project, compartment: null, sealed: false, root: null, line: null });
/** A project's work as the record reads its reach (`reachingWork`): itself and its root, both in the project. */
const work = (project) => ({ own: ctx(project), root: ctx(project), between: [] });
/** The picker's `inReach` for a place: the work covered by the place's reach (no place: everywhere). */
const reachedBy = (reaching) => (p) => R.coversThread(R.reachOf(p), reaching);
/** `places.targets` as the hub answers it, and the picker counts it once it is in. */
const tg = (...groups) => ({ groups: groups.map(([kind, targets]) => ({ kind, name: kind, targets })), default: null, safest: null });
const t = (kind, target, label, available = true) => ({ target, kind, label, available });

test("an existing thread on the one machine beside a thread-capable cloud sandbox: offered the move at once (Thread Mobility)", () => {
  const studio = node(N1, "Studio server");
  const nodes = [studio];
  const workspace = poolWs();
  const places = [place(P1, "Studio place", N1)];
  const thread = { id: T1, node: N1 };
  // The workspace has a choice (Studio, and the cloud pool), so the old whole-workspace estimate showed the picker
  // until the thread's answer came back with one runnable target.
  assert.equal(X.hasMultipleTargetsFromRows(nodes, workspace), true, "control: the workspace-wide count is 2");
  // Work held on Studio (a contact's conversation, `stays_on`): the sandbox is unavailable, so one target can take it.
  const answer = tg(["sandbox", [t("sandbox", `sandbox:${POOL}`, "Cloud pool", false)]], ["vm", []], ["node", [t("node", `node:${N1}`, "Studio server")]]);
  assert.equal(X.countRunnableThreadTargets(answer, places), 1);
  assert.equal(X.countTargetsFromRows(nodes, workspace, null, { livesOn: N1 }), 1, "the same as the hub's answer");
  // Thread Mobility: it may move off Studio into the pool mid-thread, so the rows offer the choice at once.
  const before = X.placeChoiceBeforeTargets({ nodes, workspace, places, where: { thread: T1, project: null }, thread, reached: reachedBy(work(null)) });
  assert.equal(before, true, "never locked to the machine it lives on");
  // Not yet placed on a node: the sandbox is still a choice for it, as the hub says too.
  assert.equal(X.placeChoiceBeforeTargets({ nodes, workspace, places, where: { thread: T1, project: null }, thread: { id: T1 }, reached: reachedBy(work(null)) }), true);
});

test("a thread on a node counts only that node's own VM, never another's, and no sandbox; one in a sandbox only the machines", () => {
  const nodes = [node(N1, "Studio server", vmOn), node(N2, "Home server", vmOn), node(SB, "pool box", { sandbox: POOL })];
  const workspace = poolWs();
  // Studio, Home (listed though it cannot take it), Studio's VM: Home's VM and the pool are not for it.
  assert.equal(X.countTargetsFromRows(nodes, workspace, null, { livesOn: N1 }), 3);
  assert.equal(X.countTargetsFromRows(nodes, workspace), 5, "the whole workspace: two machines, two VMs, the pool");
  // Its VM off, or its node offline: only the machines.
  assert.equal(X.countTargetsFromRows([node(N1, "Studio server", { microvm: { available: true }, vm: { enabled: false } })], workspace, null, { livesOn: N1 }), 1);
  assert.equal(X.countTargetsFromRows([node(N1, "Studio server", vmOn)], workspace, new Set([N1]), { livesOn: N1 }), 1);
  assert.equal(X.countTargetsFromRows([node(N1, "Studio server", vmOn)], workspace, null, { livesOn: N1 }), 2, "its own VM is a choice for it");
  // Living in a pool sandbox: every machine is listed, nothing else can take it.
  assert.equal(X.countTargetsFromRows(nodes, workspace, null, { livesOn: SB }), 2);
  assert.equal(X.countTargetsFromRows([nodes[0], nodes[2]], workspace, null, { livesOn: SB }), 1);
});

test("two machines where the project reaches one: no picker flash in that project's composers", () => {
  const nodes = [node(N1, "Studio server"), node(N2, "Home server")];
  const workspace = { hub_state: "running", sandbox_providers: [] };
  // Home's place serves only another project.
  const places = [place(P1, "Studio place", N1), place(P2, "Home place", N2, { projects: { kind: "only", projects: [OTHER] }, threads: { kind: "none" } })];
  assert.equal(X.hasMultipleTargetsFromRows(nodes, workspace), true, "control: the workspace-wide count is 2");
  // The hub's answer for the project lists only the machines whose place reaches it.
  assert.equal(X.countRunnableThreadTargets(tg(["node", [t("node", `node:${N1}`, "Studio server")]]), places), 1);
  const reached = reachedBy(work(PRJ));
  assert.equal(X.placeChoiceBeforeTargets({ nodes, workspace, places, where: { project: PRJ, thread: null }, reached }), false, "no picker before the targets come");
  // A thread in that project, not yet on a node, is scoped by the same reach.
  assert.equal(X.placeChoiceBeforeTargets({ nodes, workspace, places, where: { project: PRJ, thread: T1 }, thread: { id: T1, project: PRJ }, reached }), false);
});

test("work with more than one target it can run on still shows the picker at once", () => {
  const nodes = [node(N1, "Studio server"), node(N2, "Home server")];
  const workspace = { hub_state: "running", sandbox_providers: [] };
  const places = [place(P1, "Studio place", N1), place(P2, "Home place", N2, { projects: { kind: "only", projects: [OTHER] }, threads: { kind: "none" } })];
  // The project both places reach.
  assert.equal(X.placeChoiceBeforeTargets({ nodes, workspace, places, where: { project: OTHER, thread: null }, reached: reachedBy(work(OTHER)) }), true);
  // A thread on Studio in a workspace with a pool: Studio's VM is a choice for it.
  const vmNodes = [node(N1, "Studio server", vmOn)];
  assert.equal(X.placeChoiceBeforeTargets({ nodes: vmNodes, workspace: poolWs(), places, where: { thread: T1 }, thread: { id: T1, node: N1 }, reached: reachedBy(work(null)) }), true);
  // A thread on Studio in a two-machine workspace: Home is still listed (unavailable, a node), as the hub lists it.
  assert.equal(X.placeChoiceBeforeTargets({ nodes, workspace, places: [], where: { thread: T1 }, thread: { id: T1, node: N1 }, reached: reachedBy(work(null)) }), true);
  // A new thread outside any project with Studio and a thread-capable pool: the whole workspace, as the hub reads it.
  assert.equal(X.placeChoiceBeforeTargets({ nodes: [node(N1, "Studio server")], workspace: poolWs(), places, where: { thread: null, project: null }, reached: reachedBy(work(null)) }), true);
});

test("a target already set keeps the picker; work named nowhere counts the whole workspace; a paused hub only machines", () => {
  const one = [node(N1, "Studio server")];
  const workspace = { hub_state: "running", sandbox_providers: [] };
  assert.equal(X.placeChoiceBeforeTargets({ nodes: one, workspace, places: [], where: { thread: T1 }, thread: { id: T1, node: N1 }, target: `node:${N1}` }), true);
  assert.equal(X.placeChoiceBeforeTargets({ nodes: one, workspace, places: [], where: { thread: T1 }, thread: { id: T1, node: N1 } }), false);
  // No thread or project named: the reach given plays no part, as the hub reads the whole workspace then.
  const sealed = () => false;
  const two = [node(N1, "Studio server"), node(N2, "Home server")];
  assert.equal(X.placeChoiceBeforeTargets({ nodes: two, workspace, places: [], where: { thread: null, project: null }, reached: sealed }), true);
  assert.equal(X.placeChoiceBeforeTargets({ nodes: two, workspace, places: [], where: { thread: null, project: PRJ }, reached: sealed }), false);
  // A row for another thread says nothing of where this one lives.
  assert.equal(X.placeChoiceBeforeTargets({ nodes: [node(N1, "Studio server")], workspace: poolWs(), places: [], where: { thread: T1 }, thread: { id: "thr_other", node: N1 } }), true);
  // Paused: no VM or sandbox starts, so a thread on Studio has only the machines.
  assert.equal(X.countTargetsFromRows([node(N1, "Studio server", vmOn)], poolWs({ hub_state: "paused" }), null, { livesOn: N1 }), 1);
});

test("where new work would start is kept when the rows already say it cannot run there: no pop-in", () => {
  const studio = node(N1, "Studio server");
  const workspace = poolWs();
  const places = [place(P1, "Studio place", N1)];
  const thread = { id: T1, node: N1 };
  const where = { thread: T1, project: null };
  const reached = reachedBy(work(null));
  // One machine, a thread-capable pool, the workspace's (or project's) new runs set to the pool, a thread on Studio.
  // The hub's answer: `stays_on` leaves the pool unavailable, so `startsStuck` keeps the picker once it comes.
  const answer = tg(["sandbox", [t("sandbox", `sandbox:${POOL}`, "Cloud pool", false)]], ["vm", []], ["node", [t("node", `node:${N1}`, "Studio server")]]);
  assert.equal(X.countRunnableThreadTargets(answer, places), 1, "control: one target, so the count alone hides it");
  assert.equal(X.startsStuck(answer, null, `sandbox:${POOL}`), true, "the answer keeps it");
  assert.equal(X.placeChoiceBeforeTargets({ nodes: [studio], workspace, places, where, thread, reached, inherited: `sandbox:${POOL}` }), true, "shown at once");
  assert.equal(X.placeChoiceBeforeTargets({ nodes: [studio], workspace, places, where, thread, reached, inherited: "sandbox:auto" }), true);
  // Inherited Studio itself: it can run there, nothing to move; the pool is still a choice for it (Thread Mobility).
  assert.equal(X.startsStuck(answer, null, `node:${N1}`), false);
  assert.equal(X.placeChoiceBeforeTargets({ nodes: [studio], workspace, places, where, thread, reached, inherited: `node:${N1}` }), true);
  assert.equal(X.placeChoiceBeforeTargets({ nodes: [studio], workspace: { hub_state: "running", sandbox_providers: [] }, places, where, thread, reached, inherited: `node:${N1}` }), false, "one machine and nothing else: no choice");
  // Another node's VM, for a thread on Studio: `stays_on` leaves it unavailable, and a VM is no node, so kept.
  const home = node(N2, "Home server", vmOn);
  const two = { nodes: [studio, home], workspace: { hub_state: "running", sandbox_providers: [] }, places: [] };
  assert.equal(X.startsStuck(tg(["vm", [t("vm", `vm:${N2}`, "Isolated VM", false)]], ["node", [t("node", `node:${N1}`, "Studio server"), t("node", `node:${N2}`, "Home server", false)]]), null, `vm:${N2}`), true);
  assert.equal(X.placeChoiceBeforeTargets({ ...two, where, thread, reached, inherited: `vm:${N2}` }), true);
  // A machine the project does not reach, as where its new discussions start (`home`) or where new runs start: the
  // answer leaves it out, so kept.
  const scoped = [place(P1, "Studio place", N1), place(P2, "Home place", N2, { projects: { kind: "only", projects: [OTHER] }, threads: { kind: "none" } })];
  const pw = { nodes: [studio, node(N2, "Home server")], workspace: { hub_state: "running", sandbox_providers: [] }, places: scoped, where: { project: PRJ, thread: null }, reached: reachedBy(work(PRJ)) };
  assert.equal(X.startsStuck(tg(["node", [t("node", `node:${N1}`, "Studio server")]]), `node:${N2}`, null), true);
  assert.equal(X.placeChoiceBeforeTargets({ ...pw, home: `node:${N2}` }), true);
  assert.equal(X.placeChoiceBeforeTargets({ ...pw, inherited: `vm:${N2}` }), true);
  assert.equal(X.placeChoiceBeforeTargets({ ...pw, inherited: `node:${N1}` }), false, "one it reaches: the count says");
  // Work named nowhere: the whole workspace, as before.
  assert.equal(X.placeChoiceBeforeTargets({ nodes: [studio], workspace: { hub_state: "running", sandbox_providers: [] }, places, where: { thread: null, project: null }, inherited: `sandbox:${POOL}` }), false);
});

test("the chip's name before the answer is the one the answer will give (#64000 m3)", () => {
  const LAB = "sbx_01JD0000000000000000000004";
  const cloud = { id: POOL, name: "Cloud pool", kind: "custom", capabilities: { endpoint: true } };
  const lab = { id: LAB, name: "Lab", kind: "custom", capabilities: { endpoint: true } };
  const ws = (...sandbox_providers) => ({ hub_state: "running", local_node: N1, sandbox_providers });
  const nodes = [node(N1, "Studio server", vmOn), node(N2, "Home server"), node(SB, "pool box", { sandbox: POOL })];
  const places = [place(P1, "This Mac", N1), place(P2, "Home place", N2, { projects: { kind: "only", projects: [OTHER] }, threads: { kind: "none" } })];
  const before = (more) => X.placeBeforeTargets({ nodes, places, workspace: ws(cloud), where: { thread: T1 }, thread: { id: T1, node: N1, place: P1 }, reached: null, ...more });
  const at = (more) => before(more).words;
  // Nothing set and nothing inherited: no name ("Any place"), never the place it last ran at.
  assert.equal(at({}), "");
  assert.equal(at({ inherited: `node:${N1}` }), "Studio server", "the machine's name, not its place's");
  assert.equal(at({ inherited: `vm:${N1}` }), "Studio server, Isolated VM");
  assert.equal(at({ inherited: `sandbox:${POOL}` }), "Cloud pool");
  assert.equal(at({ inherited: "sandbox:auto" }), "Cloud sandbox", "one provider that runs threads: not listed as an order");
  assert.equal(at({ workspace: ws(lab, cloud), inherited: "sandbox:auto" }), "Lab → Cloud pool", "two: said as their order, as the hub says it");
  // Providers tried in order come in their parts, as the chip draws them: listed as an order, or a list the hub never lists.
  const parts = { primary: "Lab", count: 1, full: "Lab → Cloud pool" };
  for (const [how, more] of Object.entries({ inherited: { inherited: "sandbox:auto" }, home: { home: "sandbox:auto" }, set: { target: "sandbox:auto" }, list: { target: `sandbox:${LAB},${POOL}` } })) {
    const { primary, count, full } = before({ workspace: ws(lab, cloud), ...more }).chain ?? {};
    assert.deepEqual({ primary, count, full }, parts, how);
  }
  assert.equal(before({ inherited: `sandbox:${POOL}` }).chain, null, "one provider is no order");
  // An arrow in a provider's own name is no step in the order: it is read by the providers' names, as the answer's is.
  for (const more of [{ inherited: "sandbox:auto" }, { target: `sandbox:${LAB},${POOL}` }]) {
    const { primary, failovers, count } = before({ workspace: ws({ ...lab, name: "Rack → Lab" }, cloud), ...more }).chain ?? {};
    assert.deepEqual({ primary, failovers, count }, { primary: "Rack → Lab", failovers: ["Cloud pool"], count: 1 });
  }
  assert.equal(before({ target: "sandbox:sbx_gone" }).chain, null);
  // What is set, then where new work starts, then what it inherits.
  assert.equal(at({ target: `node:${N2}`, home: `node:${N1}`, inherited: "sandbox:auto" }), "Home server");
  assert.equal(at({ home: `node:${N2}`, inherited: "sandbox:auto" }), "Home server");
  assert.equal(at({ home: "sandbox:auto", inherited: `node:${N1}` }), "Cloud sandbox");
  assert.equal(at({ home: "node:nod_gone", inherited: `node:${N1}` }), "Studio server", "a start no longer there: what it inherits");
  // The hub's own machine named by its container reads "Pill hub", as the answer is drawn.
  const boxed = [node(N1, "box-node-1a2b", vmOn), nodes[1]];
  assert.equal(at({ nodes: boxed, inherited: `node:${N1}` }), "Pill hub");
  assert.equal(at({ nodes: boxed, inherited: `vm:${N1}` }), "Pill hub, Isolated VM");
  // Reach: a machine, a VM or a provider the project does not reach is not named; a VM's own reach comes before its machine's.
  const reached = reachedBy(work(PRJ));
  const inPrj = { where: { project: PRJ, thread: null }, thread: null, reached };
  const none = { projects: { kind: "none" }, threads: { kind: "none" } };
  assert.equal(at({ ...inPrj, inherited: `node:${N2}` }), "");
  assert.equal(at({ where: { thread: null, project: null }, reached, inherited: `node:${N2}` }), "Home server", "work named nowhere: the whole workspace");
  assert.equal(at({ ...inPrj, nodes: [node(N1, "Studio server", { ...vmOn, vm_reach: none })], inherited: `vm:${N1}` }), "");
  assert.equal(at({ ...inPrj, workspace: ws(lab, { ...cloud, reach: none }), inherited: "sandbox:auto" }), "Cloud sandbox");
  // Set, and the rows hold it but it cannot be offered: said so at once. One the rows do not hold may only not be in yet:
  // its kind, never lost, never what the work inherits.
  assert.equal(at({ nodes: [nodes[0], node(N2, "Home server", { revoked: true })], target: `node:${N2}` }), "No longer available");
  assert.equal(at({ target: "sandbox:sbx_gone" }), "No longer available");
  for (const more of [{}, { inherited: "sandbox:auto" }, { nodes: [], workspace: undefined, inherited: `node:${N2}` }]) {
    assert.equal(at({ ...more, target: "node:nod_new" }), "Machine");
    assert.equal(at({ ...more, target: "vm:nod_new" }), "Isolated VM");
  }
  assert.equal(at({ workspace: undefined, target: `sandbox:${POOL}`, inherited: `node:${N1}` }), "Cloud sandbox");
  // What the open list offers meanwhile: the hub's groups in the hub's order (its own machine first, then by name), each
  // available as far as the rows say.
  const list = (more) => before(more).targets.groups.map((g) => [g.name, g.targets.map((t) => `${t.label}${t.available ? "" : " (Unavailable)"}`)]);
  const zed = node("nod_01JD000000000000000000000Z", "attic", vmOn);
  assert.deepEqual(list({ nodes: [nodes[1], zed, nodes[0], nodes[2]], workspace: ws(lab, cloud) }), [
    ["Sandbox providers", ["Lab", "Cloud pool", "Lab → Cloud pool"]],
    ["Isolated VMs on machines", ["Studio server, Isolated VM", "attic, Isolated VM"]],
    ["Machines (direct)", ["Studio server", "attic", "Home server"]],
  ]);
  assert.deepEqual(list({ offline: new Set([N1]) }), [
    ["Sandbox providers", ["Cloud pool"]],
    ["Isolated VMs on machines", ["Studio server, Isolated VM (Unavailable)"]],
    ["Machines (direct)", ["Studio server (Unavailable)", "Home server"]],
  ]);
  const jobs = { id: LAB, name: "Lab", kind: "custom" };
  assert.deepEqual(list({ nodes: [], workspace: ws(jobs) }), [["Sandbox providers", ["Lab (Unavailable)"]]], "a provider for jobs alone, none connected");
  assert.deepEqual(list({ nodes: [node(SB, "lab box", { sandbox: LAB })], workspace: ws(jobs) }), [["Sandbox providers", ["Lab"]]], "one connected takes work");
  assert.deepEqual(list({ nodes: [nodes[1]], workspace: { ...ws(cloud), hub_state: "paused" } }), [["Sandbox providers", ["Cloud pool (Unavailable)"]], ["Machines (direct)", ["Home server (Unavailable)"]]], "a paused hub starts nothing");
  // A provider built in is offered once the hub is known to run its plugin (`count`), as the answer says it; tried in
  // order, while any of them can take a thread.
  const boat = { id: LAB, name: "Cloud sandboxes", kind: "integrated", plugin: "boat.dev" };
  const second = { ...boat, id: POOL, name: "Second" };
  assert.deepEqual(list({ nodes: [], workspace: ws(boat) }), [["Sandbox providers", ["Cloud sandboxes (Unavailable)"]]], "its plugin never answered");
  assert.deepEqual(list({ nodes: [], workspace: ws({ ...boat, count: 0 }) }), [["Sandbox providers", ["Cloud sandboxes"]]]);
  assert.deepEqual(list({ nodes: [], workspace: ws(boat, second) }), [["Sandbox providers", ["Cloud sandboxes (Unavailable)", "Second (Unavailable)", "Cloud sandboxes → Second (Unavailable)"]]]);
  assert.deepEqual(list({ nodes: [], workspace: ws(boat, { ...second, count: 0 }) }), [["Sandbox providers", ["Cloud sandboxes (Unavailable)", "Second", "Cloud sandboxes → Second"]]]);
  // A target set and not among them is kept in the list, said as the chip says it, once the rows hold what it names.
  assert.equal(before({ target: "sandbox:sbx_gone" }).unlisted, "No longer available");
  assert.equal(before({ target: "node:nod_new" }).unlisted, "Machine", "one the rows do not hold yet: a row of its own too, so the list has it ticked");
  assert.equal(before({ target: `node:${N2}` }).unlisted, null);
});

test("a turn says Running once a node has taken it, or once its own cloud sandbox is ready", () => {
  const studio = node(N1, "Studio server", vmOn);
  // A provider for jobs alone: a thread runs only in its pool, a sandbox connected as a node.
  const JOBS = "sbx_01JD0000000000000000000003";
  const jobsWs = { hub_state: "running", sandbox_providers: [{ id: JOBS, name: "Job pool", kind: "custom", capabilities: { endpoint: false } }] };
  const base = { nodes: [studio, node(SB, "pool box", { sandbox: JOBS })], places: [place(P1, "Studio place", N1)], workspace: jobsWs };
  // Admitted, waiting for a pool sandbox to connect: where it is set to run, not Running.
  let loc = X.resolveExecLocation({ ...base, thread: { id: T1, state: "running", place: P1, target: `sandbox:${JOBS}` } });
  assert.equal(loc.live, false);
  assert.equal(loc.detail, "Runs in Job pool cloud sandbox");
  loc = X.resolveExecLocation({ ...base, thread: { id: T1, state: "running", target: `vm:${N1}` } });
  assert.equal(loc.detail, "Runs in Isolated VM on Studio server");
  // Taken by a node: Running.
  loc = X.resolveExecLocation({ ...base, thread: { id: T1, state: "running", node: SB, target: `sandbox:${JOBS}` } });
  assert.equal(loc.live, true);
  assert.equal(loc.detail, "Running in Job pool cloud sandbox");
  assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1, state: "running", node: N1, target: `vm:${N1}` } }).detail, "Running in Isolated VM on Studio server");
  // On a node but idle: still Runs.
  assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1, state: "asleep", node: SB } }).live, false);
  // A provider that runs threads in sandboxes of their own: no node ever takes the turn (the hub names none), so
  // Running once the turn reaches its sandbox, Runs while that is made or woken.
  const own = { nodes: [studio], places: [], workspace: poolWs() };
  loc = X.resolveExecLocation({ ...own, thread: { id: T1, state: "running", target: `sandbox:${POOL}` } });
  assert.equal(loc.live, true);
  assert.equal(loc.detail, "Running in Cloud pool cloud sandbox");
  assert.equal(X.resolveExecLocation({ ...own, thread: { id: T1, state: "running", target: `sandbox:${POOL}`, sandbox_status: "starting" } }).live, false);
  assert.equal(X.resolveExecLocation({ ...own, thread: { id: T1, state: "running", target: `sandbox:${POOL}`, sandbox_status: "waking" } }).live, false);
  assert.equal(X.resolveExecLocation({ ...own, thread: { id: T1, state: "running", target: `sandbox:${POOL}`, sandbox_status: "updating" } }).live, false);
  assert.equal(X.resolveExecLocation({ ...own, thread: { id: T1, state: "asleep", target: `sandbox:${POOL}` } }).live, false);
});
