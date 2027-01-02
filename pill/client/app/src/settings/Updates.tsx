// Updates (UNIFIED_SPEC 7.12, Updates; Settings 15 and Delta 5): an area of Settings with its own pages. `updates`:
// what the hub runs, the release track, a release on offer, the update under way or the last one, and node by node
// how each stands while that matters. `updates/whats-new` (and `/<version>` for an earlier release): the notes of the
// release that runs, or, while a release is on offer or its update is under way, that release's own notes and how its
// update stands; the release that runs is the first of "Earlier updates" under them. Nothing opens by itself.
//
// The hub paces the machines on its own; no wave is shown, and the hub goes with every update started here. Only an
// update that interrupts running threads asks first. "Check for updates" asks the hub to look now (`fleet.check`). The
// node list is read from the hub (`fleet.status`) when the page opens and every three seconds while it is on screen and
// the update is rolling or paused; never otherwise. A node whose release did not check out is a failed one, with why
// in fixed words (`fleet/words.ts`), never the node's own. An update that ended is named once, as its section's name
// ("Updated to {v}", the owner's delta 5); nowhere else says it.
//
// In the desktop app its own update is a section here too, taken without leaving the page: found, downloaded, checked,
// and put in as Pill restarts (`shell/desktopUpdater.ts`). Where the app updates its hub (`desktop_managed`), that is
// the hub's update as well: no rollout is offered for it, only for the machines behind it; and a browser or a phone on
// that hub says how the app's update stands, as the hub hears it from the app, with a restart into it for the owner
// (`shell/desktopStanding.ts`); from a hub that says nothing of it, only where it is updated from.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useModel } from "../model";
import { hasFeature } from "../features";
import { NODE_ORDER, NODE_STATE, TIMING_WINDOW, act, autoUpdateOf, checkNow, live, readStatus, updateFields, windowOf } from "../fleet/data";
import type { AutoUpdate, AutoUpdateSchedule, AutoUpdateTiming, FleetCommand, FleetRollout, FleetStatus, HubUpdate, NodeUpdate, NodeUpdateState, UpdateAvailable, UpdateDownload } from "../fleet/data";
import { failure, plainVersion, refusal } from "../fleet/words";
import { HUB_WAVE, QUIET_MS, elapsed, lastHeard, percent, rolloutShare, size, rolloutSteps, stageWords, stepHeard } from "../fleet/progress";
import type { Step } from "../fleet/progress";
import { hubUpdating } from "../shell/Updating";
import { hubFeed } from "../shell/WhatsNew";
import { restartSeconds, restartingWords } from "../shell/DesktopCountdown";
import { askUpdater, cancelDesktopRestart, cancelDesktopUpdate, desktopStanding, desktopUpdate, followUpdater, mayRestart, maySteer, restartAsked, restartDesktop, setRestartAsked, takeDesktopUpdate, updateDesktopThere, updaterRefused } from "../shell/Update";
import { inHand, pendingRestart, readStanding, restartWaits, standingLine, standingOf } from "../shell/desktopStanding";
import type { DesktopStanding } from "../shell/desktopStanding";
import { appImage } from "../shell/appImage";
import { appImageMoving } from "../shell/desktopAppImage";
import { APPLICATIONS } from "./find";
import { DOWNLOAD_PAGE, actionable, bytesWords, faultWords, installWords, restartRefused, underWay, updaterBar, updaterTitle } from "../shell/desktopUpdater";
import type { UpdaterState } from "../shell/desktopUpdater";
import { platformOf } from "../shell/desktopCompanion";
import { desktopMode } from "../shell/workspace";
import { EARLIER_MOST, compareVersions, composeWhatsNew, dayLabel, isRedpillVersion, newerVersion, normalizeVersion, readFeed, releaseHeadline, releaseNotes, seenKey, vLabel } from "../shell/whatsNewLogic";
import type { ComposedSection, NoteBlock, ReleaseChannel, WhatsNewFeedResponse, WhatsNewItem, WhatsNewRelease, WhatsNewView } from "../shell/whatsNewLogic";
import { toast } from "../kit/Toast";
import { lineDown, lineReady, send, status, useRow, useRowsLoaded } from "../sync";
import { Select } from "../Select";
import { Ic, str } from "../ui";
import { LChoice, LSwitch, LWords, SelectIn, Why, uid } from "./Form";
import type { Wrote } from "./Form";
import { prefsHere } from "./channelsApart";
import { PILL_UPDATES, UPDATES, categoryOnFor, channelOnFor, minuteOptions, minuteWords } from "./notificationsModel";
import type { Prefs } from "./notificationsModel";
import { BUILT_IN, MOBILE_APP, MobileOtaSection } from "./MobileOtaSection";
import { otaState } from "../shell/mobileOta";
import { reveal, revealing } from "./reveal";
import { defaults, readDefaults } from "./workspaceDefaults";
import { Confirm, since, useSecond } from "./Overlay";
import type { Stops } from "./Overlay";
import { LActs, LEmpty, LLink, LPage, LRow, LRows, LSection, LTable } from "./DetailParts";
import type { AreaDef, AreaProps } from "./areaPage";
import { notFound } from "./shared";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/shell";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { said } from "./findWords";
import { factComma } from "./commas";
import { bracketed } from "../i18n/join";

/** The release tracks the whole fleet can follow (Delta 5): a plain choice, Stable first. */
export const TRACKS = [
  { value: "stable", get name() { return t("settings.updates.stable"); } },
  { value: "redpill", name: "Redpill" },
];
/** A track's second line, under the choice. */
export const trackLine = (one: ReleaseChannel): string => (one === "redpill" ? t("settings.updates.internalBuildsAheadStable") : t("settings.updates.publicReleases"));

/** Auto-update's choices (`workspace.set_auto_update`): whether verified releases on the track roll out by themselves. */
export const AUTO_UPDATES: Array<{ value: AutoUpdate; name: string }> = [
  { value: "off", get name() { return t("settingsInline.advancedWords.off"); } },
  { value: "non_interrupting", get name() { return t("settings.updates.nonInterruptingOnly"); } },
  { value: "all", get name() { return t("settings.updates.allUpdates"); } },
];
/** A mode's second line, under the choice. */
export const autoLine = (a: AutoUpdate, app = false): string =>
  app && a !== "off" ? t(a === "all" ? "settings.updates.downloadAutomaticallyRestart" : "settings.updates.downloadAutomaticallyRestartIdle") : a === "all" ? t("settings.updates.installEveryReleaseTrackAutomatically") : a === "non_interrupting" ? t("settings.updates.installUpdatesDontInterruptRunning") : t("settings.updates.checkAutomaticallyStartUpdatesManually");

/** How a release found reaches the member: "In-app", "In-app · Push", "Push" or "Off". */
export function updatesSaid(p: Prefs): string {
  return [p.updatesInApp ? t("settings.updates.app") : "", p.enabled && channelOnFor(p, null, "push") && categoryOnFor(p, null, null, "push", UPDATES) ? t("settings.updates.push") : ""].filter(Boolean).join(" · ") || t("settingsInline.advancedWords.off");
}
/** A span of the day, as a schedule says it: "02:00–05:00". */
export const spanWords = (w: readonly [number, number]): string => `${minuteWords(w[0])}–${minuteWords(w[1])}`;
/** When auto-update starts updates (`workspace.set_auto_update`'s `schedule`), each named window with its span. */
export const SCHEDULES: Array<{ value: AutoUpdateTiming; name: string }> = [
  { value: "immediately", get name() { return t("settings.updates.immediately"); } },
  { value: "night", get name() { return t("settings.updates.night", { spanWords: spanWords(TIMING_WINDOW.night) }); } },
  { value: "morning", get name() { return t("settings.updates.earlyMorning", { spanWords: spanWords(TIMING_WINDOW.morning) }); } },
  { value: "evening", get name() { return t("settings.updates.evening", { spanWords: spanWords(TIMING_WINDOW.evening) }); } },
  { value: "custom", get name() { return t("settingsInline.settings.custom2"); } },
];
/** A schedule in a few words: "Immediately", "At night · 02:00–05:00", or a custom one's span, "23:00–01:00". */
export function scheduleWords(s: AutoUpdateSchedule): string {
  const name = SCHEDULES.find((o) => o.value === s.timing)?.name ?? "";
  const w = windowOf(s);
  return s.timing === "custom" && w ? spanWords(w) : name;
}
/** The schedule a pick stands for, its zone kept: Custom starts from the span in use, else the night's. */
export function pickSchedule(was: AutoUpdateSchedule, to: AutoUpdateTiming): AutoUpdateSchedule {
  const zone = to !== "immediately" && was.timezone ? { timezone: was.timezone } : {};
  if (to !== "custom") return { timing: to, ...zone };
  const [start_minute, end_minute] = windowOf(was) ?? TIMING_WINDOW.night;
  return { timing: to, start_minute, end_minute, ...zone };
}
/**
 * The line under Auto-update schedule: what it needs while Auto-update is off, else the zone its hours are in, "In
 * Asia/Dubai": its own, or the one the workspace runs in (`settings.defaults`). None until that is known.
 */
export function scheduleLine(s: AutoUpdateSchedule, off: boolean, inUse: string | undefined): string | undefined {
  if (off) return t("settings.updates.needsAutoUpdate");
  const zone = s.timezone || inUse;
  return s.timing !== "immediately" && zone ? t("settings.updates.in", { zone: zone.replace(/_/g, " ") }) : undefined;
}
/**
 * Whether auto-update will start the release offered at a later window: its mode takes it, the schedule is not
 * Immediately, and no update of it ended or was stopped (that one is the member's to start again).
 */
export function startsLater(mode: AutoUpdate, s: AutoUpdateSchedule, a: UpdateAvailable, r: FleetRollout | null | undefined): boolean {
  if (mode === "off" || s.timing === "immediately") return false;
  if (mode === "non_interrupting" && a.interrupts_threads !== false) return false;
  return !(r && sameRelease(r.target_version, a.version) && r.include_hub === (a.updates_hub !== false));
}
/** How the release offered stands downloaded ahead of time: "Downloading · 42%", "Ready to install" or "Failed", with why. */
export function downloadWords(d: UpdateDownload): { value: string; line?: string; fault?: boolean } | null {
  if (d.state === "ready") return { value: t("settings.updates.readyInstall") };
  if (d.state === "not_needed") return { value: t("settings.updates.nothingDownload") };
  if (d.state === "failed") return { value: t("settingsInline.updates.failed"), line: failure(d.code) || undefined, fault: true };
  if (d.state !== "downloading") return null;
  // Never 100% while it is still at it: the last bytes are checked before the file counts.
  const pct = d.bytes_total ? Math.min(99, Math.floor(((d.bytes_done ?? 0) / d.bytes_total) * 100)) : null;
  return { value: pct === null ? t("settings.updates.downloading") : t("settings.updates.downloading2", { pct }) };
}
/** How often the node list is read again while a rollout moves. */
export const POLL_MS = 3_000;
/** How often while it rolls: each stage's word shows within a breath of the hub hearing it. */
export const POLL_ROLLING_MS = 1_500;
/** How often while what is asked about moves only by the hub's own later try: a download that failed, or not begun yet. */
export const POLL_SLOW_MS = 30_000;
/** How many reads in a row that say nothing of a download asked for before it is asked about slowly. */
const UNSAID_MOST = 5;
/** How often the release's download is read again, by where it stands; 0 is never: nothing about it will change. */
export function downloadPoll(state: UpdateDownload["state"] | undefined, unsaid: number): number {
  if (state === "ready" || state === "not_needed") return 0;
  return state === "downloading" || (!state && unsaid < UNSAID_MOST) ? POLL_MS : POLL_SLOW_MS;
}
/** Past this since the hub last heard of a rolling update, Elapsed says when ("Last heard 25 s ago"); sooner, nothing. */
export const HEARD_AFTER_MS = 20_000;
/** The most node rows drawn at once; a filter by state reaches the rest. */
export const NODE_ROWS_MOST = 300;

// The versions `fleet.status` last said, node by node: the nodes table of Places shows each beside its name.
const [versions, setVersions] = createSignal<Record<string, string>>({}, { ownedWrite: true });
export const nodeVersion = (node: string): string => versions()[node] ?? "";

// The banner's way here ("View"): the Updates page, `#/settings/updates`. Until Settings 1 routes that address, the
// window's host reads this once and opens the page.
let wanted = false;
export function wantUpdates(): void {
  wanted = true;
}
/** Whether the banner asked for Updates and it has not been shown yet: taken (and cleared) by the host that opens it. */
export const updatesWanted = (): boolean => wanted;
/** The banner's ask, taken once by the host that opens the page. */
export function takeUpdatesWanted(): boolean {
  const was = wanted;
  wanted = false;
  return was;
}

/** The one line the hub's card says of updates while they are folded: what runs, and what is new. */
export function updatesLine(ws: Row | undefined): string {
  const f = updateFields(ws);
  const r = f.rollout;
  if (live(r)) return headline(r!);
  const own = standingLine(desktopStanding(ws));
  if (own) return own;
  if (f.available) return offerName(f.available);
  return plainVersion(f.hubVersion);
}

/** The offer a workspace row holds, as one key: a look that finds another (or none) moves it. */
export const offerKey = (a: UpdateAvailable | null | undefined): string => (a ? `${a.version}:${a.updates_hub !== false}:${a.manifest_seq}:${a.checked_at}` : "");

/**
 * What an update offered is called: "{v} available", or, offered to the machines alone because the hub runs it already
 * (`updates_hub` false), "{v} for machines": never "available" under "Running {v}".
 */
export const offerName = (a: Pick<UpdateAvailable, "version" | "updates_hub">): string =>
  a.updates_hub === false ? t("settings.updates.machines", { plainVersion: plainVersion(a.version) }) : t("settings.updates.available", { plainVersion: plainVersion(a.version) });

/** A rollout under way's line, by how it stands. One that ended says no more than what still needs a look (`ended`). */
function headline(r: Pick<FleetRollout, "state" | "target_version" | "include_hub">): string {
  const v = plainVersion(r.target_version);
  if (r.include_hub === false) {
    if (r.state === "paused") return t("settings.updates.machineUpdatePaused");
    if (r.state === "halted") return t("settings.updates.machineUpdateStopped");
    return t("settings.updates.updatingMachines", { v });
  }
  if (r.state === "paused") return t("settings.updates.updatePaused", { v });
  if (r.state === "halted") return t("settings.updates.updateStopped", { v });
  return t("settings.updates.updating", { v });
}

/** A rollout with machines in it: one of the hub's alone has none. */
const withMachines = (r: FleetRollout): boolean => r.counts.nodes > 0;

/** A finished or called-off rollout that left machines needing a look: failed, rolled back, or still away. */
const leftOver = (r: FleetRollout): boolean => r.counts.failed + r.counts.rolled_back + r.counts.queued_offline > 0;

/** Whether the machine list matters: a rollout of machines under way, or one that ended with some needing a look. */
export const showMachines = (r: FleetRollout | null | undefined): boolean => !!r && (live(r) ? withMachines(r) : leftOver(r));

/** What else the counts say, beside how many are done: only what is not zero. */
function extras(r: FleetRollout): string[] {
  const c = r.counts;
  return [
    c.updating ? t("settings.updates.updating2", { updating: c.updating }) : "",
    c.failed ? t("settings.updates.failed2", { failed: c.failed }) : "",
    c.rolled_back ? t("settings.updates.rolledBack", { rolledBack: c.rolled_back }) : "",
    c.queued_offline ? t("settings.updates.queuedOffline", { queuedOffline: c.queued_offline }) : "",
  ].filter(Boolean);
}

/**
 * A release's notes, part by part: the headline, paragraphs, section headings, lists, and folded groups. Each part's
 * words are a `<bdi>`: written in their own language, they keep its order (a sentence its full stop) on a page that
 * reads the other way, and still start on the page's own edge.
 */
function Notes(props: { blocks: NoteBlock[] }): JSX.Element {
  return <For each={props.blocks}>{(b) => <NotePart block={b} />}</For>;
}

/** How many items a folded group holds, its own groups' too. */
const itemsIn = (blocks: NoteBlock[]): number => blocks.reduce((n, b) => n + (b.kind === "list" ? b.items.length : b.kind === "group" ? itemsIn(b.blocks) : 0), 0);

function NotePart(props: { block: NoteBlock }): JSX.Element {
  const b = props.block;
  switch (b.kind) {
    case "title":
      return <h3 class="pfn-t"><bdi>{releaseHeadline(b.text)}</bdi></h3>;
    case "heading":
      return <h4 class="pfn-h"><bdi>{b.text}</bdi></h4>;
    case "para":
      return <p class="pfn-p"><bdi>{b.text}</bdi></p>;
    case "list":
      return (
        <ul class="pfn-l">
          <For each={b.items}>
            {(item) => (
              <li>
                <Show when={item.lead}>
                  <b><bdi>{item.lead}</bdi></b>
                </Show>
                <Show when={item.text}>
                  <span><bdi>{item.text}</bdi></span>
                </Show>
              </li>
            )}
          </For>
        </ul>
      );
    case "group": {
      const count = itemsIn(b.blocks);
      return (
        <details class="pfn-g">
          <summary>
            <span class="pfn-gt"><bdi>{b.title || t("settings.updates.more")}</bdi></span>
            <Show when={count}>
              <span class="pfn-n num">
                <span aria-hidden="true">{count}</span>
                <span class="sr">{t(count === 1 ? "settings.updates.items.one" : "settings.updates.items.many", { n: count })}</span>
              </span>
            </Show>
            <Ic i="i-chev" class="ic s pfn-cv" />
          </summary>
          <div class="pfn-gb">
            <Notes blocks={b.blocks} />
          </div>
        </details>
      );
    }
  }
}

/** Whether the hub says anything about versions: a hub from before fleet updates shows none. */
export const hasUpdates = (ws: Row | undefined): boolean => {
  const f = updateFields(ws);
  return !!f.hubVersion || !!f.available || !!f.rollout || !!standingLine(desktopStanding(ws));
};

// ------------------------------------------------------------------ words the pages say, worked out with no page

/** The area's own line on the list of Settings: the first that holds. `checkCode`: the hub's last look failed. */
export function updatesAreaLine(ws: Row | undefined, checkCode?: string | null): string {
  const f = updateFields(ws);
  const r = f.rollout;
  if (r && r.state === "halted") return t("settings.updates.updateStopped2");
  if (r && r.state === "paused") return t("settings.updates.updatePaused2");
  if (r && r.state === "rolling") return headline(r);
  const own = standingLine(desktopStanding(ws));
  if (own) return own;
  if (f.available) return offerName(f.available);
  return checkCode ? t("settings.updates.couldntCheck") : t("settings.updates.upDate");
}

/**
 * An update's section name, by how it stands: the one place "Updated to" is said. One that leaves the hub out
 * (`include_hub` false) names the machines, never the hub's own update.
 */
export function rolloutTitle(r: Pick<FleetRollout, "state" | "target_version" | "include_hub">): string {
  const v = plainVersion(r.target_version);
  if (r.include_hub === false) {
    if (r.state === "paused") return t("settings.updates.machineUpdatePaused");
    if (r.state === "halted") return t("settings.updates.machineUpdateStopped");
    if (r.state === "cancelled") return t("settings.updates.machineUpdateCancelled");
    if (r.state === "done") return t("settings.updates.machinesUpdated", { v });
    return t("settings.updates.updatingMachines", { v });
  }
  if (r.state === "paused") return t("settings.updates.updatePaused", { v });
  if (r.state === "halted") return t("settings.updates.updateStopped", { v });
  if (r.state === "cancelled") return t("settings.updates.updateCancelled", { v });
  if (r.state === "done") return t("settings.updates.updated", { v });
  return t("settings.updates.updating", { v });
}

/**
 * What taking a release touches: the hub alone, the hub and the machines connected now, or (`updatesHub` false: the hub
 * runs it already) the machines alone. Machines, the locked word (never "nodes").
 */
export function appliesTo(updatesNodes: boolean | undefined, machines: number, updatesHub?: boolean): string {
  if (updatesHub === false) return machines > 0 ? t(machines === 1 ? "settings.updates.machines2.one" : "settings.updates.machines2.many", { n: machines }) : t("settingsInline.updates.machines3");
  if (updatesNodes === false || machines <= 0) return t("settings.updates.hubOnly");
  return t(machines === 1 ? "settings.updates.hubMachines.one" : "settings.updates.hubMachines.many", { n: machines });
}

/** The confirm's sentence before an update that interrupts running threads: the hub alone, with its machines, or the machines alone. */
export function startLead(updatesNodes: boolean | undefined, machines: number, updatesHub?: boolean): string {
  if (updatesHub === false) return machines > 0 ? t(machines === 1 ? "settings.updates.machineUpdates.one" : "settings.updates.machineUpdates.many", { n: machines }) : t("settings.updates.connectedMachinesUpdate");
  return updatesNodes === false || machines <= 0 ? t("settings.updates.onlyHubUpdates") : t(machines === 1 ? "settings.updates.hubMachinesUpdate.one" : "settings.updates.hubMachinesUpdate.many", { n: machines });
}

/** The confirm's title: the machines alone when the hub runs the release already. */
export const startTitle = (v: UpdateAvailable | null | undefined): string =>
  v?.updates_hub === false ? t("settings.updates.updateMachines", { plainVersion: plainVersion(v.version) }) : t("settings.updates.update", { plainVersion: plainVersion(v?.version) });

/** A machine's version as shown: the release its build is certified as (`display_version`), else its own. */
export const shownVersion = (n: Pick<NodeUpdate, "version" | "display_version">): string => plainVersion(n.display_version || n.version);

/**
 * Whether the catch-up offered to the machines alone (`updates_hub: false`) reaches this one, as the hub says. While a
 * rollout is under way (rolling, paused or stopped), one it holds for a later wave ("Waiting") or until it is back
 * online ("Update queued (offline)"), or one it failed or rolled back, is that rollout's: it says its state, never one
 * the catch-up still reaches. Once the rollout ends (done, cancelled) or with none, the catch-up reaches them again.
 * `rollout` is required: every caller says which rollout, if any, is under way.
 */
export const reachedBy = (
  n: Pick<NodeUpdate, "state" | "update_available">,
  offered: UpdateAvailable | null | undefined,
  rollout: FleetRollout | null | undefined,
): boolean => offered?.updates_hub === false && n.update_available === true && !UNDER_WAY.has(n.state) && !(live(rollout) && HELD.has(n.state));

/** A machine's update under way: told, staging, draining or swapping (as the hub's `busy`). */
const UNDER_WAY: ReadonlySet<NodeUpdateState> = new Set(["staging", "draining", "swapping", "unknown"]);

/** A machine the rollout under way holds (for a later wave, or until it is back online) or left failed or rolled back. */
const HELD: ReadonlySet<NodeUpdateState> = new Set(["waiting", "queued_offline", "failed", "rolled_back"]);

/**
 * A machine's state as its row says it. While the machines alone are offered the release the hub runs, one the hub
 * says the catch-up reaches (`update_available`: behind the build it names, and able to take it) is "Update
 * available", never "Up to date". Any other (newer, another track, no build for it), or one the rollout under way
 * holds or left failed or rolled back (see `reachedBy`), says its state.
 */
export function rowState(n: Pick<NodeUpdate, "state" | "update_available" | "progress">, offered: UpdateAvailable | null | undefined, rollout: FleetRollout | null | undefined): string {
  if (reachedBy(n, offered, rollout)) return t("settings.updates.updateAvailable");
  // Under way, said finer when the machine says its stage ("Downloading 42%"). One that says none is still more than
  // "Updating" by its state: fetching and checking, or swapping. Its filter stays "Updating" (`NODE_STATE`).
  return stageWords(n.state, n.progress) || UNSTAGED[n.state] || NODE_STATE[n.state];
}

/** A machine under way that says no stage, by its state alone. */
const UNSTAGED: Partial<Record<NodeUpdateState, string>> = { get staging() { return t("settings.updates.downloadingVerifying"); }, get swapping() { return t("settings.updates.restarting"); } };

/** A filter of the machine list: a state, or the machines a catch-up reaches (`behind`). */
export type MachineFilter = "" | NodeUpdateState | "behind";

/**
 * The row "Hub" of an update that did not take the hub to its version: where the update's record leaves the hub out
 * (`include_hub: false`) or the hub skipped it. Its value "Stays on {version}", the hub's reason under it. Null: the
 * hub went with it, or already runs that version.
 */
export function hubStaysWords(
  r: Pick<FleetRollout, "include_hub" | "target_version"> | null | undefined,
  hub: { state?: string; code?: string | null } | null | undefined,
  running: string,
): { value: string; line: string } | null {
  if (!r || plainVersion(r.target_version) === running) return null;
  const why = hub?.code ? failure(hub.code as never) : "";
  if (r.include_hub === false) return { value: t("settings.updates.stays", { running }), line: why };
  if (hub?.state === "skipped") return { value: t("settings.updates.stays", { running }), line: why || t("settings.updates.notUpdated") };
  return null;
}

/** What stops while an update is taken (spec 7.12, Updates): the running threads, which resume after it. */
export function updateStops(titles: string[]): Stops {
  return { groups: [{ name: t("settings.updates.runningThreads"), items: titles, n: titles.length, note: t("settings.updates.resumeAfterUpdate") }] };
}

/** The way back from "Cancel the update to {v}?", by how the update stands. */
export const keepWord = (state: string | undefined): string => (state === "rolling" ? t("settings.updates.keepUpdating") : state === "paused" ? t("settings.updates.keepPaused") : t("settings.updates.dontCancel"));

/** An update starting, before its first word of progress: no machine counted yet, the hub's wave not reached. */
export const starting = (r: Pick<FleetRollout, "state" | "wave" | "counts">): boolean => r.state === "rolling" && r.counts.nodes === 0 && r.wave < HUB_WAVE;

/**
 * The rollout's bar, by what it can say: "Starting update" before its first word, "Updating the hub" for the hub's own
 * update, else "Update progress"; paused or stopped it says so ("Update paused", "Hub update stopped"). Its share as a
 * whole percent, or null (the bar sweeps while it rolls, stands still while it does not).
 */
export function progressBar(
  r: Pick<FleetRollout, "state" | "wave" | "include_hub" | "counts" | "started_at">,
  nodes: ReadonlyArray<Pick<NodeUpdate, "state" | "progress" | "at">> | null,
  hub: Pick<HubUpdate, "state" | "progress"> | null | undefined,
): { label: string; pct: number | null } {
  if (starting(r)) return { label: t("settings.updates.startingUpdate"), pct: null };
  const share = rolloutShare(r, nodes, hub);
  const machines = withMachines(r as FleetRollout);
  const label =
    r.state === "paused" ? (machines ? t("settings.updates.updatePaused2") : t("settings.updates.hubUpdatePaused")) : r.state === "halted" ? (machines ? t("settings.updates.updateStopped2") : t("settings.updates.hubUpdateStopped")) : machines ? t("settings.updates.updateProgress") : t("settings.updates.updatingHub");
  return { label, pct: share === null ? null : percent(share) };
}

/** "{done} of {n} machines" and, under it, the counts that are not zero. */
export function nodesUpdated(r: FleetRollout): { value: string; line: string } {
  return { value: t(r.counts.nodes === 1 ? "settings.updates.machines4.one" : "settings.updates.machines4.many", { done: r.counts.done, n: r.counts.nodes }), line: extras(r).join(factComma()) };
}

/**
 * The desktop app's own update as its section shows it: what the shell says once it has something to show. In the app
 * whose hub this is, a release the hub found first is offered at once, with what the shell knows of it (`known`: it
 * has none for this system). A look that failed with nothing known is no section: the line under "Running" says it.
 */
export function ownUpdate(d: UpdaterState | null, offered: UpdateAvailable | null, running: string): UpdaterState | null {
  if (!d) return null;
  if (actionable(d) && d.version) return d;
  if (!offered || offered.updates_hub === false || sameRelease(offered.version, running)) return null;
  const known = sameRelease(d.version, offered.version);
  return { ...d, phase: "available", version: offered.version, published_at: offered.published_at, error_code: known && d.error_code === "no_desktop_build" ? d.error_code : null };
}

/** The shell's last look, asked for, did not go: never the calm answers (nothing for this system, nothing newer on this track). */
export const ownLookFailed = (d: UpdaterState | null): boolean => !!d && !!d.error_code && d.error_code !== "no_desktop_build" && d.error_code !== "downgrade" && !(d.phase === "error" && d.version);

/**
 * What a hub the desktop app updates offers its machines: the release for them alone, while any is behind it. Any other
 * hub's offer is as it is.
 */
export const fleetOfferOf = (a: UpdateAvailable | null, managed: boolean, behind: number): UpdateAvailable | null =>
  !a || !managed || a.updates_hub === false ? a : a.updates_nodes !== false && behind > 0 ? { ...a, updates_hub: false } : null;

/** The machines connected now that run an older release than this one, as the hub's list says: never a sandbox's. */
export const machinesBehind = (nodes: readonly NodeUpdate[] | undefined, version: string): number =>
  (nodes ?? []).filter((n) => n.connected && n.state !== "skipped" && compareVersions(shownVersion(n), plainVersion(version)) < 0).length;

// ------------------------------------------------------------------ the area

/** The workspace row where a model is given (the list of Settings, a page): none outside one. */
function workspaceRow(): Row | undefined {
  try {
    return useModel().workspace();
  } catch {
    return undefined;
  }
}

/** A page's name by its address under `updates`; "Not found" for one that names nothing (SettingsAt draws it). */
export function updatesTitle(path: string[]): string {
  const [a, b, ...rest] = path;
  if (!a) return t("settings.updates.updates");
  if (a === "whats-new" && !rest.length) return b ? vLabel(b) : t("settings.updates.whatsNew");
  return notFound();
}

/**
 * How the hub's last look for a release went, as the page last read it (`fleet.status`'s `check_code`, or a look the
 * member asked for): the workspace row does not say, and the list of Settings reads it from here (P2-5).
 */
const [lastLookFailed, setLastLookFailed] = createSignal(false, { ownedWrite: true });
// The page's reads of `fleet.status`, numbered as they are asked for, the latest one whose answer was taken and the
// latest one whose failure was said. They overlap and may answer out of order: a failure never costs an older read's
// answer, still newer than what is shown. Kept here, not in the page: what they say outlives it (`versions`, above).
let statusAsked = 0;
let lastAnswerTaken = 0;
let lastFailureSaid = 0;
// Goes up as a look asked for begins, and again as it says how it went: a status read knows whether either came since it
// was asked for, whichever page the look was asked for on.
let asks = 0;
/** Whether the desktop app updates this hub, as `fleet.status` last said; null before it has. Kept as `versions` is. */
const [hubManaged, setHubManaged] = createSignal<boolean | null>(null, { ownedWrite: true });
/** The area's line on the list, as `says` gives it: "Couldn't check" once the last look failed. */
export const updatesSays = (ws: Row | undefined): string => updatesAreaLine(ws, lastLookFailed() ? "failed" : null);

/** The area's row on the list of Settings: "Update stopped" and an update that waits for a restart are counted, as what waits on the member. */
export const updatesWaits = (ws: Row | undefined): number => (updateFields(ws).rollout?.state === "halted" || pendingRestart(desktopStanding(ws)) ? 1 : 0);

/** The Nodes table shows: while a rollout has machines in it, and while nodes alone are offered an update (behind the hub). */
export const showNodes = (r: FleetRollout | null | undefined, a: UpdateAvailable | null | undefined): boolean => showMachines(r) || a?.updates_hub === false;

/** Whether two versions name the same release, as released (a `v`, a build's commit aside): never two empty ones. */
export const sameRelease = (a: string | null | undefined, b: string | null | undefined): boolean => {
  const x = plainVersion(a);
  return !!x && x === plainVersion(b);
};

/**
 * The value at the end of the row "What's new": the version of a release on offer (or being updated to) whose notes it
 * holds, standing under the version that runs; else "New" after an update until it is read; else nothing.
 */
export function whatsNewRowValue(available: UpdateAvailable | null | undefined, hasNotes: boolean, running: string, isNew: boolean): string {
  if (available && hasNotes && !sameRelease(available.version, running)) return plainVersion(available.version);
  return isNew ? t("settings.updates.new") : "";
}

/** How the update of a release on offer stands: "Updating", "Paused" or "Stopped" while it is under way, else "Available". */
export function incomingStatus(r: FleetRollout | null | undefined, version: string | null | undefined): string {
  if (!r || !live(r) || !sameRelease(r.target_version, version)) return t("settings.updates.available2");
  return r.state === "paused" ? t("settingsInline.projectPage.paused") : r.state === "halted" ? t("settingsInline.projectPage.stopped") : t("settings.updates.updating3");
}

/** The release What's new leads with: one on offer, with notes, that is not the one installed already. */
export function incomingRelease(offer: UpdateAvailable | null | undefined, hasNotes: boolean, installedVersion: string | null | undefined): UpdateAvailable | null {
  return !!offer && hasNotes && !sameRelease(offer.version, installedVersion) ? offer : null;
}

/**
 * The release that led What's new, once its update ended with it installed: it stays until the page of what runs shows
 * that release (`shown`, the version that page would show now; none while the feed's read is out). Else null: withdrawn,
 * or taken over by the feed's own page.
 */
export function installedLead(was: UpdateAvailable | null | undefined, running: string | null | undefined, shown: string | null | undefined): UpdateAvailable | null {
  return !!was && sameRelease(was.version, running) && !sameRelease(shown, was.version) ? was : null;
}

/**
 * An update that took the hub to the release on offer has ended, and nothing says yet whether the hub runs it: the
 * hub's record says "done" first, and moves the version that runs and the offer only once it has next looked for a
 * release. The hub's own feed says which (`answered`: read since the update ended), an update that skipped the hub too.
 */
export const endedUnread = (r: FleetRollout | null | undefined, offer: UpdateAvailable | null | undefined, installed: string | null | undefined, answered: boolean): boolean =>
  !answered && r?.state === "done" && r.include_hub !== false && sameRelease(r.target_version, offer?.version) && !sameRelease(offer?.version, installed);

/**
 * "Earlier updates" under a release on offer: the releases of the feed up to the one installed (all of them with none
 * named), newest first, the one installed among them; never the release on offer itself. At most `EARLIER_MOST`.
 */
export function earlierForIncoming(feed: WhatsNewFeedResponse | null | undefined, upTo: string | null, incomingVersion: string): WhatsNewRelease[] {
  if (!feed) return [];
  return feed.releases.filter((r) => (!upTo || compareVersions(r.version, upTo) <= 0) && !sameRelease(r.version, incomingVersion)).slice(0, EARLIER_MOST);
}

/**
 * The update the page offers now, as it last merged the workspace row with `fleet.status` (a catch-up the hub finds
 * against the machines connected now may not be in the row yet). Null with no page.
 */
const [offeredNow, setOfferedNow] = createSignal<{ offer: UpdateAvailable | null } | null>(null, { ownedWrite: true });

/** A list or a table: the page Updates while the Machines table shows (ruling 25), by the update the page offers. */
export const updatesWide = (path: string[], ws: Row | undefined): boolean => {
  const f = updateFields(ws);
  // A page open says what it offers, nothing included: the row's is read only with no page.
  const open = offeredNow();
  return path.length === 0 && showNodes(f.rollout, open ? open.offer : f.available);
};

/** The rows of Advanced that search finds: it opens for them. */
const SCHEDULE = "Auto-update schedule";
const DOWNLOADS = "Download updates automatically";
/** What the search of Settings finds in Updates. */
export function updatesIndex(): Array<{ words: string; name: string; path: string[] }> {
  return [
    { name: "Check for updates", words: "update version release look new check", path: [] },
    { name: "Release track", words: "stable redpill channel internal builds", path: [] },
    { name: "Auto-update", words: "automatic updates auto install non-interrupting rollout", path: [] },
    ...(hasFeature("update_controls_v2")
      ? [
          { name: SCHEDULE, words: "advanced automatic updates when time night early morning evening custom hours immediately", path: [] },
          { name: DOWNLOADS, words: "advanced background download new releases ahead ready to install", path: [] },
        ]
      : []),
    { name: "Machines", words: "machines nodes rollout version state", path: [] },
    // In an app that takes them alone, as the section is drawn.
    ...(otaState().enabled ? [{ name: MOBILE_APP, words: "app update now check status this device phone tablet iphone ipad ios android", path: [] }] : []),
    ...(otaState().enabled && otaState().usingOta ? [{ name: BUILT_IN, words: "mobile app reset original go back undo update", path: [] }] : []),
    { name: "What's new", words: "changes highlights notes release notes earlier updates available", path: ["whats-new"] },
  ];
}

/** Updates as U5-A's shell mounts it (Settings 15): its pages, their names, its finds and its row on the list. */
export const updatesArea: AreaDef = {
  Area: (p) => <UpdatesArea path={p.path} go={p.go} />,
  title: updatesTitle,
  index: updatesIndex,
  says: () => updatesSays(workspaceRow()),
  waits: () => updatesWaits(workspaceRow()),
  // An update that waits for its restart is nothing gone wrong: a rollout that stopped is.
  calm: () => updateFields(workspaceRow()).rollout?.state !== "halted",
  wide: (path) => updatesWide(path, workspaceRow()),
};

/**
 * The area Updates, drawn from the address under `#/settings/updates`: its page's body only, the shell (SettingsAt)
 * draws its name, Back and "Not found". After a change of page the focus is on the page's name, unless something on
 * the page has it.
 */
export function UpdatesArea(props: AreaProps): JSX.Element {
  const page = () => props.path[0] ?? "";
  createEffect(
    () => props.path.join("/"),
    () => {
      if (typeof document === "undefined") return;
      requestAnimationFrame(() => {
        const at = document.activeElement;
        if (!at || at === document.body || !at.isConnected) document.getElementById("us-t")?.focus({ preventScroll: true });
      });
    },
  );
  return (
    <Switch fallback={null}>
      <Match when={page() === ""}>
        <UpdatesPage go={props.go} />
      </Match>
      <Match when={page() === "whats-new" && props.path.length <= 2}>
        <WhatsNewPage go={props.go} version={props.path[1] ?? null} />
      </Match>
    </Switch>
  );
}

/** What the member has seen of What's new: this device's mark or the synced row's, whichever is newer. */
function useSeen(): () => string | null {
  const me = useRow("member", () => status()?.member ?? null);
  const [marked, setMarked] = createSignal<string | null>(null, { ownedWrite: true });
  seenHere = (v) => setMarked(v);
  return () => {
    const member = status()?.member;
    let local: string | null = null;
    try {
      local = member ? normalizeVersion(localStorage.getItem(seenKey(member))) : null;
    } catch {
      local = null;
    }
    return newerVersion(newerVersion(local, normalizeVersion(str((me() as Row | null | undefined)?.whats_new_seen))), marked());
  };
}
/** What's new was read here: its row stops saying "New" at once. */
let seenHere: (v: string) => void = () => {};

/** Marks a release read on this device and for every device of the member's, as the sheet What's new does. */
function markSeen(version: string, synced: string | null): void {
  const v = normalizeVersion(version);
  const member = status()?.member;
  if (!v || !member) return;
  try {
    const kept = newerVersion(normalizeVersion(localStorage.getItem(seenKey(member))), v);
    if (kept) localStorage.setItem(seenKey(member), kept);
  } catch {
    // Storage refused: the synced mark still goes.
  }
  seenHere(v);
  if (synced && compareVersions(synced, v) >= 0) return;
  try {
    void send("member.whats_new_seen", { version: v }).answer.catch(() => {});
  } catch {
    // Not started: the next load sends this device's mark again.
  }
}

// ------------------------------------------------------------------ the page "Updates"

function UpdatesPage(props: { go: AreaProps["go"] }): JSX.Element {
  const m = useModel();
  const now = useSecond();
  const seen = useSeen();
  const f = createMemo(() => updateFields(m.workspace()));
  const rollout = () => f().rollout;
  /** The hub takes the schedule, the downloads ahead of time and the choices of notifications (one from before refuses them). */
  const controls = () => hasFeature("update_controls_v2");
  const me = useRow("member", () => status()?.member ?? null);
  const threads = useRowsLoaded("thread", () => ({ kind: "thread", where: { state: "running" } }));
  const runningThreads = threads.rows;
  /** What an update or a restart asked for now stops: being checked until the threads are read, never "Nothing else stops." before. */
  const stopsNow = (): Stops => ({ ...updateStops(runningThreads().map((runningThread) => str(runningThread.title) || t("settingsInline.updates.untitled"))), busy: !threads.loaded() });
  // The node list and what the hub says now, read while it matters (below).
  const [st, setSt] = createSignal<FleetStatus | null>(null, { ownedWrite: true });
  // The workspace row's offer a status read began against (`offerKey`): the read is trusted over the row only while
  // the row still holds that offer. A newer look (asked for, the hub's own every few minutes, a hub restarted) moves
  // the row, and the page reads the status again.
  const [stKey, setStKey] = createSignal<string | null>(null, { ownedWrite: true });
  // Check for updates (below): a look under way, and the hub refusing the last one asked for.
  const [checking, setChecking] = createSignal(false, { ownedWrite: true });
  const [checkRefused, setCheckRefused] = createSignal(false, { ownedWrite: true });
  // The guard is a plain flag, read at once: clicks in one tick see the first one's look under way.
  let looking = false;
  // The look the member asked for failed (or was refused): said even beside a release offered or a rollout.
  const [askedFailed, setAskedFailed] = createSignal(false, { ownedWrite: true });
  // The release found, with what taking it does as `fleet.status` last said it for the same version: refreshed
  // against the machines connected now, where the workspace row keeps what the hub's first look found.
  // A catch-up of the nodes alone that `fleet.status` finds against the machines connected now is shown though the
  // row has none yet.
  // One the row keeps that `fleet.status` no longer offers (the machines caught up) is not offered either.
  const available = createMemo((): UpdateAvailable | null => {
    const a = f().available;
    const s = st();
    // A read made before the row last moved says nothing of what the row holds now: the row's own, until read again.
    const trusted = !!s && stKey() === offerKey(a);
    const now = trusted ? s!.available : null;
    if (!a) return now?.updates_hub === false ? now : null;
    if (trusted && !now && a.updates_hub === false) return null;
    if (!now || now.version !== a.version) return a;
    return {
      ...a,
      updates_nodes: now.updates_nodes ?? a.updates_nodes,
      interrupts_threads: now.interrupts_threads ?? a.interrupts_threads,
      updates_hub: now.updates_hub ?? a.updates_hub,
    };
  });
  // What the page offers, for the wide measure the shell reads with no page in hand.
  createEffect(available, (a) => {
    setOfferedNow({ offer: a });
    return () => setOfferedNow(null);
  });
  /** An update of the release found is under way: Update is not offered again. */
  const rollingIt = () => live(rollout()) && sameRelease(rollout()!.target_version, available()?.version);

  // ---------------------------------------------------------- the node list, read while it matters
  const [readWhy, setReadWhy] = createSignal("", { ownedWrite: true });
  const [onScreen, setOnScreen] = createSignal(false, { ownedWrite: true });
  const [pageShown, setPageShown] = createSignal(typeof document === "undefined" || document.visibilityState !== "hidden", { ownedWrite: true });
  // The page's column (U5-A's `us-col`): its sections stand in it directly, 32 apart, with no wrapper of this page's.
  let section: HTMLElement | undefined;
  let marker: HTMLSpanElement | undefined;
  // Left, a look or a command of this page may still answer: it reads nothing more. What a read still out answers is kept
  // for the rest of the app alone (`versions`, `lastLookFailed`, `hubManaged`), and its failure is not said.
  let left = false;
  onCleanup(() => void (left = true));
  const fetchNow = async () => {
    if (left) return;
    // Against the row as it is now: trusted while the row holds the same offer.
    const key = offerKey(f().available);
    // A read begun before or during a look asked for never clears what that look said.
    const asked = asks;
    // An answer older than the last one taken says nothing. Any newer one is taken, not the newest read's alone: with a
    // hub slower than the poll, that one would always still be out. It clears only a failure older than itself.
    const mine = ++statusAsked;
    try {
      const s = await readStatus();
      if (mine < lastAnswerTaken) return;
      lastAnswerTaken = mine;
      // What outlives the page is kept though it was left: Places and the list of Settings read it.
      setHubManaged(s.desktop_managed === true);
      if (asked === asks && !looking) setLastLookFailed(!!s.check_code);
      // As shown: Places' machine rows and details say the release a certified build runs, as Updates does.
      setVersions(() => Object.fromEntries(s.nodes.map((n) => [n.node, shownVersion(n)])));
      if (left) return;
      setSt(() => s);
      setStKey(key);
      setUnsaid(s.download && sameRelease(s.download.version, f().available?.version) ? 0 : (n) => n + 1);
      if (mine > lastFailureSaid) setReadWhy("");
      // The hub answers again: a check it refused earlier no longer stands for how checks go.
      if (asked === asks && !looking) {
        setCheckRefused(false);
        // Only cleared, by a good look: never written from its own value, which may not be flushed yet.
        if (!s.check_code) setAskedFailed(false);
      }
    } catch (e) {
      // The hub swapping, or the line down a moment: the last list stays, and the line's return reads again (below).
      if (left || mine < lastAnswerTaken || mine < lastFailureSaid || hubUpdating() || lineDown(e)) return;
      lastFailureSaid = mine;
      setReadWhy(t("settings.updates.couldntLoadMachines"));
    }
  };
  onSettled(() => {
    section = marker?.parentElement ?? undefined;
    const io = typeof IntersectionObserver === "undefined" ? null : new IntersectionObserver((es) => setOnScreen(es.some((e) => e.isIntersecting)));
    if (section && io) io.observe(section);
    else setOnScreen(true);
    const vis = () => setPageShown(document.visibilityState !== "hidden");
    document.addEventListener("visibilitychange", vis);
    return () => {
      io?.disconnect();
      document.removeEventListener("visibilitychange", vis);
    };
  });
  // Read once when the page opens and when the update starts, moves to another state or wave.
  createEffect(
    () => `${rollout()?.target_version ?? ""}:${rollout()?.state ?? ""}:${rollout()?.wave ?? ""}`,
    () => void fetchNow(),
  );
  // Read again whenever the row's offer moves (a look found something, or nothing more), however it was made.
  createEffect(
    () => offerKey(f().available),
    (key, was) => void (was !== undefined && key !== was && fetchNow()),
  );
  // And once the line is back: a page opened, or left standing, while it was down has nothing else to read it.
  createEffect(lineReady, (ready, was) => void (ready && was === false && fetchNow()));
  const polling = () => onScreen() && pageShown() && !!rollout() && (rollout()!.state === "rolling" || rollout()!.state === "paused");
  // How many reads in a row said nothing of a download: from none again as one is asked for or another release offered.
  const [unsaid, setUnsaid] = createSignal(0, { ownedWrite: true });
  createEffect(
    () => `${f().autoDownload}:${offerKey(f().available)}`,
    () => void setUnsaid(0),
  );
  /** The release offered, as the hub downloads it ahead of time: only where the hub offers it and the workspace asks for it. */
  const download = (): UpdateDownload | null => {
    const d = controls() && f().autoDownload ? st()?.download : null;
    return d && sameRelease(d.version, available()?.version) ? d : null;
  };
  // A download asked for: how it stands is `fleet.status`'s alone, no row moves for it.
  const fetching = () => onScreen() && pageShown() && controls() && f().autoDownload && !!available() && !live(rollout());
  // Every 1.5 s while it rolls, every 3 s while it is paused or a release downloads.
  createEffect(
    () => (polling() ? (rollout()!.state === "rolling" ? POLL_ROLLING_MS : POLL_MS) : fetching() ? downloadPoll(download()?.state, unsaid()) : 0),
    (every) => {
      if (!every) return;
      const t = setInterval(() => void fetchNow(), every);
      return () => clearInterval(t);
    },
  );

  // ---------------------------------------------------------- the commands
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const run = async (name: FleetCommand, args: Record<string, unknown> = {}, fallback = t("settingsInline.form.notChanged")) => {
    setBusy(true);
    setWhy("");
    try {
      const out = await act(name, args);
      // An update is not kept for a later line (`onlyNow`, @pill/sync): with none, the press came to nothing, and is said to.
      if (!out.ok) setWhy(hubUpdating() ? "" : lineDown(out.reason) ? t("shell.refusal.hub") : refusal(out.reason, fallback));
      else void fetchNow();
      return out.ok;
    } finally {
      setBusy(false);
    }
  };
  // ---------------------------------------------------------- the release track the whole fleet follows
  const saved = (): ReleaseChannel => (str(m.workspace()?.release_channel) === "redpill" ? "redpill" : "stable");
  // The track picked, shown at once while the hub takes it; the saved one again if it refuses.
  const [picking, setPicking] = createSignal<ReleaseChannel | null>(null, { ownedWrite: true });
  const track = () => picking() ?? saved();
  // The choice is shown when the hub offers Redpill (`PILL_HUB_REDPILL`), and always while the workspace is on
  // Redpill, even when the hub does not offer it or `fleet.status` has not answered yet: a way back to Stable. Keyed on
  // the saved track, not the picked one, so leaving Redpill keeps the row (and focus) in place until the hub has taken
  // Stable, and a refusal never makes it blink out and back.
  const showTrack = () => st()?.redpill_enabled === true || saved() === "redpill";
  // Leaving Redpill on a hub that does not offer it takes the row away with focus in it: focus goes to What's new just
  // above, never left on the page's body. Focus the person has put elsewhere stays there.
  let trackRow: HTMLLIElement | undefined;
  let focusInTrack = false;
  let trackShown = false;
  onSettled(() => {
    const seenFocus = (e: FocusEvent) => void (focusInTrack = !!trackRow?.isConnected && trackRow.contains(e.target as Node | null));
    document.addEventListener("focusin", seenFocus);
    return () => document.removeEventListener("focusin", seenFocus);
  });
  const focusInRow = () => focusInTrack || (!!trackRow?.isConnected && trackRow.contains(document.activeElement));
  createEffect(showTrack, (shown) => {
    if (trackShown && !shown && focusInRow()) {
      const row = trackRow;
      queueMicrotask(() => {
        const at = document.activeElement;
        const lost = !at || at === document.body || !at.isConnected || !!row?.contains(at) || (!!section && at !== section && at.contains(section));
        const whatsNew = section?.querySelector<HTMLElement>('[data-detail-key="whats-new"]');
        if (lost && whatsNew?.isConnected) whatsNew.focus();
      });
    }
    if (!shown) focusInTrack = false;
    trackShown = shown;
  });
  const trackId = uid("upt");
  const setTrack = async (to: ReleaseChannel) => {
    if (to === saved() && !picking()) return;
    focusInTrack = focusInRow();
    setPicking(to);
    setBusy(true);
    setWhy("");
    let took = false;
    try {
      const a = await send("workspace.set_release_channel", { release_channel: to }).answer;
      took = !!a.ok;
      if (!a.ok) {
        const said = hubUpdating() || lineDown(str((a as { reason?: unknown }).reason)) ? "" : refusal(str((a as { reason?: unknown }).reason), t("settings.updates.trackNotChanged"));
        setWhy(said);
        // A row's refusal: the choice is back on what is saved, and a toast says why (U5-A's write rule).
        if (said) toast({ text: said, tone: "fault" });
      }
    } catch {
      setWhy(t("settings.updates.trackNotChanged"));
      toast({ text: t("settings.updates.trackNotChanged"), tone: "fault" });
    } finally {
      setBusy(false);
      // Taken: the pick stays shown until the workspace's row says it (its push may come after the answer), never a
      // blink back to the track it left. Refused: back on what is saved at once.
      if (!took || saved() === to) setPicking(null);
    }
  };
  // The saved track caught up with the pick the hub took.
  createEffect(saved, (s) => {
    if (picking() === s && !busy()) setPicking(null);
  });

  // ---------------------------------------------------------- auto-update: releases on the track roll out by themselves
  const savedAuto = (): AutoUpdate => f().autoUpdate;
  // The mode picked, shown at once while the hub takes it; the saved one again if it refuses.
  const [pickingAuto, setPickingAuto] = createSignal<AutoUpdate | null>(null, { ownedWrite: true });
  const [savingAuto, setSavingAuto] = createSignal(false, { ownedWrite: true });
  const autoUpdate = () => pickingAuto() ?? savedAuto();
  const autoId = uid("upa");
  const setAuto = async (to: AutoUpdate) => {
    if (to === savedAuto() && !pickingAuto()) return;
    setPickingAuto(to);
    setSavingAuto(true);
    let took = false;
    try {
      const a = await send("workspace.set_auto_update", { auto_update: to }).answer;
      took = !!a.ok;
      if (!a.ok) {
        const reason = str((a as { reason?: unknown }).reason);
        const said = hubUpdating() || lineDown(reason) ? "" : refusal(reason, t("settings.updates.autoUpdateNotChanged"));
        // A row's refusal: the choice is back on what is saved, and a toast says why (U5-A's write rule).
        if (said) toast({ text: said, tone: "fault" });
      }
    } catch {
      toast({ text: t("settings.updates.autoUpdateNotChanged"), tone: "fault" });
    } finally {
      setSavingAuto(false);
      // Refused: back on what is saved at once. Taken: the pick stays shown until the workspace's row moves (below),
      // whether its push comes before the answer or after it.
      if (!took) setPickingAuto(null);
    }
  };
  // The workspace's row moved: to the pick the hub took (its push before the answer or after it), or set elsewhere.
  // Either way the row is what is shown from now; a move while a pick is out is that pick's only when it says it.
  createEffect(savedAuto, (s) => {
    if (!savingAuto() || pickingAuto() === s) setPickingAuto(null);
  });

  // ---------------------------------------------------------- Advanced: when auto-update starts, and downloads ahead of it
  /**
   * One of auto-update's other choices sent, held until the workspace's row says it (its push may come after the
   * answer), so the row never blinks back to what it left. A refusal's words, else true.
   */
  const patchAuto = async (patch: { schedule: AutoUpdateSchedule } | { auto_download: boolean }, taken: () => boolean): Promise<Wrote> => {
    try {
      const a = await send("workspace.set_auto_update", patch).answer;
      if (!a.ok) return refusal(str((a as { reason?: unknown }).reason), t("settingsInline.settings.notSaved"));
    } catch {
      return t("settingsInline.settings.couldntReachHubTryAgain");
    }
    for (let i = 0; i < 40 && !taken() && !left; i++) await new Promise((r) => setTimeout(r, 50));
    return true;
  };
  const schedule = () => f().schedule;
  // The schedule last sent, until the row says it: a schedule goes whole, so one changed meanwhile builds on it, never
  // on the row, which would put the earlier change back.
  let sent: AutoUpdateSchedule | null = null;
  const setSchedule = async (to: AutoUpdateSchedule, taken: () => boolean): Promise<Wrote> => {
    sent = to;
    try {
      return await patchAuto({ schedule: to }, taken);
    } finally {
      if (sent === to) sent = null;
    }
  };
  const setTiming = (timing: AutoUpdateTiming) => setSchedule(pickSchedule(sent ?? schedule(), timing), () => schedule().timing === timing);
  const setSpan = (end: "start_minute" | "end_minute", minute: number): Promise<Wrote> | Wrote => {
    const to = { ...(sent?.timing === "custom" ? sent : schedule()), [end]: minute };
    return to.start_minute === to.end_minute ? t("settings.updates.startEndCantSameTime") : setSchedule(to, () => schedule()[end] === minute);
  };
  const setDownload = async (on: boolean): Promise<Wrote> => {
    const w = await patchAuto({ auto_download: on }, () => f().autoDownload === on);
    if (w === true) void fetchNow();
    return w;
  };
  const autoOff = () => autoUpdate() === "off";
  // Advanced stands open on arrival where something in it is set, else folded; decided once, as the workspace's row is
  // in. From then it is the member's, but for a find of search in it, which opens it.
  const isSet = (): boolean | null => (!m.workspace() ? null : schedule().timing !== "immediately" || f().autoDownload);
  const arrived = untrack(isSet);
  const [advanced, setAdvanced] = createSignal(arrived === true, { ownedWrite: true });
  let decided = arrived !== null;
  createEffect(isSet, (set) => {
    if (decided || set === null) return;
    decided = true;
    if (set) setAdvanced(true);
  });
  createEffect(revealing, (words) => {
    if (words === SCHEDULE || words === DOWNLOADS) setAdvanced(true);
  });
  // The zone the workspace runs in, which its row does not say while it is detected: read as the page opens, and again
  // when the row's own changes.
  createEffect(
    () => (controls() ? `:${str(m.workspace()?.timezone)}` : ""),
    (zone) => void (zone && readDefaults()),
  );
  const advancedId = uid("upv");

  const [asking, setAsking] = createSignal<"" | "start" | "cancel" | "machines" | "restart" | "restart-hub" | "update-hub">("", { ownedWrite: true });
  // The hub goes with it, unless the hub runs a newer release already and the nodes alone catch up (`updates_hub`).
  const start = async () => {
    const v = available();
    if (v && (await run("fleet.update_start", { version: v.version, include_hub: v.updates_hub !== false }, t("settings.updates.notStarted")))) {
      setAsking("");
      toast(t("settings.updates.updateStarted"));
    }
  };
  // One that went and whose answer was lost with the line may have started all the same: once an update has started,
  // there is nothing left to ask, though it ended or was cancelled before the line came back. Each start has its own
  // `started_at`, and the row keeps the last one.
  createEffect(
    () => rollout()?.started_at ?? 0,
    (now, was) => void (now && now !== was && (asking() === "start" || asking() === "machines") && (setAsking(""), setWhy(""))),
  );
  // Asks first unless the hub says outright it interrupts nothing: a hub that does not say is read as interrupting.
  const update = (a: UpdateAvailable) => (a.interrupts_threads !== false ? (setWhy(""), setAsking("start")) : void start());
  // On a hub the desktop app updates, the machines alone.
  const startMachines = async () => {
    const v = available();
    if (v && (await run("fleet.update_start", { version: v.version, include_hub: false }, t("settings.updates.notStarted")))) {
      setAsking("");
      toast(t("settings.updates.updateStarted"));
    }
  };
  const updateMachines = (a: UpdateAvailable) => (a.interrupts_threads !== false ? (setWhy(""), setAsking("machines")) : void startMachines());
  const cancel = async () => {
    if (await run("fleet.update_cancel", {}, t("settings.updates.notCancelled"))) {
      setAsking("");
      toast(t("settings.updates.updateCancelled2"));
    }
  };

  // ---------------------------------------------------------- the node rows
  const [filter, setFilter] = createSignal<MachineFilter>("", { ownedWrite: true });
  const filterId = uid("upf");
  const nodes = createMemo(() => {
    const list = st()?.nodes ?? [];
    const rank = (n: NodeUpdate) => NODE_ORDER.indexOf(n.state);
    return [...list].sort((a, b) => rank(a) - rank(b) || (a.name ?? "").localeCompare(b.name ?? ""));
  });
  // Staging, swapping and a state this app does not know all read "Updating": one filter for them.
  const bucket = (s: NodeUpdateState): NodeUpdateState => (s === "swapping" || s === "unknown" ? "staging" : s);
  // A machine the catch-up reaches is filtered as its row says it ("Update available"), never as "Up to date".
  const keyOf = (n: NodeUpdate): Exclude<MachineFilter, ""> => (reachedBy(n, available(), rollout()) ? "behind" : bucket(n.state));
  const filters = createMemo(() => {
    const counts = new Map<Exclude<MachineFilter, "">, number>();
    for (const n of nodes()) counts.set(keyOf(n), (counts.get(keyOf(n)) ?? 0) + 1);
    const order = NODE_ORDER.flatMap((s): Array<Exclude<MachineFilter, "">> => (s === "current" ? ["behind", s] : [s]));
    const name = (k: Exclude<MachineFilter, "">) => (k === "behind" ? t("settings.updates.updateAvailable") : NODE_STATE[k]);
    return [{ value: "", name: t("settings.updates.all", { n: nodes().length }) }, ...order.filter((k) => counts.has(k)).map((k) => ({ value: k, name: bracketed(name(k), String(counts.get(k))) }))];
  });
  // A filter whose state no node is in any more falls back to all of them.
  createEffect(
    () => filters().some((o) => o.value === filter()),
    (still) => void (still || setFilter("")),
  );
  const picked = createMemo(() => (filter() ? nodes().filter((n) => keyOf(n) === filter()) : nodes()));
  const drawn = () => picked().slice(0, NODE_ROWS_MOST);
  const anyReason = () => drawn().some((n) => !!failure(n.code));

  const released = (a: { published_at: number }) => (a.published_at ? since(a.published_at * 1000, now()) : "");
  const running = () => plainVersion(f().hubVersion || st()?.running);
  /** Nodes connected now that taking the release updates: the hub's own node is not one more. */
  const connected = () => (st()?.nodes ?? []).filter((n) => n.connected).length;
  // The machines an update reaches: connected ones, or, when the machines alone catch up, those behind it.
  const reached = () => {
    const a = available();
    if (managed() && a?.updates_hub !== false) return behind();
    if (a?.updates_hub !== false) return connected();
    return (st()?.nodes ?? []).filter((n) => reachedBy(n, a, rollout())).length;
  };
  // ---------------------------------------------------------- the desktop app's own update
  const shell = followUpdater();
  /** The desktop app updates this hub. Before the hub has said, an app that runs a hub of its own is taken to. */
  const managed = () => hubManaged() ?? (!!shell && desktopMode() === "local");
  /** This window is the desktop app whose hub this is: its update is the hub's. */
  const ownHub = () => !!shell && desktopMode() === "local" && managed();
  const own = createMemo(() => ownUpdate(desktopUpdate(), ownHub() ? available() : null, running()));
  const behind = () => machinesBehind(st()?.nodes, available()?.version ?? "");
  const fleetOffer = createMemo(() => fleetOfferOf(available(), managed(), behind()));
  /** The hub updates from the desktop app, and this is not it: a browser, a phone, another computer's Pill. */
  const elsewhere = () => (managed() && !ownHub() && !theirs() && available()?.updates_hub !== false ? available() : null);
  /**
   * That app's own update, as the hub hears it: one it can take, once it has it in hand, or why it did not go. The row says how it
   * stands; how far a download has come is the last read's, which moves no row.
   */
  const theirs = createMemo((): DesktopStanding | null => {
    const s = desktopStanding(m.workspace());
    const takes = s?.state.phase === "available" && s.state.install_mode === "self_update";
    if (s?.at !== "hub" || !(s.state.phase === "error" || takes || inHand(s))) return null;
    const now = readStanding(st()?.desktop_update);
    return now && now.state.phase === s.state.phase && sameRelease(now.state.version, s.state.version) ? { ...s, state: { ...s.state, bytes_done: now.state.bytes_done, bytes_total: now.state.bytes_total } } : s;
  });
  createEffect(
    () => onScreen() && pageShown() && theirs()?.state.phase === "downloading",
    (on) => {
      if (!on) return;
      const every = setInterval(() => void fetchNow(), POLL_ROLLING_MS);
      return () => clearInterval(every);
    },
  );
  const [theirsBusy, setTheirsBusy] = createSignal(false, { ownedWrite: true });
  const restartTheirs = async () => {
    if (theirsBusy()) return;
    setTheirsBusy(true);
    try {
      // Gone ahead, it stays busy: the hub goes next, and what is drawn over the page says so.
      if (await restartDesktop("hub")) await new Promise((done) => setTimeout(done, RESTART_GOES_MS));
    } finally {
      setTheirsBusy(false);
      setAsking("");
    }
  };
  const updateTheirs = async () => {
    if (theirsBusy()) return;
    setTheirsBusy(true);
    try {
      await updateDesktopThere();
    } finally {
      setTheirsBusy(false);
      setAsking("");
    }
  };
  /** Calls off the restart that comes by itself, from its section here: there whatever was put away of its window and toast. */
  const [callingOff, setCallingOff] = createSignal(false, { ownedWrite: true });
  const callOff = async (s: DesktopStanding | null) => {
    if (callingOff() || !s) return;
    setCallingOff(true);
    try {
      await cancelDesktopRestart(s);
    } finally {
      setCallingOff(false);
    }
  };
  /** Asks first while threads run, as its restart does: it comes by itself once the update is ready. */
  const askUpdateTheirs = () => (!threads.loaded() || runningThreads().length > 0 ? (setWhy(""), setAsking("update-hub")) : void updateTheirs());
  const askTheirs = () => (!threads.loaded() || runningThreads().length > 0 ? (setWhy(""), setAsking("restart-hub")) : void restartTheirs());
  // A release the hub found and the shell has not: the shell looks for it too, once each.
  let lookedFor = "";
  createEffect(
    () => {
      const d = desktopUpdate();
      const a = available();
      return ownHub() && d?.phase === "idle" && a && a.updates_hub !== false && !sameRelease(a.version, running()) && !sameRelease(a.version, d.version) ? offerKey(a) : "";
    },
    (key) => {
      if (!key || key === lookedFor) return;
      lookedFor = key;
      void lookOwn();
    },
  );
  // On its own hub's track. Connected to another device's, the app keeps the track it is on: that hub's is not its own.
  const lookOwn = (): Promise<UpdaterState | null> => (shell ? askUpdater((u) => u.checkNow(ownHub() ? { channel: track() } : undefined)) : Promise.resolve(null));
  const [ownBusy, setOwnBusy] = createSignal(false, { ownedWrite: true });
  /** The app's file is being moved into Applications: the shell takes one of the two at a time. */
  const adding = () => appImageMoving(appImage());
  // A press takes its own button away as the update moves: focus goes to the button in its place, never to the page's
  // body; unless the person has put it elsewhere since.
  let pressed = false;
  const steerOwn = async (go: () => Promise<UpdaterState | null>, fallback: () => string): Promise<UpdaterState | null> => {
    if (ownBusy()) return null;
    pressed = true;
    setOwnBusy(true);
    try {
      const d = await go();
      if (!d) toast({ text: fallback(), tone: "fault" });
      return d;
    } finally {
      setOwnBusy(false);
    }
  };
  createEffect(
    () => own()?.phase ?? "",
    () => {
      if (!pressed || typeof document === "undefined") return;
      requestAnimationFrame(() => {
        const at = document.activeElement;
        if (at && at !== document.body && at.isConnected) return void (pressed = !!at.closest("[data-desktop]"));
        section?.querySelector<HTMLElement>("[data-desktop] button")?.focus({ preventScroll: true });
      });
    },
  );
  /** Update, or Retry: downloads what the shell found, looking first for one it has not seen yet. */
  const takeOwn = () =>
    steerOwn(async () => {
      const known = desktopUpdate();
      const d = !known?.version || known.phase === "idle" || known.phase === "checking" ? await lookOwn() : known;
      if (d?.version && (d.phase === "available" || d.phase === "error")) return takeDesktopUpdate();
      // Nothing came of the look: why, never a press that does nothing.
      if (d && (!d.version || !actionable(d))) toast(d.error_code ? { text: faultWords(d.error_code), tone: "fault" } : { text: t("settings.updates.upDate") });
      return d;
    }, () => t("settings.updates.updateNotStarted"));
  const restartOwn = async () => {
    await steerOwn(() => askUpdater((u) => u.restartToUpdate()), () => restartRefused(updaterRefused()));
    setAsking("");
  };
  /**
   * Asks first while threads run on this computer, or while it is not known yet whether any do; another device's hub goes
   * on without this app.
   */
  const askRestart = () => (ownHub() && (!threads.loaded() || runningThreads().length > 0) ? (setWhy(""), setAsking("restart")) : void restartOwn());
  // "Restart" on the toast, while threads run: asked here.
  createEffect(
    () => (restartAsked() === "hub" ? pendingRestart(theirs()) && "restart-hub" : restartAsked() === "here" && own()?.phase === "ready" && "restart"),
    (ask) => {
      if (!ask) return;
      setRestartAsked(false);
      setAsking(ask);
    },
  );
  onCleanup(() => setRestartAsked(false));
  // ---------------------------------------------------------- Check for updates: the hub looks now
  // A release this look found, for those who hear the page: the section it adds below is not announced on its own.
  const [found, setFound] = createSignal("", { ownedWrite: true });
  const check = async () => {
    if (looking || underWay(own())) return;
    looking = true;
    asks++;
    const had = available()?.version;
    const hadOwn = own()?.version;
    setChecking(true);
    setCheckRefused(false);
    setAskedFailed(false);
    setFound("");
    // The desktop app looks for its own at the same time: null where there is none, and never a throw.
    const mine = lookOwn();
    try {
      const c = await checkNow();
      // Said: a read begun while the hub looked is older than this, whichever page asked for it. Kept at once, before the
      // app's own look is in: by then a later look may have said otherwise.
      asks++;
      setLastLookFailed(!!c.check_code);
      // A release found arrives with the workspace row; when the hub looked, and whether it failed, from here. The
      // status is read again too: what the look found is offered against the machines connected now.
      if (st()) setSt((s) => (s ? { ...s, checked_at: c.checked_at ?? null, check_code: c.check_code ?? null } : s));
      void fetchNow();
      const d = await mine;
      const mineNow = d && actionable(d) && d.version ? plainVersion(d.version) : "";
      setAskedFailed(d && ownHub() ? ownLookFailed(d) : !!c.check_code);
      // Its own hub's update is the app's: what the app found is what there is to say.
      if (mineNow && !sameRelease(mineNow, hadOwn)) {
        setFound(t("settings.updates.updateAvailable2", { mineNow }));
        return void toast(t("settings.updates.updateAvailable2", { mineNow }));
      }
      if (d && ownHub()) {
        if (ownLookFailed(d)) toast({ text: t("settings.updates.couldntCheckUpdates"), tone: "fault" });
        else if (!mineNow && !fleetOffer()) toast(d.error_code === "no_desktop_build" ? t("settings.updates.noDesktopBuildYet") : t("settings.updates.upDate"));
        return;
      }
      if (c.available && c.available.version !== had) {
        setFound(t("settings.updates.updateAvailable3", { plainVersion: plainVersion(c.available.version) }));
        toast(t("settings.updates.updateAvailable3", { plainVersion: plainVersion(c.available.version) }));
      } else if (!c.check_code && !c.available && !mineNow) toast(t("settings.updates.upDate"));
      // A look the member asked for that failed is said where they look, beside the line under "Running".
      if (c.check_code) toast({ text: t("settings.updates.couldntCheckUpdates"), tone: "fault" });
    } catch (e) {
      if (!(hubUpdating() || lineDown(e))) {
        asks++;
        setCheckRefused(true);
        setAskedFailed(true);
        setLastLookFailed(true);
        toast({ text: t("settings.updates.couldntCheckUpdates"), tone: "fault" });
      }
    } finally {
      looking = false;
      setChecking(false);
    }
  };
  // The hub's last look for a release failed: never "Up to date" on the strength of it.
  const checkFailed = () => checkRefused() || !!st()?.check_code;
  // How the last look stands, under the version that runs: what a release found says is its own section.
  // Beside a release offered or an update under way, a failed look is said only when the member asked for it.
  const checkWords = () => {
    if (checking()) return t("settingsInline.updates.checking");
    const d = ownHub() ? desktopUpdate() : null;
    if (d) {
      const shown = !!own() || !!fleetOffer() || live(rollout());
      // With nothing found, the hub's failed look counts too until the app has made one of its own.
      if (shown ? askedFailed() : ownLookFailed(d) || (d.checked_at === null && checkFailed())) return t("settings.updates.couldntCheckUpdates");
      return shown ? "" : t("settings.updates.upDate");
    }
    if (available() || theirs() || live(rollout())) return askedFailed() ? t("settings.updates.couldntCheckUpdates") : "";
    return checkFailed() ? t("settings.updates.couldntCheckUpdates") : t("settings.updates.upDate");
  };
  // One button that pauses or resumes, so focus stays on it as the update turns.
  const steer = async (r: FleetRollout) => {
    const pausing = r.state === "rolling";
    if (await (pausing ? run("fleet.update_pause", {}, t("settings.updates.notPaused")) : run("fleet.update_resume", {}, t("settings.updates.notResumed")))) toast({ text: pausing ? t("settings.updates.updatePaused2") : t("settings.updates.updateResumed"), icon: pausing ? "i-pause" : "i-play" });
  };
  /** "What's new" ends "New" after an update until it is opened. */
  const isNew = () => {
    const v = normalizeVersion(running());
    const s = seen();
    return !!v && !!s && compareVersions(v, s) > 0;
  };
  /** The update's own section: under way, or ended, named once. A cancelled one only while the release is on offer. */
  const shownRollout = () => {
    const r = rollout();
    if (!r) return null;
    // A catch-up of the machines alone is of the release the hub runs: its cancel is said all the same.
    if (r.state === "cancelled" && plainVersion(r.target_version) === running() && r.include_hub !== false) return null;
    // Nor one of a hub the desktop app updates that had no machine in it: nothing came of it.
    if (managed() && !live(r) && !withMachines(r)) return null;
    return r;
  };
  // In the desktop app its own section says how the hub it runs is updated.
  const hubStays = () => (ownHub() ? null : hubStaysWords(rollout(), st()?.hub, running()));
  /** When the hub last heard of the rollout under way: none before the record says. */
  const heard = () => {
    const r = rollout();
    const at = r ? lastHeard(r, st()?.nodes ?? null, st()?.hub) : 0;
    return at > 0 ? Math.min(at, now()) : null;
  };
  /** How long the hub has been quiet about a rolling update, once that is long enough to say; null otherwise. */
  const quietFor = (): number | null => {
    const at = rollout()?.state === "rolling" ? heard() : null;
    return at !== null && now() - at >= HEARD_AFTER_MS ? now() - at : null;
  };

  // The offered release's notes, read once per text: whether What's new holds them.
  const notes = (): NoteBlock[] => offeredNotes(available()?.notes);
  const whatsNew = () => whatsNewRowValue(available(), notes().length > 0, running(), isNew());

  const sectionId = uid("upn");
  const nodeRows = () =>
    drawn().map((n) => ({
      key: n.node,
      cells: [n.name || t("settingsInline.projectPage.machine"), shownVersion(n), ...(anyReason() ? [failure(n.code)] : []), rowState(n, available(), rollout())],
      // On the phone the row's second line carries why it failed, as the table's Reason does (no mid-dot).
      line: [shownVersion(n), failure(n.code)].filter(Boolean).join(factComma()),
      value: rowState(n, available(), rollout()),
      fault: n.state === "failed" || n.state === "rolled_back",
    }));

  return (
    <LPage label={t("settings.updates.updates")}>
        <LSection find="Version" name={t("settingsInline.updates.version")} id="upd-h" class="upa">
          <LRows>
            <LRow
              find="Running" name={t("settingsInline.projectPage.running")}
              class="upr-run"
              line={
                // Always there, empty or not: a live region added with its words is not read out.
                <span role="status" data-check-state={checking() ? "checking" : checkWords() === t("settings.updates.couldntCheckUpdates") ? "failed" : "current"}>
                  {checkWords()}
                  <Show when={found()}>
                    <span class="sr">{found()}</span>
                  </Show>
                </span>
              }
              value={<span class="num pfv" title={running()}>{running()}</span>}
            />
            {/* The release on offer's notes are in What's new: its version here, under the one that runs. */}
            <LRow
              find="What's new" name={t("settings.updates.whatsNew")}
              value={whatsNew() && whatsNew() !== t("settings.updates.new") ? <span class="num" data-incoming>{whatsNew()}</span> : whatsNew()}
              detailKey="whats-new"
              onOpen={() => props.go("updates", ["whats-new"])}
            />
            <Show when={showTrack()}>
              <li data-row="track" ref={(el) => (trackRow = el)}>
                <div class="us-row us-pick">
                  <LWords name={t("settings.updates.releaseTrack")} nameId={trackId} lineId={`${trackId}-d`} line={live(rollout()) ? t("settings.updates.cantChangedDuringUpdate") : trackLine(track())} />
                  <span class="us-row-e" data-disabled={live(rollout()) ? "" : undefined}>
                    {/* On the phone the whole row is the control, as LChoice's is: the track in words and a chevron, the
                        native select over the row (#19458). The desktop's pill says it. */}
                    <span class="us-row-v us-pick-v" aria-hidden="true">
                      {TRACKS.find((t) => t.value === track())?.name ?? ""}
                    </span>
                    <Ic i="i-down" class="ic s us-pick-c" />
                    {/* One value from a list: the system's own select (ruling 41), each track with its second line. */}
                    <Select
                      aria-labelledby={trackId}
                      aria-describedby={`${trackId}-d`}
                      value={track()}
                      disabled={live(rollout())}
                      options={TRACKS}
                      // Never disabled while the hub takes a pick: focus stays on it. A second pick meanwhile is put back.
                      onChange={(v, el) => (busy() ? void (el.value = track()) : void setTrack(v === "redpill" ? "redpill" : "stable"))}
                    />
                  </span>
                </div>
              </li>
            </Show>
            <li data-row="auto-update">
              <div class="us-row us-pick">
                <LWords name={t("settings.updates.autoUpdate")} nameId={autoId} lineId={`${autoId}-d`} line={autoLine(autoUpdate(), managed())} />
                <span class="us-row-e">
                  {/* As the track's: on the phone the whole row is the control, the native select over it. */}
                  <span class="us-row-v us-pick-v" aria-hidden="true">
                    {AUTO_UPDATES.find((o) => o.value === autoUpdate())?.name ?? ""}
                  </span>
                  <Ic i="i-down" class="ic s us-pick-c" />
                  <Select
                    aria-labelledby={autoId}
                    aria-describedby={`${autoId}-d`}
                    value={autoUpdate()}
                    options={AUTO_UPDATES}
                    // Never disabled while the hub takes a pick: focus stays on it. A second pick meanwhile is put back.
                    onChange={(v, el) => (savingAuto() ? void (el.value = autoUpdate()) : void setAuto(autoUpdateOf(v)))}
                  />
                </span>
              </div>
            </li>
            <Show when={controls()}>
              <LRow find="Notifications" name={t("settings.updates.notifications")} value={me() === undefined ? "" : updatesSaid(prefsHere(me()))} detailKey="update-notifications" onOpen={() => (props.go("notifications", []), reveal(PILL_UPDATES, ".us-page"))} />
            </Show>
          </LRows>
          {/* Above the release it may find, and still there once it has: focus stays on it. aria-disabled, never
              disabled, while it looks, for the same reason. Not during an update. */}
          <Show when={!live(rollout())}>
            <LActs>
              <button type="button" class="u-btn" data-check aria-disabled={checking() || underWay(own()) ? "true" : undefined} onClick={() => void check()}>
                {t("settings.updates.checkUpdates")}
              </button>
            </LActs>
          </Show>
        </LSection>

        <Show when={own()}>
          {(d) => (
            <DesktopUpdate
              update={d()}
              ownHub={ownHub()}
              beside={!!fleetOffer()}
              interrupts={ownHub() ? runningThreads().length : 0}
              released={d().published_at ? released({ published_at: d().published_at! }) : ""}
              busy={ownBusy() || adding() || callingOff()}
              onTake={() => void takeOwn()}
              onCancel={() => void steerOwn(cancelDesktopUpdate, () => t("settings.updates.notCancelled"))}
              onRestart={askRestart}
              onCancelRestart={() => void callOff(standingOf(desktopUpdate(), true, null))}
              onAddToApplications={() => (props.go("general", []), reveal(APPLICATIONS, ".us-page"))}
            />
          )}
        </Show>

        {/* The hub updates from the desktop app, and this is a browser, a phone or another computer: how it stands there, and
            the owner's restart into it. */}
        <Show when={theirs()}>
          {(s) => <RemoteDesktopUpdate standing={s()} may={mayRestart(s(), me() as Row | null | undefined)} owner={maySteer(s(), me() as Row | null | undefined)} interrupts={runningThreads().length} busy={theirsBusy() || callingOff()} onUpdate={askUpdateTheirs} onRestart={askTheirs} onCancelRestart={() => void callOff(s())} />}
        </Show>

        {/* From a hub that says nothing of it, or one only available: where, never a button that cannot. */}
        <Show when={elsewhere()}>
          {(a) => (
            <LSection name={offerName(a())} class="upa upv" data={{ "data-from-desktop": "" }}>
              <LRows>
                <Show when={released(a())}>
                  <LRow find="Released" name={t("settings.updates.released")} value={released(a())} />
                </Show>
                <LRow find="Update in" name={t("settings.updates.update2")} value={<span data-scope="desktop">{t("settings.updates.desktopApp")}</span>} />
              </LRows>
            </LSection>
          )}
        </Show>

        <Show when={fleetOffer() && !rollingIt() ? fleetOffer() : null}>
          {(a) => (
            <LSection
              name={offerName(a())}
              class="upa upv"
              action={{
                label: managed() ? t("settings.updates.updateMachines2") : t("settings.updates.update3"),
                // At most one main action on a page: the desktop app's own comes first.
                primary: (!own() || underWay(own())) && (!theirs() || underWay(theirs()!.state)),
                onPress: () => (managed() ? updateMachines(a()) : update(a())),
                disabled: busy() || live(rollout()),
              }}
            >
              <LRows>
                <Show when={released(a())}>
                  <LRow find="Released" name={t("settings.updates.released")} value={released(a())} />
                </Show>
                <LRow
                  find="Applies to" name={t("settings.updates.applies")}
                  value={<span data-scope={a().updates_hub === false ? "machines" : a().updates_nodes === false ? "hub" : "nodes"}>{appliesTo(a().updates_nodes, reached(), a().updates_hub)}</span>}
                />
                <Show when={a().interrupts_threads !== false && runningThreads().length}>
                  <LRow find="Interrupts" name={t("settings.updates.interrupts")} value={<span data-interrupts>{t(runningThreads().length === 1 ? "settings.updates.runningThreads2.one" : "settings.updates.runningThreads2.many", { n: runningThreads().length })}</span>} />
                </Show>
                <Show when={download() && downloadWords(download()!)}>
                  {(d) => <LRow find="Download" name={t("settings.updates.download")} line={d().line} value={<span class="num" data-download={download()?.state}>{d().value}</span>} fault={d().fault} />}
                </Show>
                <Show when={controls() && startsLater(autoUpdate(), schedule(), a(), rollout())}>
                  <LRow find="Installs" name={t("settings.updates.installs")} value={<span class="num" data-schedule>{scheduleWords(schedule())}</span>} />
                </Show>
              </LRows>
            </LSection>
          )}
        </Show>

        <Show when={shownRollout()}>
          {(r) => (
            <LSection name={rolloutTitle(r())} class="upa upu" note={<span data-row="rollout" data-state={r().state} />}>
              <Show when={live(r())}>
                <RolloutProgress rollout={r()} nodes={st()?.nodes ?? null} hub={st()?.hub ?? null} />
              </Show>
              <LRows>
                <Show when={r().state === "halted" && failure(r().halted_code)}>
                  <LRow find="Reason" name={t("settingsInline.updates.reason")} value={<span role="alert">{failure(r().halted_code)}</span>} fault />
                </Show>
                <Show
                  when={withMachines(r())}
                  fallback={
                    // No node count to give. Before the update's first word of progress (a wave before the hub's) it is
                    // starting, and nothing says yet whether nodes change: "Hub only" (7.12, Updates: no node changes)
                    // is said once the hub's own wave is reached with no machine in it, never before. The bar is the
                    // progress block's, above.
                    <Show when={!starting(r())}>
                      <LRow find="Applies to" name={t("settings.updates.applies")} value={t("settings.updates.hubOnly")} />
                    </Show>
                  }
                >
                  {/* The count alone at the row's end: the bar is the progress block's, so it never squeezes it ("0 o…"). */}
                  <LRow find="Machines updated" name={t("settings.updates.machinesUpdated2")} class="upu-n" line={nodesUpdated(r()).line && <bdi>{nodesUpdated(r()).line}</bdi>} value={<bdi class="num">{nodesUpdated(r()).value}</bdi>} />
                </Show>
                <Show when={live(r()) && r().started_at}>
                  {/* Counts while it rolls; paused or stopped, it stands at when the update last moved. Under it, only
                      once the hub has been quiet a while, when it last heard of the update. */}
                  <LRow
                    find="Elapsed" name={t("settings.updates.elapsed")}
                    line={
                      quietFor() !== null ? (
                        <span class="num" data-heard data-quiet={quietFor()! > QUIET_MS ? "" : undefined}>{t("settings.updates.lastHeard", { since: since(heard()!, now()) })}</span>
                      ) : undefined
                    }
                    value={<span class="num" data-elapsed>{elapsed((r().state === "rolling" ? now() : Math.max(r().updated_at, r().started_at)) - r().started_at)}</span>}
                  />
                </Show>
                <Show when={hubStays()}>{(h) => <LRow find="Hub" name={t("settings.updates.hub")} line={h().line} value={h().value} />}</Show>
              </LRows>
              {/* One button that pauses or resumes, so focus stays on it as the update turns; then Cancel. */}
              <Show when={live(r())}>
                <LActs>
                  <span class="upb">
                    <button type="button" class="u-btn" data-steer aria-disabled={busy() ? "true" : undefined} onClick={() => void (busy() || steer(r()))}>
                      <Ic i={r().state === "rolling" ? "i-pause" : "i-play"} class="ic s" />
                      {r().state === "rolling" ? t("settingsInline.projectPage.pause2") : t("settings.updates.resume")}
                    </button>
                    <button type="button" class="u-btn" disabled={busy()} onClick={() => (setWhy(""), setAsking("cancel"))}>
                      <Ic i="i-x" class="ic s" />
                      {t("settingsInline.form.cancel")}
                    </button>
                  </span>
                </LActs>
              </Show>
            </LSection>
          )}
        </Show>
        {/* Said once: in the confirm that asked, while it is up (`why` below), and here once there is none. */}
        <Why why={["start", "machines", "cancel"].includes(asking()) ? "" : why()} />

        <Show when={showNodes(rollout(), available()) && st()?.nodes.length}>
          <LSection find="Machines" name={t("settingsInline.updates.machines3")} id={sectionId} note={picked().length < nodes().length || picked().length > NODE_ROWS_MOST ? <span class="num">{t("settings.updates.of", { n: drawn().length, n2: nodes().length })}</span> : undefined}>
            <Show when={filters().length > 2}>
              <div class="upf">
                <span class="q" id={filterId}>
                  {t("settings.updates.show")}
                </span>
                <SelectIn id={filterId} value={filter()} options={filters()} onChange={(v) => setFilter(v as MachineFilter)} />
              </div>
            </Show>
            <div class="upn">
              <LTable label={t("settingsInline.updates.machines3")} cols={[{ name: t("settingsInline.projectPage.machine") }, { name: t("settingsInline.updates.version") }, ...(anyReason() ? [{ name: t("settingsInline.updates.reason") }] : []), { name: t("settings.updates.state") }]} rows={nodeRows()} />
            </div>
          </LSection>
        </Show>
        <Why why={readWhy()} />

        {/* The iOS / Android app's own screens, on this device alone: nothing of it anywhere else. */}
        <MobileOtaSection beside={!!fleetOffer() && !rollingIt()} />

        {/* Last, and folded until something in it is set or asked for: what stands behind Auto-update. Its rows are drawn only while it is open. */}
        <Show when={controls()}>
          <section class="us-sec upa upx" aria-labelledby={advancedId} data-sec-name="Advanced" data-open={advanced() ? "" : undefined}>
            <div class="us-sec-h upx-h">
              <h2>
                <button type="button" class="upx-b" id={advancedId} aria-expanded={advanced() ? "true" : "false"} aria-controls={`${advancedId}-c`} onClick={() => setAdvanced(!advanced())}>
                  <span class="upx-n">{t("settings.settings.advanced")}</span>
                  <Ic i="i-chev" class="ic s upx-c" />
                </button>
              </h2>
            </div>
            <div id={`${advancedId}-c`} hidden={!advanced()}>
              <Show when={advanced()}>
                <LRows>
                  <LChoice
                    find={SCHEDULE} name={said(SCHEDULE)}
                    line={scheduleLine(schedule(), autoOff(), defaults()?.timezone?.in_use)}
                    value={schedule().timing}
                    options={SCHEDULES}
                    disabled={autoOff()}
                    onChange={(v) => setTiming(v as AutoUpdateTiming)}
                  />
                  <Show when={schedule().timing === "custom" && !autoOff()}>
                    <LChoice find="From" name={t("settings.updates.from")} value={String(schedule().start_minute)} options={minuteOptions(schedule().start_minute!)} onChange={(v) => setSpan("start_minute", Number(v))} />
                    <LChoice find="Until" name={t("settings.updates.until")} value={String(schedule().end_minute)} options={minuteOptions(schedule().end_minute!)} onChange={(v) => setSpan("end_minute", Number(v))} />
                  </Show>
                  <LSwitch find={DOWNLOADS} name={said(DOWNLOADS)} line={managed() ? t("settings.updates.backgroundInstallQuit") : t("settings.updates.backgroundWithoutInstalling")} checked={f().autoDownload} onChange={setDownload} />
                </LRows>
              </Show>
            </div>
          </section>
        </Show>

      <Confirm
        open={asking() === "start"}
        title={startTitle(available())}
        lead={startLead(available()?.updates_nodes, reached(), available()?.updates_hub)}
        ok={t("settings.updates.update3")}
        stops={stopsNow()}
        busy={busy()}
        why={why()}
        onOk={() => void start()}
        onCancel={() => (setAsking(""), setWhy(""))}
      />
      <Confirm
        open={asking() === "machines"}
        title={startTitle(fleetOffer())}
        lead={startLead(true, reached(), false)}
        ok={t("settings.updates.update3")}
        stops={stopsNow()}
        busy={busy()}
        why={why()}
        onOk={() => void startMachines()}
        onCancel={() => (setAsking(""), setWhy(""))}
      />
      <Confirm
        open={asking() === "restart"}
        title={t("settings.updates.restartUpdate")}
        lead={t("settings.updates.pillReopens", { plainVersion: plainVersion(own()?.version) })}
        ok={t("settings.updates.restart")}
        stops={stopsNow()}
        busy={ownBusy() || adding()}
        onOk={() => void restartOwn()}
        onCancel={() => setAsking("")}
      />
      <Confirm
        open={asking() === "restart-hub"}
        title={t("settings.updates.restartUpdate")}
        lead={t("settings.updates.desktopReopens", { plainVersion: plainVersion(theirs()?.state.version) })}
        ok={t("settings.updates.restart")}
        stops={stopsNow()}
        busy={theirsBusy()}
        onOk={() => void restartTheirs()}
        onCancel={() => setAsking("")}
      />
      <Confirm
        open={asking() === "update-hub"}
        title={t("settings.updates.updateToAsk", { plainVersion: plainVersion(theirs()?.state.version) })}
        lead={t("settings.updates.restartsThere")}
        ok={t("settings.updates.update3")}
        stops={stopsNow()}
        busy={theirsBusy()}
        onOk={() => void updateTheirs()}
        onCancel={() => setAsking("")}
      />
      <Confirm
        open={asking() === "cancel"}
        title={t("settings.updates.cancelUpdate", { plainVersion: plainVersion(rollout()?.target_version) })}
        lead={t("settings.updates.machinesUpdatedStayUpdatedRest")}
        ok={t("settings.updates.cancelUpdate2")}
        back={keepWord(rollout()?.state)}
        busy={busy()}
        why={why()}
        onOk={() => void cancel()}
        onCancel={() => (setAsking(""), setWhy(""))}
      />
      {/* Last, so it parts no sections: the page's column, which the poll watches and focus is kept within. */}
      <span hidden data-page="updates" ref={(el) => (marker = el)} />
    </LPage>
  );
}

/** How long after a button is pressed the one that then stands in its place (Update's Cancel, Cancel's Restart) takes no press. */
const CANCEL_AFTER_MS = 600;
/** How long a restart that goes ahead is given to take the hub with it, before its button can be pressed again. */
const RESTART_GOES_MS = 10_000;

/** How far an update that moves has come: its word, the bytes of a download, and the bar (one that sweeps while no share is known). */
function UpdateBar(props: { update: UpdaterState; label: string }): JSX.Element {
  const bar = () => updaterBar(props.update);
  return (
    <div class="upg" data-progress data-state="rolling">
      <div class="upg-h">
        <span class="upg-n">{props.label}</span>
        <Show when={props.update.phase === "downloading"}>
          <span class="upg-p num">
            <span data-bytes>{bytesWords(props.update)}</span>
            <Show when={bar().pct !== null}>
              <span data-pct>{`${bar().pct}%`}</span>
            </Show>
          </span>
        </Show>
      </div>
      <span
        class={bar().pct === null ? "pfm ind" : "pfm"}
        role="progressbar"
        aria-label={`${bar().label} ${plainVersion(props.update.version)}`}
        aria-valuemin={bar().pct === null ? undefined : "0"}
        aria-valuemax={bar().pct === null ? undefined : "100"}
        aria-valuenow={bar().pct === null ? undefined : String(bar().pct)}
      >
        <span style={bar().pct === null ? undefined : { width: `${bar().pct}%` }} />
      </span>
    </div>
  );
}

/** That it waits for its restart; and, while that comes by itself, in how long. */
function PendingRestart(props: { at: DesktopStanding["at"] }): JSX.Element {
  const s = () => restartSeconds(props.at);
  return <span class="num" data-pending>{s() === null ? t("shell.update.pendingRestart") : restartingWords(s()!)}</span>;
}

/**
 * The Cancel that stands in the button's place while the restart of the app at `at` comes by itself. Called off, the
 * button is Restart to update again, under the same pointer: the second click of a double click never restarts
 * (`unless`).
 */
function countdownCancel(at: DesktopStanding["at"], callOff: () => void) {
  let pressed = -Infinity;
  return {
    runs: () => restartSeconds(at) !== null,
    cancel: () => ((pressed = performance.now()), callOff()),
    unless: (restart: () => void) => () => void (performance.now() - pressed > CANCEL_AFTER_MS && restart()),
  };
}

/** The threads it would stop, while any run. */
function Interrupts(props: { n: number }): JSX.Element {
  return (
    <Show when={props.n}>
      <LRow find="Interrupts" name={t("settings.updates.interrupts")} value={<span data-interrupts>{t(props.n === 1 ? "settings.updates.runningThreads2.one" : "settings.updates.runningThreads2.many", { n: props.n })}</span>} />
    </Show>
  );
}

/**
 * The update of the desktop app that runs this hub, on any other screen of the hub: how it stands, and the owner's
 * Update, which that computer takes from there to its restart by itself, or his restart into one that is ready.
 */
function RemoteDesktopUpdate(props: { standing: DesktopStanding; may: boolean; owner: boolean; interrupts: number; busy: boolean; onUpdate: () => void; onRestart: () => void; onCancelRestart: () => void }): JSX.Element {
  const countdown = countdownCancel("hub", () => props.onCancelRestart());
  const d = () => props.standing.state;
  const offered = () => d().phase === "available";
  const ready = () => d().phase === "ready";
  const waits = () => restartWaits(props.standing);
  const notes = createMemo((): NoteBlock[] => (ready() ? offeredNotes(d().notes ?? undefined) : []));
  const byHand = () => d().install_mode !== "self_update";
  // Kept in its place while this version settles or the app is moved, not to be pressed: it can be in a moment.
  const action = () => {
    if (!props.owner) return undefined;
    if (offered()) return { label: t("settings.updates.update3"), primary: true, onPress: props.onUpdate, disabled: props.busy };
    if (!ready() || byHand()) return undefined;
    if (countdown.runs()) return { label: t("settingsInline.form.cancel"), onPress: countdown.cancel, disabled: props.busy };
    return { label: t("settings.updates.restartUpdate2"), primary: true, onPress: countdown.unless(props.onRestart), disabled: !props.may || props.busy };
  };
  return (
    <LSection find={updaterTitle(d())} name={updaterTitle(d())} class={underWay(d()) ? "upa upu upd" : "upa upd"} data={{ "data-desktop-remote": d().phase }} action={action()}>
      <Show when={underWay(d())}>
        <UpdateBar update={d()} label={updaterBar(d()).label} />
      </Show>
      <Show when={offered()}>
        <LRows>
          <LRow find="Installs on" name={t("settings.updates.installsOn")} value={<span data-scope="desktop">{t("settings.updates.desktopApp")}</span>} />
          <Show when={d().bytes_total}>
            <LRow find="Size" name={t("settings.updates.size")} value={<span class="num">{size(d().bytes_total!)}</span>} />
          </Show>
          <LRow find="Restart" name={t("settings.updates.restartHeld")} value={t("settings.updates.afterDownload")} />
          <Interrupts n={props.interrupts} />
        </LRows>
      </Show>
      <Show when={ready()}>
        <LRows>
          <LRow find="Status" name={t("settingsInline.updates.status")} value={<PendingRestart at="hub" />} />
          <Show when={waits()}>
            <LRow find="Restart" name={t("settings.updates.restartHeld")} value={<span data-waits>{waits()}</span>} />
          </Show>
          <Show when={!byHand()}>
            <LRow find="On desktop quit" name={t("settings.updates.desktopQuit")} value={t("settings.updates.installsAutomatically")} />
          </Show>
          <Interrupts n={props.interrupts} />
        </LRows>
        <Show when={notes().length}>
          <details class="pfn-g upd-n" data-notes>
            <summary>
              <span class="pfn-gt">{t("settings.updates.releaseNotes")}</span>
              <Ic i="i-chev" class="ic s pfn-cv" />
            </summary>
            <div class="pfn-gb">
              <Notes blocks={notes()} />
            </div>
          </details>
        </Show>
      </Show>
      <Show when={d().phase === "error"}>
        <LRows>
          <LRow find="Reason" name={t("settingsInline.updates.reason")} value={<span role="alert">{faultWords(d().error_code)}</span>} fault />
          <LLink find="Download manually" name={t("settings.updates.downloadManually")} href={DOWNLOAD_PAGE.href} value={DOWNLOAD_PAGE.value} />
        </LRows>
      </Show>
    </LSection>
  );
}

/**
 * The desktop app's own update, one section from the offer to the restart. In the app whose hub this is it is named for
 * the version ("1.0.2 available", "Update to 1.0.2" while it moves, "1.0.2 ready"); on another device's hub it stands
 * beside that hub's own update, so it is named "Desktop app" and says what runs and what is newer in rows. Its one button
 * stays where it is from Update to Cancel to Restart.
 */
function DesktopUpdate(props: { update: UpdaterState; ownHub: boolean; beside: boolean; interrupts: number; released: string; busy: boolean; onTake: () => void; onCancel: () => void; onRestart: () => void; onCancelRestart: () => void; onAddToApplications: () => void }): JSX.Element {
  const countdown = countdownCancel("here", () => props.onCancelRestart());
  const d = () => props.update;
  const moving = () => underWay(d());
  /** The app cannot replace itself where it is installed: where a build is had, and what is done with it. */
  const byHand = () => d().install_mode !== "self_update";
  const install = () => installWords(d().install_mode, platformOf());
  // An AppImage that cannot be replaced where it is can be once it is added: that is the way, not a move by hand.
  const addable = () => d().install_mode === "read_only" && appImage()?.state === "not_added";
  const none = () => d().error_code === "no_desktop_build";
  /** When Update or Retry was last pressed. */
  let taken = -Infinity;
  const take = () => ((taken = performance.now()), props.onTake());
  // The button turns to Cancel under the pointer: the second click of a double click never stops what the first began.
  const stop = () => void (performance.now() - taken > CANCEL_AFTER_MS && props.onCancel());
  const action = () => {
    if (none() || byHand() || d().phase === "restarting") return undefined;
    if (moving()) return { label: t("settingsInline.form.cancel"), onPress: stop, disabled: false };
    if (d().phase === "ready" && countdown.runs()) return { label: t("settingsInline.form.cancel"), onPress: () => void (performance.now() - taken > CANCEL_AFTER_MS && countdown.cancel()), disabled: props.busy };
    if (d().phase === "ready") return { label: t("settings.updates.restartUpdate2"), primary: true, onPress: countdown.unless(props.onRestart), disabled: props.busy };
    if (d().phase === "error") return { label: t("settings.updates.retry"), primary: true, onPress: take, disabled: props.busy };
    // Beside another hub's own Update, it says whose it is.
    return { label: t("settings.updates.update3"), name: props.ownHub ? undefined : t("settings.updates.updateDesktopApp"), primary: true, onPress: take, disabled: props.busy };
  };
  const bar = () => updaterBar(d());
  const version = () => plainVersion(d().version);
  /** With no version in the section's name, the bar's word carries it. */
  const label = () => (props.ownHub ? bar().label : `${bar().label} ${version()}`);
  return (
    <LSection find={props.ownHub ? (byHand() ? `${version()} available` : updaterTitle(d())) : "Desktop app"} name={props.ownHub ? (byHand() ? t("settings.updates.available3", { version: version() }) : updaterTitle(d())) : t("settings.updates.desktopApp")} class={moving() ? "upa upu upd" : "upa upd"} data={{ "data-desktop": d().phase }} action={action()}>
      <Show when={moving()}>
        <UpdateBar update={d()} label={label()} />
      </Show>
      <Show when={!moving()}>
        <LRows>
          <Show when={!props.ownHub}>
            <LRow find="Running" name={t("settingsInline.projectPage.running")} value={<span class="num">{plainVersion(d().current_version)}</span>} />
            <LRow find={d().phase === "ready" ? "Ready to install" : "Available"} name={d().phase === "ready" ? t("settings.updates.readyInstall") : t("settings.updates.available2")} value={<span class="num">{version()}</span>} />
          </Show>
          <Switch>
            <Match when={d().phase === "ready"}>
              <LRow find="Status" name={t("settingsInline.updates.status")} value={<PendingRestart at="here" />} />
              <LRow find="On quit" name={t("settings.updates.quit")} value={t("settings.updates.installsAutomatically")} />
              <Interrupts n={props.interrupts} />
            </Match>
            <Match when={d().phase === "error" && !byHand()}>
              <LRow find="Reason" name={t("settingsInline.updates.reason")} value={<span role="alert">{faultWords(d().error_code)}</span>} fault />
              <LLink find="Download manually" name={t("settings.updates.downloadManually")} href={DOWNLOAD_PAGE.href} value={DOWNLOAD_PAGE.value} />
            </Match>
            <Match when={true}>
              <Show when={props.ownHub && props.released}>
                <LRow find="Released" name={t("settings.updates.released")} value={props.released} />
              </Show>
              <Show when={props.ownHub && props.beside}>
                <LRow find="Applies to" name={t("settings.updates.applies")} value={<span data-scope="desktop">{t("settings.updates.desktopApp")}</span>} />
              </Show>
              <Show when={!none() && !byHand() && d().bytes_total}>
                <LRow find="Size" name={t("settings.updates.size")} value={<span class="num">{size(d().bytes_total!)}</span>} />
              </Show>
              <Show when={none()}>
                <LRow find="Status" name={t("settingsInline.updates.status")} value={faultWords("no_desktop_build")} />
              </Show>
              <Show when={!none() && byHand()}>
                <LLink find="Download" name={t("settings.updates.download")} href={DOWNLOAD_PAGE.href} value={DOWNLOAD_PAGE.value} />
                <Show when={addable()} fallback={<Show when={install()}>{(words) => <LRow find="Install" name={t("settings.updates.install")} value={words()} />}</Show>}>
                  <LRow find="Install" name={t("settings.updates.install")} value={t("settings.desktopIntegrationSection.addApplications")} onOpen={props.onAddToApplications} />
                </Show>
              </Show>
            </Match>
          </Switch>
        </LRows>
      </Show>
    </LSection>
  );
}

/** A step's mark: never a dot. Done a check, stopped a pause, failed a warning, else its place in the order. */
function StepMark(props: { step: Step; n: number }): JSX.Element {
  return (
    <span class="upst-m" aria-hidden="true">
      <Switch fallback={<span class="num">{props.n}</span>}>
        <Match when={props.step.state === "done"}>
          <Ic i="i-check" class="ic s" />
        </Match>
        <Match when={props.step.state === "stopped"}>
          <Ic i="i-pause" class="ic s" />
        </Match>
        <Match when={props.step.state === "fault"}>
          <Ic i="i-warn" class="ic s" />
        </Match>
      </Switch>
    </span>
  );
}

/**
 * The update under way, above its rows: one bar for the whole of it (weighted by each machine's and the hub's stage,
 * indeterminate until something is placed) with its percent, and its steps (Machines, Hub, Done), each with who is at
 * it. Before the update's first word only the bar, sweeping: nothing says yet which steps it has.
 */
function RolloutProgress(props: { rollout: FleetRollout; nodes: NodeUpdate[] | null; hub: HubUpdate | null }): JSX.Element {
  const bar = () => progressBar(props.rollout, props.nodes, props.hub);
  const steps = () => (starting(props.rollout) ? [] : rolloutSteps(props.rollout, props.hub));
  const heardAs = () => {
    const b = bar();
    if (b.pct === null) return undefined;
    const c = props.rollout.counts;
    return c.nodes > 0 ? t(c.nodes === 1 ? "settings.updates.machinesUpdated3.one" : "settings.updates.machinesUpdated3.many", { pct: b.pct, done: c.done, n: c.nodes }) : `${b.pct}%`;
  };
  return (
    <div class="upg" data-progress data-state={props.rollout.state}>
      <div class="upg-h">
        <span class="upg-n">{bar().label}</span>
        <Show when={bar().pct !== null}>
          <span class="upg-p num" data-pct>{`${bar().pct}%`}</span>
        </Show>
      </div>
      <span
        class={bar().pct === null ? "pfm ind" : "pfm"}
        role="progressbar"
        aria-label={bar().label}
        aria-valuemin={bar().pct === null ? undefined : "0"}
        aria-valuemax={bar().pct === null ? undefined : "100"}
        aria-valuenow={bar().pct === null ? undefined : String(bar().pct)}
        aria-valuetext={heardAs()}
      >
        <span style={bar().pct === null ? undefined : { width: `${bar().pct}%` }} />
      </span>
      <Show when={steps().length}>
        <ol class="upst" aria-label={t("settingsInline.updates.steps")}>
          <For each={steps()}>
            {(step, i) => (
              <li data-step={step.key} data-state={step.state} aria-current={step.state === "active" || step.state === "stopped" || (step.state === "fault" && props.rollout.state === "halted") ? "step" : undefined}>
                <StepMark step={step} n={i() + 1} />
                <span class="upst-w">
                  <span class="upst-n">{step.name}</span>
                  <Show when={step.detail}>
                    <span class="upst-d num">{step.detail}</span>
                  </Show>
                  {/* Only where its words do not say it already ("Paused", "Updated"): never the same word twice. */}
                  <Show when={stepHeard(step)}>
                    <span class="sr">{`, ${stepHeard(step)}`}</span>
                  </Show>
                </span>
              </li>
            )}
          </For>
        </ol>
      </Show>
    </div>
  );
}

/** The offered release's notes in parts, read once per text. */
let notesFor: { text: string; blocks: NoteBlock[] } = { text: "", blocks: [] };
function offeredNotes(text: string | undefined): NoteBlock[] {
  const t = text ?? "";
  if (notesFor.text !== t) notesFor = { text: t, blocks: releaseNotes(t) };
  return notesFor.blocks;
}

// ------------------------------------------------------------------ the release on offer, for What's new

/**
 * The release on offer, as What's new reads it: the workspace row's first (at once, and as the row moves, through a hub
 * swapping too); with none there, a catch-up of the machines alone that only `fleet.status` holds (found against the
 * machines connected now), read once per workspace and per move of the update, again once the line is back after a
 * read it failed. The row keeps an ended update for good, so that read is made after an update ended too. A catch-up
 * the row itself holds is read against `fleet.status` as well, as Updates reads it: the row keeps one until the hub
 * next looks, and one the machines have caught up on since is offered no more. `on` false (an earlier release's own
 * page): nothing is read, and nothing is offered.
 */
function useOffer(on: () => boolean): { offer: () => UpdateAvailable | null; rollout: () => FleetRollout | null } {
  const m = useModel();
  const f = createMemo(() => updateFields(m.workspace()));
  const rowAvailable = () => f().available;
  const rollout = () => f().rollout;
  // What `fleet.status` last offered, and the row's offer it was read against (`offerKey`): it says nothing of another
  // the row holds since. Undefined while that read is out, or before it.
  const [st, setSt] = createSignal<{ key: string; offer: UpdateAvailable | null } | undefined>(undefined, { ownedWrite: true });
  const asks = () => on() && !hubUpdating() && (!rowAvailable() || rowAvailable()!.updates_hub === false);
  let reads = 0;
  let readFor = "";
  let readRoll = "";
  createEffect(
    () => (asks() ? `${rollout()?.target_version ?? ""}:${rollout()?.state ?? ""}:${lineReady()}:${str(m.workspace()?.id)}:${offerKey(rowAvailable())}` : ""),
    (key) => {
      if (!key) return;
      const held = offerKey(rowAvailable());
      const ws = str(m.workspace()?.id);
      const roll = `${rollout()?.target_version ?? ""}:${rollout()?.state ?? ""}`;
      // Another workspace, or the update moved (ended, say): what the last read found is not this one's to show.
      if (ws !== readFor || roll !== readRoll) setSt(undefined);
      readFor = ws;
      readRoll = roll;
      const mine = ++reads;
      readStatus().then(
        (s) => void (mine === reads && setSt({ key: held, offer: s.available ?? null })),
        // The hub swapping or the line down: what was said stands, and the row's own offer; the line's return reads again.
        () => {},
      );
      // Left, or asked again: a later answer to this read is not this page's.
      return () => void reads++;
    },
  );
  const offer = (): UpdateAvailable | null => {
    if (!on()) return null;
    const a = rowAvailable();
    const s = st();
    const said = s && s.key === offerKey(a) ? s : undefined;
    // The row's catch-up: dropped once `fleet.status` has none, and not said while one that just ended is unread. Never
    // while its own update is under way: a machine restarting to take it is away, and the hub then counts none behind.
    if (a?.updates_hub === false) {
      const r = sameRelease(rollout()?.target_version, a.version) ? rollout() : null;
      if (said ? !said.offer && !live(r) : r?.state === "done") return null;
    }
    if (a) return a;
    return said?.offer?.updates_hub === false ? said.offer : null;
  };
  return { offer, rollout };
}

// ------------------------------------------------------------------ the page "What's new"

/** The app's own copy of a track's notes, built beside it (`whats-new-<channel>.json`), or null. */
async function bundledFeed(channel: ReleaseChannel): Promise<WhatsNewFeedResponse | null> {
  try {
    const res = await fetch(new URL(`whats-new-${channel}.json`, document.baseURI), { cache: "no-store" });
    if (!res.ok || /^text\/html\b/i.test(res.headers.get("content-type") ?? "")) return null;
    const f = readFeed(await res.json());
    return f ? { ...f, channel } : null;
  } catch {
    return null;
  }
}

/**
 * The view a What's new page shows: the newest release of the track up to `upTo` (what runs, or an earlier release's
 * own version), with up to ten before it. Null: nothing for this track; an earlier release that is not in the feed is
 * also null.
 */
export function whatsNewView(feed: WhatsNewFeedResponse, upTo: string | null, exact: boolean): WhatsNewView | null {
  const out = composeWhatsNew(feed, { mode: "manual", currentVersion: upTo });
  if (out.kind !== "show") return null;
  if (exact && upTo && compareVersions(out.view.version, upTo) !== 0) return null;
  return out.view;
}

/** Highlights first: up to four, then the rest folded as "More highlights" among the changes. */
function Items(props: { items: readonly WhatsNewItem[] }): JSX.Element {
  return (
    <ul class="wn-is upw-is">
      <For each={props.items}>
        {(item) => (
          <li>
            <b><bdi>{item.title}</bdi></b>
            <Show when={item.description}>
              <span><bdi>{item.description}</bdi></span>
            </Show>
          </li>
        )}
      </For>
    </ul>
  );
}

/** The changes, each a row that opens in place ending in its count; past one row, "Expand all" and "Collapse all". */
function Changes(props: { sections: readonly ComposedSection[] }): JSX.Element {
  const [opened, setOpened] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  const all = () => props.sections.length > 0 && props.sections.every((s) => opened().has(s.id));
  const flip = (id: string, open: boolean) =>
    setOpened((was) => {
      if (was.has(id) === open) return was;
      const next = new Set(was);
      if (open) next.add(id);
      else next.delete(id);
      return next;
    });
  return (
    <LSection
      find="Changes" name={t("settings.updates.changes")}
      class="upw upw-changes"
      action={props.sections.length > 1 ? { label: all() ? t("settings.updates.collapseAll") : t("settings.updates.expandAll"), onPress: () => setOpened(all() ? new Set() : new Set(props.sections.map((s) => s.id))) } : undefined}
    >
      <div class="upw-cs">
        <For each={props.sections}>
          {(s) => (
            <details class="pfn-g upw-c" data-section={s.id} open={opened().has(s.id)} onToggle={(e) => flip(s.id, (e.currentTarget as HTMLDetailsElement).open)}>
              <summary>
                <span class="pfn-gt"><bdi>{s.title}</bdi></span>
                <span class="pfn-n num">
                  <span aria-hidden="true">{s.count}</span>
                  <span class="sr">{t(s.count === 1 ? "settings.updates.items.one" : "settings.updates.items.many", { n: s.count })}</span>
                </span>
                <Ic i="i-chev" class="ic s pfn-cv" />
              </summary>
              <div class="pfn-gb">
                <Items items={s.items} />
              </div>
            </details>
          )}
        </For>
      </div>
    </LSection>
  );
}

/**
 * What's new: the newest release of the hub's track up to the version it runs, or, with `version`, an earlier one
 * (the same, less "Earlier updates", which only the one that runs keeps: the sheet What's new leads there when a
 * release on offer would lead this page, and may span several releases). Opening it marks the release read, as the sheet What's new does. While a release
 * with notes is on offer, or its update is under way, it leads with that release instead: how its update stands
 * ("Status"), its notes, and under them the release that runs among "Earlier updates"; drawn at once from the release
 * on offer, never waiting on the feed, and never marked read before it is installed. Once the update ends, the
 * release then running is shown as ever; until the feed names it the notes being read stay, "Running", never the
 * release before it for a moment between.
 */
function WhatsNewPage(props: { go: AreaProps["go"]; version: string | null }): JSX.Element {
  const m = useModel();
  const me = useRow("member", () => status()?.member ?? null);
  const channel = (): ReleaseChannel => (str(m.workspace()?.release_channel) === "redpill" ? "redpill" : "stable");
  // What the hub runs, as Updates reads it (the stand-in fleet's too).
  const runs = () => normalizeVersion(updateFields(m.workspace()).hubVersion);
  // The release on offer, or being updated to: only on the page of what runs, never an earlier release's.
  const { offer, rollout } = useOffer(() => !props.version);
  // The feed last read, and what it was read for (`feedKey`, its track, what the row said runs). `hub`: the version the
  // hub itself said it runs, in its own feed alone: the app's copy of the notes may be ahead of its hub.
  const [read, setRead] = createSignal<{ key: string; channel: ReleaseChannel; runs: string | null; hub: string | null; feed: WhatsNewFeedResponse | null } | null>(null, { ownedWrite: true });
  let reads = 0;
  // Read again for another track, once the hub runs another release, and as an update moves: one that ended is said
  // "done" before the row says what runs, and the feed names it by then.
  const feedKey = () => `${channel()}:${runs() ?? ""}:${rollout()?.target_version ?? ""}:${rollout()?.state ?? ""}`;
  createEffect(feedKey, (key) => {
    const ch = channel();
    const ran = runs();
    const mine = ++reads;
    void (async () => {
      const own = await hubFeed();
      const f = own ?? (await bundledFeed(ch));
      if (mine === reads) setRead({ key, channel: ch, runs: ran, hub: normalizeVersion(own?.current_version), feed: f });
    })();
  });
  // Undefined while its read is out. One read for the release that ran before is no answer for the one that runs now
  // (it would name the old one), unless it named that one already; an earlier release's own page is the same in any.
  const feed = (): WhatsNewFeedResponse | null | undefined => {
    const r = read();
    return r && (props.version || (r.channel === channel() && (r.runs === runs() || sameRelease(r.hub, runs())))) ? r.feed : undefined;
  };
  // What is installed: the newer of what the row says runs and what the hub's feed said since. Either may lag behind:
  // the row until the hub next looks for a release, the feed until it is read again.
  const installed = () => {
    const r = read();
    return newerVersion(runs(), r && r.runs === runs() ? r.hub : null);
  };
  const upTo = () => (props.version ? normalizeVersion(props.version) : (feed() ? normalizeVersion(feed()!.current_version) : null) || runs());
  const view = createMemo(() => {
    const f = feed();
    return f ? whatsNewView(f, upTo(), !!props.version) : null;
  });
  // Measured against what is installed: a catch-up of the machines to the release the hub runs already is no incoming
  // release, but that release's own Status.
  const incoming = () => (props.version ? null : incomingRelease(offer(), offeredNotes(offer()?.notes).length > 0, installed() || view()?.version || null));
  // Its update just ended and the feed has not answered since: whether it is installed is not known yet.
  const unread = () => endedUnread(rollout(), offer(), installed(), read()?.key === feedKey());
  // What leads the page: the release on offer; then, its update ended while it was read, the same release (it runs now)
  // until the feed's own page of it can take its place. So the page goes from one to the other in one step.
  const lead = createMemo<UpdateAvailable | null>((was) => incoming() ?? (props.version ? null : installedLead(was, installed(), view()?.version)));
  // As its update does. One that just ended keeps the word it had until the feed says what runs, never "Available" for a
  // moment between; opened in that moment, the page says no status yet.
  const incomingSaid = createMemo<string>((was) => {
    const rel = incoming();
    if (!rel) return "";
    return unread() ? (was ?? "") : incomingStatus(rollout(), rel.version);
  });
  /** How the release that leads stands: as its update does, and "Running" once that ended with it installed. */
  const leadStatus = () => (incoming() ? incomingSaid() : t("settingsInline.projectPage.running"));
  const earlierIncoming = () => {
    const rel = lead();
    // Any feed read will do here, the last one's too: the releases before this one are the same in it.
    const f = read()?.feed;
    return rel ? earlierForIncoming(f, normalizeVersion(f?.current_version) || runs(), rel.version) : [];
  };
  // Read: marked seen for a release known to run, never one found and not installed.
  createEffect(
    () => ({ version: incoming() ? null : (lead()?.version ?? view()?.version ?? null), now: installed() }),
    ({ version, now }) => {
      if (!version || props.version) return;
      if (now && compareVersions(version, now) <= 0) markSeen(version, normalizeVersion(str((me() as Row | null | undefined)?.whats_new_seen)));
    },
  );
  /**
   * The Status of the release shown, when it is the one on offer: a catch-up of the machines to what runs, or an update
   * still under way with the hub on it already. An offer of the hub's own update to what it runs is only a row that has
   * not caught up: nothing is said of it.
   */
  const shownStatus = (version: string) => {
    const o = offer();
    if (props.version || !sameRelease(o?.version, version)) return "";
    const said = incomingStatus(rollout(), version);
    return o!.updates_hub === false || said !== t("settings.updates.available2") ? said : "";
  };
  /** The page of what runs, by either address: its "Earlier updates" too. */
  const ofInstalled = () => !props.version || sameRelease(props.version, installed());
  return (
    <LPage label={props.version ? vLabel(props.version) : t("settings.updates.whatsNew")}>
        <Show
          when={lead()}
          fallback={
            <Show when={feed() !== undefined} fallback={<LEmpty text={t("settings.updates.loading")} />}>
              <Show when={view()} fallback={<LEmpty text={props.version ? t("settings.updates.releaseNotNotes") : t("settings.updates.noReleaseNotesYetTrack")} />}>
                {(v) => (
                  <>
                    {/* The release's own title heads the page (`upw-head`, places2.css): never one of the eyebrows below it. */}
                    <LSection find={releaseHeadline(v().title) || "Highlights"} name={releaseHeadline(v().title) || t("settings.updates.highlights")} class="upw upw-head">
                      <Show when={v().summary}>
                        <p class="us-lead"><bdi>{v().summary}</bdi></p>
                      </Show>
                      <Show when={v().highlights.length}>
                        <Items items={v().highlights} />
                      </Show>
                    </LSection>
                    <Show when={v().sections.length}>
                      <Changes sections={v().sections} />
                    </Show>
                    <LSection find="Release" name={t("settings.updates.release")}>
                      <LRows>
                        <LRow find="Version" name={t("settingsInline.updates.version")} value={<span class="num">{vLabel(v().version)}</span>} />
                        <Show when={dayLabel(v().releasedAt)}>
                          <LRow find="Released" name={t("settings.updates.released")} value={dayLabel(v().releasedAt)} />
                        </Show>
                        <Show when={shownStatus(v().version)}>
                          <LRow find="Status" name={t("settingsInline.updates.status")} value={<span data-release-status>{shownStatus(v().version)}</span>} />
                        </Show>
                        <Show when={isRedpillVersion(v().version)}>
                          <LRow find="Release track" name={t("settings.updates.releaseTrack")} value="Redpill" />
                        </Show>
                      </LRows>
                    </LSection>
                    <Show when={ofInstalled() && v().earlierReleases.length}>
                      <LSection find="Earlier updates" name={t("settings.updates.earlierUpdates")}>
                        <LRows>
                          <For each={v().earlierReleases.slice(0, EARLIER_MOST)}>
                            {(r) => (
                              <LRow
                                name={vLabel(r.version)}
                                line={releaseHeadline(r.title) || dayLabel(r.released_at)}
                                value={r.title ? dayLabel(r.released_at) : undefined}
                                onOpen={() => props.go("updates", ["whats-new", normalizeVersion(r.version) ?? r.version])}
                              />
                            )}
                          </For>
                        </LRows>
                      </LSection>
                    </Show>
                  </>
                )}
              </Show>
            </Show>
          }
        >
          {(rel) => (
            <>
              {/* First, over the notes: a release's notes run past a screen or two, and how its update stands is read as
                  the page opens, never found at their foot. */}
              <LSection find="Release" name={t("settings.updates.release")}>
                <LRows>
                  <LRow find="Version" name={t("settingsInline.updates.version")} value={<span class="num">{vLabel(rel().version)}</span>} />
                  <Show when={rel().published_at}>
                    <LRow find="Released" name={t("settings.updates.released")} value={dayLabel(new Date(rel().published_at * 1000).toISOString())} />
                  </Show>
                  <Show when={leadStatus()}>
                    <LRow find="Status" name={t("settingsInline.updates.status")} value={<span data-release-status>{leadStatus()}</span>} />
                  </Show>
                  <Show when={isRedpillVersion(rel().version)}>
                    <LRow find="Release track" name={t("settings.updates.releaseTrack")} value="Redpill" />
                  </Show>
                </LRows>
              </LSection>
              {/* The hub's Markdown read into parts and drawn as words: its marks and tags never show, nor run. */}
              {/* One block of the column (never around its sections): the notes' rules hang on `.upr`. */}
              <div class="upr">
                <div class="pfnb upnb">
                  <Notes blocks={offeredNotes(rel().notes)} />
                </div>
              </div>
              {/* Under them, once the feed is read: the release that runs first, then those before it. */}
              <Show when={earlierIncoming().length}>
                <LSection find="Earlier updates" name={t("settings.updates.earlierUpdates")}>
                  <LRows>
                    <For each={earlierIncoming()}>
                      {(r) => (
                        <LRow
                          name={vLabel(r.version)}
                          line={releaseHeadline(r.title) || dayLabel(r.released_at)}
                          value={!unread() && sameRelease(r.version, installed()) ? t("settingsInline.projectPage.running") : r.title ? dayLabel(r.released_at) : undefined}
                          onOpen={() => props.go("updates", ["whats-new", normalizeVersion(r.version) ?? r.version])}
                        />
                      )}
                    </For>
                  </LRows>
                </LSection>
              </Show>
            </>
          )}
        </Show>
    </LPage>
  );
}
