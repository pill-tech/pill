// Places' words that read from facts alone (UX-24): what a machine's threads say, its hub's name, its slots. Pure, so
// the list's row, a machine's page and a place's page say each fact the same way, and a test reads them with no page.

import type { PlaceTarget, PlaceTargets, Row } from "@pill/sync";
import "../i18n/catalogs/en/fleet";
import { t } from "../i18n/t";

/** The name a container gives itself (`box-node-…`, a Docker id): a machine's address, never a name a person chose. */
const CONTAINER_HOST = /^(?:box-node-[0-9a-z-]+|[0-9a-f]{12}|[0-9a-f]{32,64})$/i;

/**
 * What becomes of new runs once the place they start at is off or gone: nothing takes them instead. The place stays
 * chosen, and its runs fail, until a person puts it right or chooses another.
 */
export const RUNS_FAIL = () => t("fleet.placesWords.newRunsFailUntilChoose");

/** The hub's machine when it has no name a person would know it by. */
export const HUB_LABEL = () => t("fleet.placesWords.pillHub");

/** A container's own hostname, as opposed to a name a person gave a machine. */
export function isContainerHost(name: string): boolean {
  return CONTAINER_HOST.test(name.trim());
}

/** The hub's machine by its name, or "Pill hub" while it has none a person chose (blank, or a container's hostname). */
export function hubLabel(name: string): string {
  const n = name.trim();
  return !n || isContainerHost(n) ? HUB_LABEL() : n;
}

/** A machine's name as a screen says it: the hub's own (`isLocal`) named by its container reads "Pill hub"; any other
 * name, and every other machine's, as it is. Blank stays blank, for the caller's own words. */
export function machineLabel(name: string, isLocal: boolean): string {
  return isLocal && isContainerHost(name) ? HUB_LABEL() : name;
}

/** A synced row, as far as these words read one. */
type Bag = Readonly<Record<string, unknown>>;
const s = (v: unknown): string => (typeof v === "string" ? v : "");

/** What the hub names the place it makes for its own machine: no name a person chose. */
const HUB_PLACE_NAME = "This machine";

/**
 * A place's name as a screen says it. One on the hub's own machine (`localNode`) as `machineLabel` says it; still called
 * "This machine", it goes by its machine's name in `nodes`, as where a thread runs does (`resolveExecLocation`).
 */
export function placeLabel(p: Bag | undefined, nodes: readonly Bag[], localNode: string | null | undefined): string {
  const name = s(p?.name);
  if (!localNode || s(p?.node) !== localNode) return name;
  const machine = name.trim() === HUB_PLACE_NAME ? s(nodes.find((n) => s(n.id) === localNode)?.name) : "";
  return machineLabel(machine || name, true);
}

/**
 * The places a channel's "Runs on" offers after its own first choice, "The hub", by id and name: only the one it is set
 * to already (`chosen`), so it can be moved back. The hub alone runs channels, and skips one set to any place
 * (`hub/src/channels.rs`, `RecordBook::channels`), so no other is offered; none chosen, there is nothing to pick.
 */
export function runsOnPlaces(places: readonly Bag[], nodes: readonly Bag[], localNode: string | null | undefined, chosen: string): Array<{ id: string; name: string }> {
  return chosen ? [{ id: chosen, name: placeLabel(places.find((p) => s(p.id) === chosen), nodes, localNode) || t("fleet.placesWords.anotherMachine") }] : [];
}

/**
 * Why a channel set to a place (`chosen`) is stopped. Only another machine is named: the hub's own (as `runsOnPlaces`
 * may call it, "Pill hub") beside "Channels run only on the hub" would contradict itself.
 */
export function stoppedWords(places: readonly Bag[], nodes: readonly Bag[], localNode: string | null | undefined, chosen: string): string {
  const p = places.find((x) => s(x.id) === chosen);
  if (p && (s(p.kind) === "hub" || (!!localNode && s(p.node) === localNode))) return t("fleet.placesWords.stoppedRunsSetting");
  return t("fleet.placesWords.stoppedSetChannelsRunOnly", { placeLabel: placeLabel(p, nodes, localNode) || t("fleet.placesWords.anotherMachine2") });
}

/** Where a kept change says someone runs: "Approved Sam as Trusted on iMessage, runs on X", "Sam: now runs on X, …". */
const RAN_ON = /((?:, |: )(?:now )?runs on )(This machine|[0-9a-z-]+)(?=, |$)/gi;

/**
 * A kept change's summary as a screen says it. The hub writes "Pill hub" for its own machine now, but one written before
 * holds its container's hostname: that hostname, while it is still the machine's name, reads "Pill hub", and "This
 * machine", the hub's own place, reads as its machine does. Any other name stays as written, a container's hostname too:
 * it may be another machine's from before it was renamed. So does every name while the hub's own machine is not known.
 */
export function changeWords(nodes: readonly Bag[], localNode: string | null | undefined): (summary: string) => string {
  const own = localNode ? s(nodes.find((n) => s(n.id) === localNode)?.name).trim() : "";
  if (!own) return (summary) => summary;
  const label = machineLabel(own, true);
  const isOwn = (name: string) => name === HUB_PLACE_NAME || (isContainerHost(own) && name.toLowerCase() === own.toLowerCase());
  return (summary) => summary.replace(RAN_ON, (all, before: string, name: string) => (isOwn(name) ? `${before}${label}` : all));
}

/**
 * A machine's state from its health row. Restarting into its update, or not back yet just after the hub started, is no
 * fault; an older hub says neither, so a machine that is not up is offline.
 */
export function placeState(x: Bag): "up" | "updating" | "reconnecting" | "offline" {
  return x.up ? "up" : x.updating ? "updating" : x.reconnecting ? "reconnecting" : "offline";
}

/** A machine's row in Health, by its id (a row from an older hub has none: by its name); none while Health says nothing of it. */
export function machineHealth(health: Bag | null | undefined, machine: Bag): Row | undefined {
  return ((health?.places as Row[] | undefined) ?? []).find((x) => x.kind === "node" && (x.id && machine.id ? x.id === machine.id : x.name === machine.name));
}

/** Why a machine that is not up is away, a key `awaySaid` says: restarting into its update, not back yet since the hub started, else offline. */
export function awayWord(health: Bag | undefined): Away {
  const state = health ? placeState(health) : "offline";
  return state === "updating" ? "Updating" : state === "reconnecting" ? "Reconnecting" : "Offline";
}

/**
 * Of `machines`, those an answer from before said were away, the ones Health says are up now, by id in one string: what a
 * page asks again on. Empty while none is; the same string while the same ones are, so an answer that changes nothing is
 * not asked for over and over.
 */
export function backUp(health: Bag | null | undefined, machines: readonly Bag[]): string {
  return machines.filter((m) => machineHealth(health, m)?.up === true).map((m) => s(m.id)).sort().join(" ");
}

const VM_SUFFIX = ", Isolated VM";
const REASON = /^(.*) (is offline|is paused|is off)$/;

/**
 * `places.targets`' answer as a screen says it (#36979): the hub names a machine by its own name, so the hub's own
 * machine (`localNode`) named by its container (`box-node-…`) reads "Pill hub", as Places says it everywhere else
 * (UX-24): its own target, its Isolated VM ("Pill hub, Isolated VM") and why either cannot take a run ("Pill hub is
 * offline"). Every other machine, and a hub's machine a person named, is left as the hub said it. The same answer
 * when nothing changes, so a screen that reads it twice draws nothing new.
 */
export function displayPlaceTargets(targets: PlaceTargets, localNode: string | null | undefined): PlaceTargets {
  if (!localNode) return targets;
  const local = (t: PlaceTarget) => t.target === `node:${localNode}` || t.target === `vm:${localNode}`;
  const relabel = (t: PlaceTarget): PlaceTarget => {
    if (!local(t)) return t;
    const vm = t.target.startsWith("vm:") && t.label.endsWith(VM_SUFFIX);
    const label = vm ? `${machineLabel(t.label.slice(0, -VM_SUFFIX.length), true)}${VM_SUFFIX}` : machineLabel(t.label, true);
    const why = t.reason ? REASON.exec(t.reason) : null;
    const reason = why && isContainerHost(why[1]!) ? `${HUB_LABEL()} ${why[2]}` : t.reason;
    return label === t.label && reason === t.reason ? t : { ...t, label, ...(reason != null ? { reason } : {}) };
  };
  let changed = false;
  const groups = targets.groups.map((g) => {
    const ts = g.targets.map(relabel);
    if (ts.every((t, i) => t === g.targets[i])) return g;
    changed = true;
    return { ...g, targets: ts };
  });
  return changed ? { ...targets, groups } : targets;
}

/**
 * `displayPlaceTargets`, kept for one reader: the same answer handed in (and the same local node) gives back the very
 * same object, so a screen that reads it in every flush draws nothing new and the reader's own flush is untouched.
 */
export function displayedTargets(): (targets: PlaceTargets, localNode: string | null | undefined) => PlaceTargets {
  let lastIn: PlaceTargets | undefined;
  let lastNode: string | null | undefined;
  let lastOut: PlaceTargets | undefined;
  return (targets, localNode) => {
    if (targets !== lastIn || localNode !== lastNode) {
      lastIn = targets;
      lastNode = localNode;
      lastOut = displayPlaceTargets(targets, localNode);
    }
    return lastOut!;
  };
}

/** Threads running against the slots a place has: "3 of 48 active"; with no cap, the count alone ("1 thread"). */
export function slotsLabel(busy: number, cap: number): string {
  if (cap > 0) return t("fleet.placesWords.active", { busy, cap });
  return busy === 1 ? t("fleet.placesWords.n1Thread") : t("fleet.placesWords.threads", { busy });
}

/**
 * A machine's Threads, one model for its row and its page: its place switched off takes none ("Off", while its State
 * still says how the machine itself runs); offline or turned off, nothing is said; else its slots.
 */
export function threadsLabel(p: { placeOff: boolean; up: boolean; busy: number; cap: number }): string {
  if (p.placeOff) return t("fleet.placesWords.off");
  if (!p.up) return "";
  return slotsLabel(p.busy, p.cap);
}

/** Why a machine is away, as the hub's Health knows it. A key, never drawn: `awaySaid` says it. */
export type Away = "Offline" | "Updating" | "Reconnecting";
const AWAY: readonly Away[] = ["Offline", "Updating", "Reconnecting"];

/** Why a machine is away, in the reader's language: "Offline" where nothing says more. */
export function awaySaid(away?: string): string {
  return away === "Updating" ? t("fleet.progress.updating") : away === "Reconnecting" ? t("fleet.placesWords.reconnecting") : t("fleet.remoteCommands.offline");
}

/** A heartbeat said beside a machine's State: the State already says why it is away, so only when it was last seen. */
export function seenLabel(beat: string): string {
  const away = AWAY.map(awaySaid).find((w) => beat.startsWith(w));
  return (away ? beat.slice(away.length).replace(/^(?:, |，)/, "") : beat).replace(/^seen/, "Seen");
}
