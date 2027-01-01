// A stand-in fleet for the tests and the layout lint: the workspace row's
// update fields and `fleet.status` shaped as the hub keeps them
// (`pill_proto::fleet`), and each rollout command applied as the hub would.
// Only a test harness loads it (`__pill.fleet.fixture`), never a shipped
// build.

import { setFixture, touched } from "./data";
import type { FleetCheck, FleetCommand, FleetCounts, FleetRollout, FleetStatus, NodeUpdate, NodeUpdateState, UpdateAvailable, UpdateDownload, UpdateProgress } from "./data";

/**
 * What a release touches: the hub and the machines, interrupting running threads (`nodes`); the hub alone, threads
 * running on (`hub`); the hub alone, but its swap stops the node on its own machine, interrupting its threads
 * (`local`); the machines alone, catching up with a hub that runs a newer release already (`catchup`); or a hub that
 * does not say (`unsaid`, an older hub), read as interrupting.
 */
export type Scope = "hub" | "nodes" | "local" | "catchup" | "unsaid";

/** A release's scope fields as the hub says them, none for a hub that does not say. */
const scopeFields = (scope: Scope | undefined): Pick<UpdateAvailable, "interrupts_threads" | "updates_nodes" | "updates_hub"> =>
  scope === "unsaid"
    ? {}
    : { interrupts_threads: scope !== "hub", updates_nodes: scope !== "hub" && scope !== "local", ...(scope === "catchup" ? { updates_hub: false } : {}) };

export interface FixtureOptions {
  /**
   * Where the fleet stands: nothing new, a release found, or a rollout of it (under way, ended, or called off). A
   * rollout of a catch-up (`scope: "catchup"`) is the machines' alone (`include_hub: false`) to the hub's release, each
   * connected machine still behind it reached by the catch-up (`update_available`), the failed and rolled back too.
   */
  state?: "none" | "available" | "rolling" | "paused" | "halted" | "done" | "cancelled";
  /**
   * What the release touches: the hub and the machines, interrupting running threads (`nodes`, the default, as a
   * release that says nothing is read), or the hub alone (`hub`): no machine is planned or told, threads keep running.
   */
  scope?: Scope;
  /** The release offered is a newer one than the live rollout (`rolling`, `paused`, `halted`) takes: it came out since. */
  newer?: boolean;
  /**
   * What `fleet.status` says taking the release does now, refreshed against the machines connected (a machine back
   * behind, or the node on the hub's own machine): over the workspace row's for the same version. Unset: the same.
   */
  liveScope?: Scope;
  /**
   * The workspace row has no update yet: only `fleet.status` offers it (a catch-up found against the machines now). With
   * `state: "done"`, it is still offered there once the update ended.
   */
  liveOnly?: boolean;
  /**
   * The other way round: the row holds the catch-up and `fleet.status` offers none, as a hub says while the machines
   * behind are away (one restarting to take it) or once they caught up.
   */
  liveNone?: boolean;
  /** Once the machines caught up, the workspace row still keeps the catch-up (its next look not made): `fleet.status` has none. */
  stale?: boolean;
  /**
   * An update that ends does so as a real hub's record says it: "done" first (the first `finish`), the version that
   * runs and the offer only once the hub has looked for a release again (the next `finish`). Off: all in one step.
   */
  rowLags?: boolean;
  /**
   * The hub's own update was skipped (the desktop app updates it, or nothing runs it to swap it): a rollout ends
   * with the hub on its old version, the release still offered.
   */
  hubSkipped?: "desktop_managed" | "no_watchdog";
  /**
   * The desktop app runs this hub and updates it (`fleet.status`'s `desktop_managed`): a rollout takes the machines
   * alone, and one with none in it is refused, as the hub refuses it. The hub's part of one that ended is skipped.
   */
  desktopManaged?: boolean;
  /**
   * How that app's own update stands, as the hub hears it from the app (the row's `desktop_update`, and
   * `fleet.status`'s): what is said over one ready for its restart, `next`. `fleet.desktop_restart` moves it on to
   * `restarting`, `fleet.desktop_update` to one that counts down to a restart, and `fleet.desktop_cancel_restart` back. Unset: nothing is said of one, as by a hub from before it.
   */
  desktopUpdate?: Record<string, unknown>;
  /** A rollout just started, before its first word of progress: the record's counts still at zero, the first wave. */
  fresh?: boolean;
  /** Some machines are away (the default): queued offline in a rollout. False: every machine is connected. */
  away?: boolean;
  /** What the hub runs, and the release found, in place of `0.2.4` and `0.3.0` (never a catch-up's): a long version. */
  versions?: { runs: string; next: string };
  /** How many nodes: 0, a hub with no machine but its own. */
  nodes?: number;
  /** The wave under way, for a rollout. */
  wave?: number;
  /** The hub refuses every command, in its own words. */
  refuse?: string;
  /** Commands go to the hub itself, on the line there is: for what a press comes to with none. */
  toHub?: boolean;
  /** Nodes the copy holds (their ids and names): the first nodes of the fleet are these. */
  known?: Array<{ node: string; name: string }>;
  /**
   * What a careless hub might hand over beside the codes: its own words with URLs, OS errors and order ids, versions
   * with their build's commit or in quotes, a nameless node, a state and a code from a newer hub, and a failed check.
   * None of it may reach the screen.
   */
  raw?: boolean;
  /**
   * The release's notes: the Markdown `pill-release whats-new render` writes (the default, as a hub hands them over),
   * plain lines as an older hub kept them, or these very words.
   */
  notes?: "markdown" | "plain" | (string & {});
  /** The hub offers the Redpill track (`fleet.status`'s `redpill_enabled`, `PILL_HUB_REDPILL`). Off by default, as a hub is. */
  redpill?: boolean;
  /** How the release offered stands downloaded ahead of time (`fleet.status`'s `download`), its version filled in. Unset: none. */
  download?: Partial<UpdateDownload> & Pick<UpdateDownload, "state">;
  /**
   * What Check for updates (`fleet.check`) does: finds the release (`found`), finds nothing new (`none`, the default),
   * fails to look (`failed`), or is refused by the hub (`refused`). It answers after `checkMs` (300 by default).
   */
  check?: "none" | "found" | "failed" | "refused";
  checkMs?: number;
  /**
   * Machines and the hub say how far their update has come (`progress`: stage, bytes, turns), as a node and hub from
   * after it do: one draining with turns still running, the hub downloading at its wave. Off: states alone, as an older
   * fleet says.
   */
  progress?: boolean;
  /**
   * Every `fleet.status` read waits to be answered (`answer`), with what the hub had when it was asked: so a test
   * answers overlapping reads in any order. A read still out stays out when another stand-in is put in.
   */
  holdStatus?: boolean;
  /** Every `fleet.status` read is refused at once. */
  failStatus?: boolean;
  /** How long ago the rollout's record last moved (10 s by default): a hub quiet a while says so under Elapsed. */
  heardAgo?: number;
}

/** The notes of the release found, as `pill-release whats-new render` writes them. */
export const NOTES_MARKDOWN = [
  "## Calmer threads",
  "",
  "_v0.3.0 — 2026-12-09_",
  "",
  "Threads switch faster & settle quietly after a hub update.",
  "",
  "### Highlights",
  "",
  "- **Faster switching**: Threads open at once, even with long histories.",
  "- **Machines reconnect**: Machines come back on their own after a hub update.",
  "",
  "<details>",
  "<summary>Improvements &amp; Fixes</summary>",
  "",
  "- **Sandbox crash**: Fixed a crash when a sandbox stops mid-turn.",
  "- **Quieter banners**: Update notices wait until a turn ends.",
  "",
  "</details>",
  "",
  "<details>",
  "<summary>Under the hood</summary>",
  "",
  "- **Smaller downloads**: Releases download in about half the time.",
  "",
  "</details>",
  "",
].join("\n");
/** The same release's notes as plain lines, as an older hub kept them. */
export const NOTES_PLAIN = "Faster thread switching.\nMachines reconnect on their own after a hub update.\nFixes a crash when a sandbox stops mid-turn.";

const RUNS = "0.2.4";
const NEXT = "0.3.0";
/** The hub's own release in a catch-up, offered to the machines behind the build it names (`NEXT`). */
const HUB_AHEAD = "0.3.1";
/** A release out since a rollout started (`newer`). */
const NEWER = "0.4.0";
const NAMES = ["Studio", "Build box", "Home Offbox", "Mac mini", "Render farm", "Gateway", "Archive", "Laptop"];
const pad = (n: number) => String(n).padStart(3, "0");
const nodeId = (n: number) => `nod_01JDFLT${String(n).padStart(19, "0")}`;

export function install(given: FixtureOptions = {}): void {
  const opts: FixtureOptions = given.desktopManaged ? { hubSkipped: "desktop_managed", ...given } : given;
  const { runs: FROM, next: TO } = opts.versions ?? { runs: RUNS, next: NEXT };
  const now = Date.now();
  const raw = !!opts.raw;
  const count = opts.nodes === 0 ? 0 : Math.max(1, opts.nodes ?? 24);
  let hubVersion = raw ? `${FROM}-3-g1a2b3c4` : opts.scope === "catchup" ? HUB_AHEAD : FROM;
  let available: UpdateAvailable | undefined =
    opts.state === "none"
      ? undefined
      : {
          version: opts.newer ? NEWER : opts.scope === "catchup" ? HUB_AHEAD : TO,
          manifest_seq: 42,
          published_at: Math.floor((now - 3 * 3_600_000) / 1000),
          notes: opts.notes === "plain" ? NOTES_PLAIN : opts.notes === undefined || opts.notes === "markdown" ? NOTES_MARKDOWN : opts.notes,
          checked_at: now - 120_000,
          ...scopeFields(opts.scope),
        };
  // What `fleet.status` says of it: refreshed when the stand-in says so, else the row's.
  const liveAvailable = (): UpdateAvailable | null => {
    if (opts.liveNone) return null;
    if (!available || !opts.liveScope) return available ?? null;
    const { interrupts_threads: _said, updates_nodes: _nodes, updates_hub: _hub, ...rest } = available;
    return { ...rest, ...scopeFields(opts.liveScope) };
  };
  // The hub's alone: its rollout plans no machine, as the hub's does.
  let hubOnly = (opts.liveScope ?? opts.scope) === "hub" || (opts.liveScope ?? opts.scope) === "local";
  // Node by node: a wave each, and how far the rollout has come.
  const wave = opts.wave ?? (opts.fresh ? 0 : opts.state === "done" ? 4 : opts.state === "halted" ? 1 : 2);
  const waveOf = (i: number) => (i < 2 ? 0 : i < Math.max(3, Math.ceil(count * 0.1)) ? 1 : i < Math.max(4, Math.ceil(count * 0.35)) ? 2 : 3);
  const rolled = opts.state === "rolling" || opts.state === "paused" || opts.state === "halted" || opts.state === "done" || opts.state === "cancelled";
  // A rollout of the hub's alone leaves every machine as it was.
  const enrolled = rolled && !hubOnly;
  const nodes: NodeUpdate[] = [];
  for (let i = 0; i < count; i++) {
    const w = waveOf(i);
    const sandbox = i % 11 === 10;
    // On the other release track: left on what it runs, and said so.
    const otherTrack = i === 12 && !sandbox;
    const away = opts.away !== false && i % 7 === 5;
    let state: NodeUpdateState = sandbox ? "skipped" : enrolled ? "waiting" : "current";
    if (enrolled && otherTrack) state = "skipped";
    else if (enrolled && !sandbox) {
      if (opts.state === "done" || opts.state === "cancelled") state = away ? "queued_offline" : "done";
      else if (w < wave) state = i === 1 ? "failed" : i === 0 && opts.state === "halted" ? "rolled_back" : away ? "queued_offline" : "done";
      else if (w === wave) state = away ? "queued_offline" : opts.state === "paused" ? "waiting" : i % 3 === 0 ? "swapping" : i % 3 === 1 ? "staging" : "waiting";
    }
    if (!enrolled && !sandbox) state = "current";
    // Said finer by a fleet that says it: the third of the wave under way drains with turns still running.
    let progress: UpdateProgress | undefined;
    if (opts.progress && enrolled) {
      if (state === "waiting" && w === wave && i % 3 === 2 && opts.state === "rolling") state = "draining";
      if (state === "staging") progress = { stage: "downloading", bytes_done: ((i * 7) % 10) * 4_800_000 + 2_400_000, bytes_total: 48_000_000 };
      else if (state === "draining") progress = { stage: "draining", active_turns: 2 };
      else if (state === "swapping") progress = { stage: "restarting" };
    }
    nodes.push({
      node: nodeId(i),
      name: i < NAMES.length ? NAMES[i]! : `Worker ${pad(i + 1)}`,
      version: state === "done" ? TO : FROM,
      state,
      wave: w,
      connected: !away,
      ...(state === "failed"
        ? { code: "fetch_failed" as const }
        : state === "rolled_back"
          ? { code: "start_failed" as const }
          : sandbox
            ? { code: "sandbox" as const }
            : state === "skipped"
              ? { code: "different_channel" as const }
              : {}),
      at: now - (i % 9) * 30_000,
      ...(progress ? { progress } : {}),
    });
  }
  if (raw) {
    // The node's own words beside the code, as an older hub kept them, and what a newer hub may say.
    const said = (n: NodeUpdate, words: string) => Object.assign(n, { error: words });
    for (const n of nodes) {
      if (n.state === "failed") said(n, `error sending request for url (https://releases.pill.dev/v0.3.0/pill-linux-x86_64.tar.zst): Connection refused (os error 111) [upd-01JDFLT-${n.node}]`);
      if (n.state === "rolled_back") said(n, `"0.3.0" exited 101 for upd-01JDFLT000-${n.node}`);
      if (n.state === "done") n.version = `${TO}+g9f8e7d6`;
      if (n.state === "waiting") n.version = `"${FROM}"`;
    }
    const strange = nodes.find((n) => n.state === "waiting" || n.state === "current");
    if (strange) Object.assign(strange, { state: "repainting", code: "cosmic_ray", name: "" });
  }
  // A catch-up: half the machines on the build the hub's release certifies (shown on that release), the rest behind.
  // The hub says which machines the catch-up reaches: the connected ones behind, never a sandbox's nor one past it.
  if (opts.scope === "catchup" && !rolled)
    nodes.forEach((n, i) => {
      if (n.state !== "current") return;
      if (i % 2 === 0) Object.assign(n, { version: TO, display_version: HUB_AHEAD });
      else if (n.connected) n.update_available = true;
    });
  // A catch-up's rollout: a machine done runs the build the hub's release names, shown on it; every other one
  // connected, never a sandbox's nor one on another track, is still behind it, as the hub says, whatever the rollout
  // made of it (failed, rolled back, waiting): the rollout under way, not the catch-up, says its state.
  if (opts.scope === "catchup" && rolled)
    for (const n of nodes) {
      if (n.state === "done") Object.assign(n, { display_version: HUB_AHEAD });
      else if (n.state !== "skipped" && n.connected) n.update_available = true;
    }
  (opts.known ?? []).slice(0, nodes.length).forEach((k, i) => Object.assign(nodes[i]!, { node: k.node, name: k.name }));
  let fresh = !!opts.fresh;
  const counts = (): FleetCounts => {
    const c: FleetCounts = { nodes: 0, done: 0, updating: 0, waiting: 0, queued_offline: 0, failed: 0, rolled_back: 0, skipped: 0 };
    if (hubOnly || fresh) return c;
    for (const n of nodes) {
      if (n.state === "skipped") c.skipped++;
      else c.nodes++;
      if (n.state === "done") c.done++;
      if (n.state === "staging" || n.state === "swapping" || n.state === "draining") c.updating++;
      if (n.state === "waiting") c.waiting++;
      if (n.state === "queued_offline") c.queued_offline++;
      if (n.state === "failed") c.failed++;
      if (n.state === "rolled_back") c.rolled_back++;
    }
    return c;
  };
  let rollout: FleetRollout | undefined = rolled
    ? {
        // A catch-up's rollout takes the machines alone to the hub's release (as Update starts it), the hub left out.
        target_version: opts.scope === "catchup" ? HUB_AHEAD : TO,
        channel: "stable",
        state: opts.state as FleetRollout["state"],
        wave,
        include_hub: opts.scope !== "catchup",
        started_at: now - 25 * 60_000,
        ...(opts.state === "halted" ? { halted: raw ? "the hub's update failed: open /var/lib/pill/hub.new: permission denied (os error 13)" : "2 of 12 nodes updated failed or rolled back, more than 5%", halted_code: "too_many_failed" as const } : {}),
        counts: counts(),
        updated_at: now - (opts.heardAgo ?? 10_000),
      }
    : undefined;
  // A catch-up done leaves the hub on the newer release it already runs, as finishing() does.
  // With `liveOnly`, the release stays offered by `fleet.status` alone: a catch-up of the machines found after the
  // update ended (the row keeps that ended update for good, and offers nothing).
  if (opts.state === "done" && !opts.hubSkipped) {
    if (opts.scope !== "catchup") hubVersion = TO;
    if (!opts.liveOnly) available = undefined;
  }
  // The hub's part, as the book keeps it.
  const hubPart = (): FleetStatus["hub"] => {
    if (rollout?.state === "done") return opts.hubSkipped ? { state: "skipped", code: opts.hubSkipped } : { state: "done" };
    if (rollout && rollout.wave === 4)
      return { state: "staging", at: Date.now() - 4_000, ...(opts.progress ? { progress: { stage: "downloading", bytes_done: 18_000_000, bytes_total: 52_000_000 } } : {}) };
    return { state: rollout ? "waiting" : "current" };
  };
  let checkedAt = now - 120_000;
  let checkCode: FleetStatus["check_code"] = raw ? "release_unavailable" : null;
  const ws = { hub_version: hubVersion, ...(available && !opts.liveOnly ? { update_available: available } : {}), ...(rollout ? { fleet: rollout } : {}) };
  let desktop: Record<string, unknown> | undefined = opts.desktopUpdate && { phase: "ready", running_version: hubVersion, available_version: TO, release_notes: NOTES_MARKDOWN, downloaded_bytes: null, total_bytes: 490_000_000, install_mode: "self_update", can_restart: (opts.desktopUpdate.phase ?? "ready") === "ready", unproven: false, held: false, updated_at_ms: now, ...opts.desktopUpdate };
  if (desktop) (ws as { desktop_update?: unknown }).desktop_update = desktop;
  const sync = () => {
    if (desktop) (ws as { desktop_update?: unknown }).desktop_update = desktop;
    ws.hub_version = hubVersion;
    if (available && !opts.liveOnly) (ws as { update_available?: UpdateAvailable }).update_available = available;
    else delete (ws as { update_available?: UpdateAvailable }).update_available;
    if (rollout) (ws as { fleet?: FleetRollout }).fleet = { ...rollout, counts: counts() };
    else delete (ws as { fleet?: FleetRollout }).fleet;
    touched();
  };
  // What the hub itself runs, when the row does not say so yet (`rowLags`).
  let restarted: string | null = null;
  const status = (): FleetStatus => ({
    running: restarted ?? hubVersion,
    channel: "stable",
    available: liveAvailable(),
    rollout: rollout ? { ...rollout, counts: counts() } : null,
    hub: hubPart(),
    // A rollout of the hub's alone has no machine in it, but every machine is still listed as it runs: the nodes
    // table's versions come from here.
    nodes,
    artifacts: { fetches: { "pill-0.3.0-linux-x86_64.tar.zst": rolled ? 1 : 0 } },
    checked_at: checkedAt,
    check_code: checkCode,
    ...(opts.redpill ? { redpill_enabled: true } : {}),
    ...(opts.desktopManaged !== undefined ? { desktop_managed: opts.desktopManaged, hub_swaps_self: !opts.desktopManaged } : {}),
    ...(desktop ? { desktop_update: desktop } : {}),
    ...(opts.download && available ? { download: { version: available.version, ready: 0, total: 2, ...opts.download } } : {}),
  });
  const check = async (): Promise<FleetCheck> => {
    await new Promise((r) => setTimeout(r, opts.checkMs ?? 300));
    if (opts.check === "refused") throw new Error("not allowed");
    checkedAt = Date.now();
    checkCode = opts.check === "failed" ? "release_unavailable" : null;
    if (opts.check === "found" && !rollout) {
      available = { version: opts.scope === "catchup" ? HUB_AHEAD : TO, manifest_seq: 43, published_at: Math.floor(Date.now() / 1000), notes: NOTES_MARKDOWN, checked_at: checkedAt, ...scopeFields(opts.scope) };
      sync();
    }
    return { running: hubVersion, channel: "stable", available: liveAvailable(), checked_at: checkedAt, check_code: checkCode, looked: true };
  };
  const act = (name: FleetCommand, args: Record<string, unknown>): { ok: true } | { ok: false; reason: string } => {
    if (opts.refuse) return { ok: false, reason: opts.refuse };
    const set = (patch: Partial<FleetRollout>) => {
      if (rollout) rollout = { ...rollout, ...patch, updated_at: Date.now() };
    };
    switch (name) {
      case "fleet.update_start":
        if (!available) return { ok: false, reason: "no update to roll out" };
        if (opts.desktopManaged && !nodes.some((n) => n.state !== "skipped" && n.version !== available!.version)) return { ok: false, reason: "This hub updates with the desktop app" };
        hubOnly = (liveAvailable() ?? available).updates_nodes === false;
        fresh = false;
        if (!hubOnly) for (const n of nodes) if (n.state !== "skipped") n.state = n.wave === 0 ? "staging" : "waiting";
        rollout = { target_version: String(args.version ?? available.version), channel: "stable", state: "rolling", wave: hubOnly ? 4 : 0, include_hub: args.include_hub !== false, started_at: Date.now(), counts: counts(), updated_at: Date.now() };
        break;
      case "fleet.update_pause":
        set({ state: "paused" });
        break;
      case "fleet.update_resume": {
        if (rollout) {
          const { halted: _gone, halted_code: _code, ...rest } = rollout;
          rollout = { ...rest, state: "rolling", updated_at: Date.now() };
        }
        break;
      }
      case "fleet.update_cancel":
        set({ state: "cancelled" });
        break;
      case "fleet.desktop_restart":
        if (desktop?.can_restart !== true) return { ok: false, reason: "Not restarted: no update is ready to install" };
        desktop = { ...desktop, phase: "restarting", can_restart: false };
        break;
      case "fleet.desktop_update":
        if (desktop?.phase !== "available") return { ok: false, reason: "Not updated: there is no update to download" };
        desktop = { ...desktop, phase: "ready", can_restart: true, restart_at: Date.now() + 30_000, updated_at_ms: Date.now() };
        break;
      case "fleet.desktop_cancel_restart":
        if (!desktop) return { ok: false, reason: "Not cancelled: this hub is not run by the desktop app" };
        desktop = { ...desktop, restart_at: null, updated_at_ms: Date.now() };
        break;
    }
    sync();
    return { ok: true };
  };
  // The rollout finished, as the hub would say once the hub itself is on the target.
  finishing = () => {
    if (!rollout) return;
    const offered = available;
    // A catch-up's machines take the build the hub's release names, shown on that release.
    const build = rollout.include_hub === false && opts.scope === "catchup" ? TO : rollout.target_version;
    if (!hubOnly)
      for (const n of nodes)
        if (n.state !== "skipped") {
          n.state = n.connected ? "done" : "queued_offline";
          if (n.connected) Object.assign(n, { version: build, update_available: false }, build !== rollout.target_version ? { display_version: rollout.target_version } : {});
        }
    if (opts.rowLags && rollout.state !== "done") {
      if (rollout.include_hub !== false && !opts.hubSkipped) restarted = rollout.target_version;
      rollout = { ...rollout, state: "done", wave: 4, updated_at: Date.now() };
      return sync();
    }
    restarted = null;
    // A catch-up of the machines alone leaves the hub on the newer release it runs.
    if (rollout.include_hub === false) available = opts.desktopManaged ? available : undefined;
    else if (!opts.hubSkipped) {
      hubVersion = rollout.target_version;
      available = undefined;
    }
    rollout = { ...rollout, state: "done", wave: 4, updated_at: Date.now() };
    sync();
    if (opts.stale && offered) {
      (ws as { update_available?: UpdateAvailable }).update_available = offered;
      touched();
    }
  };
  // A copy as it is asked: `status` hands over the live list of machines.
  const asked = (): Promise<FleetStatus> => {
    const said = JSON.parse(JSON.stringify(status())) as FleetStatus;
    return new Promise((ok, no) => void out.push((fail) => (fail ? no(new Error("the hub refused")) : ok(said))));
  };
  const refused = (): Promise<FleetStatus> => Promise.reject(new Error("the hub refused"));
  setFixture({ ws, status: opts.failStatus ? refused : opts.holdStatus ? asked : status, ...(opts.toHub ? {} : { act }), check });
}

/** The `fleet.status` reads held back (`holdStatus`) and not answered yet, oldest first. */
const out: Array<(fail: boolean) => void> = [];
export const held = (): number => out.length;
/** Answers the oldest `n` reads held back (every one, left out), or fails them. */
export function answer(n = out.length, fail = false): void {
  for (const say of out.splice(0, n)) say(fail);
}

let finishing: (() => void) | null = null;
/** The stand-in's rollout is done: every node it reached updated, and the hub too. */
export function finish(): void {
  finishing?.();
}

export function remove(): void {
  finishing = null;
  setFixture(null);
}
