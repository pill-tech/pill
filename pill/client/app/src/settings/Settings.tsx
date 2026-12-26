// Settings: a place with addresses, one design on both frames (UNIFIED_SPEC 7.12; section 1.5, R12). Each area is
// pages of the ledger at `#/settings/<area>/...`, a project's settings are one page at `#/settings/projects/<project>`,
// and the list of areas is the sidebar's body on the desktop and a root screen on the phone. The modal window, its tab
// column and its search are retired: every way in opens an address. Every row is drawn only where the hub's record of
// settings names it, and an action "with an agent" or "with Hive" opens a brief in a new discussion that is not sent
// until Start.

import { Errored, For, Show, createEffect, createMemo, createRoot, createSignal, onCleanup, onSettled, runWithOwner, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { MemberUiPrefs, MemberUiPrefsPatch, Row } from "@pill/sync";
import { resolveMemberUiPrefs } from "@pill/sync";
import { useModel } from "../model";
import { placesArea } from "./Places";
import { integrationsArea, legacyItem } from "./Integrations";
import { skillsArea } from "./Skills";
import { vaultArea } from "./VaultSection";
import { DevicesArea, SignOutHere, devicesIndex, devicesSays, devicesTitle, devicesWaits } from "./Devices";
import { LEGAL_LINKS } from "../home/legal";
import { NotificationsArea, notificationsIndex, notificationsSaysNow, notificationsTitle } from "./Notifications";
import { getPlatform, isConnectOnly } from "../platform";
import { appLockOn, biometricName, promptOwner, setAppLock } from "../platform/bridgeRuntime";
import { updatesArea } from "./Updates";
import { MemoryArea, memoryIndex, memorySays, memoryTitle, memoryUp, memoryWaits } from "./Memory";
import { links, setLinks, readSettingsRecord } from "./Auth";
import { ModelsArea, modelsIndex, modelsSays, modelsTitle, modelsUp, modelsWaits } from "./Harnesses";
import { AUTO_ZONE, AUTO_ZONE_NAME, ZONES, hubZoneName, systemZone, zoneOptions, zoneShown } from "./zoneList";
import { useDaysBeginIn } from "../usage/UsageSettings";
import { VoiceArea, onOpenProviders, voiceIndex, voiceSays, voiceTitle } from "./Dictation";
import { onDictationSetup } from "../dictation/VoiceButton";
import { LChoice, LCount, LLongChoice, LSwitch, LText } from "./Form";
import type { Wrote } from "./Form";
import { LActs, LDanger, LLink, LPage, LRow, LRows, LSection } from "./DetailParts";
import { OpenOnRow } from "./OpenOnRow";
import { DesktopCompanionSection, companionOffered } from "./DesktopCompanionSection";
import { Sheet as KitSheet } from "../kit/Sheet";
import { Search as KitSearch } from "../kit/Search";
import { Page } from "../kit/Page";
import { Empty, Skeleton } from "../kit/States";
import { Btn } from "../kit/Button";
import { toast } from "../kit/Toast";
import { plainWords } from "../shell/refusals";
import { openNewProject } from "../project/NewProject";
import { Confirm } from "./Overlay";
import { scrollWithin } from "../shell/scrollWithin";
import { SETTINGS_AREAS as ROUTE_AREAS, beforeFlow, canGoBackHistory, closeTo, discussBrief, go, goBack, hashOf, phone, place, replacePlace, settingsAt, settingsOfTab } from "../route";
import { shownPreviousPlace, shownScreen } from "../shell/shownPlace";
import { liveNames, placeLabel } from "../shell/backLabel";
import { nameSettingsPages } from "../shell/settingsPageNames";
import { wideBack, wideDetailBack } from "../shell/wideBack";
import { closeDetail } from "./detail";
import { signInLinkStays } from "./harnessAuth";
import type { Place, Screen, SettingsArea as RouteArea } from "../route";
import { ProjectPage } from "./ProjectParts";
import { lineDown, link, send, status, the, useListLoaded, useRow, useRows, useRowsOf } from "../sync";
import { Picker } from "../thread/Picker";
import { chipSpeedWord, pickedSpeed, shownHarness } from "../kit/modelPick";
import { unaskedSpeed } from "../thread/effortChoice";
import { speedsOf } from "../thread/pickRows";
import { usePickerData } from "../thread/pickerData";
import { ASSISTANT_NAME, Ic, ProjectIcon, cap, str } from "../ui";
import { DEFAULT_SNOOZE_PRESETS, resetSnoozePresets, setSnoozePresets, snoozePresets } from "../shell/settle";
import type { SnoozePresetSpec } from "../shell/settle";
import { THEMES, setTheme, shownTheme } from "../theme";
import { openOnboarding } from "../onboarding/parts";
import type { Theme } from "../theme";
import { tabOf } from "./tabs";
import { generalDrawn, generalFinds, projectFinds, wordsFound } from "./find";
import type { PageFind } from "./find";
import { Advanced, openAdvanced, useSent } from "./Advanced";
import { GENERAL_ADVANCED, IDLE_LEAD, IDLE_LEAD_DEFAULT, IDLE_LEAST, IDLE_LEAST_DEFAULT, IDLE_MODES, idleCompactOf, presetOptions } from "./advancedWords";
import type { IdleCompact } from "./advancedWords";
import { ResourcesSection, resourceNames } from "./Resources";
import { resourceFinds } from "./resourceReach";
import { offersSignOutHere } from "../shell/link";
import { CONNECTED_FINDS, ConnectedTo, connectedToDrawn } from "./ConnectedTo";
import { hasFeature } from "../features";
import { usePageSections } from "./onPage";
import { AssistantAvatar, AssistantPicturePlaceholder, useAssistantPicture, useAssistantPictureEdit } from "../assistant/AssistantAvatar";
import { changeSetting } from "./briefs";
import "../design/settings2.css";
import "../design/r5b-accounts-usage.css";
import "../design/settings-lineless.css";
import "../design/settings-ends.css";
import "../design/settings-surfaces.css";
import "../design/settings-next.css";

// ------------------------------------------------------------ the record's list

const [listed, setListed] = createSignal<Row[] | null>(null, { ownedWrite: true });
let asking = false;
/** The next ask after one that failed, waiting out its backoff: dropped when a line opens and it is asked at once. */
let again: ReturnType<typeof setTimeout> | undefined;
let watching = false;

/**
 * Asks the hub for the list until it answers: while the line is down the ask fails at once and is asked again after a
 * backoff, or at once when a line opens (`watchLine`), so a cold load never idles on the timer once the line is up.
 */
function ask(wait = 500): void {
  if (listed() || asking) return;
  clearTimeout(again);
  again = undefined;
  let p: ReturnType<typeof the>;
  try {
    p = the();
  } catch {
    again = setTimeout(() => ask(Math.min(wait * 2, 10_000)), wait);
    return;
  }
  asking = true;
  // A line that opened while this was out: asked again at once on it, never after the timer.
  const on = untrack(link);
  p.settings().then(
    (r) => {
      asking = false;
      setListed(() => r.settings);
      readSettingsRecord(r.settings);
    },
    () => {
      asking = false;
      if (untrack(link) !== on) ask(wait);
      else again = setTimeout(() => ask(Math.min(wait * 2, 10_000)), wait);
    },
  );
}

/**
 * Whether the copy holds the hub's core rows (Resources among them), so an empty list of them is empty: the device's
 * copy is read whole and a catch-up came past its first part (`core`). Once so it stays so through a drop and the
 * catch-up after it, whose phase is `core` again over a copy that holds them. Not when the copy was emptied to be sent
 * again (`resent`), until it is past that part anew. Watched for the session from `watchLine`, whatever page is open.
 */
let coreIn: Accessor<boolean> = () => false;
const PAST_CORE: ReadonlySet<string | undefined> = new Set(["first", "history", "ready"]);

/** From the first use, once a session: every line that opens asks at once for a list still not read. */
function watchLine(): void {
  if (watching) return;
  watching = true;
  runWithOwner(null, () =>
    createRoot(() => {
      createEffect(link, () => ask());
      coreIn = createMemo((was?: boolean) => {
        const s = status();
        return !!s?.whole && (PAST_CORE.has(s.sync?.phase) || (!!was && !s.resent));
      });
    }),
  );
}

/** The record's settings, asked of the hub once a session. */
export function useSettings(): Accessor<Row[] | null> {
  watchLine();
  ask();
  return listed;
}

const scopeOf = (s: Row) => str(s.scope);

export { PROJECT_TABS, RENAMED, SYSTEM_TABS, tabOf } from "./tabs";
export type { SystemTab } from "./tabs";

export { findSettings } from "./find";
export type { Found } from "./find";

/**
 * Brings a line of the open settings into view and marks it a moment, once it is drawn. It first waits a beat, so
 * the tab a search opened has replaced the one it was on, then looks for up to three seconds while the tab loads.
 * `or`: the line it lands on while its own is not drawn. `focus`: the line's control takes the keyboard too.
 */
function reveal(words: string, root: string, opts: { or?: string; focus?: boolean } = {}, tries = 60, waited = false): void {
  if (!waited) return void setTimeout(() => reveal(words, root, opts, tries, true), 50);
  const q = words.toLowerCase();
  // Only a setting's own line that shows: never words a release's notes happen to share (Places, Updates), nor
  // anything folded away or hidden.
  const shownIn = (sel: string) => [...document.querySelectorAll<HTMLElement>(`${root} :is(${sel})`)].filter((e) => !e.closest(".pfn") && e.getClientRects().length > 0);
  const exact = (name: string) => shownIn("h1,h2,h3,b,label,legend,.ilb span,.rl-info b,button,dt,th,.tnm,.us-row-n,.u-row-n,.pjr-n>span").find((e) => (e.textContent ?? "").trim().toLowerCase() === name);
  const el = exact(q) ??
    shownIn("h2,h3,b,.ilb span,.tnm,.us-row-n,.u-row-n").find((e) => (e.textContent ?? "").toLowerCase().includes(q)) ??
    (opts.or ? exact(opts.or.toLowerCase()) : undefined);
  if (!el) {
    if (tries > 0) setTimeout(() => reveal(words, root, opts, tries - 1, true), 50);
    return;
  }
  const line = (el.closest("li, tr, .fd, .pjr, section") as HTMLElement | null) ?? el;
  // Its own pane only: never the window's panel or the app's frame, which would slide the whole window.
  scrollWithin(line, { block: "center" });
  if (opts.focus) line.querySelector<HTMLElement>("select, [role=switch]")?.focus({ preventScroll: true });
  line.setAttribute("data-found", "");
  setTimeout(() => line.removeAttribute("data-found"), 1600);
}

// ------------------------------------------------------------ System

/**
 * The Assistant's one model: its own thread and every contact's conversation. Until one is picked it runs on what
 * new work starts on, and that model is shown as chosen. Drawn in Settings and in the Assistant's header.
 */
export function AssistantModelPicker(props: { side?: "top" | "bottom" }): JSX.Element {
  const m = useModel();
  const pickerData = usePickerData(m);
  const am = () => (m.workspace()?.assistant_model as Row | null | undefined) ?? (m.workspace()?.default_model as Row | null | undefined) ?? null;
  // The speed said with a pick: the member's own, never the default's carried over. While the Assistant follows the
  // default model its speed shows as it runs (the default's); a pick that leaves that speed untouched sets none
  // (Standard), so the default's faster speed is never copied onto the Assistant unasked.
  // (Standard), so the default's faster speed is never copied onto the Assistant unasked: compared with the shown speed
  // as far as the picked model and harness offer it (`unaskedSpeed`), so a clamp to Fast never slips one through.
  const assistantSpeed = (c: { model: string | null; harness: string | null; speed?: string | null }): string | null => {
    const own = m.workspace()?.assistant_model as Row | null | undefined;
    if (own) return pickedSpeed(c.speed);
    const shown = am() ? str(am()!.speed) || null : null;
    // One saved with no harness runs as the row it is shown on.
    const from = shown ? shownHarness(pickerData.index(), { model: str(am()!.model) || null, harness: str(am()!.harness) || null, effort: null }) : null;
    return unaskedSpeed(c.speed, shown, speedsOf(m.models().find((x) => x.name === c.model)), c.harness, from);
  };
  return (
    <Picker
      placeless
      side={props.side}
      none="Choose a model"
      // Its speed named as the chip says it (`chipSpeedWord`): never one its model or harness no longer offers.
      label={(v, row) => (am() ? [`Assistant model: ${str(am()!.model)}`, chipSpeedWord(row, v)].filter(Boolean).join(", ") : "Assistant model: choose a model")}
      value={{ model: am() ? str(am()!.model) || null : null, harness: am() ? str(am()!.harness) || null : null, effort: am() ? str(am()!.effort) || null : null, speed: am() ? str(am()!.speed) || null : null, place: null }}
      onChange={(c) => {
        if (!c.model) return;
        const speed = assistantSpeed(c);
        send("workspace.set_assistant_model", { model: c.model, harness: c.harness, ...(c.effort ? { effort: c.effort } : {}), ...(speed ? { speed } : {}) });
      }}
    />
  );
}

/** What a workspace falls back to where nothing is set (R4C `settings.defaults`). */
interface SettingsDefaults {
  timezone?: { auto: string; set: string; is_auto: boolean; system: string | null; in_use: string };
}
const [defaults, setDefaults] = createSignal<SettingsDefaults | null>(null, { ownedWrite: true });
/**
 * Whether `settings.defaults` has had its answer on a line that is up: read, or refused by the hub itself (an older
 * hub that has no such read), never by a line still down. General waits on it so Time zone's line is drawn with it.
 */
const [defaultsSettled, setDefaultsSettled] = createSignal(false, { ownedWrite: true });
let defaultsAsked = 0;
let defaultsShown = 0;
/** Reads `settings.defaults` again; a late answer never replaces a newer one. An older hub leaves it unread. */
function readDefaults(): void {
  const n = ++defaultsAsked;
  let p: ReturnType<typeof the>;
  try {
    p = the();
  } catch {
    return;
  }
  p.read<SettingsDefaults>("settings.defaults", {})
    .then((got) => {
      if (n > defaultsShown) (defaultsShown = n, setDefaults(() => got));
      setDefaultsSettled(true);
    })
    .catch((e) => {
      if (!lineDown(e)) setDefaultsSettled(true);
    });
}

/** How long General waits on its first answers before it draws what it has anyway (a hub that is down, or slow). */
const GENERAL_WAIT_MS = 2500;

/** Auto-settle presets: inactivity in ms (`""` is off), or a custom amount. */
const AUTO_SETTLE: Array<[string, string]> = [
  ["", "Off"],
  ["3600000", "1 hour"],
  ["21600000", "6 hours"],
  ["43200000", "12 hours"],
  ["86400000", "24 hours"],
  ["259200000", "3 days"],
  ["604800000", "7 days"],
  ["custom", "Custom…"],
];
const SETTLE_UNITS: Array<[string, number]> = [
  ["minutes", 60_000],
  ["hours", 3_600_000],
  ["days", 86_400_000],
];
const SETTLE_LEAST = 60_000;
const SETTLE_MOST = 365 * 86_400_000;
const unitMs = (unit: string) => SETTLE_UNITS.find(([u]) => u === unit)?.[1] ?? 3_600_000;
const settleUnitOf = (ms: number) => (ms % 86_400_000 === 0 ? "days" : ms % 3_600_000 === 0 ? "hours" : "minutes");

/** How much a harness asks before it acts, the workspace's default. */
const ASKS_FIRST: Array<[string, string]> = [
  ["nothing", "Accept everything"],
  ["escalated", "Ask when escalated"],
  ["commands", "Ask before commands"],
  ["everything", "Ask before everything"],
];

const DRAFTS: Array<[number, string]> = [
  [0, "Never"],
  [60_000, "Within 1 min"],
  [5 * 60_000, "Within 5 min"],
  [15 * 60_000, "Within 15 min"],
  [60 * 60_000, "Within 1 hour"],
];

const draftsWords = (ms: number) => (ms % 60_000 === 0 ? `Within ${ms / 60_000} min` : `Within ${Math.round(ms / 1000)} s`);

const pad2 = (n: number) => String(n).padStart(2, "0"); /* taste-skill-ignore: a clock (18:00) */

// ------------------------------------------------------------ General (Settings 4)
//
// UNIFIED_SPEC 7.12, General: what the whole workspace is set to and what this one device keeps for itself. It is the
// shipped System tab without its model rows (they live on Models, section "Defaults"), with
// "Days begin in" from the Usage tab, "Merge drafts" from the Assistant tab and "Auto-settle". Addresses: `general`,
// `general/snooze` and `general/snooze/<interval>`. Every row sends what the app sends; Appearance and the intervals
// are this browser's own. "Sidebar" is the member's own: which sections it shows (R17), switches on their `ui_prefs`.

/** Where a page of an area leads: an area and the path inside it (UNIFIED_SPEC 7.12, "The place"). `replace` writes
 *  over the page on screen (route.ts `go`): a page that is gone hands on to its area's own, never left behind for Back.
 *  `taken` runs as the move is made, never for one a page holds back (a change not saved). */
export type GoTo = (area: string, path?: string[], opts?: { replace?: boolean; taken?: () => void }) => void;

/** A write as a row answers it: `true` when the hub took it (`held` is told the revision), else its refusal in plain words. */
async function wrote(name: string, args: Record<string, unknown>, fallback = "Not saved", held?: (rev: number) => void): Promise<Wrote> {
  try {
    const a = await send(name, args).answer;
    if (a.ok) {
      held?.(Number((a as { rev?: unknown }).rev ?? 0) || 0);
      return true;
    }
    if (a.rejected?.why === "expect") return "Changed elsewhere. Try again.";
    return plainWords(str((a as { reason?: unknown }).reason), fallback) || fallback;
  } catch {
    return "Couldn't reach your hub. Try again.";
  }
}

/** An amount of time in words, as Auto-settle says one of the member's own: "45 minutes", "2 hours", "10 days". */
export function settleWords(ms: number): string {
  const u = settleUnitOf(ms);
  const n = ms / unitMs(u);
  const word = u === "days" ? "day" : u === "hours" ? "hour" : "minute";
  return `${n} ${word}${n === 1 ? "" : "s"}`;
}

/** Auto-settle's choices: Off, the presets, a saved amount the list lacks in its place by length, then Custom. */
export function settleOptions(saved: number | null): Array<{ value: string; name: string }> {
  const presets = AUTO_SETTLE.filter(([v]) => v !== "custom").map(([value, name]) => ({ value, name }));
  if (saved !== null && !presets.some((o) => o.value === String(saved))) {
    const at = presets.findIndex((o) => o.value !== "" && Number(o.value) > saved);
    presets.splice(at < 0 ? presets.length : at, 0, { value: String(saved), name: settleWords(saved) });
  }
  return [...presets, { value: "custom", name: "Custom" }];
}

/** The sheet "Auto-settle": an amount (1 to 999) and its unit, then Save. Leaving it changes nothing. */
function SettleSheet(props: { open: boolean; saved: number | null; onClose: () => void }): JSX.Element {
  const start = () => props.saved ?? 2 * 3_600_000;
  const [unit, setUnit] = createSignal("hours");
  const [amount, setAmount] = createSignal(2);
  const [wrong, setWrong] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      const u = settleUnitOf(start());
      setUnit(u);
      setAmount(Math.min(999, Math.max(1, start() / unitMs(u))));
      setWrong("");
    },
  );
  const save = async () => {
    if (busy()) return;
    const ms = amount() * unitMs(unit());
    if (ms < SETTLE_LEAST || ms > SETTLE_MOST) return void setWrong("From 1 minute to 365 days");
    setBusy(true);
    // The hub's own words where it gave a reason ("Changed elsewhere. Try again.", "Couldn't reach your hub. Try
    // again."), else the sheet's sentence.
    const w = await wrote("workspace.set_auto_settle", { after_ms: ms }, "Not saved. Try again.");
    setBusy(false);
    if (w === true) props.onClose();
    else setWrong(typeof w === "string" && w ? w : "Not saved. Try again.");
  };
  return (
    <KitSheet
      open={props.open}
      title="Auto-settle"
      class="us-sheet"
      onClose={props.onClose}
      foot={
        <button type="button" class="u-btn pri" aria-disabled={busy() ? "true" : undefined} aria-busy={busy() ? "true" : undefined} onClick={() => void save()}>
          Save
        </button>
      }
    >
      <LRows>
        <LCount name="Amount" value={amount()} min={1} max={999} onChange={(n) => (setWrong(""), setAmount(n))} />
        <LChoice name="Unit" value={unit()} options={SETTLE_UNITS.map(([u]) => ({ value: u, name: cap(u) }))} onChange={(v) => (setWrong(""), setUnit(v), true)} />
      </LRows>
      <Show when={wrong()}>
        <p class="q why" role="alert">
          {wrong()}
        </p>
      </Show>
    </KitSheet>
  );
}

const WEEKDAY_NAMES = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/** When an interval wakes, as its row ends: "In 1 hour", "Today at 18:00", "Tomorrow at 09:00", "Monday at 09:00". */
export function wakesWords(p: SnoozePresetSpec): string {
  if (p.kind === "relative") {
    const word = p.unit === "days" ? "day" : p.unit === "hours" ? "hour" : "minute";
    return `In ${p.amount} ${word}${p.amount === 1 ? "" : "s"}`;
  }
  const at = `${pad2(p.hour)}:${pad2(p.minute)}`;
  if (p.kind === "today") return `Today at ${at}`;
  if (p.kind === "tomorrow") return `Tomorrow at ${at}`;
  return `${WEEKDAY_NAMES[p.weekday] ?? "Monday"} at ${at}`;
}

/** A time of day typed as text ("18:00", "9:30"), or null. */
export function timeOf(text: string): { hour: number; minute: number } | null {
  const m = /^\s*(\d{1,2})[:.](\d{2})\s*$/.exec(text);
  if (!m) return null;
  const hour = Number(m[1]);
  const minute = Number(m[2]);
  return hour <= 23 && minute <= 59 ? { hour, minute } : null;
}

const SNOOZE_KINDS: Array<{ value: SnoozePresetSpec["kind"]; name: string }> = [
  { value: "relative", name: "Relative" },
  { value: "today", name: "Today" },
  { value: "tomorrow", name: "Tomorrow" },
  { value: "weekday", name: "Next weekday" },
];
const isDefault = (list: SnoozePresetSpec[]) => JSON.stringify(list) === JSON.stringify(DEFAULT_SNOOZE_PRESETS);

/** The page "Snooze intervals": one section, "Intervals", a row each that opens its page; "Reset to defaults" asks first. */
function SnoozeList(props: { go: GoTo }): JSX.Element {
  const [asking, setAsking] = createSignal(false);
  const add = () => {
    const id = `custom-${Date.now().toString(36)}`;
    setSnoozePresets([...snoozePresets(), { id, label: "3 hours", kind: "relative", amount: 3, unit: "hours" }]);
  };
  const labels = () => DEFAULT_SNOOZE_PRESETS.map((p) => p.label);
  return (
    <LPage>
      <LSection name="Intervals" action={{ label: "Add interval", onPress: add }}>
        <LRows>
          <For each={snoozePresets()} keyed={(p) => p.id}>
            {(p) => <LRow name={p().label} value={wakesWords(p())} onOpen={() => props.go("general", ["snooze", p().id])} detailKey={`snooze:${p().id}`} />}
          </For>
        </LRows>
        <LActs>
          <button type="button" class="u-btn" disabled={isDefault(snoozePresets())} onClick={() => setAsking(true)}>
            Reset to defaults
          </button>
        </LActs>
      </LSection>
      <Confirm
        open={asking()}
        title="Reset to defaults?"
        lead={`Your intervals are replaced by ${labels().slice(0, -1).join(", ")} and ${labels().at(-1)}.`}
        ok="Reset"
        strong
        onOk={() => (resetSnoozePresets(), setAsking(false), toast("Intervals reset"))}
        onCancel={() => setAsking(false)}
      />
    </LPage>
  );
}

/** An interval's page: Label, Type, then Amount and Unit, Weekday or Time; last "Remove {label}", which asks first. */
function SnoozePage(props: { id: string; go: GoTo }): JSX.Element {
  const p = () => snoozePresets().find((x) => x.id === props.id) ?? null;
  const [asking, setAsking] = createSignal(false);
  const put = (next: SnoozePresetSpec) => setSnoozePresets(snoozePresets().map((x) => (x.id === next.id ? next : x)));
  const kind = (k: SnoozePresetSpec["kind"]) => {
    const now = p()!;
    if (k === now.kind) return;
    if (k === "relative") put({ id: now.id, label: now.label, kind: "relative", amount: 1, unit: "hours" });
    else if (k === "today") put({ id: now.id, label: now.label, kind: "today", hour: 18, minute: 0 });
    else if (k === "tomorrow") put({ id: now.id, label: now.label, kind: "tomorrow", hour: 9, minute: 0 });
    else put({ id: now.id, label: now.label, kind: "weekday", weekday: 1, hour: 9, minute: 0 });
  };
  const remove = () => {
    const label = p()!.label;
    setAsking(false);
    setSnoozePresets(snoozePresets().filter((x) => x.id !== props.id));
    props.go("general", ["snooze"]);
    toast(`${label} removed`);
  };
  return (
    <Show when={p()} fallback={<SettingsNotFound go={props.go} />}>
      {(now) => (
        <LPage>
          <LRows>
            <LText name="Label" value={now().label} most={40} check={(v) => (v ? "" : "Enter a name.")} onSave={(v) => (put({ ...now(), label: v }), true)} />
            <LChoice name="Type" value={now().kind} options={SNOOZE_KINDS} onChange={(v) => (kind(v as SnoozePresetSpec["kind"]), true)} />
            <Show when={now().kind === "relative" ? (now() as Extract<SnoozePresetSpec, { kind: "relative" }>) : null}>
              {(r) => (
                <>
                  <LCount name="Amount" value={r().amount} min={1} max={999} onChange={(n) => put({ ...r(), amount: n })} />
                  <LChoice
                    name="Unit"
                    value={r().unit}
                    options={[
                      { value: "minutes", name: "Minutes" },
                      { value: "hours", name: "Hours" },
                      { value: "days", name: "Days" },
                    ]}
                    onChange={(v) => (put({ ...r(), unit: v as "minutes" | "hours" | "days" }), true)}
                  />
                </>
              )}
            </Show>
            <Show when={now().kind === "weekday" ? (now() as Extract<SnoozePresetSpec, { kind: "weekday" }>) : null}>
              {(w) => <LChoice name="Weekday" value={String(w().weekday)} options={WEEKDAY_NAMES.map((name, i) => ({ value: String(i), name }))} onChange={(v) => (put({ ...w(), weekday: Number(v) }), true)} />}
            </Show>
            <Show when={now().kind !== "relative" ? (now() as Extract<SnoozePresetSpec, { hour: number }>) : null}>
              {(t) => (
                <LText
                  name="Time"
                  value={`${pad2(t().hour)}:${pad2(t().minute)}`}
                  placeholder="18:00"
                  check={(v) => (timeOf(v) ? "" : "Enter a time, like 18:00.")}
                  onSave={(v) => (put({ ...t(), ...timeOf(v)! }), true)}
                />
              )}
            </Show>
          </LRows>
          <Show when={snoozePresets().length > 1}>
            <LDanger label={`Remove ${now().label}`} onPress={() => setAsking(true)} />
          </Show>
          <Confirm open={asking()} title={`Remove ${now().label}?`} lead="What is already snoozed keeps its time." ok="Remove" strong onOk={remove} onCancel={() => setAsking(false)} />
        </LPage>
      )}
    </Show>
  );
}


/** "Days begin in": the zone Usage's day begins in, the hub's own while none is saved; Auto-detect is this device's. */
function DaysBeginIn(): JSX.Element {
  const d = useDaysBeginIn();
  const KEY = "pill.tz.auto.usage";
  const [auto, setAuto] = createSignal<boolean | null>(
    (() => {
      try {
        const v = localStorage.getItem(KEY);
        return v === null ? null : v === "1";
      } catch {
        return null;
      }
    })(),
  );
  const saved = () => d.got()?.tz ?? "";
  const inUse = () => d.got()?.machineTz ?? "";
  // Auto-detect, once picked on this device, keeps the day on this device's zone when another one is in use.
  let sentFor = "";
  createEffect(
    () => (d.got() && auto() === true ? saved() || inUse() || "UTC" : ""),
    (now) => {
      const mine = systemZone();
      if (!now || now === mine || sentFor === `${now}>${mine}`) return;
      sentFor = `${now}>${mine}`;
      void d.set(mine);
    },
  );
  const pick = (v: string): Promise<Wrote> | Wrote => {
    const on = v === AUTO_ZONE;
    setAuto(on);
    try {
      localStorage.setItem(KEY, on ? "1" : "0");
    } catch {
      // A device that keeps nothing: Auto-detect lasts until the screen closes.
    }
    if (!on) return d.set(v);
    const mine = systemZone();
    return (saved() || inUse()) !== mine ? d.set(mine) : true;
  };
  return (
    <Show
      when={!d.failed()}
      fallback={
        <LRow
          name="Days begin in"
          line="Sets the day in Usage."
          value="Not read"
          fault
          end={
            <button type="button" class="u-btn" onClick={() => void d.read()}>
              Try again
            </button>
          }
        />
      }
    >
      <LLongChoice
        name="Days begin in"
        line="Sets the day in Usage."
        search="Search time zones"
        value={zoneShown({ auto: auto(), value: saved(), inUse: inUse(), hubDefault: true })}
        options={zoneOptions(saved(), hubZoneName(inUse() || undefined), undefined)}
        disabled={!d.got()}
        onChange={pick}
      />
    </Show>
  );
}

/** The workspace's "Time zone": a long choice, Auto-detect (System) first, the zone it found said under the name. */
function TimeZoneRow(): JSX.Element {
  const m = useModel();
  const set = () => str(m.workspace()?.timezone);
  createEffect(set, () => readDefaults());
  const auto = () => set().toLowerCase() === AUTO_ZONE || (!set() && defaults()?.timezone?.is_auto === true);
  const value = () => (auto() ? AUTO_ZONE : set() || "UTC");
  const detected = () => defaults()?.timezone?.system || defaults()?.timezone?.in_use || "";
  const options = createMemo(() => {
    const zones = [...new Set([value() === AUTO_ZONE ? "" : value(), "UTC", ...ZONES])].filter(Boolean);
    return [{ value: AUTO_ZONE, name: AUTO_ZONE_NAME }, ...zones.map((z) => ({ value: z, name: z }))];
  });
  return (
    <LLongChoice
      name="Time zone"
      line={auto() && detected() ? detected() : undefined}
      search="Search time zones"
      value={value()}
      options={options()}
      disabled={!m.workspace()}
      onChange={async (v) => {
        const w = await wrote("workspace.set_timezone", { timezone: v });
        readDefaults();
        return w;
      }}
    />
  );
}

/**
 * A switch of "Sidebar": a section a thread list may show. On, it is there; off, it is not: every one of them reads the
 * same way, whichever way its field is kept (`flip`: the field hides it).
 */
interface SectionSwitch {
  name: string;
  /** What a screen reader and Settings' search call it. */
  spoken: string;
  help?: string;
  on: (prefs: MemberUiPrefs) => boolean;
  field: keyof MemberUiPrefsPatch & ("show_waiting_section" | "hide_working_section" | "hide_snoozed_threads" | `hide_settled_${string}`);
  flip?: boolean;
  /** What Settings' search finds it by, beside its spoken name. */
  words: string;
}

/** The sidebar's sections a member may show or hide: Working and Waiting fold their threads out of the list; Snoozed and
 *  the three Settled ones hold what is put away. All shown at first but Waiting. */
export const SECTION_SWITCHES: readonly SectionSwitch[] = [
  { name: "Working", spoken: "Show working section", help: "Running threads fold into a section of their own. Off, they stay in the list.", on: (p) => !p.hideWorkingSection, field: "hide_working_section", flip: true, words: "sidebar sections working running fold" },
  {
    name: "Waiting",
    spoken: "Show waiting section",
    help: "Threads waiting on a background thread, tool or task fold into a section of their own. Off, they stay in the list.",
    on: (p) => p.showWaitingSection,
    field: "show_waiting_section",
    words: "sidebar sections waiting background jobs helpers fold",
  },
  { name: "Snoozed", spoken: "Show snoozed threads", on: (p) => !p.hideSnoozedThreads, field: "hide_snoozed_threads", flip: true, words: "sidebar sections snoozed hide" },
  { name: "Settled outcomes", spoken: "Show settled outcomes", on: (p) => !p.hideSettledOutcomes, field: "hide_settled_outcomes", flip: true, words: "sidebar sections settled hide" },
  { name: "Settled threads", spoken: "Show settled threads", on: (p) => !p.hideSettledThreads, field: "hide_settled_threads", flip: true, words: "sidebar sections settled hide" },
  { name: "Settled discussions", spoken: "Show settled discussions", on: (p) => !p.hideSettledDiscussions, field: "hide_settled_discussions", flip: true, words: "sidebar sections settled hide" },
];

/**
 * "Sidebar": which sections a thread list shows, on the member's own `ui_prefs`, sent with `member.set_ui_prefs` and
 * drawn at once (the sync package predicts the member row), so the sidebar changes before the hub answers; a refusal
 * puts both back. The member's own row, never the first of the workspace's: every member's row syncs (P2-5). Until it is
 * read none can be pressed (ruling 48).
 */
function SidebarSections(): JSX.Element {
  const mine = useRow("member", () => status()?.member ?? null);
  const me = () => mine() ?? null;
  const prefs = createMemo(() => resolveMemberUiPrefs(me()));
  return (
    <LSection name="Sidebar" id="us-ss" note="Hidden sections stay in Search">
      <LRows>
        <For each={SECTION_SWITCHES}>{(k) => <LSwitch name={k.name} label={k.spoken} help={k.help} describedBy="us-ss-n" checked={k.on(prefs())} disabled={!me()} onChange={(on) => wrote("member.set_ui_prefs", { [k.field]: k.flip ? !on : on })} />}</For>
      </LRows>
    </LSection>
  );
}

/** The App lock row's line: by the biometric's name, the passcode when there is none. */
function appLockLine(kind: string | null): string {
  if (!kind) return "Unlock Pill with your passcode";
  return kind === "Biometrics" ? "Unlock Pill with your fingerprint or face" : `Unlock Pill with ${kind}`;
}

/**
 * App lock, on a device with a biometric (Face ID, Touch ID, a fingerprint): Pill opens behind it, and locks again
 * each time it goes to the back (`shell/BridgeRuntime.tsx`). Kept on this device alone; none where there is no biometric,
 * unless it is on already (the biometric turned off or removed since): the lock opens with the passcode then, and the
 * row stays so it can be turned off.
 */
function AppLockRow(): JSX.Element {
  const platform = getPlatform();
  const [kind, setKind] = createSignal<string | null>(null);
  const [on, setOn] = createSignal(appLockOn(globalThis.localStorage));
  void platform.biometrics.available().then((k) => setKind(biometricName(k, platform.kind)), () => setKind(null));
  const flip = async (want: boolean): Promise<Wrote> => {
    // Turned on only once the person shows the biometric works here: a lock that cannot open is never set.
    // Counted as the lock's own prompts are (`promptOwner`): its sheet coming and going never locks the app.
    if (want && !(await promptOwner((r) => platform.biometrics.authenticate(r), "Turn on App lock"))) return "Not turned on";
    setAppLock(globalThis.localStorage, want);
    setOn(want);
    return true;
  };
  return (
    <Show when={kind() || on()}>
      <LSwitch name="App lock" line={appLockLine(kind())} checked={on()} onChange={flip} />
    </Show>
  );
}

/**
 * The assistant's picture, under its name: optional, none by default, and drawn only for a hub whose record names it
 * (`generalDrawn().assistantPicture`). With none, a quiet circle and Upload; with one, the picture, Change and
 * Remove. A refusal is said on the row's second line, in the fault colour. Removed, the keyboard is left on Upload,
 * never on the page: Remove goes with the picture.
 */
function AssistantPictureRow(): JSX.Element {
  const at = useAssistantPicture();
  const edit = useAssistantPictureEdit();
  let up: HTMLButtonElement | undefined;
  const remove = async () => {
    if (edit.busy()) return;
    if (await edit.remove()) up?.focus({ preventScroll: true });
  };
  return (
    <LRow
      name="Assistant picture"
      class="aavr"
      line={edit.why() ? <span role="alert">{edit.why()}</span> : undefined}
      lineFault={!!edit.why()}
      lead={<AssistantAvatar size={40} fallback={<AssistantPicturePlaceholder size={40} />} />}
      end={
        <span class="aavr-acts" aria-busy={edit.busy() ? "true" : undefined}>
          <Btn
            class="aavr-up"
            ref={(el) => (up = el)}
            aria-label={at() ? "Change assistant picture" : "Upload assistant picture"}
            aria-busy={edit.busy() ? "true" : undefined}
            aria-disabled={edit.busy() ? "true" : undefined}
            onClick={() => !edit.busy() && edit.choose()}
          >
            {at() ? "Change" : "Upload"}
          </Btn>
          <Show when={at()}>
            <Btn kind="quiet" class="aavr-rm" aria-label="Remove assistant picture" aria-disabled={edit.busy() ? "true" : undefined} onClick={() => void remove()}>
              Remove
            </Btn>
          </Show>
          {edit.input()}
        </span>
      }
    />
  );
}

/**
 * Workspace's Advanced part: "Auto-compact idle threads" and, while it is on, how long before the cache expires and the
 * least context worth it. `workspace.set_idle_compact` takes the three together, so each change is built on the last
 * one sent, and turning it off keeps the other two; one never set is left out, so it goes on following the hub's own.
 */
function WorkspaceAdvanced(): JSX.Element {
  const m = useModel();
  const idle = useSent<IdleCompact>(
    () => idleCompactOf(m.workspace()?.idle_compact),
    () => Number(m.workspace()?.rev ?? 0) || 0,
  );
  const set = async (change: Partial<IdleCompact>): Promise<Wrote> => {
    const next = { ...idle.latest(), ...change };
    const done = idle.put(next);
    let rev: number | null = null;
    const w = await wrote("workspace.set_idle_compact", { ...next }, undefined, (r) => (rev = r));
    done(rev);
    return w;
  };
  const lead = createMemo(() => idle.value().lead_ms ?? IDLE_LEAD_DEFAULT);
  const least = createMemo(() => idle.value().min_tokens ?? IDLE_LEAST_DEFAULT);
  const leads = createMemo(() => presetOptions(IDLE_LEAD, lead()));
  const leasts = createMemo(() => presetOptions(IDLE_LEAST, least()));
  return (
    <Advanced id={GENERAL_ADVANCED} of="Workspace">
      <LRows label="Advanced">
        <LChoice
          name="Auto-compact idle threads"
          help="Shortens a thread's context just before its prompt cache expires, so picking it up again costs less."
          value={idle.value().mode}
          options={IDLE_MODES}
          disabled={!m.workspace()}
          onChange={(v) => set({ mode: v })}
        />
        <Show when={idle.value().mode !== "off"}>
          <LChoice name="Time before cache expires" value={String(lead())} options={leads()} onChange={(v) => set({ lead_ms: Number(v) })} />
          <LChoice name="Minimum context" value={String(least())} options={leasts()} onChange={(v) => set({ min_tokens: Number(v) })} />
        </Show>
      </LRows>
    </Advanced>
  );
}

/** The page "General": Workspace, Resources, Sidebar, then This device; Snooze intervals opens its list. */
function GeneralPage(props: { settings: Row[]; go: GoTo }): JSX.Element {
  const m = useModel();
  // The member's own row, never the first of the workspace's (P2-5): "Your name" renames only them.
  const mine = useRow("member", () => status()?.member ?? null);
  const me = () => mine() ?? undefined;
  const ws = () => m.workspace();
  // The whole record, not the tab's rows: the hub files "Merge drafts to one person" under the Assistant.
  const drawn = () => generalDrawn(props.settings);
  const [custom, setCustom] = createSignal(false);
  const settle = (): number | null => {
    const v = ws()?.auto_settle_after_ms;
    return typeof v === "number" ? v : null;
  };
  const drafts = () => Number(ws()?.drafts_window ?? 0);
  // Time zone's defaults asked beside the record's list as the page opens, and again on each line that opens until
  // answered, so its line comes in with the page rather than under it.
  createEffect(link, () => void (untrack(defaultsSettled) || readDefaults()));
  // Drawn whole or not at all: until the record's list, the workspace's row, the member's own, Time zone's defaults and
  // Resources are in, the page is its flat bars, so no row comes in above another after the page is drawn (a cold load
  // moved every row under Your name by some 230), nor grows as its value comes (on a phone Merge drafts said "Never" on
  // one line, then its value on two). Opened again it has them all at once. A hub that does not answer in time gets the
  // page as it is.
  // Resources' list and rows, watched here as the section watches them (the same list), so they are in and held when
  // the section is drawn with the rest: a section that came in after would move every row under it. An empty list
  // counts only once the copy could hold one (`coreIn`: the device's copy read whole, as the first read leaves
  // resources out, and a catch-up past its first part, where they come, a small one). The rest of the catch-up is not
  // waited on (a slow one would hold the page to its time limit), nor is a reconnect's. `resourceNames()` keeps the same
  // list and its rows watched for the session (Settings search's own watch), so opened again (Back from Snooze
  // intervals, another area and back) the page reads them from the copy at once: no ask of the worker, no flat bars.
  resourceNames();
  const resourceKeys = useListLoaded(() => ({ kind: "resource", order: [{ field: "name" }] }));
  const resourceRows = useRowsOf("resource", () => resourceKeys() ?? []);
  const resourcesReady = () => {
    const k = resourceKeys();
    return coreIn() && k !== undefined && resourceRows().length >= k.length;
  };
  const [late, setLate] = createSignal(false);
  const waited = setTimeout(() => setLate(true), GENERAL_WAIT_MS);
  onCleanup(() => clearTimeout(waited));
  let whole = false;
  const ready = createMemo(() => (whole ||= late() || ((listed() !== null || props.settings.length > 0) && !!ws() && (!drawn().yourName || !!me()) && (!drawn().timeZone || defaultsSettled()) && resourcesReady())));
  return (
    <LPage>
      <Show
        when={ready()}
        fallback={
          <div class="us-gen-wait" aria-busy="true">
            <Skeleton lines={8} />
          </div>
        }
      >
        <LSection name="Workspace">
          <LRows>
            <Show when={drawn().yourName && me()}>
              <LText name="Your name" value={str(me()!.name)} check={(v) => (v ? "" : "Enter a name.")} onSave={(v) => wrote("member.rename", { member: str(me()!.id), name: v }, "Not saved. Try again.")} />
            </Show>
            <LText name="Assistant name" value={str(ws()?.assistant_name) || ASSISTANT_NAME} most={40} check={(v) => (v ? "" : "Enter a name.")} onSave={(v) => wrote("workspace.name_assistant", { name: v }, "Not saved. Try again.")} />
            <Show when={drawn().assistantPicture}>
              <AssistantPictureRow />
            </Show>
            <Show when={drawn().approvals}>
              <LChoice
                name="Approvals"
                value={str(ws()?.asks_first) || "nothing"}
                options={ASKS_FIRST.map(([value, name]) => ({ value, name }))}
                disabled={!ws()}
                onChange={(v) => wrote("workspace.set_asks_first", { asks_first: v })}
              />
            </Show>
            <Show when={drawn().mergeDrafts}>
              <LChoice
                name="Merge drafts"
                line="Drafts to one person become one ask."
                value={String(drafts())}
                options={(DRAFTS.some(([v]) => v === drafts()) ? DRAFTS : [...DRAFTS, [drafts(), draftsWords(drafts())] as [number, string]]).map(([v, n]) => ({ value: String(v), name: n }))}
                onChange={(v) => wrote("workspace.set_drafts_window", { window: Number(v) })}
              />
            </Show>
            <Show when={drawn().autoSettle}>
              <LChoice
                name="Auto-settle"
                help="Quiet discussions and threads settle after this long, once nothing is open or waiting. Those already past it settle soon after you turn it on. Restore any from Settled."
                value={settle() === null ? "" : String(settle())}
                options={settleOptions(settle())}
                disabled={!ws()}
                onChange={(v) => {
                  if (v === "custom") return (setCustom(true), true);
                  return wrote("workspace.set_auto_settle", { after_ms: v === "" ? null : Number(v) });
                }}
              />
            </Show>
            <Show when={drawn().timeZone}>
              <TimeZoneRow />
            </Show>
            <DaysBeginIn />
            {/* The setup guide (src/onboarding), opened again at any time: its own address, so Settings is left for it. */}
            <LRow
              name="Setup guide"
              end={
                <Btn class="sys-guide onb-open-guide" onClick={() => openOnboarding()}>
                  Open setup guide
                </Btn>
              }
            />
          </LRows>
          <Show when={hasFeature("token_efficiency_settings_ui") && drawn().autoCompactIdle}>
            <WorkspaceAdvanced />
          </Show>
        </LSection>
        <ResourcesSection />
        <SidebarSections />
        <LSection name="This device" note="Not synced">
          <LRows>
            <ConnectedTo />
            <LChoice seg name="Appearance" value={shownTheme()} options={THEMES.map(([value, name]) => ({ value, name }))} onChange={(v) => (setTheme(v as Theme), true)} />
            <OpenOnRow />
            <LRow name="Snooze intervals" value={String(snoozePresets().length)} onOpen={() => props.go("general", ["snooze"])} detailKey="general:snooze" />
            <AppLockRow />
          </LRows>
        </LSection>
        {/* The desktop app's Menu Bar and global shortcut, both off until turned on: in a desktop shell alone. */}
        <DesktopCompanionSection />
        <LSection name="About">
          <LRows>
            {LEGAL_LINKS.map((l) => (
              <LLink name={l.name} href={l.href} />
            ))}
          </LRows>
        </LSection>
        {/* This device signing itself out: the page's last thing, alone. */}
        <SignOutHere us />
      </Show>
      <SettleSheet open={custom()} saved={settle()} onClose={() => setCustom(false)} />
    </LPage>
  );
}

/** The title of a General page, for the bar: the area's own, "Snooze intervals", or the interval's label. */
export function generalTitle(path: string[]): string {
  if (!path.length) return "General";
  if (path[0] !== "snooze" || path.length > 2) return "Not found";
  if (path.length === 1) return "Snooze intervals";
  return snoozePresets().find((p) => p.id === path[1])?.label ?? "Not found";
}

/** General's pages by their path: the page, the intervals, an interval. */
export function GeneralArea(props: { path: string[]; go: GoTo; settings: Row[] }): JSX.Element {
  return (
    <Show when={props.path.length} fallback={<GeneralPage settings={props.settings} go={props.go} />}>
      <Show when={props.path[0] === "snooze" && props.path.length <= 2} fallback={<SettingsNotFound go={props.go} />}>
        <Show when={props.path[1]} keyed fallback={<SnoozeList go={props.go} />}>
          {(id) => <SnoozePage id={id} go={props.go} />}
        </Show>
      </Show>
    </Show>
  );
}

/** What General lists for the search of Settings: its rows, its pages and the words a member might type instead. */
export function generalIndex(list: Row[] = []): PageFind[] {
  return [
    // "Disconnect & sign out this device" only where General draws it: never in the desktop app (`SignOutHere`).
    ...generalFinds(list, { signOutHere: offersSignOutHere(isConnectOnly(), globalThis.location?.origin ?? "", globalThis), companion: companionOffered(), connected: connectedToDrawn() ? CONNECTED_FINDS : null, advanced: hasFeature("token_efficiency_settings_ui") }),
    // "Sidebar", by the switches' spoken names.
    ...SECTION_SWITCHES.map((k) => ({ name: k.spoken, words: k.words, path: [] })),
    ...snoozePresets().map((p) => ({ name: p.label, words: `snooze ${p.label}`, path: ["snooze", p.id] })),
    // Resources, and each by its name, while any is drawn.
    ...resourceFinds(resourceNames()),
  ];
}

// ------------------------------------------------------------ the place, U5-A's half (Settings 1)
//
// UNIFIED_SPEC 7.12, "The place": the list of areas (the sidebar's body on the desktop, the root screen on the phone),
// the page at an address (the bar with the page's name and Back one step up, under it one column: 760 where it is
// read, 1200 where it is a list or a table; ruling 25) and the address that names nothing. The router's half (route.ts,
// App.tsx, shell/Sidebar.tsx, search/Search.tsx) is Stage 3's, which mounts these and retires the window and
// `openSystem` last; until then the window above keeps working beside them. The areas other waves draw are passed in
// (`areas`), so no file here imports a page it does not own.

/** One area of the list, in its group and order. */
export interface SettingsArea {
  id: string;
  name: string;
  group: "Workspace" | "System";
}
export const SETTINGS_AREAS: readonly SettingsArea[] = [
  { id: "general", name: "General", group: "Workspace" },
  { id: "notifications", name: "Notifications", group: "Workspace" },
  { id: "models", name: "Models", group: "Workspace" },
  { id: "skills", name: "Skills", group: "Workspace" },
  { id: "integrations", name: "Integrations", group: "Workspace" },
  { id: "memory", name: "Memory", group: "Workspace" },
  { id: "vault", name: "Vault", group: "Workspace" },
  { id: "voice", name: "Voice", group: "Workspace" },
  { id: "places", name: "Places", group: "System" },
  { id: "devices", name: "Devices", group: "System" },
  { id: "updates", name: "Updates", group: "System" },
];
const AREA_NAME = new Map(SETTINGS_AREAS.map((a) => [a.id, a.name]));
/** Each area's mark on the list, from the app's one sprite. */
const AREA_ICON: Readonly<Record<string, string>> = {
  general: "i-gear",
  notifications: "i-bell",
  models: "i-layers",
  skills: "i-book",
  integrations: "i-plug",
  memory: "i-memory",
  vault: "i-key",
  voice: "i-mic",
  places: "i-server",
  devices: "i-laptop",
  updates: "i-dl",
};
/** An area's mark, drawn at the start of its row and read after its name (`order`, settings-next.css): it says nothing
 *  the name does not. A project's row has the project's own icon there. */
const AreaMark = (p: { area: string }): JSX.Element => <Ic i={AREA_ICON[p.area] ?? "i-gear"} class="u-ic us-side-ic" />;

/** What an area gives the shell: its pages, each page's name, its finds, and what it says of itself on the list. */
export interface AreaDef {
  Area: (props: { path: string[]; go: GoTo }) => JSX.Element;
  title: (path: string[]) => string;
  index?: () => PageFind[];
  /** The phone's list: what the area says of itself ("6 machines"), or while `waits` what waits. */
  says?: () => string;
  /** How many things wait for the member there; the row then ends in the count (desktop) or the words in the fault colour (phone). */
  waits?: () => number;
  /** The page is a list or a table: the column is 1200 wide, not 760. */
  wide?: (path: string[]) => boolean;
  /** Where Back leads from a page inside the area; left out, one step up the path. */
  up?: (path: string[]) => string[];
  /** What stands right after a page's title in its bar (a tier chip); left out, or nothing returned, none. */
  titleEnd?: (path: string[]) => JSX.Element | undefined;
}

/** U5-A's own areas; the shell takes the rest from `areas`. */
function ownAreas(settings: () => Row[]): Record<string, AreaDef> {
  return {
    general: { Area: (p) => <GeneralArea path={p.path} go={p.go} settings={settings()} />, title: generalTitle, index: () => generalIndex(settings()) },
    memory: { Area: (p) => <MemoryArea path={p.path} go={p.go} />, title: memoryTitle, index: memoryIndex, says: memorySays, waits: memoryWaits, up: memoryUp },
  };
}

/** One thing a search of Settings found, the page it is on and, inside an Advanced part, which one (`AdvancedFind`). */
export type SettingsFind = Omit<PageFind, "words">;

/** The group of what is found on the page of the project in view: under its name, apart from the projects found by theirs. */
const IN_PROJECT = "project";

/** What a find is drawn by, so a write behind it leaves its row (and the keyboard on it) where it is: a project by its id. */
export const findKey = (area: string, f: SettingsFind): string => (area === "projects" ? f.path.join("/") : `${f.name}\n${f.path.join("/")}`);

/**
 * The search of Settings over the areas, then the projects: what is found by its own name before what is found by a
 * word about it, in an area as over them; an area the words name first. `inView`: the project whose own settings are
 * looked in too, and what they list.
 */
export function settingsFinds(q: string, defs: Record<string, AreaDef>, projects: ReadonlyArray<{ id: string; name: string }> = [], inView: { name: string; finds: PageFind[] } | null = null): Array<{ area: string; name: string; finds: SettingsFind[] }> {
  const found = (list: readonly PageFind[]) => list.filter((e) => wordsFound(`${e.name} ${e.words}`, q)).map(({ words: _, ...e }): SettingsFind => e);
  const nameFirst = (hits: SettingsFind[]) => {
    const byName = hits.filter((h) => wordsFound(h.name, q));
    return { byName, finds: [...byName, ...hits.filter((h) => !byName.includes(h))] };
  };
  const groups: Array<{ area: string; name: string; finds: SettingsFind[]; rank: number }> = [];
  for (const a of SETTINGS_AREAS) {
    if (!defs[a.id]) continue;
    const seen = new Set<string>();
    const own: SettingsFind[] = wordsFound(a.name, q) ? [{ name: a.name, path: [] }] : [];
    const hits = [...own, ...found(defs[a.id]?.index?.() ?? [])].filter((e) => {
      const k = `${e.name}\n${e.path.join("/")}`;
      return !seen.has(k) && !!seen.add(k);
    });
    if (!hits.length) continue;
    const { byName, finds } = nameFirst(hits);
    groups.push({ area: a.id, name: a.name, finds, rank: own.length ? 0 : byName.length ? 1 : 2 });
  }
  const live = projects.filter((p) => wordsFound(p.name, q)).map((p): SettingsFind => ({ name: p.name, path: [p.id] }));
  if (live.length) groups.push({ area: "projects", name: "Projects", finds: live, rank: 1 });
  const inProject = nameFirst(found(inView?.finds ?? []));
  if (inView && inProject.finds.length) groups.push({ area: IN_PROJECT, name: inView.name, finds: inProject.finds, rank: inProject.byName.length ? 1 : 2 });
  return groups.sort((x, y) => x.rank - y.rank).map(({ rank: _, ...g }) => g);
}

/** How many of an area's finds are drawn before "{n} more". */
const FINDS_SHOWN = 4;

/**
 * Whether the sidebar header's Back (`Sidebar.tsx`, `.sh-back`) is on screen: drawn (there is somewhere to go back to;
 * never on a phone, #53300), at every width of the column (`sidebar-ux.css`), and in a header that is itself on screen.
 * Read from the screen, never from a width of its own: again as the header changes size (a drag of the column), gains
 * or loses its Back, its attributes change, the pointer turns coarse or fine, or the history behind changes.
 */
function headerBackShown(): Accessor<boolean> {
  const read = (): boolean => {
    if (typeof document === "undefined") return false;
    const b = document.querySelector("header.sh > .sh-back");
    return !!b && b.getClientRects().length > 0;
  };
  const [shown, setShown] = createSignal(read(), { ownedWrite: true });
  const sized = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => update());
  const changed = typeof MutationObserver === "undefined" ? null : new MutationObserver(() => update());
  // The header this watches: found again until it is (the list may be made before the header is in the page).
  let watched: Element | null = null;
  const watch = () => {
    if (watched?.isConnected || typeof document === "undefined") return;
    sized?.disconnect();
    changed?.disconnect();
    watched = document.querySelector("header.sh");
    if (!watched) return;
    sized?.observe(watched);
    changed?.observe(watched, { childList: true, attributes: true });
  };
  const update = () => (watch(), setShown(read()));
  let frame = 0;
  const later = () => {
    if (typeof requestAnimationFrame === "undefined") return;
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(update);
  };
  // The header's Back comes and goes with the history (its own `Show`): read now and once its screen has drawn.
  const behind = createMemo(() => canGoBackHistory());
  createEffect(behind, () => (update(), later()));
  const pointer = typeof matchMedia === "undefined" ? null : matchMedia("(pointer: coarse)");
  pointer?.addEventListener("change", later);
  onCleanup(() => {
    sized?.disconnect();
    changed?.disconnect();
    pointer?.removeEventListener("change", later);
    if (typeof cancelAnimationFrame !== "undefined") cancelAnimationFrame(frame);
  });
  return shown;
}

/**
 * The list of areas. Desktop: the sidebar's body, its head "Settings" and "Search settings" (with a Back out of
 * Settings beside "Settings" only while the sidebar header shows none of its own: opened cold, with nothing behind),
 * the groups Workspace and System heard by name and parted by space, then "Projects" with "New project". The row of
 * the page on show has `aria-current="page"`. Phone: the root screen in the ledger's grammar, each row ending in what
 * the area says of itself. A search lists its finds in the list's place, a group for each area (rows on the phone).
 */
export function SettingsAreaList(props: { at: string[]; go: GoTo; leave: () => void; areas?: Record<string, AreaDef>; settings?: Row[] }): JSX.Element {
  const m = useModel();
  const [q, setQ] = createSignal("");
  // One Back at a time: the list's own only while the sidebar header's is not on screen.
  const headerBack = headerBackShown();
  // U5-A's own areas are made once; the others come in as they are given.
  const own = ownAreas(() => props.settings ?? []);
  const defs = createMemo(() => ({ ...(props.areas ?? {}), ...own }));
  const live = () => m.projects().filter((p) => p.state !== "archived");
  // The project whose settings the search looks in too: the one on show, else the one Settings was opened from.
  const inView = () => {
    const id = props.at[0] === "projects" ? props.at[1] : leaveTarget().project;
    const p = id ? live().find((x) => str(x.id) === id) : undefined;
    return p ? { name: str(p.name), finds: projectFinds(props.settings ?? [], str(p.id), hasFeature("token_efficiency_settings_ui")) } : null;
  };
  const finds = createMemo(() => (q().trim() ? settingsFinds(q().trim(), defs(), live().map((p) => ({ id: str(p.id), name: str(p.name) })), inView()) : []));
  // An area with many finds draws the first few until its "{n} more" is pressed; a new search folds them again.
  const [whole, setWhole] = createSignal<readonly string[]>([]);
  const drawn = (g: { area: string; finds: SettingsFind[] }) => (whole().includes(g.area) || g.finds.length <= FINDS_SHOWN + 1 ? g.finds : g.finds.slice(0, FINDS_SHOWN));
  const type = (v: string) => (setQ(v), setWhole([]));
  // "{n} more" goes as it is pressed: the focus stands on the first row it brought, where the arrows go on from.
  const unfold = (area: string) => {
    const pressed = document.activeElement;
    const box = pressed?.closest(".us-find");
    const i = [...(box?.querySelectorAll("button") ?? [])].indexOf(pressed as HTMLButtonElement);
    setWhole([...whole(), area]);
    if (box && i >= 0) requestAnimationFrame(() => box.isConnected && box.querySelectorAll("button")[i]?.focus());
  };
  // The arrows walk the finds, from the field down and back up into it.
  const walk = (e: KeyboardEvent) => {
    if ((e.key !== "ArrowDown" && e.key !== "ArrowUp") || !q().trim()) return;
    const box = (e.currentTarget as HTMLElement).closest<HTMLElement>(".us-side, .us-root");
    const rows = [...(box?.querySelectorAll<HTMLElement>(".us-find button") ?? [])];
    const i = rows.indexOf(document.activeElement as HTMLElement);
    e.preventDefault();
    const to = e.key === "ArrowDown" ? rows[i + 1] : i > 0 ? rows[i - 1] : box?.querySelector<HTMLElement>(".u-search-in");
    to?.focus();
  };
  // Settings with no area named opens on General, so that is the row it stands on.
  const current = (area: string) => (props.at[0] ?? "general") === area && area !== "projects";
  const open = (area: string, path: string[] = [], taken?: () => void) => (setQ(""), props.go(area, path, taken && { taken }));
  // The sections of the page on show, under its row while the page is long (`onPage.ts`).
  const sections = usePageSections(() => props.at.join("/"));
  const OnPage = (p: { of: string }) => (
    <Show when={sections.names().length}>
      <div class="us-side-on" role="group" aria-label={`Sections of ${p.of}`}>
        <For each={sections.names()}>
          {(n) => (
            <button type="button" class="us-side-sub" aria-current={sections.at() === n ? "location" : undefined} onClick={() => sections.show(n)}>
              {n}
            </button>
          )}
        </For>
      </div>
    </Show>
  );
  // A find opens its page; a row on that page is brought into view and marked a moment, as shipped (Settings 3).
  // One inside an Advanced part has that part opened first, and its control takes the keyboard.
  const openFind = (group: string, f: SettingsFind) => {
    const area = group === IN_PROJECT ? "projects" : group;
    open(area, f.path, () => openAdvanced(f.adv ?? null));
    if (area === "projects" && !f.adv) return;
    if (f.name !== AREA_NAME.get(area)) reveal(f.name, area === "projects" ? ".pjp" : ".us-page", { or: f.or, focus: !!f.adv });
  };
  const search = (
    <KitSearch
      label="Search settings"
      placeholder="Search settings"
      value={q()}
      onInput={type}
      onEnter={() => finds()[0] && openFind(finds()[0]!.area, finds()[0]!.finds[0]!)}
      onKeyDown={(e) => (e.key === "Escape" && q() ? (e.preventDefault(), e.stopPropagation(), type("")) : walk(e))}
    />
  );
  // The last row where the hub offers it: what was typed, handed to an agent in a new thread not sent until Start. The
  // words stay while the page on show is not left (its unsaved change asked about, and kept).
  const askAgent = () => discussBrief(changeSetting(q().trim()), () => setQ(""));
  const askWords = () => `Ask an agent about \u201c${q().trim()}\u201d`;
  const found = () => (
    <Show
      when={!phone()}
      fallback={
        <div class="us-find" onKeyDown={walk}>
          <Show when={finds().length} fallback={<p class="us-none" role="status">Nothing found</p>}>
            <For each={finds()} keyed={(g) => g.area}>
              {(g) => (
                <LSection name={g().name}>
                  <LRows>
                    <For each={drawn(g())} keyed={(f) => findKey(g().area, f)}>
                      {(f) => <LRow name={f().name} onOpen={() => openFind(g().area, f())} />}
                    </For>
                    <Show when={g().finds.length > drawn(g()).length}>
                      <LRow name={`${g().finds.length - drawn(g()).length} more`} class="us-find-more" onOpen={() => unfold(g().area)} />
                    </Show>
                  </LRows>
                </LSection>
              )}
            </For>
          </Show>
          <Show when={hasFeature("settings_search_ask_agent")}>
            <LRows class="us-find-ask">
              <LRow name={askWords()} lead={<Ic i="i-compose" class="u-ic us-side-ic" />} onOpen={askAgent} />
            </LRows>
          </Show>
        </div>
      }
    >
      <div class="us-find" onKeyDown={walk}>
        <Show when={finds().length} fallback={<p class="us-none" role="status">Nothing found</p>}>
          <For each={finds()} keyed={(g) => g.area}>
            {(g) => (
              <div class="us-side-g">
                <h3 class="us-side-h">{g().name}</h3>
                <For each={drawn(g())} keyed={(f) => findKey(g().area, f)}>
                  {(f) => (
                    <button type="button" class="us-side-row" onClick={() => openFind(g().area, f())}>
                      <span class="us-side-t">{f().name}</span>
                    </button>
                  )}
                </For>
                <Show when={g().finds.length > drawn(g()).length}>
                  <button type="button" class="us-side-row us-side-more" onClick={() => unfold(g().area)}>
                    {`${g().finds.length - drawn(g()).length} more`}
                  </button>
                </Show>
              </div>
            )}
          </For>
        </Show>
        <Show when={hasFeature("settings_search_ask_agent")}>
          <button type="button" class="us-side-row us-side-ask" onClick={askAgent}>
            <Ic i="i-compose" class="u-ic us-side-ic" />
            <span class="us-side-t">{askWords()}</span>
          </button>
        </Show>
      </div>
    </Show>
  );
  return (
    <Show
      when={!phone()}
      fallback={
        <Page title="Settings" layout="reading" class="us-page us-root">
          {search}
          <Show when={!q().trim()} fallback={found()}>
            <For each={["Workspace", "System"] as const}>
              {(group) => (
                <LSection name={group}>
                  <LRows>
                    <For each={SETTINGS_AREAS.filter((a) => a.group === group && !!defs()[a.id])}>
                      {(a) => {
                        const waits = () => defs()[a.id]?.waits?.() ?? 0;
                        return <LRow name={a.name} lead={<AreaMark area={a.id} />} value={defs()[a.id]?.says?.() ?? ""} fault={waits() > 0} onOpen={() => open(a.id)} />;
                      }}
                    </For>
                  </LRows>
                </LSection>
              )}
            </For>
            <LSection name="Projects" action={{ label: "New project", onPress: () => openNewProject() }}>
              <LRows>
                <For each={live()} keyed={(p) => str(p.id)}>
                  {(p) => <LRow name={str(p().name)} lead={<ProjectIcon name={str(p().name)} icon={p().icon} class="us-side-ic" />} onOpen={() => open("projects", [str(p().id)])} />}
                </For>
              </LRows>
            </LSection>
          </Show>
        </Page>
      }
    >
      <nav class="us-side" aria-label="Settings">
        <div class="us-side-top">
          <div class="us-side-name">
            {/* One Back at a time: while the sidebar header's Back is on screen (`Sidebar.tsx`), none here; opened cold
                (nothing behind), the list carries its own. */}
            <Show when={!headerBack()}>
              <button type="button" class="u-ib" aria-label={`Back to ${leaveWhere()}`} title={`Back to ${leaveWhere()}`} onClick={() => props.leave()}>
                <Ic i="i-back" class="u-ic" />
              </button>
            </Show>
            <h2>Settings</h2>
          </div>
          {search}
        </div>
        <Show when={!q().trim()} fallback={found()}>
          <For each={["Workspace", "System"] as const}>
            {(group) => (
              <div class="us-side-g" role="group" aria-label={group}>
                <For each={SETTINGS_AREAS.filter((a) => a.group === group && !!defs()[a.id])}>
                  {(a) => {
                    const waits = () => defs()[a.id]?.waits?.() ?? 0;
                    return (<>
                      <button type="button" class="us-side-row" aria-current={current(a.id) ? "page" : undefined} aria-label={waits() ? `${a.name}, ${defs()[a.id]?.says?.() ?? ""}` : undefined} onClick={() => open(a.id)}>
                        <span class="us-side-t">{a.name}</span>
                        <AreaMark area={a.id} />
                        <Show when={waits()}>
                          <span class="us-side-n">{waits()}</span>
                        </Show>
                      </button>
                      <Show when={current(a.id)}>
                        <OnPage of={a.name} />
                      </Show>
                    </>);
                  }}
                </For>
              </div>
            )}
          </For>
          <div class="us-side-g">
            <div class="us-side-h">
              <h3>Projects</h3>
              <button type="button" class="u-ib" aria-label="New project" title="New project" onClick={() => openNewProject()}>
                <Ic i="i-plus" class="u-ic" />
              </button>
            </div>
            <For each={live()} keyed={(p) => str(p.id)}>
              {(p) => (<>
                <button type="button" class="us-side-row" aria-current={props.at[0] === "projects" && props.at[1] === str(p().id) ? "page" : undefined} onClick={() => open("projects", [str(p().id)])}>
                  <span class="us-side-t">{str(p().name)}</span>
                  <ProjectIcon name={str(p().name)} icon={p().icon} class="us-side-ic" />
                </button>
                <Show when={props.at[0] === "projects" && props.at[1] === str(p().id)}>
                  <OnPage of={str(p().name)} />
                </Show>
              </>)}
            </For>
          </div>
        </Show>
      </nav>
    </Show>
  );
}

// Back lands where the member left (7.12, as the retired window and the Assistant do): the control pressed on a page
// to go into a page inside it is kept, by that page's path, and takes the keyboard again when Back returns there. Kept
// by what names it (its item key, else its accessible name), since the page draws its rows again.
const openers = new Map<string, { key: string | null; name: string }>();
let shownPath: string | null = null;
let pressing = false;
const nameOf = (el: Element) => (el.getAttribute("aria-label") || el.textContent || "").trim();
const keyOf = (el: Element) => {
  const li = el.closest<HTMLElement>("li[data-provider], li[data-harness]");
  return (el as HTMLElement).dataset?.detailKey ?? li?.dataset.provider ?? li?.dataset.harness ?? null;
};
function keepOpeners() {
  if (pressing || typeof document === "undefined") return;
  pressing = true;
  document.addEventListener(
    "click",
    (e) => {
      const el = (e.target as Element | null)?.closest?.("button, a[href], [role=button]");
      if (!el || shownPath === null || !el.closest(".us-page") || el.closest(".u-bar")) return;
      openers.set(shownPath, { key: keyOf(el), name: nameOf(el) });
    },
    true,
  );
}
/** The control that opened a page inside `path`, drawn again on it; null when none is kept or it is gone. */
function openerOn(path: string, page: Element | null): HTMLElement | null {
  const o = openers.get(path);
  if (!o || !page) return null;
  // Only what can take the keyboard now: drawn, not disabled, not under an inert part.
  const all = [...page.querySelectorAll<HTMLElement>("button, a[href], [role=button]")].filter(
    (e) => !e.closest(".u-bar") && e.getClientRects().length > 0 && !(e as HTMLButtonElement).disabled && e.getAttribute("aria-disabled") !== "true" && !e.closest("[inert]"),
  );
  // By its item key where it has one (its words may have changed meanwhile: a health, a count), else by its name.
  return (o.key ? (all.find((e) => keyOf(e) === o.key && nameOf(e) === o.name) ?? all.find((e) => keyOf(e) === o.key)) : null) ?? all.find((e) => nameOf(e) === o.name) ?? null;
}

/**
 * The page at an address: the bar with the page's name (Back one step up, on a page inside an area), and the one
 * column under it. An area of the list that names nothing at its path, or no area at all, is "Not found"; a page that
 * fails as it is drawn says "This page did not open." On the phone `#/settings` itself is the list of areas.
 */
export function SettingsAt(props: { path: string[]; go: GoTo; leave: () => void; areas?: Record<string, AreaDef>; settings?: Row[]; routed?: boolean }): JSX.Element {
  // Made once, so a page is not drawn again when its own data changes (an interval renamed keeps its focus).
  const own = ownAreas(() => props.settings ?? []);
  const defs = createMemo(() => ({ ...(props.areas ?? {}), ...own }));
  const area = () => props.path[0] ?? (phone() ? "" : "general");
  return (
    <Show when={area()} fallback={<SettingsAreaList at={[]} go={props.go} leave={props.leave} areas={props.areas} settings={props.settings} />}>
      {/* One page frame an area: keyed on the area's id, not on its definition. */}
      <Show when={area()} keyed>
        {(at) => {
          const def = () => defs()[at] ?? null;
          const rest = () => props.path.slice(1);
          const title = () => (def() ? def()!.title(rest()) : "Not found");
          // Back: the area's own way up, else one step; none from an area's own page (the list is beside it) or from
          // an address that names nothing.
          const up = () => (def() && rest().length ? (def()!.up?.(rest()) ?? rest().slice(0, -1)) : null);
          const upName = () => {
            const u = up();
            if (!u || !def()) return "Settings";
            return u.length ? def()!.title(u) : (AREA_NAME.get(at) ?? "Settings");
          };
          // At an address (Settings as a place), Back is the app's one Back: to the screen this page was opened from
          // (a thread's link, Usage's Model prices), else up the area, written over this page so the two never loop.
          // Hosted in a window's tab, the window's own steps (`props.go`).
          const upPlace = (): Place => {
            const u = up();
            const a = routeArea(at);
            return u && a ? settingsAt(a, ...u) : settingsAt();
          };
          const backWhere = () => {
            const prev = props.routed ? shownPreviousPlace() : null;
            return prev ? placeLabel(prev, liveNames) : up() ? upName() : "Settings";
          };
          const backTo = () => (props.routed ? void goBack(upPlace()) : up() ? props.go(at, up()!) : props.go(""));
          // After a change of page the focus is on the page's name, unless something on the page or the list of areas
          // still has it (a pressed row of the sidebar keeps it).
          let heading: HTMLHeadingElement | undefined;
          keepOpeners();
          // On the page's address itself: an effect's apply runs on every run of its source (Solid 2.0 effects never
          // compare), and the path is read again at every move of the place, the same address too.
          const pagePath = createMemo(() => props.path.join("/"));
          // A frame gone with Settings left: the page it showed is no longer where Back starts from. A frame drawn again
          // in its place (a phone's list and page, another area) sets it first, in the same flush, so it stays.
          onCleanup(() => {
            const was = shownPath;
            queueMicrotask(() => {
              if (shownPath === was && !document.querySelector(".us-page:not(.us-root)")) shownPath = null;
            });
          });
          createEffect(
            pagePath,
            (path) => {
              // Back one or more steps up (a page inside this one was shown): the control that opened it, again.
              const up = shownPath !== null && shownPath.startsWith(`${path}/`);
              shownPath = path;
              // An open popover, dialog, confirm (an alertdialog) or menu keeps the focus: one taken from a menu closes it.
              const overlayOpen = () =>
                !!document.querySelector("[data-slot=popover-content][data-open], [role=dialog][data-open], [role=alertdialog][data-open], [data-slot=menu-content][data-open], [data-slot=menu-content]:popover-open:not([data-closed])");
              requestAnimationFrame(() => {
                const on = document.activeElement;
                if (!heading?.isConnected) return;
                if (overlayOpen()) return;
                // A row of the list of areas pressed (the sidebar) keeps the keyboard, Back or not.
                if (on && on !== document.body && on.isConnected && on.closest(".us-side")) return;
                const page = heading.closest(".us-page");
                const onBar = (e: Element | null) => !!e && e !== document.body && !!page?.querySelector(".u-bar")?.contains(e);
                // A control on the page the member already moved the keyboard to keeps it: the opener only takes it from
                // nowhere, the page's name, the bar's own Back, or anything outside the page (a phone's Back in the
                // app's own head, which is no part of the page).
                const free = !on || on === document.body || !on.isConnected || on === heading || onBar(on) || !page?.contains(on);
                // The control that opened the page inside, given the keyboard: true once it holds it. On a phone it may
                // not take it yet (the page under it still sliding back in), so it is asked again below.
                const tryOpener = () => {
                  const o = openerOn(path, page);
                  if (!o) return false;
                  o.focus();
                  return document.activeElement === o;
                };
                if (up && free && tryOpener()) return;
                // Back pressed (the bar's own Back keeps the keyboard as the page under it draws): where the opener is
                // kept but not drawn yet, or not able to take the keyboard yet, it is waited for.
                const waitFor = up && free && openers.has(path);
                if (on && on !== document.body && on.isConnected && page?.contains(on) && !(waitFor && onBar(on))) return;
                if (!onBar(on)) heading.focus({ preventScroll: true });
                if (!waitFor) return;
                // The name (or Back) holds the keyboard meanwhile and hands it to the opener once it can: a second at
                // most, and never past an overlay opened or a focus the member moved.
                const until = performance.now() + 1000;
                const look = () => {
                  if (shownPath !== path || !heading?.isConnected || overlayOpen()) return;
                  const at = document.activeElement;
                  if (at !== heading && at !== document.body && !onBar(at)) return;
                  if (tryOpener()) return;
                  if (performance.now() < until) requestAnimationFrame(look);
                  else if (document.activeElement !== heading) heading.focus({ preventScroll: true });
                };
                requestAnimationFrame(look);
              });
            },
          );
          return (
            <Page
              title={title()}
              layout={def()?.wide?.(rest()) ? "wide" : "reading"}
              class="us-page"
              titleId="us-t"
              titleRef={(el) => (heading = el)}
              titleEnd={def()?.titleEnd?.(rest())}
              back={up() || phone() ? backTo : undefined}
              backLabel={backWhere()}
              deskBack={!!up() && (!props.routed || wideDetailBack())}
            >
              <Show when={!!def() && title() !== "Not found"} fallback={<SettingsNotFound go={props.go} />}>
                <Errored fallback={<p class="us-none" role="alert">This page did not open.</p>}>
                  {(() => {
                    const Area = def()!.Area;
                    return <Area path={rest()} go={props.go} />;
                  })()}
                </Errored>
              </Show>
            </Page>
          );
        }}
      </Show>
    </Show>
  );
}

/** An address that names nothing: "Nothing at this address", "The setting may have moved.", and "Open Settings". */
export function SettingsNotFound(props: { go: GoTo }): JSX.Element {
  return <Empty title="Nothing at this address" text="The setting may have moved." icon="i-search" actions={<Btn onClick={() => props.go("")}>Open Settings</Btn>} />;
}

// ------------------------------------------------------------ sign-in links

/** Sign-in links as the hub sends them: the page of the account whose sign-in waits on the member. */
let listening = false;
function listenForSignIns() {
  if (listening) return;
  listening = true;
  the().onSignInLink((l) => {
    setLinks({ ...links(), [l.account]: { link: l.link, ...(l.code ? { code: l.code } : {}) } });
    // The member started it and it waits on them: the account's page, unless they are already where it goes on (its
    // harness's page or its own, or onboarding), where the sign-in panel they pressed shows it.
    const screen = place().screen;
    const p = the();
    // The rows as Models and onboarding watch them (by name); a bare list where nothing watches that one.
    const keys = p.list({ kind: "account", order: [{ field: "name" }] }) ?? p.list({ kind: "account" }) ?? [];
    const accounts = keys.map((k) => p.row("account", k)).filter((r): r is Row => !!r);
    if (!signInLinkStays(screen.kind, settingsPath(screen), l.account, accounts)) go(settingsAt("models", "provider", l.account));
  });
}

/**
 * The harnesses Pill runs, each by its plain name. `listed` ones are offered to install even before the record has
 * them; one that is not shows once the hub knows it.
 */
const HARNESS_WORDS: Array<{ name: string; label: string; desc: string; listed: boolean }> = [
  { name: "claude-code", label: "Claude Code", desc: "Anthropic's coding agent.", listed: true },
  { name: "codex", label: "Codex", desc: "OpenAI's coding agent.", listed: true },
  { name: "codex-security", label: "Codex Security", desc: "OpenAI's security scanning agent.", listed: true },
  { name: "opencode", label: "OpenCode", desc: "Open source, any provider models.dev lists.", listed: true },
  { name: "antigravity", label: "Antigravity", desc: "Google's coding agent.", listed: true },
  { name: "pi", label: "Pi", desc: "The Pi coding agent, on any provider.", listed: true },
  { name: "muse", label: "Muse Code", desc: "Meta's Muse Code.", listed: true },
];

/** `Claude Code`, `claude-code` and `claude_code` are one harness. */
const squashName = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");

/** Every harness the record has, added or only available, then any listed one it lacks. */
export function harnessItems(harnesses: Row[]): Array<{ name: string; label: string; desc: string }> {
  const words = (name: string) => HARNESS_WORDS.find((w) => squashName(w.name) === squashName(name) || squashName(w.label) === squashName(name));
  const items = harnesses.map((h) => {
    const name = str(h.name);
    const w = words(name);
    return { name, label: w?.label ?? name, desc: w?.desc ?? "" };
  });
  const have = new Set(items.map((i) => squashName(i.label)));
  return [...items, ...HARNESS_WORDS.filter((w) => w.listed && !have.has(squashName(w.label))).map(({ name, label, desc }) => ({ name, label, desc }))];
}


// ------------------------------------------------------------ the place, mounted (Settings 1)
//
// UNIFIED_SPEC 7.12, "The place", and section 1.5, R12: Settings is a place with addresses and no window. The router
// (`route.ts`) reads `#/settings`, `#/settings/<area>` and deeper, and `#/settings/projects/<project>` (`add` makes
// one); the app's frame (`App.tsx`) draws the page at the address (`SettingsPlace`), the sidebar's body is the list of
// areas on the desktop (`SettingsSide`), and on the phone `#/settings` is the list itself, a root screen. Every way
// in opens an address: what still calls `openSystem` by a tab's name opens that tab's area (`settingsOfTab`).

/** The router's word for an area, from a word the shell was given. */
const routeArea = (area: string): RouteArea | undefined => ((ROUTE_AREAS as readonly string[]).includes(area) ? (area as RouteArea) : undefined);

/** Opens a Settings address: `openSettings("general", ["snooze"])`; no area is `#/settings`. */
export function openSettings(area = "", path: string[] = [], opts?: { replace?: boolean; taken?: () => void }): void {
  const a = routeArea(area);
  go(a ? settingsAt(a, ...path) : settingsAt(), opts);
}

/**
 * The address a tab of the retired window leads to (7.12, Ways in), with an account's own page where one is named:
 * a sign-in's account opens its page under Models (`#/settings/models/provider/<account>`). Kept by this name for the
 * screens that still ask for a tab (the composer, Usage, Getting started, the update notice): none opens a window.
 */
export function openSystem(part?: string, account: string | null = null, _straight = false, _title?: string): void {
  // Asked for no tab (the phone's More, "Settings"): the place itself, the list of areas on the phone.
  if (!part) return go(settingsAt());
  const tab = tabOf(part);
  if (account && (tab === "Harnesses" || part === "Accounts")) return go(settingsAt("models", "provider", account));
  // A project's Git account or connection (`git:<id>`, `con:<id>`, ProjectParts.tsx): its own page under Integrations.
  const item = legacyItem(account);
  if (item) return go(settingsAt("integrations", ...item.slice(1)));
  go(settingsOfTab(part));
}

// A mic tapped before dictation is set: Voice's page "Transcription".
onDictationSetup(() => go(settingsAt("voice", "transcription")));
// Dictation with no model to clean up with: Models, whose section "Providers" holds the API providers.
onOpenProviders(() => go(settingsAt("models")));

/** The last address outside Settings: where "Back" at the list's head leads (Home when there is none). */
let outside: Place | null = null;

/** A Settings page (or a project's shipped settings): what leaving Settings steps back over. */
const inSettings = (p: Place): boolean => p.screen.kind === "settings-page" || p.screen.kind === "settings";

/** Where leaving Settings goes: the screen just before the Settings pages walked through, else the last address outside
 * Settings, else Home. One place for the Back's words and its move, so they never part. */
const leaveTarget = (): Place => beforeFlow(inSettings) ?? outside ?? { project: null, screen: { kind: "none" } };

/**
 * Leaves Settings for where the member was before (`leaveTarget`): the Settings pages walked through are stepped back over
 * at once when that place is the screen before them (the app's one Back, never a second entry for it), else it is written
 * over the pages, so Back from there never reopens Settings in a loop.
 */
export function leaveSettings(): void {
  closeTo(leaveTarget(), inSettings);
}

/** Where leaving Settings goes, by name, for its Back: "Back to Home". */
export function leaveWhere(): string {
  return placeLabel(leaveTarget(), liveNames);
}

const goTo: GoTo = (area, path = [], opts) => openSettings(area, path, opts);

/** The page's place as the router has it: `[area, ...path]`, or the parts of an address that names nothing. */
export function settingsPath(s: Screen): string[] {
  if (s.kind !== "settings-page") return [];
  if (s.unknown) return s.path ?? [];
  return s.area ? [s.area, ...(s.path ?? [])] : [];
}

/**
 * The areas other waves draw, made once (a new object would remount the page, #10284 note 7). Models, Voice and
 * Devices are U5-B's; Places (with its Cloud sandboxes), Integrations (with Git), Updates and Skills are U5-C's
 * (`placesArea`, `integrationsArea`, `updatesArea`, `skillsArea`). MCP servers have no area of their own: Integrations
 * (built-in and custom plugins) is the one place for CLIs, APIs and MCP servers, and `#/settings/mcp` opens it.
 */
let slots: Record<string, AreaDef> | undefined;
/**
 * Made on first use, then the one object every time: built while the modules load it would reach an area that is
 * still loading (Places and Updates import the shell back), so it waits for the first page or list that asks.
 */
export const settingsAreaSlots = (): Record<string, AreaDef> => (slots ??= {
  models: { Area: (p) => <ModelsArea path={p.path} go={p.go} />, title: modelsTitle, index: modelsIndex, says: modelsSays, waits: modelsWaits, up: modelsUp },
  voice: { Area: (p) => <VoiceArea path={p.path} go={p.go} />, title: voiceTitle, index: voiceIndex, says: voiceSays },
  devices: { Area: (p) => <DevicesArea path={p.path} go={p.go} />, title: devicesTitle, index: devicesIndex, says: devicesSays, waits: devicesWaits },
  notifications: { Area: (p) => <NotificationsArea path={p.path} go={p.go} />, title: notificationsTitle, index: notificationsIndex, says: notificationsSaysNow, up: () => [] },
  places: placesArea,
  integrations: integrationsArea,
  updates: updatesArea,
  skills: skillsArea,
  vault: vaultArea,
});

/** The areas' own titles, by area: what a Back to one of their pages says ("Back to Claude Code"), never its address's words. */
const OWN_TITLES: Readonly<Record<string, (path: string[]) => string>> = { general: generalTitle, memory: memoryTitle };
nameSettingsPages((area, path) => (settingsAreaSlots()[area]?.title ?? OWN_TITLES[area])?.(path) ?? "");

/** The list of areas as the sidebar's body on the desktop, the page at the address beside it. */
export function SettingsSide(): JSX.Element {
  const list = useSettings();
  return <SettingsAreaList at={settingsPath(place().screen)} go={goTo} leave={leaveSettings} areas={settingsAreaSlots()} settings={list() ?? []} />;
}

/**
 * The page at a Settings address: an area's page (`SettingsAt`) or a project's settings (one page, Settings 13). On the
 * phone `#/settings` is the list of areas, a root screen. The old page "New project" (`#/settings/projects/add`) is
 * kept as a way in: it becomes Settings' own address in place (so Back never returns to one that opens it again) and
 * opens New project's sheet over it.
 */
export function SettingsPlace(): JSX.Element {
  const m = useModel();
  const list = useSettings();
  const path = () => settingsPath(shownScreen());
  const project = () => (path()[0] === "projects" && path()[1] && path()[1] !== "add" ? path()[1]! : null);
  const projectSettings = createMemo(() => (list() ?? []).filter((s) => scopeOf(s) === "project"));
  // Back from a project's page: to the screen it was opened from (the project's own page, its menu), else the list of
  // areas. Shown on a desktop or an iPad only while the sidebar's own Back is not on screen (`wideBack`).
  const back = () => void goBack(settingsAt());
  const backWhere = () => placeLabel(shownPreviousPlace() ?? settingsAt(), liveNames);
  const adding = () => path()[0] === "projects" && path()[1] === "add" && path().length === 2;
  createEffect(adding, (add) => {
    // Only over Settings' own address: never over a move away still waiting on its thread (`useShown`).
    if (!add || untrack(place).screen.kind !== "settings-page") return;
    replacePlace(settingsAt());
    // Once the address has moved: a sheet open as it moves would close with it (K18).
    setTimeout(openNewProject, 0);
  });
  return (
    <div class={{ main: true, "us-main": true, mm: phone() }}>
      <Show when={path()[0] === "projects"} fallback={<SettingsAt path={path()} go={goTo} leave={leaveSettings} areas={settingsAreaSlots()} settings={list() ?? []} routed />}>
        <Show
          when={project()}
          keyed
          fallback={
            <Show when={!adding()}>
              <NotFoundPage />
            </Show>
          }
        >
          {(id) => {
            // Keyed on the project (the outer Show), never on its row: each of the row's updates is a new object, and a
            // keyed Show would draw the page again for it, dropping an open confirm, a sheet or what was typed.
            const row = createMemo(() => (path().length === 2 ? m.projects().find((p) => p.id === id) : undefined));
            return (
              <Show when={row()} fallback={<NotFoundPage />}>
                {(r) => <ProjectPage project={r()} settings={projectSettings()} back={back} backLabel={backWhere()} deskBack={wideBack()} onArchived={() => go(settingsAt(), { replace: true })} />}
              </Show>
            );
          }}
        </Show>
      </Show>
    </div>
  );
}

/** "Not found" as a page of its own, for a project's address that names nothing. */
function NotFoundPage(): JSX.Element {
  return (
    <Page title="Not found" layout="reading" class="us-page" back={() => void goBack(settingsAt())} backLabel={placeLabel(shownPreviousPlace() ?? settingsAt(), liveNames)} deskBack={wideBack()}>
      <SettingsNotFound go={goTo} />
    </Page>
  );
}

/**
 * What Settings keeps while the app runs: the last address outside it (for "Back" at the list's head), sign-in
 * links (`pill://sign-in/<account>` in a thread, and the hub's own while a sign-in waits on the member) opening the
 * account's page, and the sheets of Settings put away when the address changes.
 */
export function SettingsHost(): JSX.Element {
  createEffect(
    () => place(),
    (p) => {
      if (p.screen.kind !== "settings-page") outside = p;
    },
  );
  // An item a shipped part opened in place (a Git account, a connection) belongs to the page it was opened on: a
  // change of address puts it away, so no page comes back to a stale item with no way out (P1-2).
  // A move to another address closes it; a move to the same one (the place written again) does not.
  const placeHash = createMemo(() => hashOf(place()));
  createEffect(placeHash, () => closeDetail());
  signInLinks();
  onSettled(() => listenForSignIns());
  return null as unknown as JSX.Element;
}

/** `pill://sign-in/<account>`, the link a thread is given when it starts a sign-in: the account's page. */
function signInLinks() {
  onSettled(() => {
    const click = (e: MouseEvent) => {
      const a = (e.target as Element | null)?.closest?.("a[href^='pill://sign-in/']") as HTMLAnchorElement | null;
      if (!a) return;
      e.preventDefault();
      go(settingsAt("models", "provider", decodeURIComponent(a.getAttribute("href")!.slice("pill://sign-in/".length))));
    };
    document.addEventListener("click", click);
    return () => document.removeEventListener("click", click);
  });
}
