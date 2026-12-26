// Where work runs (thread/execLocation.ts, thread/ExecBadge.tsx): a place picker is offered only when there is a
// choice of where (two targets a thread can run on; a cloud sandbox that only takes jobs is none), or something is
// already set that must stay clearable. A thread, a discussion and a task say quietly where they run: wherever there
// is more than one target, and always in an Isolated VM or a cloud sandbox. Never in the sidebar, never an id or a
// mid-dot. First the pure rules, then against a real hub: the demo's two nodes and Studio server's VM, then one node
// with a job-only sandbox provider.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { MP, chipName, chipOf, isOpen, openPicker, pickRow } from "./model-picker-ui.mjs";

const here = dirname(fileURLToPath(import.meta.url));
// The real `allTargets` and `vmOf` (sync/src/targets.ts), in place of the package import the app's bundler resolves.
const targetsJs = ts
  .transpileModule(readFileSync(resolve(here, "../../sync/src/targets.ts"), "utf8"), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } })
  .outputText.replace(/^export /gm, "")
  .replace(/^import .*$/gm, "");
const X = await load("thread/execLocation", { "@pill/sync": targetsJs });
const F = await load("settings/find");

const J = JSON.stringify;
const N1 = "nod_01JD0000000000000000000001";
const N2 = "nod_01JD0000000000000000000002";
const SB = "nod_01JD0000000000000000000009";
const P1 = "plc_01JD0000000000000000000001";
const P2 = "plc_01JD0000000000000000000002";
const BOAT = "sbx_01JD0000000000000000000001";
const T1 = "thr_01JD0000000000000000000001";

const node = (id, name, more = {}) => ({ id, name, state: "running", revoked: false, ...more });
const vmOn = { microvm: { available: true }, vm: { enabled: true } };
const vmOff = { microvm: { available: true }, vm: { enabled: false } };
const noKvm = { microvm: { available: false, reason: "no KVM" } };
const place = (id, name, n) => ({ id, name, node: n });
const ws = (more = {}) => ({ hub_state: "running", sandbox_providers: [], ...more });
const boatWs = (more = {}) => ws({ sandbox_providers: [{ id: BOAT, name: "boat.dev", kind: "custom" }], ...more });
/** `places.targets` as the hub answers it. */
const tg = (...groups) => ({ groups: groups.map(([kind, targets]) => ({ kind, name: kind, targets })), default: null, safest: null });
const t = (kind, target, label, available = true) => ({ target, kind, label, available });

const IDS = /\b(nod|plc|sbx|thr|itm)_|·/;
const clean = (loc) => {
  if (!loc) return;
  assert.ok(!IDS.test(loc.label) && !IDS.test(loc.detail), `no id or mid-dot: ${J(loc)}`);
};

test("one node, alone or beside a job-only cloud sandbox, is no choice; two nodes, a VM or a thread-capable sandbox are", () => {
  const one = tg(["node", [t("node", `node:${N1}`, "Studio")]]);
  assert.equal(X.countRunnableThreadTargets(one, []), 1);
  assert.equal(X.hasMultipleTargets(one, []), false);
  // boat.dev takes jobs only: no sandbox is connected for threads, so it is unavailable to a thread.
  const withBoat = tg(["sandbox", [t("sandbox", `sandbox:${BOAT}`, "boat.dev", false)]], ["node", [t("node", `node:${N1}`, "Studio")]]);
  assert.equal(X.countRunnableThreadTargets(withBoat, []), 1);
  assert.equal(X.hasMultipleTargets(withBoat, []), false);
  // Two nodes, one offline: both are configured, so both count.
  const two = tg(["node", [t("node", `node:${N1}`, "Studio"), t("node", `node:${N2}`, "Home", false)]]);
  assert.equal(X.countRunnableThreadTargets(two, []), 2);
  assert.equal(X.hasMultipleTargets(two, []), true);
  const vm = tg(["vm", [t("vm", `vm:${N1}`, "Studio, Isolated VM")]], ["node", [t("node", `node:${N1}`, "Studio")]]);
  assert.equal(X.hasMultipleTargets(vm, []), true);
  // A VM whose node cannot take a run now is no choice for a thread.
  const vmDown = tg(["vm", [t("vm", `vm:${N1}`, "Studio, Isolated VM", false)]], ["node", [t("node", `node:${N1}`, "Studio")]]);
  assert.equal(X.hasMultipleTargets(vmDown, []), false);
  const sandbox = tg(["sandbox", [t("sandbox", `sandbox:${BOAT}`, "boat.dev")]], ["node", [t("node", `node:${N1}`, "Studio")]]);
  assert.equal(X.hasMultipleTargets(sandbox, []), true);
});

test("before the targets are read, the places in reach are counted", () => {
  assert.equal(X.countRunnableThreadTargets(null, []), 0);
  assert.equal(X.countRunnableThreadTargets(null, [place(P1, "Studio", N1)]), 1);
  assert.equal(X.hasMultipleTargets(null, [place(P1, "Studio", N1)]), false);
  assert.equal(X.hasMultipleTargets(undefined, [place(P1, "Studio", N1), place(P2, "Home", N2)]), true);
  // The hub's own place takes no thread.
  assert.equal(X.countRunnableThreadTargets(null, [{ id: "plc_hub", name: "Hub", kind: "hub" }, place(P1, "Studio", N1)]), 1);
  assert.equal(X.hasMultipleTargets(null, [{ id: "plc_hub", name: "Hub", kind: "hub" }, place(P1, "Studio", N1)]), false);
});

test("where new work starts is unavailable: the picker stays so it can be moved", () => {
  const withBoat = tg(["sandbox", [t("sandbox", `sandbox:${BOAT}`, "boat.dev", false)]], ["node", [t("node", `node:${N1}`, "Studio")]]);
  assert.equal(X.startsStuck(withBoat, null, null), false);
  // One node, a project's discussions set to a job-only sandbox: kept.
  assert.equal(X.startsStuck(withBoat, `sandbox:${BOAT}`, null), true);
  assert.equal(X.startsStuck(withBoat, `vm:${N2}`, null), true, "gone from the targets");
  assert.equal(X.startsStuck(withBoat, `node:${N1}`, null), false);
  // Inherited: missing, or unavailable and not a node; a node offline still takes its runs once back.
  assert.equal(X.startsStuck(withBoat, null, `sandbox:${BOAT}`), true);
  assert.equal(X.startsStuck(withBoat, null, `node:${N2}`), true, "a node no longer there");
  const offline = tg(["node", [t("node", `node:${N1}`, "Studio", false)]]);
  assert.equal(X.startsStuck(offline, null, `node:${N1}`), false);
  assert.equal(X.startsStuck(offline, `node:${N1}`, null), true, "a discussion's start unavailable now");
  assert.equal(X.startsStuck(null, `sandbox:${BOAT}`, `sandbox:${BOAT}`), false, "not read yet");
});

test("a picker stays for a target or place already set, so it can be seen and cleared", () => {
  const one = tg(["node", [t("node", `node:${N1}`, "Studio")]]);
  const sole = [place(P1, "Studio", N1)];
  assert.equal(X.showPlacePicker(one, sole, null, null), false);
  assert.equal(X.showPlacePicker(one, sole, "", ""), false);
  // A target whose node is gone, or a sandbox that cannot take threads: still drawn to clear it.
  assert.equal(X.showPlacePicker(one, sole, `node:${N2}`, null), true);
  assert.equal(X.showPlacePicker(one, sole, `sandbox:${BOAT}`, null), true);
  // Where it lists places (no targets): a place that is the only one changes nothing; any other is shown.
  assert.equal(X.showPlacePicker(null, sole, null, P1), false);
  assert.equal(X.showPlacePicker(null, sole, null, P2), true);
  assert.equal(X.showPlacePicker(null, [], null, P1), true);
  // Where it lists targets, the place a thread last ran on is no choice to clear.
  assert.equal(X.showPlacePicker(one, sole, null, P2), false);
  assert.equal(X.showPlacePicker(one, [place(P1, "Hub", null), place(P2, "Studio", N1)], null, P2), false);
  const two = tg(["node", [t("node", `node:${N1}`, "Studio"), t("node", `node:${N2}`, "Home")]]);
  assert.equal(X.showPlacePicker(two, sole, null, null), true);
});

test("the synced rows count as places.targets does, with no read", () => {
  const studio = node(N1, "Studio", noKvm);
  assert.equal(X.countTargetsFromRows([studio], ws()), 1);
  assert.equal(X.hasMultipleTargetsFromRows([studio], boatWs()), false, "a provider with no sandbox connected");
  assert.equal(X.hasMultipleTargetsFromRows([studio, node(N2, "Home", noKvm)], ws()), true, "two machines");
  assert.equal(X.hasMultipleTargetsFromRows([studio, node(N2, "Home", { ...noKvm, state: "off" })], ws()), true, "an off node is still one");
  assert.equal(X.hasMultipleTargetsFromRows([studio, node(N2, "Home", { ...noKvm, revoked: true })], ws()), false, "a revoked node is none");
  assert.equal(X.hasMultipleTargetsFromRows([node(N1, "Studio", vmOn)], ws()), true, "its VM, on");
  assert.equal(X.hasMultipleTargetsFromRows([node(N1, "Studio", vmOff)], ws()), false, "its VM, off");
  assert.equal(X.hasMultipleTargetsFromRows([node(N1, "Studio", { microvm: { available: true } })], ws()), true, "on unless turned off");
  assert.equal(X.hasMultipleTargetsFromRows([node(N1, "Studio", vmOn)], ws(), new Set([N1])), false, "a VM on a node offline cannot take one");
  assert.equal(X.hasMultipleTargetsFromRows([node(N1, "Studio", vmOn)], ws({ hub_state: "paused" })), false, "a paused hub starts nothing");
  const box = node(SB, "boat box", { sandbox: BOAT });
  assert.equal(X.countTargetsFromRows([studio, box], boatWs()), 2, "a sandbox connected that takes threads; the box is no machine");
  assert.equal(X.countTargetsFromRows([studio, box, node("nod_01JD0000000000000000000008", "boat box 2", { sandbox: BOAT })], boatWs()), 2, "one per provider");
  assert.equal(X.countTargetsFromRows([studio, { ...box, revoked: true }], boatWs()), 1);
  assert.equal(X.countTargetsFromRows([studio, { ...box, state: "paused" }], boatWs()), 1);
  assert.equal(X.countTargetsFromRows([studio, box], boatWs(), new Set([SB])), 1, "offline");
  assert.equal(X.countTargetsFromRows([studio, box], ws()), 1, "a provider since removed");
});

test("a provider that runs threads in sandboxes of their own counts with no node row (zero ghost nodes)", () => {
  const studio = node(N1, "Studio", noKvm);
  const POOL = "sbx_01JD0000000000000000000002";
  // A custom plugin that described a private endpoint: its threads' sandboxes are made on demand, never nodes.
  const threads = ws({ sandbox_providers: [{ id: POOL, name: "Cloud pool", kind: "custom", capabilities: { endpoint: true, resume: true } }] });
  assert.equal(X.sandboxRunsThreads(threads.sandbox_providers[0]), true);
  assert.equal(X.countTargetsFromRows([studio], threads), 2, "one machine and one thread-capable provider");
  assert.equal(X.hasMultipleTargetsFromRows([studio], threads), true);
  // The integrated provider runs threads by what pill.dev knows of it, with no capabilities written on its row, and takes
  // one once the hub has run its plugin (it counted its sandboxes); before that, as places.targets says, jobs only.
  const integrated = (more = {}) => ws({ sandbox_providers: [{ id: BOAT, name: "boat.dev", kind: "integrated", plugin: "boat.dev", ...more }] });
  assert.equal(X.sandboxRunsThreads(integrated().sandbox_providers[0]), true);
  assert.equal(X.countTargetsFromRows([studio], integrated()), 1, "its plugin not yet run on the hub");
  assert.equal(X.countTargetsFromRows([studio], integrated({ count: 0 })), 2, "counted by the hub: its plugin runs");
  // One that takes jobs alone (no endpoint), or an integrated one pill.dev does not know to run threads: no choice.
  const jobs = ws({ sandbox_providers: [{ id: POOL, name: "Job pool", kind: "custom", capabilities: { endpoint: false } }] });
  assert.equal(X.countTargetsFromRows([studio], jobs), 1);
  assert.equal(X.countTargetsFromRows([studio], ws({ sandbox_providers: [{ id: POOL, name: "Other", kind: "integrated", plugin: "other" }] })), 1);
  // Counted once, a node row of its or not; a paused hub starts nothing.
  assert.equal(X.countTargetsFromRows([studio, node(SB, "pool box", { sandbox: POOL })], threads), 2);
  assert.equal(X.countTargetsFromRows([studio], { ...threads, hub_state: "paused" }), 1);
  // The badge says where it runs, by the provider's name, never an id.
  // Its thread never gets a node (the hub names none for a sandbox of its own): Running once its sandbox is ready.
  const loc = X.resolveExecLocation({ thread: { id: T1, state: "running", target: `sandbox:${POOL}` }, nodes: [studio], places: [], workspace: threads });
  assert.deepEqual(loc, { kind: "sandbox", icon: "i-cloud", label: "Cloud pool", live: true, detail: "Running in Cloud pool cloud sandbox" });
  clean(loc);
  assert.equal(X.showExecIndicator(loc, X.hasMultipleTargetsFromRows([studio], threads)), true);
  // While its sandbox is made, woken or updated (`sandbox_status`), the turn has not reached it: Runs.
  for (const sandbox_status of ["starting", "waking", "updating"]) {
    const waiting = X.resolveExecLocation({ thread: { id: T1, state: "running", target: `sandbox:${POOL}`, sandbox_status }, nodes: [studio], places: [], workspace: threads });
    assert.deepEqual(waiting, { kind: "sandbox", icon: "i-cloud", label: "Cloud pool", live: false, detail: "Runs in Cloud pool cloud sandbox" }, sandbox_status);
  }
  // `sandbox:auto` and a list of providers run in a sandbox of their own when one of them runs threads.
  const at = (target, workspace) => X.resolveExecLocation({ thread: { id: T1, state: "running", target }, nodes: [studio], places: [], workspace }).live;
  assert.equal(at("sandbox:auto", threads), true);
  assert.equal(at(`sandbox:${BOAT},${POOL}`, threads), true);
  assert.equal(at("sandbox:auto", jobs), false, "jobs alone: it waits for a pool sandbox to take it");
  assert.equal(at(`sandbox:${POOL}`, jobs), false);
  // Idle: where it runs.
  assert.equal(X.resolveExecLocation({ thread: { id: T1, state: "asleep", target: `sandbox:${POOL}` }, nodes: [studio], places: [], workspace: threads }).live, false);
});

test("where a thread runs: the node it was placed on first, in a VM when its target or an awake VM says so", () => {
  const studio = node(N1, "Studio server", vmOn);
  const home = node(N2, "Home server", noKvm);
  const box = node(SB, "boat box", { sandbox: BOAT });
  const places = [place(P1, "Studio place", N1), place(P2, "Home place", N2)];
  const base = { nodes: [studio, home, box], places, workspace: boatWs({ local_node: N1 }) };
  const run = { id: T1, state: "running" };

  let loc = X.resolveExecLocation({ ...base, thread: { ...run, node: N1 } });
  assert.deepEqual(loc, { kind: "local", icon: "i-laptop", label: "Local", live: true, detail: "Local (Studio server)" });
  loc = X.resolveExecLocation({ ...base, thread: { ...run, node: N2 } });
  assert.deepEqual(loc, { kind: "node", icon: "i-server", label: "Home server", live: true, detail: "Running on Home server" });
  loc = X.resolveExecLocation({ ...base, thread: { ...run, node: SB } });
  assert.deepEqual(loc, { kind: "sandbox", icon: "i-cloud", label: "boat.dev", live: true, detail: "Running in boat.dev cloud sandbox" });
  loc = X.resolveExecLocation({ ...base, workspace: ws(), thread: { ...run, node: SB } });
  assert.deepEqual(loc, { kind: "sandbox", icon: "i-cloud", label: "Cloud sandbox", live: true, detail: "Running in a cloud sandbox" });
  loc = X.resolveExecLocation({ ...base, workspace: ws(), targets: tg(["sandbox", [t("sandbox", `sandbox:${BOAT}`, "Home Offbox")]]), thread: { ...run, node: SB } });
  assert.equal(loc.label, "Home Offbox", "its provider's name from the targets");
  loc = X.resolveExecLocation({ ...base, thread: { ...run, node: N1, target: `vm:${N1}` } });
  assert.deepEqual(loc, { kind: "vm", icon: "i-shield", label: "Isolated VM", live: true, detail: "Running in Isolated VM on Studio server" });
  // A VM awake for this thread, with no target saying so; one asleep or stopping does not run it.
  const withVm = (state) => node(N2, "Home server", { microvm: { available: true, active_vms: [{ id: "vm-1", thread_id: T1, label: "x", started_at: 1, state }] } });
  for (const state of ["booting", "running"]) assert.equal(X.resolveExecLocation({ ...base, nodes: [studio, withVm(state)], thread: { ...run, node: N2 } }).kind, "vm", state);
  for (const state of ["sleeping", "stopping"]) assert.equal(X.resolveExecLocation({ ...base, nodes: [studio, withVm(state)], thread: { ...run, node: N2 } }).kind, "node", state);
  // Placed on a node, its place says nothing more.
  assert.equal(X.resolveExecLocation({ ...base, thread: { ...run, node: N2, place: P1 } }).label, "Home server");
  // A node with no name: never its id.
  loc = X.resolveExecLocation({ ...base, nodes: [node(N2, "")], thread: { ...run, node: N2 } });
  assert.deepEqual(loc, { kind: "node", icon: "i-server", label: "Remote machine", live: true, detail: "Running on Remote machine" });
  for (const n of [N1, N2, SB]) clean(X.resolveExecLocation({ ...base, thread: { ...run, node: n } }));
});

test("no node yet: its target before any place the record admitted it at, as the hub sends it", () => {
  const studio = node(N1, "Studio server", vmOn);
  const home = node(N2, "Home server", noKvm);
  const places = [place(P1, "Studio place", N1), place(P2, "Home place", N2)];
  const base = { nodes: [studio, home], places, workspace: boatWs({ local_node: N1 }) };
  // Admitted at Studio's place, waiting for where it is set to run: no node has taken the turn, so it is not Running yet.
  let loc = X.resolveExecLocation({ ...base, thread: { id: T1, state: "running", place: P1, target: `sandbox:${BOAT}` } });
  assert.deepEqual(loc, { kind: "sandbox", icon: "i-cloud", label: "boat.dev", live: false, detail: "Runs in boat.dev cloud sandbox" });
  loc = X.resolveExecLocation({ ...base, thread: { id: T1, place: P1, target: `vm:${N2}` } });
  assert.deepEqual(loc, { kind: "vm", icon: "i-shield", label: "Isolated VM", live: false, detail: "Runs in Isolated VM on Home server" });
  loc = X.resolveExecLocation({ ...base, thread: { id: T1, place: P1, target: `node:${N2}` } });
  assert.deepEqual(loc, { kind: "node", icon: "i-server", label: "Home server", live: false, detail: "Runs on Home server" });
  loc = X.resolveExecLocation({ ...base, thread: { id: T1, place: P2, target: `node:${N1}` } });
  assert.deepEqual(loc, { kind: "local", icon: "i-laptop", label: "Local", live: false, detail: "Local (Studio server)" });
  loc = X.resolveExecLocation({ ...base, workspace: ws(), thread: { id: T1, place: P1, target: `sandbox:${BOAT}` } });
  assert.deepEqual(loc, { kind: "sandbox", icon: "i-cloud", label: "Cloud sandbox", live: false, detail: "Runs in a cloud sandbox" });
  loc = X.resolveExecLocation({ ...base, nodes: [], thread: { id: T1, target: `vm:${N1}` } });
  assert.deepEqual(loc, { kind: "vm", icon: "i-shield", label: "Isolated VM", live: false, detail: "Runs in an Isolated VM" });
  loc = X.resolveExecLocation({ ...base, nodes: [], thread: { id: T1, target: `node:${N2}` } });
  assert.deepEqual(loc, { kind: "node", icon: "i-server", label: "Remote machine", live: false, detail: "Runs on Remote machine" });
  // Inherited: its own, then its project's, then the workspace's, each before a place.
  assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1, place: P1 }, project: { target: `node:${N2}` } }).label, "Home server");
  assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1, place: P2 }, workspace: boatWs({ default_target: `vm:${N1}` }) }).label, "Isolated VM");
  assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1, target: `node:${N2}` }, project: { target: `vm:${N1}` } }).label, "Home server", "its own first");
  // A project's discussion target is already the discussion's own (`thread.target`), so a project row adds nothing more.
  assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1 }, project: { target: `node:${N2}`, discussion_target: `sandbox:${BOAT}` } }).label, "Home server");
});

test("a contact's conversation runs only where the contact is set to run", () => {
  const base = { nodes: [node(N1, "Studio server", vmOn), node(N2, "Home server", noKvm)], places: [place(P2, "Home place", N2)], workspace: boatWs({ default_target: `node:${N1}` }) };
  const contact = (runs_at, more = {}) => ({ id: T1, assistant: { contact_tier: "trusted" }, runs_at, target: `node:${N1}`, ...more });
  assert.equal(X.effectiveTarget({ ...base, thread: contact(`sandbox:${BOAT}`) }), `sandbox:${BOAT}`);
  assert.equal(X.resolveExecLocation({ ...base, thread: contact(`sandbox:${BOAT}`) }).label, "boat.dev");
  assert.equal(X.resolveExecLocation({ ...base, thread: contact(`vm:${N1}`) }).label, "Isolated VM");
  assert.equal(X.resolveExecLocation({ ...base, thread: contact(`node:${N2}`) }).label, "Home server");
  // A place pin names no target: never its own, its project's or the workspace's; its place says.
  assert.equal(X.effectiveTarget({ ...base, thread: contact(`place:${P2}`) }), "");
  assert.equal(X.resolveExecLocation({ ...base, thread: contact(`place:${P2}`, { place: P2 }) }).label, "Home server");
  assert.equal(X.resolveExecLocation({ ...base, thread: contact(null) }), null);
  // The owner's own conversation is placed as any thread.
  assert.equal(X.effectiveTarget({ ...base, thread: { ...contact(`sandbox:${BOAT}`), assistant: { contact_tier: "owner" } } }), `node:${N1}`);
});

test("with no target, its place as the record keeps it: pinned first, then where it was admitted, then its task's", () => {
  const studio = node(N1, "Studio server", vmOn);
  const home = node(N2, "Home server", noKvm);
  const base = { nodes: [studio, home], places: [place(P1, "Studio place", N1), place(P2, "Home place", N2)], workspace: ws({ local_node: N1 }) };
  assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1, pinned_place: P2, place: P1 } }).label, "Home server");
  assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1, place: P2 }, item: { place: P1 } }).label, "Home server");
  assert.equal(X.resolveExecLocation({ ...base, item: { place: P1 } }).label, "Local");
  // A place whose node row is not here: its own name.
  let loc = X.resolveExecLocation({ ...base, nodes: [], thread: { id: T1, place: P2 } });
  assert.deepEqual(loc, { kind: "node", icon: "i-server", label: "Home place", live: false, detail: "Runs on Home place" });
  loc = X.resolveExecLocation({ ...base, nodes: [], thread: { id: T1, place: P1 } });
  assert.deepEqual(loc, { kind: "local", icon: "i-laptop", label: "Local", live: false, detail: "Local (Studio place)" });
  // Nothing set and nowhere placed: nothing to say.
  assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1 } }), null);
  assert.equal(X.resolveExecLocation(base), null);
});

test("Running only while a turn runs; idle, settled or unclaimed work says where it runs", () => {
  const base = { nodes: [node(N1, "Studio server", vmOn), node(N2, "Home server", noKvm), node(SB, "boat box", { sandbox: BOAT })], places: [], workspace: boatWs() };
  for (const state of ["asleep", "warm", "queued", "archived", ""]) {
    assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1, state, node: N2 } }).detail, "Runs on Home server", state);
    assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1, state, node: SB } }).detail, "Runs in boat.dev cloud sandbox", state);
    assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1, state, node: N1, target: `vm:${N1}` } }).detail, "Runs in Isolated VM on Studio server", state);
    assert.equal(X.resolveExecLocation({ ...base, workspace: boatWs({ local_node: N1 }), nodes: [], thread: { id: T1, state, target: `node:${N1}` } }).detail, "Runs locally", state);
  }
  assert.equal(X.resolveExecLocation({ ...base, thread: { id: T1, state: "running", node: N2 } }).detail, "Running on Home server");
  assert.equal(X.resolveExecLocation({ ...base, workspace: boatWs({ local_node: N1 }), nodes: [], thread: { id: T1, state: "running", node: N1, target: `node:${N1}` } }).detail, "Running locally");
  // An unclaimed task: its project's (or the workspace's) target, as any thread there would run; nothing when none.
  const item = { place: null };
  let loc = X.resolveExecLocation({ ...base, item, project: { target: `vm:${N1}` } });
  assert.deepEqual(loc, { kind: "vm", icon: "i-shield", label: "Isolated VM", live: false, detail: "Runs in Isolated VM on Studio server" });
  loc = X.resolveExecLocation({ ...base, item, project: { target: `sandbox:${BOAT}` } });
  assert.deepEqual(loc, { kind: "sandbox", icon: "i-cloud", label: "boat.dev", live: false, detail: "Runs in boat.dev cloud sandbox" });
  assert.equal(X.resolveExecLocation({ ...base, item, workspace: boatWs({ default_target: `node:${N2}` }) }).detail, "Runs on Home server");
  assert.equal(X.resolveExecLocation({ ...base, item, project: {} }), null);
});

test("two locations that say the same are the same", () => {
  const a = { kind: "node", icon: "i-server", label: "Home", detail: "Runs on Home", live: false };
  assert.equal(X.sameLocation(a, { ...a }), true);
  assert.equal(X.sameLocation(a, { ...a, live: true, detail: "Running on Home" }), false);
  assert.equal(X.sameLocation(null, null), true);
  assert.equal(X.sameLocation(a, null), false);
});

test("Settings search offers Where new runs start only while Places draws it", () => {
  const list = [{ name: "Where new runs start", tab: "Places", scope: "system" }, { name: "Isolated VM", tab: "Places", scope: "system" }];
  const words = (r) => r.map((f) => `${f.tab}: ${f.words}`);
  assert.deepEqual(words(F.findSettings("Where new runs start", false, list, true)), ["Places: Where new runs start"]);
  assert.deepEqual(words(F.findSettings("Where new runs start", false, list)), ["Places: Where new runs start"], "shown by default");
  assert.deepEqual(F.findSettings("Where new runs start", false, list, false), []);
  assert.deepEqual(F.findSettings("where new", false, [], false), [], "nor its own words");
  assert.deepEqual(words(F.findSettings("Isolated VM", false, list, false)), ["Places: Isolated VM"], "the rest of Places stays");
});

test("the indicator: with a choice of where, or always in a VM or a sandbox; one machine and it runs there, nothing", () => {
  const at = (kind) => ({ kind, label: "x", detail: "x", icon: "i-server", live: true });
  assert.equal(X.showExecIndicator(null, true), false);
  assert.equal(X.showExecIndicator(undefined, false), false);
  for (const kind of ["node", "local"]) {
    assert.equal(X.showExecIndicator(at(kind), false), false, kind);
    assert.equal(X.showExecIndicator(at(kind), true), true, kind);
  }
  for (const kind of ["sandbox", "vm"]) {
    assert.equal(X.showExecIndicator(at(kind), false), true, kind);
    assert.equal(X.showExecIndicator(at(kind), true), true, kind);
  }
  // One node with a VM it had running this thread in, its VM since turned off: still said.
  const studio = node(N1, "Studio server", vmOff);
  const loc = X.resolveExecLocation({ nodes: [studio], places: [], workspace: ws(), thread: { id: T1, node: N1, target: `vm:${N1}` } });
  assert.equal(X.showExecIndicator(loc, X.hasMultipleTargetsFromRows([studio], ws())), true);
});

// ------------------------------------------------------------ which cloud sandbox runs it (the Queue's groups)

test("the cloud sandbox a running thread is in: its provider by name, else one Cloud sandbox, never an id", () => {
  const BOAT2 = "sbx_01JD0000000000000000000002";
  const SB2 = "nod_01JD0000000000000000000008";
  const studio = node(N1, "Studio server");
  const pool = node(SB, "", { sandbox: BOAT });
  const nameless = node(SB2, "", { sandbox: BOAT2 });
  const workspace = boatWs({ sandbox_providers: [{ id: BOAT, name: "boat.dev", kind: "custom" }, { id: BOAT2, name: "", kind: "custom" }] });
  const boat = { key: `sandbox:${BOAT}`, name: "boat.dev" };
  const cloud = { key: "sandbox", name: "Cloud sandbox" };
  const of = (thread, more = {}) => X.runningSandboxOf({ thread, workspace, nodes: [studio, pool, nameless], ...more });
  const said = [];
  const seen = (r) => (said.push(r), r);

  // On a provider's pool sandbox, connected as a node: that provider, as an array or a map of the nodes.
  assert.deepEqual(seen(of({ id: T1, node: SB })), boat, "a pool sandbox");
  assert.deepEqual(seen(of({ id: T1, node: SB }, { nodes: new Map([[N1, studio], [SB, pool]]) })), boat, "the nodes as a map");
  assert.deepEqual(seen(of({ id: T1, node: SB2 })), cloud, "a provider with no name");
  assert.deepEqual(seen(of({ id: T1, node: SB }, { workspace: ws() })), cloud, "a provider the workspace no longer lists");
  // On a machine's node: that machine, whatever its own, its project's or the workspace's target says since.
  assert.equal(of({ id: T1, node: N1, target: `sandbox:${BOAT}` }), null, "its own target");
  assert.equal(of({ id: T1, node: N1 }, { project: { target: `sandbox:${BOAT}` } }), null, "its project's");
  assert.equal(of({ id: T1, node: N1 }, { workspace: { ...workspace, default_target: "sandbox:auto" } }), null, "the workspace's");

  // No node: a sandbox of its own, by its target, its project's or the workspace's, in that order.
  assert.deepEqual(seen(of({ id: T1, target: `sandbox:${BOAT}`, place: P1 })), boat, "its own target, a stale place aside");
  assert.deepEqual(seen(of({ id: T1, target: `sandbox: ${BOAT} ` })), boat, "spaces around the id");
  assert.deepEqual(seen(of({ id: T1 }, { project: { target: `sandbox:${BOAT}` } })), boat, "its project's target");
  assert.deepEqual(seen(of({ id: T1 }, { workspace: { ...workspace, default_target: `sandbox:${BOAT}` } })), boat, "the workspace's");
  assert.equal(of({ id: T1, target: `node:${N1}` }, { project: { target: `sandbox:${BOAT}` } }), null, "its own target first");
  // A node it names that is gone from the rows: its target then.
  assert.deepEqual(seen(of({ id: T1, node: "nod_gone", target: `sandbox:${BOAT}` })), boat, "a node gone, its target");
  // auto, a list of providers, one unknown or with no name: the one Cloud sandbox.
  for (const target of ["sandbox:auto", "sandbox: auto", `sandbox:${BOAT},${BOAT2}`, "sandbox:sbx_unknown", `sandbox:${BOAT2}`, "sandbox:", "sandbox: "]) {
    assert.deepEqual(seen(of({ id: T1, target })), cloud, target);
  }
  assert.deepEqual(seen(of({ id: T1, target: `sandbox:${BOAT}` }, { workspace: undefined })), cloud, "no workspace row yet");
  // A contact's conversation runs only where the contact is set to run, never its own target.
  const contact = (runs_at) => ({ id: T1, assistant: { contact_tier: "trusted" }, runs_at, target: `node:${N1}` });
  assert.deepEqual(seen(of(contact(`sandbox:${BOAT}`))), boat, "a contact pinned to boat.dev");
  assert.equal(of(contact(`node:${N1}`)), null, "a contact pinned to a machine");
  assert.equal(of({ ...contact(""), target: `sandbox:${BOAT}` }), null, "a contact pinned nowhere: not its own target");
  assert.deepEqual(seen(of({ ...contact(`node:${N1}`), assistant: { contact_tier: "owner" }, target: `sandbox:${BOAT}` })), boat, "the owner's own: its target");

  // A machine, a VM or nothing at all: no sandbox.
  for (const thread of [{ id: T1 }, { id: T1, place: P1 }, { id: T1, target: `vm:${N1}` }, { id: T1, target: `node:${N2}` }, null, undefined]) assert.equal(of(thread), null, J(thread));
  assert.equal(X.runningSandboxOf({ thread: { id: T1 }, nodes: [] }), null, "no rows at all");

  // Never an id, never a Node.
  for (const r of said) {
    assert.ok(!IDS.test(r.name) && !/\bnode\b/i.test(r.name), `no id or Node: ${J(r)}`);
    assert.ok(r.key === "sandbox" || r.key === `sandbox:${BOAT}`, r.key);
  }
});

test("the badge and the Queue agree: a sandbox for the one is a sandbox for the other, by the same name", () => {
  const BOAT2 = "sbx_01JD0000000000000000000002";
  const SB2 = "nod_01JD0000000000000000000008";
  const nodes = [node(N1, "Studio server", vmOn), node(N2, "Home server", noKvm), node(SB, "", { sandbox: BOAT }), node(SB2, "", { sandbox: BOAT2 })];
  const places = [place(P1, "Studio place", N1), place(P2, "Home place", N2)];
  const workspace = boatWs({ sandbox_providers: [{ id: BOAT, name: "boat.dev", kind: "custom" }, { id: BOAT2, name: "", kind: "custom" }] });
  const local = { ...workspace, local_node: N1 };
  const contact = (runs_at, more = {}) => ({ id: T1, state: "running", assistant: { contact_tier: "trusted" }, runs_at, target: `node:${N1}`, ...more });
  const run = (more) => ({ id: T1, state: "running", ...more });
  const cases = [
    ["a provider's pool sandbox", { thread: run({ node: SB, place: P1 }) }, "sandbox"],
    ["a pool sandbox of a provider with no name", { thread: run({ node: SB2 }) }, "sandbox"],
    ["a pool sandbox of a provider gone from the workspace", { thread: run({ node: SB }), workspace: ws() }, "sandbox"],
    ["a machine's node, its own target a sandbox since", { thread: run({ node: N2, target: `sandbox:${BOAT}` }) }, "node"],
    ["a machine's node, its project's target a sandbox", { thread: run({ node: N2 }), project: { target: "sandbox:auto" } }, "node"],
    ["a machine's node, a VM on it", { thread: run({ node: N1, target: `vm:${N1}` }) }, "vm"],
    ["this machine's own node", { thread: run({ node: N1 }), workspace: local }, "local"],
    ["a remote machine's node", { thread: run({ node: N2 }) }, "node"],
    ["a sandbox of its own, by its target", { thread: run({ target: `sandbox:${BOAT}`, place: P1 }) }, "sandbox"],
    ["by its project's target", { thread: run({}), project: { target: `sandbox:${BOAT}` } }, "sandbox"],
    ["by the workspace's", { thread: run({}), workspace: { ...workspace, default_target: `sandbox:${BOAT}` } }, "sandbox"],
    ["sandbox:auto", { thread: run({ target: "sandbox:auto" }) }, "sandbox"],
    ["a list of providers", { thread: run({ target: `sandbox:${BOAT},${BOAT2}` }) }, "sandbox"],
    ["a provider unknown", { thread: run({ target: "sandbox:sbx_unknown" }) }, "sandbox"],
    ["a provider with no name", { thread: run({ target: `sandbox:${BOAT2}` }) }, "sandbox"],
    ["no workspace row yet", { thread: run({ target: `sandbox:${BOAT}` }), workspace: undefined }, "sandbox"],
    ["a node gone from the rows, its target a sandbox", { thread: run({ node: "nod_gone", target: `sandbox:${BOAT}` }) }, "sandbox"],
    ["a node gone from the rows, no target: its place", { thread: run({ node: "nod_gone", place: P2 }) }, "node"],
    ["a contact pinned to boat.dev", { thread: contact(`sandbox:${BOAT}`) }, "sandbox"],
    ["a contact pinned to a machine", { thread: contact(`node:${N2}`) }, "node"],
    ["a contact pinned nowhere, its own target a sandbox", { thread: contact("", { target: `sandbox:${BOAT}` }) }, null],
    ["a VM by its target", { thread: run({ target: `vm:${N2}` }) }, "vm"],
    ["a machine by its target", { thread: run({ target: `node:${N2}` }) }, "node"],
    ["only a place", { thread: run({ place: P2 }) }, "node"],
    ["nothing says", { thread: run({}) }, null],
  ];
  for (const [what, more, kind] of cases) {
    const x = { nodes, places, workspace, ...more };
    const loc = X.resolveExecLocation(x);
    const sb = X.runningSandboxOf(x);
    assert.equal(loc?.kind ?? null, kind, `${what}: the badge's kind`);
    assert.equal(loc?.kind === "sandbox", sb !== null, `${what}: a sandbox for both or for neither (${J({ loc, sb })})`);
    if (sb) assert.equal(loc.label, sb.name, `${what}: the same name`);
    // The same with the nodes as the Queue holds them, by id.
    assert.deepEqual(X.runningSandboxOf({ ...x, nodes: new Map(nodes.map((n) => [n.id, n])) }), sb, `${what}: nodes as a map`);
  }
});

test("execLocation says Machine, never Node, in every word a member reads", () => {
  const src = readFileSync(resolve(here, "../src/thread/execLocation.ts"), "utf8");
  // Every string literal (a label, a detail), comments aside.
  const code = src.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/.*$/gm, "");
  const literals = [...code.matchAll(/"([^"\\]*)"|`([^`]*)`/g)].map((m) => m[1] ?? m[2]);
  for (const l of literals) assert.doesNotMatch(l, /\bNode\b|Remote node/, l);
  assert.match(code, /"Remote machine"/);
});

// ------------------------------------------------------------ against a real hub

const HUB = resolve(here, "../../../target/release/pill-hub");
const FAKE = resolve(here, "fixtures/pill-sandbox-fake");
const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const step = (what) => console.log(`step: ${what}`);
const settle = async (ok, ms = 10_000) => {
  for (let i = 0; i < ms / 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const EXL = (root) => `[...(${root}?.querySelectorAll('.exl') ?? [])].map((e) => ({ label: e.querySelector('.exl-t')?.textContent ?? '', title: e.getAttribute('title') ?? '', aria: e.getAttribute('aria-label') ?? '', kind: e.dataset.exec, icon: e.querySelector('use')?.getAttribute('href') ?? '' }))`;
const HEADER = `document.querySelector('.th .thh')`;
/** Every indicator on the page sits in a thread's header, a task's row or a task's field: never in the sidebar. */
const STRAYS = `[...document.querySelectorAll('.exl')].filter((e) => !e.closest('.thh .who, .al .ar, .fd, .tkfd, .tkwo')).map((e) => e.parentElement?.className ?? '')`;
const leaks = (list) => list.filter((x) => IDS.test(`${x.label} ${x.title} ${x.aria}`) || /\b(vm|node|sandbox):/.test(`${x.title} ${x.aria}`));

async function view(app, width, mode, hash) {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height: width <= 600 ? 844 : 900, deviceScaleFactor: 2, mobile: width <= 600 });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${hash}` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
}
async function openThread(app, thread) {
  await app.run(`__pill.go({ project: ${J(thread.project ?? null)}, screen: { kind: "thread", id: ${J(thread.id)} } })`);
  await app.until(`document.querySelector('#th-title')?.textContent.includes(${J(thread.title || "New thread")})`, 20_000);
}
/** The header holds the indicator within its width: nothing spills, the words are cut short rather than wrap. */
const fits = `(() => {
  const h = ${HEADER}, e = h?.querySelector('.exw .exl');
  if (!h || !e) return 'none';
  const hr = h.getBoundingClientRect(), r = e.getBoundingClientRect(), t = e.querySelector('.exl-t');
  const cs = getComputedStyle(e);
  // A spill is the indicator's only when the header holds its width once the indicator's line is taken out.
  const spillWith = h.scrollWidth > h.clientWidth + 1;
  const line = e.closest('.exw');
  line.style.display = 'none';
  const spillWithout = h.scrollWidth > h.clientWidth + 1;
  line.style.display = '';
  return { inside: r.left >= hr.left - 0.5 && r.right <= hr.right + 0.5, spill: spillWith && !spillWithout, oneLine: r.height <= 24, ellipsis: getComputedStyle(t).textOverflow, color: cs.color, font: cs.fontSize };
})()`;

test("against a real hub: indicators with a choice of where, none with one node, pickers only where there is a choice", async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ signal: t.signal });
  const dir = mkdtempSync(join(tmpdir(), "pill-exl-"));
  try {
    const nodes = rows(app.hub, "node");
    const studio = nodes.find((n) => n.name === "Studio server");
    const homeNode = nodes.find((n) => n.name === "Home server");
    assert.ok(studio && homeNode, "the demo's two nodes");
    assert.ok(await settle(() => rows(app.hub, "node").find((n) => n.id === studio.id)?.microvm?.available === true, 20_000), "Studio server can run a VM");
    const local = rows(app.hub, "workspace")[0]?.local_node === studio.id;
    const studioWord = local ? "Local" : "Studio server";

    // A job-only sandbox provider: added, never connected for threads.
    const plugin = join(dir, "pill-sandbox-fake");
    copyFileSync(FAKE, plugin);
    chmodSync(plugin, 0o755);
    const added = cmd(app.hub, "sandbox_provider.add", { kind: "custom", name: "Home Offbox", plugin });
    assert.equal(added.ok, true, `the provider is added: ${J(added)}`);
    const provider = rows(app.hub, "workspace")[0].sandbox_providers.find((p) => p.name === "Home Offbox");
    assert.ok(provider, "the provider row");

    // A thread at Home, a discussion with Hive, and a task its role's thread claimed.
    const hiveRoles = new Set(rows(app.hub, "role").filter((r) => r.project_role === "hive").map((r) => r.id));
    const all = rows(app.hub, "thread").filter((t) => t.state !== "archived" && t.origin?.kind !== "routine");
    // A member's own thread at Home (a channel's conversation is drawn as a chat, not a thread).
    const homeThread = all.find((t) => !t.project && !t.parent && t.origin?.kind === "member");
    const discussion = all.find((t) => t.project && hiveRoles.has(t.role) && !t.parent);
    // A role's task in progress on a thread of its own (the seed starts one per role, titled as its task).
    const titled = new Map(rows(app.hub, "thread").map((t) => [t.id, t.title]));
    const item = rows(app.hub, "item").find((i) => i.state === "open" && i.claim?.thread && i.outcome && titled.get(i.claim.thread) === i.title);
    assert.ok(homeThread && discussion && item, `demo work: ${J({ home: !!homeThread, discussion: !!discussion, item: !!item })}`);
    const worker = rows(app.hub, "thread").find((t) => t.id === item.claim.thread);
    for (const [t, target] of [
      [homeThread, `node:${studio.id}`],
      [discussion, `vm:${studio.id}`],
      [worker, `node:${studio.id}`],
    ]) {
      const r = cmd(app.hub, "thread.set_target", { thread: t.id, target });
      assert.equal(r.ok, true, `${t.title}: ${J(r)}`);
    }

    // Where each runs: its node, else the target just set, else its place; said by name.
    const wordFor = (id) => {
      const t = rows(app.hub, "thread").find((x) => x.id === id);
      const ws0 = rows(app.hub, "workspace")[0];
      const byNode = (n) => (n === ws0.local_node ? "Local" : rows(app.hub, "node").find((x) => x.id === n)?.name);
      if (t.node) return byNode(t.node);
      // No node yet: its target, as the hub sends it, before any place it was admitted at.
      if (String(t.target ?? "").startsWith("node:")) return byNode(t.target.slice(5));
      const p = rows(app.hub, "place").find((x) => x.id === (t.pinned_place || t.place));
      if (p) return p.node && p.node === ws0.local_node ? "Local" : rows(app.hub, "node").find((x) => x.id === p.node)?.name || p.name;
      return studioWord;
    };
    step("two nodes and a VM: the thread, the discussion and the task say where they run; the sidebar says nothing");
    await view(app, 1440, "ink", "#/");
    await openThread(app, homeThread);
    await app.until(`${EXL(HEADER)}.length === 1`, 15_000);
    let seen = await app.run(EXL(HEADER));
    assert.equal(seen[0].label, wordFor(homeThread.id));
    assert.equal(seen[0].icon, seen[0].label === "Local" ? "#i-laptop" : "#i-server");
    assert.deepEqual(leaks(seen), []);
    assert.deepEqual(await app.run(STRAYS), []);

    await openThread(app, discussion);
    await app.until(`${EXL(HEADER)}[0]?.label === 'Isolated VM'`, 15_000);
    seen = await app.run(EXL(HEADER));
    assert.equal(seen[0].icon, "#i-shield");
    assert.match(seen[0].title, /Isolated VM on Studio server$/);
    assert.equal(seen[0].aria, seen[0].title);
    assert.deepEqual(leaks(seen), []);

    await app.run(`__pill.go({ project: ${J(item.project)}, screen: { kind: "outcome", id: ${J(item.outcome)}, item: ${J(item.id)} } })`);
    const panel = `document.querySelector('.pn.it')`;
    await app.until(`[...(${panel}?.querySelectorAll('.tkwo > h3') ?? [])].some((e) => e.textContent === 'Working on it')`, 25_000);
    // The device's copy of the claiming thread carries the target just set: a worker at rest comes cut in the catch-up
    // (`SLIM_THREAD`: no `target`, no `node`) and is never filled while idle, so the task's panel asks for it whole.
    await app.until(`__pill.the().row('thread', ${J(worker.id)})?.target === ${J(`node:${studio.id}`)}`, 20_000);
    await app.until(`${EXL(panel)}.length === 1`, 20_000);
    seen = await app.run(EXL(panel));
    assert.equal(seen[0].label, wordFor(worker.id), "the task's panel, under who works on it");
    assert.equal(await app.run(`${panel}.querySelector('.exl').closest('.tkwo')?.querySelector('h3')?.textContent`), "Working on it");
    const row = `[...document.querySelectorAll('.al li')].find((li) => li.querySelector('.l1')?.textContent === ${J(item.title)})`;
    await app.until(`${EXL(row)}.length === 1`, 15_000);
    seen = await app.run(EXL(row));
    assert.equal(seen[0].label, wordFor(worker.id), "the task's row");
    assert.equal(await app.run(`${row}.querySelector('.exl').closest('button')?.classList.contains('ar')`), true, "inside the row's own button, not one of its own");
    assert.equal(await app.run(`${row}.querySelectorAll('.exl button, .exl a').length`), 0);
    assert.deepEqual(leaks(seen), []);
    assert.deepEqual(await app.run(STRAYS), []);

    step("a place picker where there is a choice: the Home composer's Where it runs chip, Places' Where new runs start");
    // Where it runs is its own chip beside the model's (spec 5.4), never inside the model picker.
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(`!!document.querySelector('.comp .u-mp-chip') && !!document.querySelector('.comp .pkc.plc')`, 20_000);
    await app.run(`document.querySelector('.comp .pkc.plc').click()`);
    await app.until(`[...document.querySelectorAll('.pkp.plp .pkpl .pkh')].some((h) => h.textContent === 'Where it runs')`, 15_000);
    await app.run(`document.querySelector('.comp .pkc.plc').click()`);
    await app.until(`!document.querySelector('.pkp.plp')`);
    await openThread(app, discussion);
    await app.until(`!!document.querySelector('.comp .pkc.plc')`, 15_000);

    step("the header at 1440, 834 and 390, Dark and Light: within its width, one line, cut short, never orange");
    for (const mode of ["ink", "paper"])
      for (const width of [1440, 834, 390]) {
        await view(app, width, mode, "#/");
        await openThread(app, discussion);
        await app.until(`${EXL(HEADER)}.length === 1`, 15_000);
        await pause(400);
        const f = await app.run(fits);
        assert.equal(f.inside, true, `${mode} ${width}: ${J(f)}`);
        assert.equal(f.spill, false, `${mode} ${width}: ${J(f)}`);
        assert.equal(f.oneLine, true, `${mode} ${width}: ${J(f)}`);
        assert.equal(f.ellipsis, "ellipsis");
        assert.equal(f.font, "12px");
        const [r, g, b] = f.color.match(/\d+/g).map(Number);
        assert.ok(!(r > 200 && g < 140 && b < 90), `not orange: ${f.color}`);
        assert.deepEqual(await app.run(STRAYS), [], `${mode} ${width}`);
      }

    step("down to one node: Home server revoked, Studio server's VM off; the provider still takes jobs only");
    // Nothing set on the discussion: nothing for its picker to keep showing.
    assert.equal(cmd(app.hub, "thread.set_target", { thread: discussion.id, target: null }).ok, true);
    assert.equal(cmd(app.hub, "node.revoke", { node: homeNode.id }).ok, true);
    assert.equal(cmd(app.hub, "node.vm_configure", { node: studio.id, enabled: false }).ok, true);
    assert.ok(await settle(() => rows(app.hub, "node").find((n) => n.id === studio.id)?.vm?.enabled === false), "the VM is off");
    const answer = JSON.parse(execFileSync(HUB, ["read", "places.targets", "{}", "--data", app.hub]).toString());
    const offered = (answer.result?.groups ?? answer.output?.groups ?? answer.groups ?? []).flatMap((g) => g.targets);
    assert.equal(offered.filter((x) => x.available || x.kind === "node").length, 1, `one runnable target: ${J(offered)}`);

    await view(app, 1440, "ink", "#/");
    // The page's own copy says one node before anything is asserted absent.
    await app.until(`__pill.the().row('node', ${J(homeNode.id)})?.revoked === true && __pill.the().row('node', ${J(studio.id)})?.vm?.enabled === false`, 30_000);
    step("one node: no indicator on the thread, the discussion or the task");
    await openThread(app, homeThread);
    await pause(1500);
    assert.deepEqual(await app.run(EXL(HEADER)), []);
    await openThread(app, discussion);
    await pause(1500);
    assert.deepEqual(await app.run(EXL(HEADER)), []);
    step("one node: the discussion's composer has no place chip");
    assert.equal(await app.run(`!!document.querySelector('.comp .pkc.plc')`), false);
    await app.run(`__pill.go({ project: ${J(item.project)}, screen: { kind: "outcome", id: ${J(item.outcome)}, item: ${J(item.id)} } })`);
    await app.until(`!!document.querySelector('.pn.it .tkd')`, 20_000);
    await pause(1000);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.exl')].length`), 0);

    step("one node: the Home composer has no Where it runs chip, no place on the model chip, and the picker no place list");
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    const chip = chipOf(".comp");
    await app.until(`!!${chip}`, 20_000);
    await pause(1500);
    assert.equal(await app.run(`!!document.querySelector('.comp .pkc.plc')`), false, "no place chip");
    // Every name a place or a target goes by: none of them on the chip.
    const names = [...rows(app.hub, "node").map((n) => n.name), ...rows(app.hub, "place").map((p) => p.name), "Home Offbox", "Isolated VM", "Anywhere with room", "Any place"].filter(Boolean);
    const words = await app.run(`${chip}.textContent.trim()`);
    assert.deepEqual(names.filter((n) => words.includes(n)), [], `no place on the chip: ${J(words)}`);
    assert.match(await app.run(`${chip}.getAttribute('aria-label')`), /^Model: /);
    await openPicker(app, chip);
    await pause(800);
    assert.equal(await app.run(`document.querySelectorAll('${MP} .pkpl, ${MP} .pkl').length`), 0, "no place list in the model picker");
    // Gemini 3.8 Flash offers no effort: picked, the picker closes.
    await pickRow(app, "Gemini 3.8 Flash");
    await app.until(`!${isOpen}`, 5_000);
    await app.until(`${chipName(chip)} === 'Gemini 3.8 Flash'`);

    step("one node: Places has no Where new runs start");
    // Settings is a place (UNIFIED_SPEC 7.12): the account button opens it, and Places is its own page.
    await app.run(`document.querySelector('.sft .wsb').click()`);
    await app.until(`location.hash.startsWith('#/settings')`);
    await app.run(`(location.hash = '#/settings/places', true)`);
    await app.until(`!!document.querySelector('.us-page #pl-nodes')`, 15_000);
    await pause(1500);
    assert.equal(await app.run(`!!document.querySelector('#pl-def')`), false);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);

    step("one node, a thread set to the cloud sandbox: its indicator still shows, and its picker stays to clear it");
    // A thread that already runs on Studio server stays there (the hub refuses to move it), so a new one is set to
    // the sandbox. Nothing connects for threads, so it waits there, unplaced.
    await view(app, 1440, "paper", "#/");
    const made = cmd(app.hub, "thread.create", { title: "Sandbox run", target: `sandbox:${provider.id}` });
    assert.equal(made.ok, true, J(made));
    const sandboxed = rows(app.hub, "thread").find((t) => t.title === "Sandbox run");
    assert.ok(sandboxed, "the new thread");
    await openThread(app, sandboxed);
    await app.until(`${EXL(HEADER)}[0]?.label === 'Home Offbox'`, 15_000);
    seen = await app.run(EXL(HEADER));
    assert.equal(seen[0].icon, "#i-cloud");
    assert.equal(seen[0].title, "Runs in Home Offbox cloud sandbox");
    assert.deepEqual(leaks(seen), []);
    await app.until(`!!document.querySelector('.comp-r .pkc.plc')`, 20_000);
    await app.run(`document.querySelector('.comp-r .pkc.plc').click()`);
    await app.until(`[...document.querySelectorAll('.pkp .pkpl .pkh')].some((h) => h.textContent === 'Where it runs')`, 15_000);
    assert.deepEqual(await app.run(STRAYS), []);
  } finally {
    await app.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a role's target comes after the thread's own and before its project's, as the hub places it", () => {
  const studio = node(N1, "Studio server", vmOn);
  const workspace = boatWs({ default_target: `node:${N1}` });
  const role = { id: "rol_tester", target: `vm:${N1}` };
  const project = { id: "prj_lab", target: `sandbox:${BOAT}` };
  // Own, else role's, else project's, else the workspace's.
  assert.equal(X.effectiveTarget({ thread: { target: `node:${N1}` }, role, project, workspace }), `node:${N1}`);
  assert.equal(X.effectiveTarget({ thread: {}, role, project, workspace }), `vm:${N1}`);
  assert.equal(X.effectiveTarget({ thread: {}, role: { id: "rol_none" }, project, workspace }), `sandbox:${BOAT}`);
  assert.equal(X.effectiveTarget({ thread: {}, role: null, project: {}, workspace }), `node:${N1}`);
  // A contact's conversation keeps to its pin, whatever its role says.
  assert.equal(X.effectiveTarget({ thread: { assistant: { contact_tier: "trusted" }, runs_at: `node:${N1}` }, role, project, workspace }), `node:${N1}`);
  // The badge reads it: a thread whose role pins the VM says so before it has a node.
  const loc = X.resolveExecLocation({ thread: { id: T1, state: "asleep" }, role, project: {}, workspace, nodes: [studio], places: [] });
  assert.equal(loc.kind, "vm", J(loc));
  // And the Queue's groups: a role pinned to a provider puts a running thread under it.
  const sb = X.runningSandboxOf({ thread: { id: T1, state: "running" }, role: { id: "r", target: `sandbox:${BOAT}` }, project: {}, workspace, nodes: [] });
  assert.ok(sb && sb.key !== "sandbox", J(sb));
  assert.equal(X.runningSandboxOf({ thread: { id: T1, state: "running" }, role: { id: "r" }, project: {}, workspace, nodes: [] }), null);
});

test("a thread that lives on a machine stays there when it inherits a sandbox it cannot run in, as the hub places it", () => {
  const POOL = "sbx_01JD0000000000000000000002";
  const studio = node(N1, "Studio server");
  const pool = node(SB, "boat box", { sandbox: BOAT });
  const workspace = boatWs();
  // Any list, or a provider whose sandbox it is not in; a machine or a VM never.
  assert.equal(X.sandboxElsewhere("sandbox:auto", ""), true);
  assert.equal(X.sandboxElsewhere(`sandbox:${BOAT},${POOL}`, BOAT), true);
  assert.equal(X.sandboxElsewhere(`sandbox:${BOAT}`, ""), true);
  assert.equal(X.sandboxElsewhere(`sandbox:${BOAT}`, BOAT), false);
  assert.equal(X.sandboxElsewhere(`vm:${N1}`, ""), false);
  assert.equal(X.sandboxElsewhere(`node:${N1}`, ""), false);
  for (const project of [{ target: "sandbox:auto" }, { target: `sandbox:${BOAT},${POOL}` }, { target: `sandbox:${BOAT}` }]) {
    // Its project's, its role's or the workspace's: it stays on its machine.
    assert.equal(X.effectiveTarget({ thread: { id: T1, node: N1 }, project, workspace, nodes: [studio] }), `node:${N1}`, project.target);
    assert.equal(X.effectiveTarget({ thread: { id: T1, node: N1 }, role: project, project: {}, workspace, nodes: [studio] }), `node:${N1}`);
    assert.equal(X.effectiveTarget({ thread: { id: T1, node: N1 }, project: {}, workspace: { ...workspace, default_target: project.target }, nodes: [studio] }), `node:${N1}`);
    // A new thread, on no machine yet, inherits the sandbox.
    assert.equal(X.effectiveTarget({ thread: { id: T1 }, project, workspace, nodes: [studio] }), project.target);
  }
  // One that lives in that provider's sandbox stays in it, whatever other sandbox it inherits: still isolated.
  assert.equal(X.effectiveTarget({ thread: { id: T1, node: SB }, project: { target: `sandbox:${BOAT}` }, workspace, nodes: [pool] }), `sandbox:${BOAT}`);
  for (const target of ["sandbox:auto", `sandbox:${BOAT},${POOL}`, `sandbox:${POOL}`]) {
    assert.equal(X.effectiveTarget({ thread: { id: T1, node: SB }, project: { target }, workspace, nodes: [pool] }), `sandbox:${BOAT}`, target);
    assert.equal(X.inheritedTarget({ project: { target }, workspace, node: SB, nodeSandbox: BOAT }), `sandbox:${BOAT}`, target);
  }
  // A sandbox it cannot run in never hides a level below it can: its role's over its project's VM, its project's over
  // the workspace's VM.
  assert.equal(X.effectiveTarget({ thread: { id: T1, node: N1 }, role: { target: "sandbox:auto" }, project: { target: `vm:${N1}` }, workspace, nodes: [studio] }), `vm:${N1}`);
  assert.equal(X.effectiveTarget({ thread: { id: T1, node: N1 }, project: { target: "sandbox:auto" }, workspace: { ...workspace, default_target: `vm:${N1}` }, nodes: [studio] }), `vm:${N1}`);
  assert.equal(X.inheritedTarget({ role: { target: `sandbox:${BOAT}` }, project: { target: `vm:${N1}` }, workspace, node: N1, nodeSandbox: "" }), `vm:${N1}`);
  // A node row not synced yet: read as a machine of its own (the badge and the Queue never call it a sandbox).
  assert.equal(X.effectiveTarget({ thread: { id: T1, node: N1 }, project: { target: "sandbox:auto" }, workspace, nodes: [] }), `node:${N1}`);
  assert.equal(X.effectiveTarget({ thread: { id: T1, node: N1 }, project: { target: "sandbox:auto" }, workspace, nodes: new Map() }), `node:${N1}`);
  assert.equal(X.runningSandboxOf({ thread: { id: T1, state: "running", node: N1 }, project: { target: "sandbox:auto" }, workspace, nodes: [] }), null);
  // A target of its own is kept as it is, never widened to the machine.
  assert.equal(X.effectiveTarget({ thread: { id: T1, node: N1, target: "sandbox:auto" }, project: {}, workspace, nodes: [studio] }), "sandbox:auto");
  // A contact's conversation keeps to its pin.
  assert.equal(X.effectiveTarget({ thread: { id: T1, node: N1, assistant: { contact_tier: "trusted" }, runs_at: "sandbox:auto" }, project: {}, workspace, nodes: [studio] }), "sandbox:auto");
  // What the composer offers as inherited says the machine, never the sandbox it cannot run in.
  assert.equal(X.inheritedTarget({ project: { target: "sandbox:auto" }, workspace, node: N1, nodeSandbox: "" }), `node:${N1}`);
  assert.equal(X.inheritedTarget({ project: { target: "sandbox:auto" }, workspace }), "sandbox:auto");
  // And the badge: on the Studio server, never a cloud sandbox, running or idle.
  for (const state of ["running", "asleep"]) {
    const loc = X.resolveExecLocation({ thread: { id: T1, state, node: N1 }, project: { target: "sandbox:auto" }, workspace, nodes: [studio], places: [] });
    assert.equal(loc.kind, "node", J(loc));
    assert.equal(loc.label, "Studio server");
  }
  assert.equal(X.runningSandboxOf({ thread: { id: T1, state: "running", node: N1 }, project: { target: "sandbox:auto" }, workspace, nodes: [studio] }), null);
});

test("a thread that lives in a cloud sandbox of its own stays in one when what it inherits moves to a machine, as the hub places it", () => {
  const POOL = "sbx_01JD0000000000000000000002";
  const studio = node(N1, "Studio server");
  const workspace = boatWs();
  const inBoat = { id: T1, sandbox_provider: BOAT };
  // Its project, its role or the workspace moved to a machine, its VM, or cleared: it stays in its provider's sandbox.
  for (const target of [`node:${N1}`, `vm:${N1}`, ""]) {
    const at = target ? { target } : {};
    assert.equal(X.effectiveTarget({ thread: inBoat, project: at, workspace, nodes: [studio] }), `sandbox:${BOAT}`, `project ${target}`);
    assert.equal(X.effectiveTarget({ thread: inBoat, role: at, project: {}, workspace, nodes: [studio] }), `sandbox:${BOAT}`, `role ${target}`);
    assert.equal(X.effectiveTarget({ thread: inBoat, project: {}, workspace: { ...workspace, default_target: target || undefined }, nodes: [studio] }), `sandbox:${BOAT}`, `workspace ${target}`);
    assert.equal(X.inheritedTarget({ project: at, workspace, sandboxProvider: BOAT }), `sandbox:${BOAT}`, target);
    // A new thread, living nowhere yet, inherits the machine.
    if (target) assert.equal(X.effectiveTarget({ thread: { id: T1 }, project: at, workspace, nodes: [studio] }), target);
  }
  // A cloud sandbox it inherits is followed (another provider, any, a list), the first level naming one passing over a
  // machine above it.
  for (const target of ["sandbox:auto", `sandbox:${POOL}`, `sandbox:${POOL},${BOAT}`]) {
    assert.equal(X.effectiveTarget({ thread: inBoat, project: { target }, workspace, nodes: [studio] }), target, target);
    assert.equal(X.effectiveTarget({ thread: inBoat, role: { target: `node:${N1}` }, project: { target }, workspace, nodes: [studio] }), target, target);
  }
  // Its own target wins: only it moves the thread onto a machine.
  assert.equal(X.effectiveTarget({ thread: { ...inBoat, target: `node:${N1}` }, project: { target: "sandbox:auto" }, workspace, nodes: [studio] }), `node:${N1}`);
  // A machine it lives on is read first (the hub never holds both).
  assert.equal(X.effectiveTarget({ thread: { ...inBoat, node: N1 }, project: { target: "sandbox:auto" }, workspace, nodes: [studio] }), `node:${N1}`);
  // A contact's conversation keeps to its pin.
  const contact = { ...inBoat, assistant: { contact_tier: "trusted" }, runs_at: `node:${N1}` };
  assert.equal(X.effectiveTarget({ thread: contact, project: { target: "sandbox:auto" }, workspace, nodes: [studio] }), `node:${N1}`);
  // And the badge: in boat.dev's sandbox, never on the Studio server.
  const loc = X.resolveExecLocation({ thread: { ...inBoat, state: "asleep" }, project: { target: `node:${N1}` }, workspace, nodes: [studio], places: [] });
  assert.equal(loc.kind, "sandbox", J(loc));
  clean(loc);
});

test("an unclaimed task that must run at a machine's place says that machine, never a cloud sandbox it would only inherit", () => {
  const MAC = "nod_01JD0000000000000000000003";
  const PMAC = "plc_01JD0000000000000000000003";
  const PHUB = "plc_01JD0000000000000000000004";
  const PSB = "plc_01JD0000000000000000000005";
  const mac = node(MAC, "MacBook Pro");
  const other = node(N2, "Home server", vmOn);
  const pooled = node(SB, "boat-sbx-1", { sandbox: BOAT });
  const places = [place(PMAC, "MacBook place", MAC), place(P2, "Home place", N2), { id: PHUB, name: "Hub", kind: "hub", node: N2 }, place(PSB, "Pooled sandbox", SB)];
  const threadsWs = (more = {}) => ws({ sandbox_providers: [{ id: BOAT, name: "boat.dev", kind: "integrated", plugin: "boat.dev", count: 1 }], ...more });
  const auto = { target: "sandbox:auto" };
  const remote = { nodes: [mac, other, pooled], places, workspace: threadsWs() };
  const local = { ...remote, workspace: threadsWs({ local_node: MAC }) };
  const autoWs = { ...remote, project: {}, workspace: threadsWs({ default_target: "sandbox:auto" }) };
  const say = (loc) => (clean(loc), loc && `${loc.kind}:${loc.label}`);
  const RUNS_MAC = { kind: "node", icon: "i-server", label: "MacBook Pro", live: false, detail: "Runs on MacBook Pro" };

  // Placed on the MacBook in a sandbox:auto project or workspace: the MacBook (Local where it is local), not started.
  assert.deepEqual(X.resolveExecLocation({ ...remote, item: { place: PMAC }, project: auto }), RUNS_MAC);
  assert.deepEqual(X.resolveExecLocation({ ...autoWs, item: { place: PMAC } }), RUNS_MAC);
  assert.equal(say(X.resolveExecLocation({ ...local, item: { place: PMAC }, project: auto })), "local:Local");
  assert.equal(X.resolveExecLocation({ ...local, item: { place: PMAC }, project: auto }).live, false);
  // Placed on the MacBook in a project on another machine: the MacBook.
  assert.deepEqual(X.resolveExecLocation({ ...remote, item: { place: PMAC }, project: { target: `node:${N2}` } }), RUNS_MAC);
  // An inherited Isolated VM keeps it isolated.
  assert.equal(say(X.resolveExecLocation({ ...remote, item: { place: PMAC }, project: { target: "vm:" + N2 } })), "vm:Isolated VM");
  // A target of its own wins over its place.
  assert.equal(say(X.resolveExecLocation({ ...remote, item: { place: PMAC, target: `sandbox:${BOAT}` }, project: auto })), "sandbox:boat.dev");
  // Its own machine target, no place, in a sandbox:auto workspace: that machine.
  assert.deepEqual(X.resolveExecLocation({ ...autoWs, item: { target: `node:${MAC}` } }), RUNS_MAC);
  // The hub's own place takes no thread: what it inherits stands.
  assert.equal(say(X.resolveExecLocation({ ...remote, item: { place: PHUB }, project: auto })), "sandbox:Cloud sandbox");
  // A place it waits on, open or met (a needs wait stands while its place is up): that machine.
  const needs = (p, resolved) => ({ on: { kind: "needs", of: { kind: "place", place: p } }, ...(resolved ? { resolved: { at: 1 } } : {}) });
  for (const resolved of [false, true]) assert.deepEqual(X.resolveExecLocation({ ...autoWs, item: { waits_on: [needs(PMAC, resolved)] } }), RUNS_MAC, `resolved: ${resolved}`);
  // A provider's sandbox connected as a node says its provider; an Agent-Managed server says the server.
  assert.deepEqual(X.resolveExecLocation({ ...remote, item: { place: PSB }, project: auto }), { kind: "sandbox", icon: "i-cloud", label: "boat.dev", live: false, detail: "Runs in boat.dev cloud sandbox" });
  const am = node(MAC, "mac-1", { agent_managed: { label: "Build box", integration_name: "Hetzner", integration_id: "int_h" } });
  const loc = X.resolveExecLocation({ ...remote, nodes: [am, other], item: { place: PMAC }, project: auto });
  assert.deepEqual(loc, X.agentManagedAt(am, false));
  assert.equal(loc.agentManaged?.label, "Build box");
  // Its node's row not here yet: the place's own name.
  assert.equal(say(X.resolveExecLocation({ ...remote, nodes: [other], item: { place: PMAC }, project: auto })), "node:MacBook place");
  // The indicator is drawn for it where there is a choice of where.
  assert.equal(X.showExecIndicator(X.resolveExecLocation({ ...remote, item: { place: PMAC }, project: auto }), true), true);

  // Threads are never moved to a place here: a thread made for a placed task carries its place's target as its own.
  assert.deepEqual(X.resolveExecLocation({ ...remote, thread: { id: T1, target: `node:${MAC}`, pinned_place: PMAC }, item: { place: PMAC }, project: auto }), RUNS_MAC);
  // A thread in a cloud sandbox of its own, pinned to the MacBook's place by its claim, stays in its sandbox.
  assert.deepEqual(X.resolveExecLocation({ ...remote, thread: { id: T1, state: "running", node: null, target: null, pinned_place: PMAC }, item: { place: PMAC }, project: auto }), {
    kind: "sandbox",
    icon: "i-cloud",
    label: "Cloud sandbox",
    live: true,
    detail: "Running in a cloud sandbox",
  });
  // Claimed, its thread on a node: that node, Running, whatever the task's place says.
  assert.deepEqual(X.resolveExecLocation({ ...remote, thread: { id: T1, state: "running", node: N2 }, item: { place: PMAC }, project: auto }), {
    kind: "node",
    icon: "i-server",
    label: "Home server",
    live: true,
    detail: "Running on Home server",
  });
});

test("the place a task must run at is the one place it names or waits on, as the record reads it; two is none", () => {
  const needs = (p, more = {}) => ({ on: { kind: "needs", of: { kind: "place", place: p } }, ...more });
  assert.equal(X.itemNeedsPlace(null), "");
  assert.equal(X.itemNeedsPlace({}), "");
  assert.equal(X.itemNeedsPlace({ place: P1 }), P1);
  assert.equal(X.itemNeedsPlace({ waits_on: [needs(P1)] }), P1);
  assert.equal(X.itemNeedsPlace({ waits_on: [needs(P1, { resolved: { at: 1 } })] }), P1, "a met wait still names it");
  assert.equal(X.itemNeedsPlace({ waits_on: [needs(P1), needs(P1)], place: P1 }), P1, "the same place counted once");
  assert.equal(X.itemNeedsPlace({ waits_on: [needs(P1)], place: P2 }), "", "two places: none guessed");
  assert.equal(X.itemNeedsPlace({ waits_on: [needs(P1), needs(P2)] }), "");
  assert.equal(X.itemNeedsPlace({ waits_on: [{ on: { kind: "needs", of: { kind: "account", account: "x" } } }] }), "");
  // Two places: what it inherits stands, never one of them.
  const nodes = [node(N1, "Studio server"), node(N2, "Home server")];
  const places = [place(P1, "Studio place", N1), place(P2, "Home place", N2)];
  const workspace = ws({ sandbox_providers: [{ id: BOAT, name: "boat.dev", kind: "integrated", plugin: "boat.dev", count: 1 }] });
  const loc = X.resolveExecLocation({ nodes, places, workspace, item: { waits_on: [needs(P1)], place: P2 }, project: { target: "sandbox:auto" } });
  assert.equal(loc.kind, "sandbox", J(loc));
});

test("an unclaimed task held for a role runs as that role, and waits on it while the roles are read", () => {
  const role = { id: "rol_01JD0000000000000000000001", target: `node:${N2}` };
  const roles = [role];
  const held = { holder: { kind: "agent", role: role.id } };
  assert.equal(X.effectiveThreadRole(null, null, roles, held), role);
  assert.equal(X.effectiveThreadRole(undefined, null, roles, { ...held, target: `node:${N1}` }), role, "its role, whatever it names");
  assert.equal(X.effectiveThreadRole(null, null, [], held), null, "not read yet");
  assert.equal(X.effectiveThreadRole(null, null, roles, { holder: { kind: "member", member: "mem_x" } }), null);
  assert.equal(X.effectiveThreadRole(null, null, roles, null), null);
  assert.equal(X.effectiveThreadRole(null, null, roles), null, "the three-argument call is unchanged");
  // A thread's own role still comes first; the task's holder is not read for it.
  assert.equal(X.effectiveThreadRole({ id: T1 }, null, roles, held), null);
  assert.equal(X.placeWaitsOnRole(null, [], held), true);
  assert.equal(X.placeWaitsOnRole(null, [], { ...held, target: `node:${N1}` }), false, "a target of its own says where");
  assert.equal(X.placeWaitsOnRole(null, [], { holder: { kind: "member", member: "mem_x" } }), false);
  assert.equal(X.placeWaitsOnRole(null, [], {}), false);
  assert.equal(X.placeWaitsOnRole(null), false, "the old call is unchanged");
  assert.equal(X.placeWaitsOnRole({ id: T1, role: role.id }, [], { ...held, target: `node:${N1}` }), true, "a thread reads its own");
  // Its role's machine, nothing set on the task, in a sandbox:auto workspace.
  const nodes = [node(N1, "Studio server"), node(N2, "Home server")];
  const loc = X.resolveExecLocation({ nodes, places: [], role, item: held, project: {}, workspace: ws({ default_target: "sandbox:auto" }) });
  assert.equal(loc.label, "Home server", J(loc));
});

// Residual M1 (cut-row 1-RTT flash): a task's claiming worker at rest is held cut (`SLIM_THREAD`) until its whole row
// comes (`useWholeThread`), and again when a reconnect's catch-up cuts it anew. The cut row has no `target` or `node`,
// so read as is it says where its role, project or workspace runs for a moment, then moves: `ExecWhere` reads a row
// still held cut as not in yet (`whole` false), nothing at all, and the worker's own place once it is whole.
test("a claiming worker's row still held cut says nothing, then the worker's own place once whole", async () => {
  const framesJs = ts.transpileModule(readFileSync(resolve(here, "../../sync/src/frames.ts"), "utf8"), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext },
  }).outputText;
  const dir = mkdtempSync(join(tmpdir(), "pill-frames-"));
  writeFileSync(join(dir, "frames.mjs"), framesJs);
  const { cut, SLIM_THREAD } = await import(pathToFileURL(join(dir, "frames.mjs")).href);
  rmSync(dir, { recursive: true, force: true });

  const nodes = [node(N1, "Studio server"), node(N2, "Home server")];
  const role = { id: "rol_01JD0000000000000000000001" };
  const item = { id: "itm_01JD0000000000000000000001", state: "open", holder: { kind: "agent", role: role.id }, claim: { thread: T1 } };
  const base = { nodes, places: [], role, item, project: { id: "prj_lab" }, workspace: ws({ default_target: `node:${N1}` }) };
  // The worker at rest on Home server, as the hub holds it whole; a list's copy holds it cut.
  const whole = { id: T1, project: "prj_lab", role: role.id, state: "idle", title: "Worker", rev: 7, node: N2, target: `node:${N2}`, last_at: 1 };
  const slim = cut(whole);
  assert.ok(!SLIM_THREAD.includes("target") && !SLIM_THREAD.includes("node"), "a list's row leaves where it runs out");
  assert.equal(slim.node, undefined);
  assert.equal(slim.target, undefined);

  // The flash this fixes: the cut row, read as whole, says the workspace's machine before the worker's.
  assert.equal(X.execWhereLocation({ ...base, thread: slim })?.label, "Studio server", "read as whole, the cut row guesses");
  assert.equal(X.execWhereLocation({ ...base, thread: slim, whole: true })?.label, "Studio server");
  // Held cut: nothing at all, never the inherited place.
  assert.equal(X.execWhereLocation({ ...base, thread: slim, whole: false }), null, "a row still cut is not in yet");
  assert.equal(X.showExecIndicator(X.execWhereLocation({ ...base, thread: slim, whole: false }), true), false, "so no badge is drawn");
  // Whole: the worker's own machine, at once.
  const loc = X.execWhereLocation({ ...base, thread: whole, whole: true });
  assert.deepEqual([loc?.kind, loc?.label], ["node", "Home server"], J(loc));
  assert.equal(X.showExecIndicator(loc, true), true);
  clean(loc);
  // A whole row may leave `target` unset: whole says it is in, never which fields it has (an idle worker with its node).
  const noTarget = { ...whole, target: undefined };
  assert.equal(X.execWhereLocation({ ...base, thread: noTarget, whole: true })?.label, "Home server");
  // No thread (an unclaimed task): `whole` says nothing of it.
  assert.equal(X.execWhereLocation({ ...base, item: { ...item, claim: null }, whole: false })?.label, "Studio server");
  // The roles not read yet still hold back a place that waits on one, as before.
  assert.equal(X.execWhereLocation({ ...base, role: null, thread: noTarget, whole: true, rolesLoaded: false }), null);
  assert.equal(X.execWhereLocation({ ...base, role: null, thread: noTarget, whole: true, rolesLoaded: true })?.label, "Home server");
  assert.equal(X.execWhereLocation({ ...base, role: null, thread: whole, whole: true, rolesLoaded: false })?.label, "Home server", "a target of its own draws at once");

  // ExecWhere reads it through `execWhereLocation`, and ItemExecWhere passes the hold's answer.
  const badge = readFileSync(resolve(here, "../src/thread/ExecBadge.tsx"), "utf8");
  assert.match(badge, /execWhereLocation\(\{ thread: props\.thread, .*whole: props\.whole, rolesLoaded: env\.rolesLoaded\?\.\(\) \}\)/);
  assert.match(badge, /const whole = useWholeThread\(claimed\);/);
  assert.match(badge, /<ExecWhere thread=\{claimed\(\) \? thread\(\) : null\} item=\{props\.item\} whole=\{whole\(\)\}/);
});
