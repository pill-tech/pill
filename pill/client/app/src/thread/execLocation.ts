// Where work runs, said once for every screen: whether there is a choice of where at all (more than one target a
// thread can run on), and where one thread, discussion or task runs now (Local, a node, an Isolated VM, a cloud
// sandbox). Pure, so the node tests read it with no page. Never a raw id in a label or a tooltip.
//
// Two ways to count the targets, kept in step with the hub's `places.targets` (crates/proto/src/targets.rs):
// from its answer (`countRunnableThreadTargets`), and from the rows every client already holds
// (`hasMultipleTargetsFromRows`), so a list of tasks reads no targets per row.

import { allTargets, isMachine, vmOf } from "@pill/sync";
import type { PlaceTargets, Row } from "@pill/sync";
import { LOST_TARGET } from "./lostTarget";
import { displayPlaceTargets, machineLabel } from "../settings/placesWords";
import { failoverChain, offeredChain } from "./failover";
import type { FailoverChain } from "./failover";
import { t as say } from "../i18n/t";
import "../i18n/catalogs/en/composer";

export { LOST_TARGET };

export type ExecKind = "sandbox" | "vm" | "node" | "local";

export interface ExecLocation {
  kind: ExecKind;
  /** Short words: `Local`, a node's name, `Isolated VM`, a provider's name. */
  label: string;
  /** The tooltip and accessible name, in plain words. */
  detail: string;
  icon: "i-cloud" | "i-shield" | "i-server" | "i-laptop";
  /** A turn runs there now (on a node, or in a cloud sandbox of its own once ready): the words say Running, else Runs. */
  live: boolean;
  /**
   * An Agent-Managed server (`node.agent_managed`): a server an integration's agent made and attached for this work.
   * Never a place to pick: the thread stays there, so the indicator is always drawn and the picker gives way to it.
   */
  agentManaged?: AgentManagedAt;
}

/** The server an Agent-Managed location names: its integration's name and id, and the server's own label. */
export interface AgentManagedAt {
  integrationName: string;
  integrationId: string;
  label: string;
}

const str = (v: unknown): string => (typeof v === "string" ? v : "");

// ------------------------------------------------------------ is there a choice of where

/**
 * How many targets a thread could be sent to. With the hub's answer: each node (one offline or paused still counts,
 * runs wait for it), and each Isolated VM or cloud sandbox that can take a thread now. A provider whose sandboxes
 * only take jobs (none connected for threads) is no choice for a thread, so it is not counted. Before the answer
 * (or where none is read), the places in reach that take threads (the hub's own place takes none).
 */
export function countRunnableThreadTargets(targets: PlaceTargets | null | undefined, places: readonly Row[]): number {
  if (targets) return allTargets(targets).filter((t) => t.available || t.kind === "node").length;
  return places.filter((p) => p && p.kind !== "hub").length;
}

export const hasMultipleTargets = (targets: PlaceTargets | null | undefined, places: readonly Row[]): boolean => countRunnableThreadTargets(targets, places) >= 2;

/**
 * Whether a place picker is drawn: there is a choice, or something is already set that the member must be able to see
 * and clear (a target whose node went away; where the picker lists places, a place that is not the only one). With
 * targets the picker lists targets, not places, so a thread's place (where it last ran) asks for nothing.
 */
export function showPlacePicker(targets: PlaceTargets | null | undefined, places: readonly Row[], explicitTarget: string | null | undefined, explicitPlace: string | null | undefined): boolean {
  if (hasMultipleTargets(targets, places)) return true;
  if (str(explicitTarget)) return true;
  if (targets) return false;
  const place = str(explicitPlace);
  if (place && !(places.length === 1 && str(places[0]?.id) === place)) return true;
  return false;
}

/**
 * What a picker says of `target`, set explicitly and not among the targets, kept as the choice so it can be moved:
 * null while it is listed, nothing is set, or the targets have not answered (no flash). A pool the targets never list
 * as one (`sandbox:auto`, a list of providers) is "Cloud sandbox" while one of its providers still runs threads (as the
 * hub places it, `runsInOwnSandbox`); anything else (a revoked machine, a removed provider, a pool with none left) is
 * {@link LOST_TARGET}.
 */
export function unlistedTarget(targets: PlaceTargets | null | undefined, target: string | null | undefined, workspace?: Row | null): string | null {
  if (!targets || !targets.groups.length || !target) return null;
  if (allTargets(targets).some((t) => t.target === target)) return null;
  if (target.startsWith("sandbox:")) {
    const rest = target.slice(8).trim();
    if ((rest === "auto" || rest.includes(",")) && runsInOwnSandbox(target, workspace)) return cloudSandbox().name;
  }
  return LOST_TARGET;
}

/**
 * Whether where new work would start is somewhere it cannot run now, so the picker must stay to move it: `home` (where
 * a project's new discussions start) missing from the targets or unavailable, or `inherited` (the project's or the
 * workspace's) missing, or unavailable and not a node (a node offline still takes its runs once back).
 */
export function startsStuck(targets: PlaceTargets | null | undefined, home: string | null | undefined, inherited: string | null | undefined): boolean {
  if (!targets) return false;
  const all = allTargets(targets);
  const h = str(home);
  if (h) {
    const found = all.find((t) => t.target === h);
    if (!found || !found.available) return true;
  }
  const i = str(inherited);
  if (i) {
    const found = all.find((t) => t.target === i);
    if (!found || (!found.available && found.kind !== "node")) return true;
  }
  return false;
}

/**
 * Whether a sandbox provider runs threads in sandboxes of their own, reached by the hub and never a node (the
 * provider's `capabilities.endpoint`, as `SandboxProvider::effective_capabilities` in crates/proto/src/places.rs
 * reads it: an integrated provider says it by its plugin, a custom one by what its plugin described).
 */
export function sandboxRunsThreads(p: Row | null | undefined): boolean {
  if (!p) return false;
  if (str(p.kind) === "integrated") return INTEGRATED_THREADS.has(str(p.plugin));
  return ((p.capabilities ?? null) as Row | null)?.endpoint === true;
}

/**
 * The integrated providers whose sandboxes run threads (crates/proto/src/places.rs `integrated_capabilities`, those
 * with `endpoint`; boxd.sh and morph.so have no private address). Their rows
 * may carry `capabilities` (`hub.sandbox_described` refreshes them from `describe`; old records carry none), but what
 * an integrated provider's sandboxes can do is pill.dev's own, so their plugin says it here and stored ones are not read.
 */
export const INTEGRATED_THREADS: ReadonlySet<string> = new Set(["boat.dev", "instabox.sh", "daytona.io", "e2b.dev", "sprites.dev", "modal.com", "blaxel.ai"]);

/**
 * Whether a thread can be sent to a provider that runs threads in sandboxes of their own, as far as the rows say: the
 * hub offers one only while its plugin runs on the hub's machine (`hub/src/targets.rs` `sandbox_jobs`). A custom
 * plugin was run by the hub when it was attached (its `describe`); an integrated one is known to run once the hub has
 * counted its sandboxes with it (`count`, written only when its plugin answered).
 */
export function sandboxTakesThreads(p: Row | null | undefined): boolean {
  if (!sandboxRunsThreads(p)) return false;
  return str(p?.kind) !== "integrated" || typeof p?.count === "number";
}

/**
 * The work `places.targets` is read for, as the rows say before it answers: `covers`, whether the work reaches a
 * machine (the reach of that machine's place; one with no place reaches everywhere, as `node_reach` reads it), and
 * `livesOn`, the node work is held on: a contact's conversation, which the hub keeps where it lives (`stays_on`). An
 * owner's thread is never held where it lives now: it moves mid-thread (Thread Mobility), so it passes none. None: the
 * whole workspace.
 */
export interface WorkScope {
  covers?: ((node: Row) => boolean) | null;
  livesOn?: string | null;
  /** The providers seen paused by their operator (`pausedProviders`): one that runs threads takes none, as the answer says. */
  paused?: ReadonlySet<string> | null;
}

/** The sandbox providers the hub lately saw paused by their operator (`workspace.sandbox_paused`); an older hub says none. */
const pausedProviders = (workspace: Row | null | undefined): ReadonlySet<string> => new Set(((workspace?.sandbox_paused as unknown[] | undefined) ?? []).map(str).filter(Boolean));

/** Whether a node is one of a provider's sandboxes, as the hub's `pool` counts them: never an Agent-Managed server. */
const inPool = (n: Row | null | undefined, provider: string): boolean => !!n && !n.revoked && !n.agent_managed && str(n.sandbox) === provider && str(n.state || "running") === "running";

/**
 * The same count as `places.targets` would give (the whole workspace, or the work `scope` names), from the synced rows
 * alone: each machine (not revoked, not a provider's sandbox) the work reaches, each such machine's Isolated VM that can
 * run and is on, and each sandbox provider that takes a thread: one that runs threads in sandboxes of their own (made
 * when a thread needs one, never a node row; `sandboxTakesThreads`), or one with a sandbox connected as a node that
 * takes work. A thread that lives on a node stays there (`hub/src/targets.rs` `stays_on`): every machine is still
 * listed, but only that node's own VM can take it, and no sandbox. `offline`: the nodes the health row says are not
 * connected now; any other node is taken as connected. A paused hub starts nothing, so only the machines count then.
 */
export function countTargetsFromRows(nodes: readonly Row[], workspace: Row | null | undefined, offline?: ReadonlySet<string> | null, scope?: WorkScope | null): number {
  const up = (n: Row) => !offline || !offline.has(str(n.id));
  const running = str(workspace?.hub_state || "running") === "running";
  const covers = scope?.covers;
  const machines = nodes.filter((n) => isMachine(n) && (!covers || covers(n)));
  let count = machines.length;
  if (!running) return count;
  const vmRuns = (n: Row) => {
    const vm = vmOf(n);
    return vm.available && vm.enabled && up(n) && str(n.state || "running") === "running";
  };
  const on = str(scope?.livesOn);
  if (on) {
    const home = machines.find((n) => str(n.id) === on);
    return count + (home && vmRuns(home) ? 1 : 0);
  }
  for (const n of machines) if (vmRuns(n)) count++;
  const providers = ((workspace?.sandbox_providers as Row[] | undefined) ?? []).filter(Boolean);
  const threads = providers.filter((p) => str(p.id) && sandboxRunsThreads(p));
  const isPaused = (p: Row) => !!scope?.paused?.has(str(p.id)) && sandboxRunsThreads(p);
  // One of several paused: the answer still offers the others both by name and as their order (`sandbox:auto`).
  if (threads.length >= 2 && threads.some(isPaused) && threads.some((p) => !isPaused(p) && sandboxTakesThreads(p))) count++;
  for (const p of providers) {
    const id = str(p.id);
    if (!id || isPaused(p)) continue;
    if (sandboxTakesThreads(p) || nodes.some((n) => inPool(n, id) && up(n))) count++;
  }
  return count;
}

export const hasMultipleTargetsFromRows = (nodes: readonly Row[], workspace: Row | null | undefined, offline?: ReadonlySet<string> | null, scope?: WorkScope | null): boolean =>
  countTargetsFromRows(nodes, workspace, offline, scope) >= 2;

/**
 * Whether a place picker is drawn before `places.targets` answers, from the rows alone, scoped as the hub scopes its
 * answer, so it rarely flashes in or out once that comes: `where.thread` reads what reaches that thread (a thread moves
 * mid-thread, Thread Mobility: where it lives now, on a machine or in a cloud sandbox, never narrows the choice; an
 * Isolated VM's thread and a contact's conversation are locked instead, `mobilityLock`); `where.project` what reaches
 * the project's work; neither, the whole workspace. `reached`: whether the work reaches a place (a node with no place passes `undefined`); none, every place.
 * `target`: one already set keeps the picker, so it can be cleared. `home` and `inherited` (as `startsStuck` reads
 * them): where new work would start, kept when the rows already say it cannot run there (`stuckFromRows`; a cloud
 * sandbox, `sandboxStuck`). Where only the answer can say (a VM that cannot run, a node gone from the rows), the picker
 * still comes in once it does. `offered`: what the rows say the answer will list (`placeBeforeTargets`, `naming`), where
 * the caller has it; else worked out here.
 */
export function placeChoiceBeforeTargets(i: {
  nodes: readonly Row[];
  workspace: Row | null | undefined;
  offline?: ReadonlySet<string> | null;
  places: readonly Row[];
  where?: { thread?: string | null; project?: string | null } | null;
  thread?: Row | null;
  reached?: ((place: Row | undefined) => boolean) | null;
  target?: string | null;
  home?: string | null;
  inherited?: string | null;
  offered?: PlaceTargets | null;
}): boolean {
  if (str(i.target)) return true;
  const scoped = !!(str(i.where?.thread) || str(i.where?.project));
  const reached = scoped ? i.reached : null;
  const scope: WorkScope = {
    covers: reached ? (n) => reached(i.places.find((p) => p && str(p.node) === str(n.id))) : null,
    // A contact's conversation stays where it lives, as the hub's answer will say (`stays_on`); an owner's thread
    // moves, so it is held nowhere.
    livesOn: str(i.where?.thread) && str(i.thread?.id) === str(i.where?.thread) && isContact(i.thread) ? str(i.thread?.node) || null : null,
    paused: pausedProviders(i.workspace),
  };
  if (stuckFromRows(i.nodes, scope, i.home, i.inherited)) return true;
  if ([str(i.home), str(i.inherited)].some((target) => sandboxStuck(i, target))) return true;
  return hasMultipleTargetsFromRows(i.nodes, i.workspace, i.offline, scope);
}

/**
 * Whether the rows already say `startsStuck` will hold once `places.targets` answers for this work: `home` or
 * `inherited` names a machine (`node:`, or `vm:` on it) the work does not reach, which the answer leaves out; or, for
 * work held on a node (`scope.livesOn`, a contact's conversation), a sandbox or another node's VM (a node offline still
 * counts, so `node:` elsewhere is not stuck).
 */
function stuckFromRows(nodes: readonly Row[], scope: WorkScope, home: string | null | undefined, inherited: string | null | undefined): boolean {
  const on = str(scope.livesOn);
  const stuck = (target: string): boolean => {
    if (!target) return false;
    if (on && target.startsWith("sandbox:")) return true;
    const m = /^(node|vm):(.+)$/.exec(target);
    if (!m) return false;
    if (on && m[1] === "vm" && m[2] !== on) return true;
    const n = nodes.find((x) => x && str(x.id) === m[2]);
    return !!n && isMachine(n) && !!scope.covers && !scope.covers(n);
  };
  return stuck(str(home)) || stuck(str(inherited));
}

/**
 * Whether the rows already say `startsStuck` will hold for work that starts at `target`, a cloud sandbox: its provider
 * is paused, gone from the workspace, or out of the work's reach, as the list they give says. Never where that may only
 * not be known yet: no workspace read, a provider the hub has not counted (`sandboxTakesThreads`), or, for one that
 * takes work only in a sandbox connected as a node, no node read.
 */
function sandboxStuck(i: Parameters<typeof placeChoiceBeforeTargets>[0], target: string): boolean {
  if (!target.startsWith("sandbox:") || !i.workspace) return false;
  const providers = ((i.workspace.sandbox_providers as Row[] | undefined) ?? []).filter((p) => p && (target === "sandbox:auto" ? sandboxRunsThreads(p) : str(p.id) === target.slice(8)));
  const paused = pausedProviders(i.workspace);
  const unknown = (p: Row) => (sandboxRunsThreads(p) ? !sandboxTakesThreads(p) && !paused.has(str(p.id)) : !i.nodes.length);
  if (str(i.workspace.hub_state || "running") === "running" && providers.some(unknown)) return false;
  return startsStuck(i.offered ?? placeBeforeTargets(i).naming, null, target);
}

/**
 * What `places.targets` will list for some work, from the synced rows alone (crates/proto/src/targets.rs
 * `Places::targets`): each provider, `sandbox:auto` said as its order where two or more run threads, each machine's
 * Isolated VM that can run, each machine; in the hub's groups and order (its own machine first, then by name), each
 * available as far as the rows say. `reached`: whether the work reaches a row's `reach`; none, the whole workspace.
 */
function targetsFromRows(nodes: readonly Row[], workspace: Row | null | undefined, places: readonly Row[], reached: ((row: Row | undefined) => boolean) | null, offline?: ReadonlySet<string> | null): PlaceTargets {
  const own = (reach: unknown): boolean => !reached || reached({ reach } as Row);
  const running = str(workspace?.hub_state || "running") === "running";
  const up = (n: Row) => running && !offline?.has(str(n.id)) && str(n.state || "running") === "running";
  const providers = ((workspace?.sandbox_providers as Row[] | undefined) ?? []).filter((p) => p && str(p.id) && (!p.reach || own(p.reach)));
  const threads = providers.filter(sandboxRunsThreads);
  // One that runs threads takes one only while the hub can run its plugin (`sandboxTakesThreads`) and its operator has not
  // paused it, a sandbox connected or not; any other, once one of its sandboxes is connected.
  const paused = pausedProviders(workspace);
  const takes = (p: Row) => running && (sandboxRunsThreads(p) ? sandboxTakesThreads(p) && !paused.has(str(p.id)) : nodes.some((n) => inPool(n, str(p.id)) && up(n)));
  const local = str(workspace?.local_node);
  const first = (n: Row) => (local && str(n.id) === local ? 0 : 1);
  const by = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);
  const machines = nodes.filter(isMachine).sort((a, b) => first(a) - first(b) || by(str(a.name).toLowerCase(), str(b.name).toLowerCase()) || by(str(a.id), str(b.id)));
  const covers = (n: Row) => !reached || reached(places.find((p) => p && str(p.node) === str(n.id)));
  // In the hub's own words, as its answer will say them: `Picker.tsx` says them in the app's language as it draws them.
  const groups: PlaceTargets["groups"] = [
    {
      kind: "sandbox",
      name: "Sandbox providers",
      targets: [
        ...providers.map((p) => ({ target: `sandbox:${str(p.id)}`, kind: "sandbox" as const, label: str(p.name), available: takes(p) })),
        ...(threads.length >= 2 ? [{ target: "sandbox:auto", kind: "sandbox" as const, label: threads.map((p) => str(p.name)).join(" → "), available: threads.some(takes) }] : []),
      ],
    },
    {
      kind: "vm",
      name: "Isolated VMs on machines",
      targets: machines
        .filter((n) => vmOf(n).available && vmOf(n).enabled && (n.vm_reach ? own(n.vm_reach) : covers(n)))
        .map((n) => ({ target: `vm:${str(n.id)}`, kind: "vm" as const, label: `${str(n.name)}, Isolated VM`, available: up(n) })),
    },
    { kind: "node", name: "Machines (direct)", targets: machines.filter(covers).map((n) => ({ target: `node:${str(n.id)}`, kind: "node" as const, label: str(n.name), available: up(n) })) },
  ];
  return displayPlaceTargets({ groups: groups.filter((g) => g.targets.length) }, str(workspace?.local_node) || null);
}

/**
 * What the place chip and its open list say before `places.targets` answers, from the rows alone, so both say the same
 * once that comes: the target set, else where new work starts (`home`), else what it inherits, each named as the answer
 * will name it; empty where none is ("Any place"). Never the thread's place: that is where it last ran, not where it is
 * set to run (#64000 m3). `chain`: providers tried in order, in their parts, as the chip draws them. `targets`: what the
 * list offers meanwhile. `unlisted`: a target set and not among them, as {@link unlistedTarget} says it where the rows
 * hold what it names; one they do not hold may only not have come yet, so it says its kind ("Machine", "Isolated VM",
 * "Cloud sandbox"), never lost and never what the work would otherwise inherit.
 * `reachUnsettled`: `reached` is only part of what the work may reach (a parent not come yet), so it narrows the list
 * alone: `naming`, what a place is named by, leaves it out, and a target set out of that part is listed all the same, in
 * its own group as the whole list has it, so its row stays where it is once the parent comes.
 */
export function placeBeforeTargets(i: Parameters<typeof placeChoiceBeforeTargets>[0] & { reachUnsettled?: boolean }): { words: string; chain: FailoverChain | null; targets: PlaceTargets; naming: PlaceTargets; unlisted: string | null } {
  const scoped = !!(str(i.where?.thread) || str(i.where?.project));
  const reached = scoped ? (i.reached ?? null) : null;
  const listed = targetsFromRows(i.nodes, i.workspace, i.places, reached, i.offline);
  const targets = reached && i.reachUnsettled ? targetsFromRows(i.nodes, i.workspace, i.places, null, i.offline) : listed;
  const said = { targets: listed, naming: targets };
  const labelOf = (target: string): string => allTargets(targets).find((t) => t.target === target)?.label ?? "";
  const chainOf = (target: string): FailoverChain | null => (labelOf(target) ? offeredChain(allTargets(targets), target) : (targetWords(target, [], i.workspace)?.chain ?? null));
  const set = str(i.target);
  const held = set.startsWith("sandbox:") ? !!i.workspace : i.nodes.some((n) => n && str(n.id) === set.slice(set.indexOf(":") + 1));
  const unlisted = held ? unlistedTarget(targets, set, i.workspace) : (targetWords(set, i.nodes, i.workspace)?.words ?? null);
  if (unlisted) return { words: unlisted, chain: unlisted === LOST_TARGET ? null : chainOf(set), ...said, unlisted };
  // Named, and out of the part of the reach that is in: kept as the choice where the whole list has it, so neither its
  // place nor its "Unavailable" changes once the parent comes.
  if (set && labelOf(set) && !allTargets(listed).some((t) => t.target === set)) {
    const offered = new Set([set, ...allTargets(listed).map((t) => t.target)]);
    const groups = targets.groups.map((g) => ({ ...g, targets: g.targets.filter((t) => offered.has(t.target)) })).filter((g) => g.targets.length);
    return { words: labelOf(set), chain: chainOf(set), targets: { ...targets, groups }, naming: targets, unlisted };
  }
  const home = str(i.home);
  const starts = !!home && (!!labelOf(home) || (home.startsWith("sandbox:") && ((i.workspace?.sandbox_providers as Row[] | undefined) ?? []).some(sandboxRunsThreads)));
  for (const target of [set || (starts ? home : ""), str(i.inherited)]) {
    const words = target && (labelOf(target) || sandboxTargetName(target, i.workspace, targets));
    if (words) return { words, chain: chainOf(target), ...said, unlisted };
  }
  return { words: "", chain: null, ...said, unlisted };
}

// ------------------------------------------------------------ where one runs

export interface ExecInputs {
  thread?: Row | null;
  /** The thread's role, whose own target comes after the thread's and before its project's. */
  role?: Row | null;
  item?: Row | null;
  project?: Row | null;
  workspace?: Row | null;
  nodes: readonly Row[];
  places: readonly Row[];
  targets?: PlaceTargets | null;
}

/** A provider's name, from the workspace's providers or the targets; never its id. */
function providerName(id: string, workspace: Row | null | undefined, targets: PlaceTargets | null | undefined): string {
  const p = ((workspace?.sandbox_providers as Row[] | undefined) ?? []).find((x) => x && str(x.id) === id);
  const fromTargets = targets ? allTargets(targets).find((t) => t.target === `sandbox:${id}`)?.label : "";
  return str(p?.name) || str(fromTargets) || cloudSandbox().name;
}

/**
 * A cloud sandbox target's name as the header says it (`sandboxAt`): its provider's, else "Cloud sandbox" (`sandbox:auto`
 * or a list, which `places.targets` names only with two or more providers that run threads). Empty for any other target.
 */
export function sandboxTargetName(target: string | null | undefined, workspace: Row | null | undefined, targets?: PlaceTargets | null): string {
  const t = str(target);
  return t.startsWith("sandbox:") ? providerName(t.slice(8), workspace, targets) : "";
}

// `live`: a turn runs now, so it says Running; otherwise where it runs (idle, settled, not started, unclaimed).
const sandboxAt = (label: string, live: boolean): ExecLocation => ({
  kind: "sandbox",
  icon: "i-cloud",
  label,
  live,
  detail: label === cloudSandbox().name ? say(live ? "composer.place.runningCloud" : "composer.place.runsCloud") : say(live ? "composer.place.runningCloudOf" : "composer.place.runsCloudOf", { name: label }),
});

const vmAt = (host: string, live: boolean): ExecLocation => ({
  kind: "vm",
  icon: "i-shield",
  label: say("composer.place.vm"),
  live,
  detail: host ? say(live ? "composer.place.runningVmOn" : "composer.place.runsVmOn", { name: host }) : say(live ? "composer.place.runningVm" : "composer.place.runsVm"),
});

const localAt = (name: string, live: boolean): ExecLocation => ({
  kind: "local",
  icon: "i-laptop",
  label: say("composer.place.local"),
  live,
  detail: name ? say("composer.place.localOf", { name }) : say(live ? "composer.place.runningLocal" : "composer.place.runsLocal"),
});

const nodeAt = (name: string, live: boolean): ExecLocation => {
  const label = name || say("composer.place.remote");
  return { kind: "node", icon: "i-server", label, live, detail: say(live ? "composer.place.runningOn" : "composer.place.runsOn", { name: label }) };
};

/**
 * An Agent-Managed server's location: its label (else the node's name), its integration's name beside it, said in
 * plain words (never an id, never a mid-dot). A server detached since (revoked) runs nothing now.
 */
export function agentManagedAt(node: Row, live: boolean): ExecLocation {
  const m = (node.agent_managed ?? {}) as Row;
  const label = str(m.label) || str(node.name) || say("composer.place.server");
  const integrationName = str(m.integration_name) || say("composer.place.cloudName");
  const on = live && !node.revoked;
  return {
    kind: "node",
    icon: "i-cloud",
    label,
    live: on,
    detail: say(on ? "composer.place.runningManaged" : "composer.place.runsManaged", { name: label, app: integrationName }),
    agentManaged: { integrationName, integrationId: str(m.integration_id), label },
  };
}

/**
 * The node a thread is bound to when it is an Agent-Managed server still attached: the node it lives on, else its own
 * `node:` target. One disconnected since (revoked) binds nothing: the thread's place picker comes back, its target
 * Unavailable, so it can be moved.
 */
export function agentManagedNodeOf(thread: Row | null | undefined, nodes: readonly Row[]): Row | null {
  const find = (id: string) => (id ? (nodes.find((n) => n && str(n.id) === id) ?? null) : null);
  const bound = (n: Row | null) => (n && n.agent_managed && !n.revoked ? n : null);
  const on = find(str(thread?.node));
  if (on) return bound(on);
  const own = str(thread?.target);
  return bound(own.startsWith("node:") ? find(own.slice(5)) : null);
}

const TARGET = /^(sandbox|vm|node):./;

/**
 * Whether a thread with no node and this target runs in a cloud sandbox of its own (`hub/src/targets.rs` `place`): a
 * `sandbox:<provider>` that runs threads, or `sandbox:auto` or a list of providers where one does
 * (`thread_candidates`).
 */
function runsInOwnSandbox(target: string, workspace: Row | null | undefined): boolean {
  if (!target.startsWith("sandbox:")) return false;
  const providers = ((workspace?.sandbox_providers as Row[] | undefined) ?? []).filter(Boolean);
  const rest = target.slice(8).trim();
  if (rest === "auto") return providers.some(sandboxRunsThreads);
  const named = rest.split(",").map((x) => x.trim()).filter(Boolean);
  return named.some((id) => sandboxRunsThreads(providers.find((p) => str(p.id) === id)));
}

/**
 * Whether `target`, inherited by a thread that lives on a machine (`nodeSandbox`: the provider whose sandbox that
 * machine is, if one), is a cloud sandbox it cannot run in: any list of providers, or a provider whose sandbox it does
 * not live in (`targets::sandbox_elsewhere`). A machine or a VM never is.
 */
export function sandboxElsewhere(target: string, nodeSandbox: string): boolean {
  if (!target.startsWith("sandbox:")) return false;
  const rest = target.slice(8).trim();
  if (rest === "auto" || rest.includes(",")) return true;
  return rest !== nodeSandbox;
}

/**
 * What a thread inherits (its role's, else its project's, else the workspace's), as the hub reads it for a thread
 * that names no target of its own (`targets::effective_for_bound`). One that lives on a machine already (`node`) never
 * takes a cloud sandbox it cannot run in: on a machine of its own, the next level down it can run at (a VM under a
 * sandbox), else its machine; in a provider's sandbox (`nodeSandbox`), that provider's sandbox. One that lives in a
 * cloud sandbox of its own (`sandboxProvider`, on no machine) is never pulled onto a machine: the first cloud sandbox
 * it inherits, else its provider's sandbox. Empty when none applies.
 */
export function inheritedTarget(i: { item?: Row | null; role?: Row | null; project?: Row | null; workspace?: Row | null; node?: string; nodeSandbox?: string; sandboxProvider?: string }): string {
  // A task's own target (`item.target`) is ahead of its role's, its project's and the workspace's, for work no thread runs yet.
  const levels = [str(i.item?.target), str(i.role?.target), str(i.project?.target), str(i.workspace?.default_target)].filter(Boolean);
  const first = levels[0] ?? "";
  if (!i.node && i.sandboxProvider) return levels.find((t) => t.startsWith("sandbox:")) ?? `sandbox:${i.sandboxProvider}`;
  if (!i.node || !first) return first;
  if (i.nodeSandbox) return sandboxElsewhere(first, i.nodeSandbox) ? `sandbox:${i.nodeSandbox}` : first;
  return levels.find((t) => !sandboxElsewhere(t, "")) ?? `node:${i.node}`;
}

/**
 * A project's Hive: the role every member-started discussion in it runs as (`record/src/may.rs` `project_role`), so a
 * new discussion inherits its target before the project's. Only its project role says it, as the hub reads it: a role
 * merely named Hive is not the project's Hive, and a project with none has none (its discussions inherit the
 * project's target). None outside a project.
 */
export function projectHiveRole(roles: readonly Row[], project: string | null | undefined): Row | null {
  const id = str(project);
  if (!id) return null;
  return (
    roles.find((r) => {
      const scope = (r?.scope ?? null) as Row | null;
      return !!r && str(scope?.kind) === "project" && str(scope?.project) === id && str(r.project_role) === "hive";
    }) ?? null
  );
}

/**
 * Whether a thread row is the device's own drawing of a discussion the member just started in a project, before the
 * hub answers (`predict.ts` `thread.create`: `rev` and `created_rev` 0, no parent, no role named, started by a member).
 * The hub runs every such discussion as the project's Hive (`record/src/may.rs` `project_role`).
 */
export function isPredictedMemberDiscussion(thread: Row | null | undefined): boolean {
  if (!thread || !str(thread.project) || str(thread.role) || thread.parent) return false;
  if (Number(thread.rev) !== 0 || Number(thread.created_rev) !== 0) return false;
  return str(((thread.origin ?? null) as Row | null)?.kind) === "member";
}

/**
 * The role a thread runs as, as far as the rows say now: its own; else, for a member's new discussion the hub has not
 * answered yet (`isPredictedMemberDiscussion`), the Hive of its project (`project`, else the thread's own), which the
 * hub assigns it. None otherwise: a thread the hub keeps with no role (a worker, an assistant's) is never taken for
 * Hive, and a role not read yet is none until it is. With no thread, a task's (`item`): the role it is held for
 * (`holder` an agent's role), which its worker runs as.
 */
export function effectiveThreadRole(thread: Row | null | undefined, project: string | null | undefined, roles: readonly Row[], item?: Row | null): Row | null {
  if (!thread) {
    const held = itemHolderRole(item);
    return held ? (roles.find((r) => r && str(r.id) === held) ?? null) : null;
  }
  const own = str(thread?.role);
  if (own) return roles.find((r) => r && str(r.id) === own) ?? null;
  if (!isPredictedMemberDiscussion(thread)) return null;
  return projectHiveRole(roles, str(project) || str(thread?.project));
}

/** The role a task is held for (`holder`, an agent's role): its worker runs as it. Empty for a member or none. */
function itemHolderRole(item: Row | null | undefined): string {
  const h = (item?.holder ?? null) as Row | null;
  return h && str(h.kind) === "agent" ? str(h.role) : "";
}

/**
 * Whether where a thread runs waits on its role, so that until the roles are read its place is better not drawn than
 * drawn as its project's for a moment: it runs as a role (its own, or Hive for a just-sent discussion) and names no
 * place of its own. A target of its own, a contact's conversation (it runs where its contact is set to) or an
 * Agent-Managed server it is bound to (`nodes` its node, when read) say where with no role. A thread on a machine
 * still waits: its role says whether it runs on that machine or in its Isolated VM (`inheritedTarget`). With no
 * thread, a task (`item`) held for a role with no target of its own waits too: its role may set an Isolated VM or a
 * machine ahead of its project's target.
 */
export function placeWaitsOnRole(thread: Row | null | undefined, nodes?: readonly Row[], item?: Row | null): boolean {
  if (!thread) return !!item && !str(item.target) && !!itemHolderRole(item);
  if (str(thread.target)) return false;
  const contact = (thread.assistant ?? null) as Row | null;
  if (contact && str(contact.contact_tier) !== "owner") return false;
  if (nodes && agentManagedNodeOf(thread, nodes)) return false;
  return !!str(thread.role) || isPredictedMemberDiscussion(thread);
}

/** A node by id, from a list or a map of them. */
function nodeIn(nodes: ReadonlyMap<string, Row> | readonly Row[] | undefined, id: string): Row | undefined {
  if (!id || !nodes) return undefined;
  return Array.isArray(nodes) ? (nodes as readonly Row[]).find((n) => n && str(n.id) === id) : (nodes as ReadonlyMap<string, Row>).get(id);
}

/**
 * The one place a task must run at, as the record reads it (`record/src/hub.rs` `item_place`): each place it waits on
 * (`WaitOn::Needs { of: Needs::Place }`; a needs wait stands while its place is up too, so one met still names it) and
 * the place it names (`item.place`), counted once each. Empty when it names none, or more than one (the hub refuses
 * to start its worker then, so none is guessed).
 */
export function itemNeedsPlace(item: Row | null | undefined): string {
  const places = new Set<string>();
  for (const w of (item?.waits_on as Row[] | undefined) ?? []) {
    const on = (w?.on ?? null) as Row | null;
    const of = (on?.of ?? null) as Row | null;
    if (str(on?.kind) === "needs" && str(of?.kind) === "place" && str(of?.place)) places.add(str(of?.place));
  }
  if (str(item?.place)) places.add(str(item?.place));
  return places.size === 1 ? [...places][0]! : "";
}

/**
 * The target it runs on, as the hub places it (`hub/src/targets.rs` `placing`): a contact's conversation runs only
 * where the contact is set to run (a place pin names no target); any other its own, else what it inherits
 * ([`inheritedTarget`]: a thread that lives on a machine stays there rather than inherit a sandbox it cannot run in, and
 * one that lives in a cloud sandbox of its own stays in one rather than inherit a machine).
 * Empty when none applies.
 */
export function effectiveTarget(i: Pick<ExecInputs, "thread" | "role" | "project" | "workspace"> & { item?: Row | null; nodes?: ReadonlyMap<string, Row> | readonly Row[] }): string {
  const a = (i.thread?.assistant ?? null) as Row | null;
  if (a && str(a.contact_tier) !== "owner") {
    const pin = str(i.thread?.runs_at);
    return TARGET.test(pin) ? pin : "";
  }
  const own = str(i.thread?.target);
  if (own) return own;
  const node = str(i.thread?.node);
  // A task's own target is for the thread that takes it (`thread.create` with it): once a thread runs the work, that
  // thread's own target (or its role's, its project's, the workspace's) says where, as the hub reads it.
  return inheritedTarget({
    item: i.thread ? null : i.item,
    role: i.role,
    project: i.project,
    workspace: i.workspace,
    node,
    nodeSandbox: str(nodeIn(i.nodes, node)?.sandbox),
    sandboxProvider: node ? "" : str(i.thread?.sandbox_provider),
  });
}

/**
 * Where it runs, in the hub's order: the node it was placed on; else, for a task no thread has claimed that names no
 * target of its own, the machine whose place it must run at (over a target it only inherits, bar an Isolated VM); else
 * its target (`hub/src/runner/dispatch.rs` sends a thread
 * with no node to its target's node, whatever place the record admitted it at); else, only with no target, its place
 * as the record keeps it (`pinned_place`, then `place`, then its task's). Null when none says.
 */
export function resolveExecLocation(i: ExecInputs): ExecLocation | null {
  const target = effectiveTarget(i);
  // Running once a node has taken the turn: one the record admitted that waits for its target says Runs. A thread in a
  // cloud sandbox of its own never gets a node (the hub names none for it), so it says Running once its sandbox is
  // ready (`sandbox_status` gone: the turn reached it), and Runs while that sandbox is made ready.
  const running = str(i.thread?.state) === "running";
  const live = running && (str(i.thread?.node) ? true : runsInOwnSandbox(target, i.workspace) && !str(i.thread?.sandbox_status));
  const placeOf = (id: string) => (id ? i.places.find((p) => p && str(p.id) === id) : undefined);
  const nodeOf = (id: string) => (id ? i.nodes.find((n) => n && str(n.id) === id) : undefined);
  const localNode = str(i.workspace?.local_node);
  // A machine a task's place names (`fallback`: the place's name while its node's row is not here): a provider's
  // sandbox connected as a node says its provider, an Agent-Managed server says so, the local one Local.
  const onMachine = (nodeId: string, fallback: string, on: boolean): ExecLocation => {
    const n = nodeOf(nodeId);
    if (n && str(n.sandbox)) return sandboxAt(providerName(str(n.sandbox), i.workspace, i.targets), on);
    if (n && n.agent_managed && !n.revoked) return agentManagedAt(n, on);
    if (localNode && nodeId === localNode) return localAt(machineLabel(str(n?.name) || fallback, true), on);
    return nodeAt(str(n?.name) || fallback, on);
  };

  // 0. An Agent-Managed server it lives on, or names as its own target: it never moves from there.
  const managed = agentManagedNodeOf(i.thread, i.nodes);
  if (managed) return agentManagedAt(managed, running && !!str(i.thread?.node));

  // 1. Placed on a node.
  const node = nodeOf(str(i.thread?.node));
  if (node) {
    if (str(node.sandbox)) return sandboxAt(providerName(str(node.sandbox), i.workspace, i.targets), live);
    const threadId = str(i.thread?.id);
    // Only a VM awake for this thread: one asleep or stopping no longer runs it.
    const inVm = !!threadId && vmOf(node).active.some((v) => v.thread_id === threadId && (v.state === "booting" || v.state === "running"));
    const isLocal = !!localNode && str(node.id) === localNode;
    if (target.startsWith("vm:") || inVm) return vmAt(machineLabel(str(node.name), isLocal), live);
    if (isLocal) return localAt(machineLabel(str(node.name), true), live);
    return nodeAt(str(node.name), live);
  }

  // 1b. A task no thread has claimed yet, with no target of its own, that must run at a machine's place
  // (`itemNeedsPlace`): its worker starts there (`targets::place_target`), over a cloud sandbox or another machine it
  // would only inherit; an inherited Isolated VM keeps it isolated, and the hub's own place takes no thread. Not yet
  // started, so it says Runs. A thread is never read here: `thread.create` writes its place's target as its own, and
  // a claim pins a place without moving it from where it runs.
  if (!i.thread && !str(i.item?.target)) {
    const placeRow = placeOf(itemNeedsPlace(i.item));
    if (placeRow && str(placeRow.kind) !== "hub" && str(placeRow.node) && !target.startsWith("vm:")) return onMachine(str(placeRow.node), str(placeRow.name), false);
  }

  // 2. Its target.
  if (target.startsWith("sandbox:")) return sandboxAt(providerName(target.slice(8), i.workspace, i.targets), live);
  if (target.startsWith("vm:")) return vmAt(machineLabel(str(nodeOf(target.slice(3))?.name), !!localNode && target.slice(3) === localNode), live);
  if (target.startsWith("node:")) {
    const id = target.slice(5);
    if (localNode && id === localNode) return localAt(machineLabel(str(nodeOf(id)?.name), true), live);
    return nodeAt(str(nodeOf(id)?.name), live);
  }

  // 3. Its place, when no target applies.
  const placeRow = placeOf(str(i.thread?.pinned_place)) ?? placeOf(str(i.thread?.place)) ?? placeOf(str(i.item?.place));
  if (placeRow) {
    const onNode = nodeOf(str(placeRow.node));
    if (localNode && str(placeRow.node) === localNode) return localAt(machineLabel(str(onNode?.name) || str(placeRow.name), true), live);
    return nodeAt(str(onNode?.name) || str(placeRow.name), live);
  }
  return null;
}

/**
 * What `ExecWhere` says: where it runs (`resolveExecLocation`), or null while that is not read yet, so that nothing is
 * said rather than a guess. Not read yet: its thread's row still held cut (`whole` false, from `useWholeThread`), so
 * where the thread runs (`target`, `node`) is not in and the cut row would read as one that names none, its role's,
 * project's or task's place shown for a moment (a whole row may leave either unset, so only the hold says it is
 * whole); or, with the roles not read yet (`rolesLoaded` false), a role where it runs waits on (`placeWaitsOnRole`):
 * nothing, rather than where its project runs for a moment. A thread or task that names its own place draws at once.
 */
export function execWhereLocation(i: ExecInputs & { whole?: boolean; rolesLoaded?: boolean }): ExecLocation | null {
  if (i.thread && i.whole === false) return null;
  if (i.rolesLoaded === false && !i.role && placeWaitsOnRole(i.thread, i.nodes, i.item)) return null;
  return resolveExecLocation(i);
}

/** The cloud sandbox a running thread is in, as the Queue groups it: one fold per provider, never its raw id. */
export interface RunningSandbox {
  /** The group's key: `sandbox:<provider id>` for a named provider, else `sandbox` (one "Cloud sandbox" for the rest). */
  key: string;
  /** The provider's name; `Cloud sandbox` when no named provider says. */
  name: string;
}

const cloudSandbox = (): RunningSandbox => ({ key: "sandbox", name: say("composer.place.cloud") });

/** A named provider's group, or the one "Cloud sandbox" group when the id names none with a name. */
function sandboxGroup(id: string, workspace: Row | null | undefined): RunningSandbox {
  const p = ((workspace?.sandbox_providers as Row[] | undefined) ?? []).find((x) => x && str(x.id) === id);
  return id && p && str(p.name) ? { key: `sandbox:${str(p.id)}`, name: str(p.name) } : cloudSandbox();
}

/**
 * Whether a thread runs in a cloud sandbox, and which provider's, in the order `resolveExecLocation` reads it: the node
 * it was placed on (a provider's sandbox connected as a node; a machine's node keeps it on that machine, whatever its
 * target says since), else, with no node, its target (`sandbox:<provider>`, or `sandbox:auto` or a list of providers,
 * which name no one provider). Null when it runs on a machine. `auto`, a list, and a provider unknown or with no name
 * share the one "Cloud sandbox" group.
 */
export function runningSandboxOf(i: {
  thread?: Row | null;
  role?: Row | null;
  project?: Row | null;
  workspace?: Row | null;
  nodes: ReadonlyMap<string, Row> | readonly Row[];
}): RunningSandbox | null {
  const id = str(i.thread?.node);
  const node = !id ? undefined : Array.isArray(i.nodes) ? (i.nodes as readonly Row[]).find((n) => n && str(n.id) === id) : (i.nodes as ReadonlyMap<string, Row>).get(id);
  if (node) return str(node.sandbox) ? sandboxGroup(str(node.sandbox), i.workspace) : null;
  const target = effectiveTarget(i);
  if (!target.startsWith("sandbox:")) return null;
  const rest = target.slice(8).trim();
  return rest && rest !== "auto" && !rest.includes(",") ? sandboxGroup(rest, i.workspace) : cloudSandbox();
}

/**
 * Whether the indicator is drawn: wherever there is more than one target, and always for an Isolated VM, a cloud
 * sandbox or an Agent-Managed server (it is worth knowing). One machine and it runs there: nothing to say.
 */
export function showExecIndicator(loc: ExecLocation | null | undefined, hasMultiple: boolean): boolean {
  if (!loc) return false;
  return hasMultiple || loc.kind === "sandbox" || loc.kind === "vm" || !!loc.agentManaged;
}

/** Two locations that say the same, so a memo that works one out again draws nothing new. */
export const sameLocation = (a: ExecLocation | null | undefined, b: ExecLocation | null | undefined): boolean =>
  a === b ||
  (!!a &&
    !!b &&
    a.kind === b.kind &&
    a.label === b.label &&
    a.detail === b.detail &&
    a.icon === b.icon &&
    a.live === b.live &&
    a.agentManaged?.integrationName === b.agentManaged?.integrationName &&
    a.agentManaged?.integrationId === b.agentManaged?.integrationId);

// ------------------------------------------------------------ moving a thread mid-thread

/** A contact's conversation: a line's thread whose contact is not the owner, run where its contact is set to. */
export function isContact(t: Row | null | undefined): boolean {
  const a = (t?.assistant ?? null) as Row | null;
  return !!a && str(a.contact_tier) !== "owner";
}

/**
 * Why a thread's "Where it runs" cannot be changed, if it cannot (Thread Mobility): only an Isolated VM's thread (it
 * never leaves one, `vm_confined`) and a contact's conversation (it runs where its contact is set to). Any other
 * thread, on a machine or in a cloud sandbox, moves to any target that reaches it. `label`: where it runs, in short
 * words (never an id); `reason`: why it stays, short. `machine`: the Isolated VM's machine, only where `label` is it and
 * its Isolated VM (`Studio server · Isolated VM`), so a chip can say that part as its badge; never read back out of the
 * label, as a machine's own name may hold a ` · `.
 */
export interface MobilityLock {
  kind: "vm" | "contact";
  label: string;
  machine?: string;
  reason: string;
}

export const VM_LOCK_REASON = "Stays in its Isolated VM";
export const CONTACT_LOCK_REASON = "Set by the contact";

export function mobilityLock(i: { thread?: Row | null; inherited?: string | null; nodes: ReadonlyMap<string, Row> | readonly Row[]; workspace?: Row | null; label?: (target: string) => string }): MobilityLock | null {
  const t = i.thread;
  if (!t || !str(t.id)) return null;
  // Said from the rows at once ("Studio server · Isolated VM", a machine's or a provider's name), the hub's own label
  // once its answer is in: never a bare kind while the answer is on its way.
  const words = (target: string) => (TARGET.test(target) ? i.label?.(target) || targetWords(target, i.nodes, i.workspace)?.words || "" : "");
  // An Isolated VM is said one way before and after that answer (the hub's label has a comma): by its machine, in parts.
  const inVmOf = (target: string): Pick<MobilityLock, "label" | "machine"> | null => {
    const machine = vmMachine(target, i.nodes, i.workspace);
    return machine ? { label: say("composer.place.vmAt", { name: machine }), machine } : null;
  };
  if (isContact(t)) {
    const pin = str(t.runs_at);
    const node = nodeIn(i.nodes, str(t.node));
    const local = str(i.workspace?.local_node);
    // The hub's own machine named by its container reads "Pill hub" here too, as a pin naming it does (`targetWords`).
    const on = machineLabel(str(node?.name), !!local && local === str(node?.id));
    return { kind: "contact", ...(inVmOf(pin) ?? { label: words(pin) || on || say("composer.place.contact") }), reason: CONTACT_LOCK_REASON };
  }
  const target = str(t.target) || str(i.inherited);
  const node = nodeIn(i.nodes, str(t.node));
  const id = str(t.id);
  const inVm = !!node && vmOf(node).active.some((v) => v.thread_id === id && (v.state === "booting" || v.state === "running"));
  if (!target.startsWith("vm:") && !inVm) return null;
  // The machine it is (or will be) in: the node it lives on while a VM there runs it, else its target's.
  const vm = inVm ? `vm:${str(node!.id)}` : target;
  return { kind: "vm", ...(inVmOf(vm) ?? { label: say("composer.place.vm") }), reason: VM_LOCK_REASON };
}

// ------------------------------------------------------------ a task's one-off target

/** The machine whose Isolated VM a target is (`vm:` alone), by the name it is said by; empty for any other target, or one not known. */
export const vmMachine = (target: string | null | undefined, nodes: ReadonlyMap<string, Row> | readonly Row[], workspace: Row | null | undefined): string => {
  const t = str(target).trim();
  return t.startsWith("vm:") ? machineNamed(t.slice(3).trim(), nodes, workspace) : "";
};

/** A machine's name by its id, the hub's own named by its container as "Pill hub" (#36979); empty while not known. */
const machineNamed = (id: string, nodes: ReadonlyMap<string, Row> | readonly Row[], workspace: Row | null | undefined): string => {
  const local = str(workspace?.local_node);
  return machineLabel(str(nodeIn(nodes, id)?.name), !!local && local === id);
};

/**
 * A task's own target (`item.target`, set once for it: ahead of its role's, its project's and the workspace's), in the
 * words a badge says it: a machine by its name, `<Machine> · Isolated VM`, `Cloud sandbox` for any provider that runs
 * threads, a provider by its name (several tried in order: their names, first to last). Never an id, never "node":
 * one no longer known says what kind it is. Null when it names none. `chain`: the several in their parts, for a badge.
 */
export function targetWords(target: string | null | undefined, nodes: ReadonlyMap<string, Row> | readonly Row[], workspace: Row | null | undefined): { kind: ExecKind; icon: ExecLocation["icon"]; words: string; chain?: FailoverChain } | null {
  const t = str(target).trim();
  const m = /^(sandbox|vm|node):(.+)$/.exec(t);
  if (!m) return null;
  const rest = m[2]!.trim();
  if (m[1] === "sandbox") {
    if (rest === "auto") return { kind: "sandbox", icon: "i-cloud", words: cloudSandbox().name };
    const providers = ((workspace?.sandbox_providers as Row[] | undefined) ?? []).filter(Boolean);
    const names = rest
      .split(",")
      .map((x) => x.trim())
      .filter(Boolean)
      .map((id) => str(providers.find((p) => str(p.id) === id)?.name));
    if (!names.length || !names.every(Boolean)) return { kind: "sandbox", icon: "i-cloud", words: cloudSandbox().name };
    const chain = failoverChain(names);
    return { kind: "sandbox", icon: "i-cloud", words: chain?.full ?? names[0]!, ...(chain ? { chain } : {}) };
  }
  const local = str(workspace?.local_node);
  const name = machineNamed(rest, nodes, workspace);
  if (m[1] === "vm") return { kind: "vm", icon: "i-shield", words: name ? say("composer.place.vmAt", { name }) : say("composer.place.vm") };
  return { kind: local && local === rest ? "local" : "node", icon: local && local === rest ? "i-laptop" : "i-server", words: name || say("composer.place.machine") };
}
