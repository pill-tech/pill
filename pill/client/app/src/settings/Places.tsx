// Places and Integrations in the system window, as board 10g draws them: a
// list a row a place (or a connection), its room or its last read on the
// right, a line under it when something needs saying (offline, full, a
// harness behind, signed out, in test), and the row opens to its details.
// A place is added, changed and removed here; a connection's reach (who may
// use it) is set on its row.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import { NumberInput, NumberInputControl, NumberInputDecrement, NumberInputGroup, NumberInputIncrement } from "@ui-sdk/solid/number-input";
import type { JSX } from "@solidjs/web";
import { isImeComposing } from "../kit/ime";
import { hasFeature } from "../features";
import type { Row } from "@pill/sync";
import { isMachine, reachOf } from "@pill/sync";
import { discussBrief, go, place as where } from "../route";
import type { Brief } from "../route";
import { asked, caughtUps, read, send, status, useHealth, useRow, useRows, useRowsIn, useRowsLoaded } from "../sync";
import { terminalOffered } from "../terminal/offered";
import { useModel } from "../model";
import { Ic, ProjectIcon, iso, ran, str } from "../ui";
import { HeldCount, Help, LChoice, LSwitch, LText, LWords, PressPill, SelectIn, Why, uid, useAct } from "./Form";
import { Making } from "../kit/Making";
import { countText } from "../kit/AtOnceStepper";
import type { Wrote } from "./Form";
import { UsedBy, useReachRows, usedByWords } from "./Reach";
import { accessTokens } from "./resourceReach";
import { LReachSection } from "./LReach";
import { NodeSpotlight } from "./NodeSpotlight";
import { NodeStorage } from "./NodeStorage";
import { machineAwayWord } from "./nodeStorageModel";
import { placeLane, sentValue, writeRow } from "./writeLane";
import { Cmd, Confirm, clock, since, useSecond } from "./Overlay";
import { plainWords } from "../shell/refusals";
import { standingLine } from "../shell/desktopStanding";
import { desktopStanding } from "../shell/Update";
import { LanSetup, PairBox, RelayControl, TailscaleSetup, connectionOf, defaultVia, lanReady } from "./Devices";
import { SandboxesArea, SandboxesSection, sandboxesIndex, sandboxesTitle, sandboxesUp, sandboxesWide } from "./Sandboxes";
import { IntegrationsPart, hostedAreas } from "./Integrations";
import { PlaceTargetPicker, useTargets } from "./PlaceTargetPicker";
import { showPlacePicker } from "../thread/execLocation";
import { useThisComputer } from "../thread/thisComputer";
import { hasUpdates, nodeVersion, takeUpdatesWanted, updatesLine } from "./Updates";
import { keptNumber, type LateRelease, PlaceAtOnceSends, stepOf, steppedFrom, StepPress } from "./atOnce";
import { runningOnPlace, waitingOnPlace } from "../queue/placeLoad";
import { IsolatedVmsRow } from "./IsolatedVms";
import { LActs, LDanger, LEmpty, LMore, LPage, LRow, LRows, LSection } from "./DetailParts";
import { MachineTelemetry } from "./MachineTelemetry";
import type { LMoreProps } from "./DetailParts";
import { phone } from "../kit/frame";
import { HUB_LABEL, awaySaid, awayWord as awayWordOf, hubLabel, machineHealth, placeState, seenLabel, slotsLabel, threadsLabel } from "./placesWords";
import { HostedSettings, leaveSettings, shared, titleOf } from "./areaPage";
import type { AreaDef, AreaProps, GoTo } from "./areaPage";
import { browserOnline, integrationRows, useCatalog, useMachines, usePlugins } from "./integrations/api";
import { eachMachine, entryOf, health as integrationHealth, pluginHealth, profileMachine, profilesSay, statusShort, withReason, backendsProfilesSay, foldBackends, unifiedChildrenOf, profilesNow } from "./integrations/catalog";
import { PermissionList } from "./PermissionRow";
import type { PermissionItem } from "./PermissionRow";
import { CUA_WORDS, PLACE_WORDS, leadLine, placeSays } from "../kit/permission";
import type { Machine, Place } from "../kit/permission";
import { accessLead, kitState, macOf, permissionRow } from "../cua/access";
import type { PermissionRowSays } from "../cua/access";
import { OUTSIDE, approvalOptions, approvalRule, remoteCommandsFacts, remoteCommandsOn, remoteCommandsSummary, remotePlaceName, remoteRules, remoteThreads, remoteWhat, ruleUse } from "./remoteCommands";
import type { RemoteRule } from "./remoteCommands";
import { MachineFolderAccess, WorkspaceFolderAccess } from "./FolderAccess";
import { inheritedMode, machineAccessValue } from "./folderAccess";
import type { FolderMode } from "./folderAccess";
import { knownVolumes } from "../files/Locations";
import "../design/r5b-ops.css";
import "../design/places2.css";
import { notFound } from "./shared";
import "../i18n/catalogs/en/fleet";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { Within, asPart } from "./Within";
import { factComma } from "./commas";

const hhmm = (at: number) => new Date(at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });

export function Kv(props: { k: string; children: JSX.Element }): JSX.Element {
  return (
    <div class="kv">
      <span class="kl">{props.k}</span>
      {props.children}
    </div>
  );
}

const KIND: Record<string, string> = { get here() { return t("settings.places.computer"); }, get vm() { return t("settings.places.virtualMachines"); }, get away() { return t("settings.places.anotherMachine"); } };
const WHEN_FULL: Record<string, string> = { get queue() { return t("settings.places.queue"); }, get next() { return t("settings.places.nextPlace"); }, get queue_then_next() { return t("settings.places.queueThenNextPlace"); } };
const PLACE_KIND: Record<string, string> = { get hub() { return t("settings.updates.hub"); }, get node() { return t("settingsInline.projectPage.machine"); } };
const MIN = 60_000;
/** The record's kind (hub or node); a place from before kinds counts by where it is, and any other kind as a node. */
const kindOf = (p: Row) => (str(p.kind) === "hub" || (!str(p.kind) && p.where === "here") ? "hub" : "node");
const opts = (r: Record<string, string>) => Object.entries(r).map(([value, name]) => ({ value, name }));

const HELP = {
  get on() { return t("settings.places.offNoNewWorkStarts"); },
  get atOnce() { return t("settings.places.howManyThreadsRunHere"); },
  get whenFull() { return t("settings.places.whatNewWorkDoesWhen"); },
  get idle() { return t("settings.places.howLongFinishedThreadStays"); },
};

/**
 * A place's At once, at its "Work" row's end (the Roles page's stepper): − and + step it, kept on release; typed, kept
 * on leaving it or Enter. Each number is sent against the place as it is then (`place.update`), one at a time, and only
 * At once itself moving on elsewhere mid-edit is a conflict. Drawn on a machine's page and on a place's page alike.
 */
function AtOnceRow(props: { place: Row; name: string }): JSX.Element {
  const panel = uid("ao");
  const place = (): Row | undefined => props.place;
  /** The place runs this many threads at once. A memo: the field is drawn again only when this number changes, never
   * when something else on the place does (what is typed there stays). */
  const cap = createMemo(() => Number(place()?.at_once ?? 0));
  const ao = useAct(() => t("settingsInline.form.notChanged"));
  /** The place as it was when At once was focused or typed in. Only its At once moving on since is a conflict: a
   * rename on the row (which renames the place the hub made for the node) or any other change to the place is not. */
  let editFrom: Row | undefined;
  /** Something was typed since the edit began or the last step. */
  let typed = false;
  /** The numbers out to the hub (`settings/atOnce.ts`, `PlaceAtOnceSends`): one `place.update` at a time, the latest
   * step held behind it and sent once its echo is in (in the place's lane, writeLane.ts, which sends it against the row
   * only once the row holds the lane's last write). */
  const sends = new PlaceAtOnceSends(cap());
  /** The place's revision, as the device draws it. */
  const rowRev = createMemo(() => Number(place()?.rev ?? 0) || 0);
  /** The number this row means now: held, else sent, else the place's. */
  const meant = () => sends.meant(cap());
  let field: HTMLInputElement | undefined;
  /** What the stepper shows while it is stepped or typed in: the place's own again whenever that moves elsewhere. */
  const [shown, setShown] = createSignal<number | null>(cap(), { ownedWrite: true });
  /** A typed number refused, or an edit Escape dropped: ui-sdk's own commit of it changes nothing. */
  let refused = false;
  let dropping = false;
  /** The tap or press-less click `changeCap` kept at once: ui-sdk's commit in that same event is dropped. */
  let keptOn: Event | undefined;
  /** The number the press under way began from was typed, and not yet sent. */
  let overTyped = false;
  /** A − or + whose release was heard late: a tap is its first step alone. A swipe or a slide off it is none: the number
   * from before it is shown again, and one typed there is sent on leaving the field, as if never stepped. */
  const keepLate = ({ value, cancelled }: LateRelease) => {
    setShown(value);
    const pl = place();
    if (!pl || value === null || value === meant()) return;
    if (cancelled && overTyped && editFrom) typed = true;
    else sendCap(pl, value);
  };
  const press = new StepPress(keepLate);
  /** Sends a number kept here, against the place as it is now: the hub still refuses one that moves on before this
   * reaches it, and then the field shows the place's own again. One at a time: while one is out, the latest waits. */
  const sendCap = (pl: Row, v: number) => {
    ao.setWhy("");
    const mark = sends.send(v);
    if (!mark) return;
    // In the place's lane with its other rows (writeLane.ts): sent against the row once it holds the lane's last write.
    void writeRow(placeLane(str(pl.id)), () => place() ?? pl, { at_once: v }, async (c, against) => ({ ok: await ao.act("place.update", { place: str(pl.id), ...c }, against ? { kind: "place", row: against } : undefined), rev: ao.rev() })).then((out) => {
      const was = sends.answered(mark, !!out?.ok, out?.rev);
      if (was === "refused") {
        press.dropped();
        return void setShown(cap());
      }
      // Answered: its echo may be in already (the row at or past the revision it was applied at).
      if (was === "answered") seen(cap(), rowRev());
    });
  };
  /** At once as the place stands (`c`, at revision `r`): seen on each change of either, and once the send out answers. */
  const seen = (c: number, r: number) => {
    const s = sends.seen(c, r);
    // Its own number not back yet: only an edit begun before it moves on to it, as its echo would.
    if (s.kind === "ahead") {
      if (editFrom && Number(editFrom.at_once ?? 0) !== c) editFrom = place();
      return;
    }
    if (s.kind === "same") return;
    const own = s.kind === "echo";
    // A step held behind its own send goes now, against the row its echo brought. Moved elsewhere instead, it is
    // dropped and that is said.
    const pl = place();
    if (s.kind === "echo") {
      if (s.send !== undefined && pl) sendCap(pl, s.send);
    } else {
      press.dropped();
      setShown(c);
      if (s.dropped) ao.setWhy(t("settingsInline.settings.changedElsewhereTryAgain"));
    }
    // Its own echo leaves the field as it is: it already shows that number or one stepped or typed since, and a press
    // or a key still down when the echo lands keeps its step (ui-sdk keeps nothing on release from a field put back
    // under it).
    if (!editFrom || Number(editFrom.at_once ?? 0) === c) return;
    editFrom = place();
    // What was typed after its own send went is kept: sent on leaving the field, against the row its echo brought.
    if (own) return;
    if (typed) ao.setWhy(t("settingsInline.settings.changedElsewhereTryAgain"));
    typed = false;
  };
  // At once changed elsewhere mid-edit: the field shows the new one, and the edit starts again from it (so typing the
  // old number back is sent, not taken as no change). What was typed is gone, and that is said. The revision is read
  // too: its own number's echo is the row reaching the revision its write was applied at, often with no new number.
  createEffect(
    () => [cap(), rowRev()] as const,
    ([c, r]) => seen(c, r),
  );
  /** The stepper's value as it moves. A typed number is kept by `setTyped`, never by ui-sdk's commit (which clamps
   * it, and skips a number typed back after it moved elsewhere): what ui-sdk would make of a refused one is dropped. */
  const changeCap = (next: number | null, d: { reason: string; event?: Event; cancel: () => void }) => {
    if (dropping || (refused && d.reason === "input-commit")) return d.cancel();
    if (d.reason === "input-change" || d.reason === "input-commit") return void setShown(next);
    refused = false;
    // A press or a step key. Home and End move the caret, never At once (ui-sdk would set 1 or 999).
    const step = stepOf(d.reason, d.event as KeyboardEvent | undefined);
    if (d.reason === "step-key" && step === 0) return d.cancel();
    // The step takes the text as its start, so leaving the field never sends it again.
    const wasTyped = typed;
    typed = false;
    // ui-sdk steps from the text: from an empty field, 0, 1000 or 1.5 it would keep its own clamp (1 or 999). From
    // text this would not keep, the step starts from the number this row means, and is kept at once.
    const start = keptNumber(field?.value ?? "");
    if (start === null) {
      d.cancel();
      const from = meant();
      const n = steppedFrom(from, step);
      if (press.stepped(d.event, from, n, true)) overTyped = false;
      setShown(n);
      ao.setWhy("");
      const pl = place();
      if (pl && n !== from) sendCap(pl, n);
      return;
    }
    if (press.stepped(d.event, start, next)) overTyped = wasTyped;
    setShown(next);
    // A finger's or a pen's tap steps on its release, and a click with no press behind it (a key on − or +, a screen
    // reader, `.click()`) steps as it lands: ui-sdk commits in that same event, before this number reaches its value,
    // and would keep nothing, or, after typing, the typed number. Kept here at once instead, and that commit dropped.
    const pressed = d.reason === "increment-press" || d.reason === "decrement-press";
    if (!pressed || (d.event?.type !== "pointerup" && d.event?.type !== "click")) return;
    keptOn = d.event;
    const pl = place();
    if (pl && next !== null && next !== meant()) sendCap(pl, next);
  };
  /** A − or + press, or an arrow key, kept when it ends (a tap or a click with no press is kept by `changeCap`).
   * Typing is `setTyped`'s. */
  const setStep = (v: number | null, d: { reason: string; event?: Event }) => {
    const kept = d.event !== undefined && d.event === keptOn;
    keptOn = undefined;
    if (kept || d.reason === "input-change" || d.reason === "input-commit" || dropping) return;
    const late = press.ended(d.event);
    if (late) return keepLate(late);
    const pl = place();
    if (!pl || v === null) return void setShown(meant());
    if (v !== meant()) sendCap(pl, v);
  };
  /** At once typed, on leaving the field or Enter (before ui-sdk's own commit): sent when something was typed and it is
   * not the number this row means (`meant()`: held, else sent, else the place's). Empty, out of range or not whole, the
   * field shows `meant()` again, so a step sent or held and not back yet stays; At once changed elsewhere since the edit
   * began, it shows the place's own (`cap()`) and says so. A step is never sent again from here. */
  const setTyped = (el: HTMLInputElement) => {
    if (dropping) return;
    const began = editFrom;
    editFrom = undefined;
    const wasTyped = typed;
    typed = false;
    const pl = place();
    if (!wasTyped || !pl) return;
    if (began && Number(began.at_once ?? 0) !== cap()) {
      setShown(cap());
      return ao.setWhy(t("settingsInline.settings.changedElsewhereTryAgain"));
    }
    const raw = el.value.trim();
    if (raw === "") return void setShown(meant());
    const v = keptNumber(raw);
    if (v === null) {
      refused = true;
      // The number this row means: a step sent and not back yet stays (its own echo leaves the field as it is).
      setShown(meant());
      return ao.setWhy(t("settings.places.wholeNumber1999"));
    }
    setShown(v);
    if (v !== meant()) sendCap(pl, v);
  };
  return (
    <li class="pao us-why">
      <div class="us-row">
        <LWords name={t("settings.places.once")} nameId={`${panel}-a`} />
        <span class="us-row-e">
          {/* The Roles page's stepper: − and + step it, kept on release; typed, kept on leaving it or Enter. */}
          <NumberInput class="nst" value={shown()} min={1} max={999} onValueChange={changeCap} onValueCommit={setStep}>
            <NumberInputGroup class="nst-g">
              <NumberInputDecrement class="nst-b" onPointerDown={(e: PointerEvent) => press.pressed(e)} aria-label={t("settings.places.fewerThreadsOnce", { name: props.name })}>
                <Ic i="i-minus" class="u-ic" />
              </NumberInputDecrement>
              <NumberInputControl
                class="num"
                aria-labelledby={`${panel}-a`}
                ref={(el: HTMLInputElement) => (field = el)}
                onFocus={() => ((editFrom = place()), (refused = false))}
                // Typing starts the edit too: a field focused without a focus event still keeps its row.
                onInput={() => ((editFrom ??= place()), (typed = true), (refused = false), ao.setWhy(""))}
                onFocusOut={(e) => setTyped(e.currentTarget)}
                onKeyDown={(e) => {
                  if (isImeComposing(e)) return;
                  if (e.key === "Enter") e.currentTarget.blur();
                  // Home and End move the caret, as in any text field (Shift selects), never At once.
                  if ((e.key === "Home" || e.key === "End") && !e.altKey && !e.ctrlKey && !e.metaKey) {
                    e.preventDefault();
                    const el = e.currentTarget;
                    const at = e.key === "Home" ? 0 : el.value.length;
                    const anchor = (el.selectionDirection === "backward" ? el.selectionEnd : el.selectionStart) ?? at;
                    if (e.shiftKey) el.setSelectionRange(Math.min(anchor, at), Math.max(anchor, at), at < anchor ? "backward" : "forward");
                    else el.setSelectionRange(at, at);
                    return;
                  }
                  if (e.key !== "Escape") return;
                  e.stopPropagation();
                  editFrom = undefined;
                  typed = false;
                  refused = false;
                  setShown(meant());
                  ao.setWhy("");
                  // Leaving the field commits what is typed: dropped, as Escape asks.
                  dropping = true;
                  try {
                    e.currentTarget.blur();
                  } finally {
                    dropping = false;
                  }
                }}
              />
              {/* Under a finger, at rest, its number is drawn here, centred between the buttons. */}
              <span class="nst-v" aria-hidden="true">
                {shown() === null ? "" : countText(shown()!)}
              </span>
              <NumberInputIncrement class="nst-b" onPointerDown={(e: PointerEvent) => press.pressed(e)} aria-label={t("settings.places.moreThreadsOnce", { name: props.name })}>
                <Ic i="i-plus" class="u-ic" />
              </NumberInputIncrement>
            </NumberInputGroup>
          </NumberInput>
        </span>
      </div>
      <Why why={ao.why()} />
    </li>
  );
}

/** Idle timeout as typed: blank for the place's own way, else a whole number of minutes, at most a week. */
export function idleCheck(v: string): string {
  if (!v) return "";
  const n = Number(v);
  return Number.isInteger(n) && n >= 1 && n <= 10080 ? "" : t("settings.places.enterWholeNumberMinutesLeave");
}

/** A change to one place, or what to change read from the place as it is when the change goes (null: nothing). */
type PlaceChange = Record<string, unknown> | ((place: Row) => Record<string, unknown> | null);

/**
 * Changes to one place from the rows of a page (`place.update`): `true` once one holds, else the refusal's words. Every
 * row of every page that writes a place goes in that place's one lane (writeLane.ts: Work, At once, On, Access), one
 * at a time, read from the place as the device holds it when it goes, and sent against that row only once the row holds
 * the lane's last write that held (by the revision the hub applied it at). So two rows changed in quick succession, or
 * a count stepped faster than its echo, are never refused by their own page, while a change made elsewhere still is.
 * `up`: the page's own act, when the page says its refusals itself (a place's On). `onHeld`: told the revision a change
 * that held was applied at, inside the lane, before the next write in it reads the place (a When full a wait reads).
 */
function usePlacePatch(up = useAct(() => t("settingsInline.form.notChanged"))) {
  return async (place: () => Row, change: PlaceChange, onHeld?: (rev: number) => void): Promise<Wrote> => {
    const id = str(place().id);
    const out = await writeRow(
      placeLane(id),
      place,
      change,
      async (said, against) => {
        const ok = await up.act("place.update", { place: id, ...said }, against ? { kind: "place", row: against } : undefined);
        return { ok, rev: up.rev() };
      },
      onHeld,
    );
    return out === null || out.ok || up.why() || false;
  };
}

/**
 * A place's "Work", every row set right here and held at once (7.12, A page is a ledger): its own name where it has one
 * apart from its machine's (`named`), On while a machine's place is switched off (`offOn`; else the machine's State
 * pauses and turns it off), At once, When full (and how long it waits first) and Idle timeout.
 */
function PlaceWork(props: { place: Row; name: string; named?: boolean; offOn?: boolean }): JSX.Element {
  const p = () => props.place;
  const patch = usePlacePatch();
  const when = () => (p().when_full ?? {}) as Row;
  const then = () => str(when().then) || "queue";
  const wait = () => Number(when().minutes ?? 10) || 10;
  const waitOf = (pl: Row) => Number(((pl.when_full ?? {}) as Row).minutes ?? 10) || 10;
  // The When full this page sent last, read in the row's stead until the row reaches the revision it was applied at: a
  // wait stepped after it is read against it, so it never sets "Queue, then next place" back over the choice just made.
  const sentThen = sentValue<string>();
  const thenOf = (pl: Row) => sentThen.read(Number(pl.rev ?? 0), str(((pl.when_full ?? {}) as Row).then) || "queue");
  const thenUp = useAct(() => t("settingsInline.form.notChanged"));
  const patchThen = usePlacePatch(thenUp);
  // Held inside the lane (`onHeld`): a wait already queued behind the choice reads it, never the row it was made over.
  const setThen = (v: string): Promise<Wrote> =>
    patchThen(p, (pl) => ({ when_full: v === "queue_then_next" ? { then: v, minutes: waitOf(pl) } : { then: v } }), (rev) => sentThen.held(rev, v));
  const idle = () => (p().keeps_idle ? String(Math.round(Number(p().keeps_idle) / MIN)) : "");
  return (
    <LSection find="Work" name={t("settingsInline.places.work")}>
      <LRows>
        <Show when={props.named}>
          <LText find="Place name" name={t("settings.places.placeName")} value={str(p().name)} check={(v) => (v ? "" : t("settings.places.giveName"))} onSave={(v) => patch(p, { name: v })} />
        </Show>
        <Show when={props.offOn && p().state === "off"}>
          <LSwitch find="On" name={t("settings.places.on")} checked={false} help={HELP.on} refused={t("settingsInline.form.notChanged")} onChange={(v) => (v ? patch(p, { state: "on" }) : true)} />
        </Show>
        <AtOnceRow place={p()} name={props.name} />
        <LChoice
          find="When full" name={t("settings.places.whenFull")}
          value={then()}
          options={opts(WHEN_FULL)}
          help={HELP.whenFull}
          refused={t("settingsInline.form.notChanged")}
          onChange={setThen}
        />
        <Show when={then() === "queue_then_next"}>
          <HeldCount name={t("settings.places.waitMinutes")} saved={wait()} min={1} max={1440} write={(n) => patch(p, (pl) => (thenOf(pl) === "queue_then_next" ? { when_full: { then: "queue_then_next", minutes: n } } : null))} />
        </Show>
        <LText
          find="Idle timeout (min)" name={t("settings.places.idleTimeoutMin")}
          value={idle()}
          placeholder={t("settings.places.optional")}
          help={HELP.idle}
          check={idleCheck}
          onSave={(v) => (v ? patch(p, { keeps_idle: Number(v) * MIN }) : p().keeps_idle ? patch(p, { clear_keeps_idle: true }) : true)}
        />
      </LRows>
    </LSection>
  );
}

/** The paired nodes no place stands for: a node a place runs on (`place.node`) is that place's row, never its own. */
export function unlinked(places: Row[], nodes: Row[]): Row[] {
  const linked = new Set(places.map((p) => str(p.node)).filter(Boolean));
  return nodes.filter((n) => !n.revoked && !linked.has(str(n.id)));
}

// ------------------------------------------------------------ Places: the hub, its nodes, its sandbox providers

type NodeState = "running" | "paused" | "off";
const stateOf = (n: Row): NodeState => (n.state === "paused" || n.state === "off" ? n.state : "running");
const STATE_WORD: Record<NodeState, string> = { get running() { return t("settingsInline.projectPage.running"); }, get paused() { return t("settingsInline.projectPage.paused"); }, get off() { return t("settingsInline.advancedWords.off"); } };
const osIcon = (os: string) => (/mac/i.test(os) ? "i-laptop" : "i-server");

// Asked first only where it stops running work: a node turned off with threads on it, and the hub turned off
// (it starts again only on its own machine). Pausing loses nothing and is undone with Resume, so it is done at once.
type Ask = { kind: "off"; node: string } | { kind: "huboff" };

export function PlacesArea(props: AreaProps): JSX.Element {
  const m = useModel();
  const health = useHealth();
  // In with no network too, over a copy kept from before: what waits on the machines' rows is drawn there as well.
  const { rows: nodeRows, loaded: nodeRowsLoaded } = useRowsIn("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const running = useRows("thread", () => ({ kind: "thread", where: { state: "running" } }));
  // The standing approvals for remote commands, every machine's: each machine's row counts its own.
  const ruleRows = useRows("rule", () => ({ kind: "rule", where: { state: "active" } }));
  const remote = createMemo(() => remoteRules(ruleRows()));
  const now = useSecond();
  const ws = () => m.workspace();
  // Machines only: a node a sandbox provider started takes that provider's runs and is shown under it.
  const nodes = createMemo(() => nodeRows().filter(isMachine));
  const targets = useTargets();
  const localId = () => str(ws()?.local_node);
  const local = () => nodes().find((n) => n.id === localId());
  const hubUp = () => str(ws()?.hub_state || "running") === "running";
  /** The hub's machine runs a node that is not off. */
  const hasLocal = () => !!local() && stateOf(local()!) !== "off";
  const withMachine = () => !!local() && stateOf(local()!) === "running";
  const host = () => (ws()?.hub_host ?? {}) as Row;
  const hostName = () => hubLabel(str(host().name) || str(local()?.name));
  /** A machine as Places names it everywhere but its own Name field: the hub's own by `hubLabel` (UX-24). */
  const machineName = (n: Row | null | undefined) => (n && str(n.id) === localId() ? hubLabel(str(n.name)) : str(n?.name));
  /** The host as "on <host>" names it, or null while it has no name a person chose (never "the hub on Pill hub"). */
  const onHost = (h: string) => (h === HUB_LABEL() ? null : h);
  const healthOf = (n: Row) => machineHealth(health(), n);
  const online = (n: Row) => healthOf(n)?.up === true;
  // Every online machine's drives are read while Places is open, so each row below says them without its page opened.
  usePreloadVolumes(() => nodes().filter(online).map((n) => str(n.id)));
  const fileAccessOf = (n: Row): NodeFileAccess => ({ online: online(n), away: awayWord(n), vols: volumesSeen().get(str(n.id)), loading: volumesLoading().has(str(n.id)) });
  const threadsOn = (n: Row) => running().filter((t) => t.node === n.id);
  /** Its running threads, as the synced rows have them (the hub's health has no count of its own). */
  const busyOn = (n: Row) => threadsOn(n).length;
  const awayWord = (n: Row) => awayWordOf(healthOf(n));
  const shownState = (n: Row) => (!online(n) ? awaySaid(awayWord(n)) : !hubUp() && stateOf(n) === "running" ? t("settingsInline.projectPage.paused") : STATE_WORD[stateOf(n)]);
  /** A machine's remote commands, fact by fact: On or Off, its standing approvals counted, and its connection. */
  const remoteFacts = (n: Row) => remoteCommandsFacts(n, online(n), remote().filter((r) => r.node === str(n.id)).length, awayWord(n));
  const beat = (n: Row) => {
    const h = healthOf(n);
    if (online(n)) return h?.beat_at ? since(Number(h.beat_at), now()) : "";
    const seen = Number(h?.away_since ?? h?.beat_at ?? n.last_seen ?? 0);
    return seen ? t("settings.places.awaySeen", { away: awaySaid(awayWord(n)), since: since(seen, now()) }) : awaySaid(awayWord(n));
  };
  const linkedPlace = (n: Row) => m.places().find((p) => str(p.node) === n.id);
  const reachNames = useReachRows().name;
  /** A machine's own reach (its place's; with none, everywhere) and its Isolated VM's own, if it sets one. */
  const machineReach = (n: Row) => reachOf(linkedPlace(n));
  const vmOwnReach = (n: Row) => (n.vm_reach ? reachOf({ reach: n.vm_reach } as Row) : null);
  /** Its row's access tokens in the list (`accessTokens`): none while the machine and its VM reach everywhere. */
  const Access = (p: { n: Row }) => (
    <>
      {accessTokens(machineReach(p.n), vmOwnReach(p.n), (r) => usedByWords(r, reachNames)).map((one) => (
        <span class="pacc" data-acc={one.kind} title={t(one.kind === "vm" ? "settings.places.isolatedVmAccess.yes" : "settings.places.isolatedVmAccess.no", { words: one.words })}>
          <Ic i={one.kind === "vm" ? "i-shield" : "i-users"} class="ic s" />
          <span class="sr">{one.kind === "vm" ? "" : t("settings.places.accessIs")}</span>
          <span class="pacc-t">{one.words}</span>
        </span>
      ))}
    </>
  );
  const moving = () => (ws()?.hub_move as Row | null | undefined) ?? null;
  const movingTo = () => {
    const mv = moving();
    if (!mv) return "";
    const d = (mv.dest ?? {}) as Row;
    if (d.kind === "node") return str(nodes().find((n) => n.id === d.node)?.name) || t("settingsInline.places.machine");
    return str(mv.to) || t("settings.places.newMachine");
  };

  const [ask, setAsk] = createSignal<Ask | null>(null);
  const cf = useAct(() => t("settingsInline.form.notChanged"));
  const row = useAct(() => t("settingsInline.form.notChanged"));

  // ---------------------------------------------------------- confirmations
  const askNode = () => {
    const a = ask();
    return a && a.kind === "off" ? (nodes().find((n) => n.id === a.node) ?? null) : null;
  };
  const affected = () => [...(local() && stateOf(local()!) === "running" ? [local()!] : []), ...nodes().filter((n) => n.id !== localId() && online(n) && stateOf(n) === "running")];
  const confirmText = (): { title: string; lead: string; ok: string } => {
    const a = ask();
    if (!a) return { title: "", lead: "", ok: "" };
    if (a.kind === "off") {
      const n = askNode();
      const name = machineName(n);
      const k = n ? busyOn(n) : 0;
      const tail = n?.id !== localId() ? "" : onHost(name) ? t("settings.places.hubKeepsRunningOn", { name }) : t("settings.places.hubKeepsRunning");
      return { title: t("settings.places.turnOff", { name }), lead: t(k === 1 ? "settings.places.runningThreadStopsNowTurn.one" : "settings.places.runningThreadStopsNowTurn.many", { n: k, tail }), ok: t("settings.places.turnOff2") };
    }
    const back = onHost(hostName()) ? t("settings.places.hubStartsOn", { host: hostName() }) : t("settings.places.hubStartsOwn");
    return { title: t("settings.places.turnOffHub"), lead: t(withMachine() ? "settings.places.hubOffPausesOwn" : "settings.places.hubOffPauses", { back }), ok: t("settings.places.turnOffHub2") };
  };
  const confirm = async () => {
    const a = ask();
    if (!a) return;
    let ok = false;
    if (a.kind === "huboff") ok = await cf.act("workspace.turn_off_hub", {});
    else if (a.node === localId()) ok = await cf.act("node.disable_on_hub", { mode: "off" });
    else ok = await cf.act("node.turn_off", { node: a.node });
    if (ok) setAsk(null);
  };
  /** Pausing: done at once, Resume undoes it. */
  const pause = (id: string) => void row.act(id === localId() ? "node.disable_on_hub" : "node.pause", id === localId() ? { mode: "pause" } : { node: id });
  /** Turning off: asked first only while threads run there. */
  const turnOff = (n: Row) => {
    const id = str(n.id);
    if (busyOn(n)) return setAsk({ kind: "off", node: id });
    void row.act(id === localId() ? "node.disable_on_hub" : "node.turn_off", id === localId() ? { mode: "off" } : { node: id });
  };

  // ---------------------------------------------------------- the hub
  const hubActs = (noOff?: boolean) => (
    <Show
      when={hubUp()}
      fallback={
        <button type="button" class="u-btn pri" disabled={row.busy()} onClick={() => void row.act("workspace.resume_hub", {})}>
          <Ic i="i-play" class="u-ic" />
          {t("settings.places.resumeHub")}
        </button>
      }
    >
      <button type="button" class="u-btn" onClick={() => void row.act("workspace.pause_hub", {})}>
        <Ic i="i-pause" class="u-ic" />
        {t("settings.places.pauseHub")}
      </button>
      <Show when={!noOff}>
        <button type="button" class="u-btn" onClick={() => setAsk({ kind: "huboff" })}>
          <Ic i="i-power" class="u-ic" />
          {t("settings.places.turnOffHub2")}
        </button>
      </Show>
    </Show>
  );
  const localActs = () => {
    const n = local()!;
    if (!hubUp()) return <span class="q">{t("settings.places.waitsHub")}</span>;
    return (
      <>
        <Show
          when={stateOf(n) === "running"}
          fallback={
            <button type="button" class="u-btn" disabled={row.busy()} onClick={() => void row.act("node.enable_on_hub", {})}>
              <Ic i="i-play" class="u-ic" />
              {t("settings.places.resumeMachine")}
            </button>
          }
        >
          <button type="button" class="u-btn" onClick={() => pause(str(n.id))}>
            <Ic i="i-pause" class="u-ic" />
            {t("settings.places.pauseMachine")}
          </button>
        </Show>
        <button type="button" class="u-btn" onClick={() => turnOff(n)}>
          <Ic i="i-power" class="u-ic" />
          {t("settings.places.turnOffMachine")}
        </button>
      </>
    );
  };


  // ---------------------------------------------------------- a node's row
  // Its buttons stay the same elements while the row's heartbeat changes it, so focus stays where it is. None while it
  // is offline or the hub is paused: its State says so, once.
  const NodeActs = (p: { n: Row; noOff?: boolean }) => {
    const name = () => machineName(p.n);
    const id = () => str(p.n.id);
    const s = () => stateOf(p.n);
    return (
      <Show when={online(p.n) && hubUp()}>
        <Show when={s() === "running"}>
          <button type="button" class="u-btn" aria-label={t("settings.places.pause", { name: name() })} onClick={() => pause(id())}>
            <Ic i="i-pause" class="ic s" />
            {t("settingsInline.projectPage.pause2")}
          </button>
        </Show>
        <Show when={s() !== "running"}>
          <button type="button" class="u-btn" aria-label={t(s() === "off" ? "settings.places.turn.yes" : "settings.places.turn.no", { name: name() })} disabled={row.busy()} onClick={() => void row.act(id() === localId() ? "node.enable_on_hub" : "node.resume", id() === localId() ? {} : { node: id() })}>
            <Ic i="i-play" class="ic s" />
            {s() === "off" ? t("settingsInline.projectPage.turn") : t("settings.updates.resume")}
          </button>
        </Show>
        <Show when={s() !== "off" && !p.noOff}>
          <button type="button" class="u-btn" aria-label={t("settings.places.turnOff3", { name: name() })} onClick={() => turnOff(p.n)}>
            <Ic i="i-power" class="ic s" />
            {t("settings.places.turnOff2")}
          </button>
        </Show>
      </Show>
    );
  };
  /**
   * A machine's quick actions behind its row's More, on every frame (#19458, "detail page and a menu"): the same ones
   * NodeActs draws on the machine's own page, Turn off last in the fault colour, through the same confirm. None while
   * it is offline or the hub is paused: the row then only opens its page.
   */
  const nodeMore = (n: Row): LMoreProps | undefined => {
    if (!online(n) || !hubUp()) return undefined;
    const id = str(n.id);
    const s = stateOf(n);
    const items = [
      s === "running" ? { value: "pause", label: t("settingsInline.projectPage.pause2") } : { value: "on", label: s === "off" ? t("settingsInline.projectPage.turn") : t("settings.updates.resume"), disabled: row.busy() },
      ...(s !== "off" ? ["-" as const, { value: "off", label: t("settings.places.turnOff2"), danger: true }] : []),
    ];
    return {
      label: t("settings.places.more", { machineName: machineName(n) }),
      items,
      onSelect: (v) => {
        if (v === "pause") return pause(id);
        if (v === "off") return turnOff(n);
        if (v === "on") void row.act(id === localId() ? "node.enable_on_hub" : "node.resume", id === localId() ? {} : { node: id });
      },
    };
  };
  const NodeRow = (p: { n: Row; page?: boolean }) => {
    const n = () => p.n;
    const panel = uid("nd");
    const rn = useAct(() => t("settings.devices.notRenamed"));
    const patchPlace = usePlacePatch();
    const place = () => linkedPlace(n());
    /** The node's place runs this many threads at once (0: no place says). A memo: the At once field is drawn again
     * only when this number changes, never when something else on the place does (what is typed there stays). */
    const cap = createMemo(() => Number(place()?.at_once ?? 0));
    /** What runs there: at its place, as the hub counts it against the cap (a top-level assistant main thread takes
     * none of it, `runningOnPlace`); else on the node. */
    const busy = () => {
      const pl = place();
      return pl ? runningOnPlace(running(), str(pl.id), str(ws()?.assistant_thread) || null) : busyOn(n());
    };
    /** Its Threads, one model on its row and its page (`threadsLabel`): its place switched off takes none ("Off", its
     * State still the machine's own); an offline or off node says nothing; else "3 of 48 active". */
    const threadsCell = () => threadsLabel({ placeOff: place()?.state === "off", up: online(n()) && stateOf(n()) !== "off", busy: busy(), cap: cap() });
    /** The same on a line with no column over it to name it (the phone's row, an iPad's): "Off" beside a machine that says
     * Running would be the machine's. */
    const threadsAlone = () => (threadsCell() === t("fleet.placesWords.off") ? t("settings.places.threadsOff") : threadsCell());
    /** Its name in the list: the hub's own machine by "Pill hub" while its name is only a container's hostname. */
    const shownName = () => machineName(n());
    /** Its system, or nothing when it never said (the row then has no System at all). The node row alone says it: a
     * health place carries no `os` (`PlaceHealth`, proto client.rs). */
    const osOf = () => str(n().os);
    // The phone's row (#19458): the whole row opens the node's page, one aligned block: its system's mark, the name
    // (and Hub) over what it runs, its version, its threads and its heartbeat, its state at the end; its quick acts
    // behind a More beside the row, or a chevron while it has none. No dots between the facts: room parts them.
    const phoneRow = () => {
      const more = () => nodeMore(n());
      const phoneBeat = () => (online(n()) ? beat(n()) : seenLabel(beat(n())));
      return (
        <li class={online(n()) && stateOf(n()) !== "off" ? "ndr ndr-p" : "ndr ndr-p is-off"} data-node={str(n().id)}>
          <div class="pnm pnm-p">
            {/* No label of its own: a screen reader hears the row's words in order, its facts and its state with its name. */}
            <button type="button" class="an" onClick={() => props.go("places", [str(n().id)])}>
              <Ic i={osIcon(osOf())} class="ic pnm-ic" />
              <span class="pnm-t">
                <span class="pnm-h">
                  <span class="one">
                    <bdi>{shownName()}</bdi>
                  </span>
                  <Show when={n().id === localId()}>
                    <span class="ptag">{t("settings.updates.hub")}</span>
                  </Show>
                </span>
                <span class="q pmeta">
                  <Show when={osOf()}>
                    <span>
                      <bdi>{osOf()}</bdi>
                    </span>
                  </Show>
                  <Show when={nodeVersion(str(n().id))}>
                    <span class="num pver pfv" title={nodeVersion(str(n().id))}>
                      <bdi>{nodeVersion(str(n().id))}</bdi>
                    </span>
                  </Show>
                  <Show when={threadsAlone()}>
                    <span class="num">
                      <bdi>{threadsAlone()}</bdi>
                    </span>
                  </Show>
                  <Access n={n()} />
                  {/* Away, its state is at the row's end: here only when it was last seen. */}
                  <Show when={phoneBeat()}>
                    <span class="num">
                      <bdi>{phoneBeat()}</bdi>
                    </span>
                  </Show>
                </span>
              </span>
              <span class="pst-w">{shownState(n())}</span>
              <Show when={!more()}>
                <Ic i="i-chev" class="ic s cv" />
              </Show>
            </button>
            <Show when={more()}>{(mo) => <LMore {...mo()} />}</Show>
          </div>
        </li>
      );
    };
    // The list's row (UX-06): the name opens the node's page (`#/settings/places/<node>`), its quick acts stay on the
    // row. A row of the list, never a table's: its facts each say their own name (Threads, Heartbeat, State), the
    // columns line up across the rows (a subgrid of the list), and the name wraps rather than being cut. Narrow, the
    // facts go under the name and the acts under those.
    if (!p.page)
      return (
        <Show when={!phone()} fallback={phoneRow()}>
          <li class={online(n()) && stateOf(n()) !== "off" ? "ndr" : "ndr is-off"} data-node={str(n().id)}>
            <div class="pnm">
              {/* One button is the machine's whole identity: its system's mark, its name (and Hub) over what it runs. A
                  finger's 44 then grows the block round both lines, never a gap between the name and its system. Its
                  facts are its description, so a screen reader still hears them after the name (and Hub) and state. */}
              <button
                type="button"
                class="an pnm-in"
                aria-label={t(n().id === localId() ? "settings.places.hub.yes" : "settings.places.hub.no", { shownName: shownName(), shownState: shownState(n()) })}
                aria-describedby={`${panel}-m`}
                onClick={() => props.go("places", [str(n().id)])}
              >
                <Ic i={osIcon(osOf())} />
                <span class="pnm-t">
                  <span class="pnm-h">
                    <span class="one">
                      <bdi>{shownName()}</bdi>
                    </span>
                    <Show when={n().id === localId()}>
                      <span class="ptag">{t("settings.updates.hub")}</span>
                    </Show>
                  </span>
                  <span class="q pmeta" id={`${panel}-m`}>
                    <Show when={osOf()}>
                      <span>
                        <bdi>{osOf()}</bdi>
                      </span>
                    </Show>
                    <Show when={nodeVersion(str(n().id))}>
                      <span class="num pver pfv" title={nodeVersion(str(n().id))}>
                        <bdi>{nodeVersion(str(n().id))}</bdi>
                      </span>
                    </Show>
                    <Access n={n()} />
                    {/* A narrow column (an iPad's) says the facts here, on the system's line, as the phone's row does. */}
                    <Show when={threadsAlone()}>
                      <span class="num ndf-in">
                        <bdi>{threadsAlone()}</bdi>
                      </span>
                    </Show>
                    <Show when={beat(n())}>
                      <span class="num ndf-in">
                        <bdi>{online(n()) ? beat(n()) : seenLabel(beat(n()))}</bdi>
                      </span>
                    </Show>
                  </span>
                </span>
              </button>
            </div>
            <span class="ndf" data-f="threads">
              <Show when={threadsCell()}>
                <span class="ndf-k">{t("settingsInline.places.threads")}</span>
                <span class="ndf-v num">
                  <bdi>{threadsCell()}</bdi>
                </span>
              </Show>
            </span>
            <span class="ndf" data-f="beat">
              <Show when={seenLabel(beat(n()))}>
                <span class="ndf-k">{t("settings.places.heartbeat")}</span>
                <span class="ndf-v num">
                  <bdi>{seenLabel(beat(n()))}</bdi>
                </span>
              </Show>
            </span>
            <span class="ndf" data-f="state">
              <span class="ndf-k">{t("settings.updates.state")}</span>
              <span class="ndf-v pst-w">{shownState(n())}</span>
            </span>
            {/* The row opens its machine wherever it is pressed; what else it does is behind its More, as on the phone. */}
            <span class="pac">
              <Show when={nodeMore(n())} fallback={<Ic i="i-chev" class="ic s cv" />}>
                {(mo) => <LMore {...mo()} />}
              </Show>
            </span>
          </li>
        </Show>
      );
    // The machine's page (7.12, a machine's page), one ledger as a place's page is: "Machine", its place's "Work" and
    // "Access", each row set right here (no sheet stands in for the page, so Back always leaves the page itself), its
    // screen and files, and last "Turn off machine". A refusal of its State's buttons is said under
    // them (P2-9).
    return (
      <LPage>
        <LSection find="Machine" name={t("settingsInline.projectPage.machine")} id={`${panel}-h`}>
          <LRows>
            <LText
              find="Name" name={t("settingsInline.devices.name")}
              value={str(n().name)}
              check={(v) => (v ? "" : t("settings.places.giveName"))}
              onSave={async (v) => (await rn.act("node.rename", { node: str(n().id), name: v })) || rn.why() || false}
            />
            <Show when={n().id === localId()}>
              <LRow find="Hub" name={t("settings.updates.hub")} value={t("settings.places.hubRunsHere")} />
            </Show>
            <LRow
              find="State" name={t("settings.updates.state")}
              value={shownState(n())}
              line={!online(n()) ? seenLabel(beat(n())) || undefined : !hubUp() ? t("settings.places.waitsHub") : undefined}
              end={
                <Show when={online(n()) && hubUp()}>
                  <span class="phr-a" data-node={str(n().id)}>
                    <NodeActs n={n()} noOff />
                  </span>
                </Show>
              }
            />
            <LRow find="Threads" name={t("settingsInline.places.threads")} value={threadsCell() || t("settingsInline.projectPage.none")} />
            <Show when={osOf()}>
              <LRow find="System" name={t("settings.devices.system")} value={osOf()} />
            </Show>
            {/* A paired machine has no provider's region, unless its place had one set before: kept settable. */}
            <Show when={place() && str(place()!.region) ? place() : undefined}>
              {(pl) => <LText find="Region" name={t("settings.places.region")} value={str(pl().region)} none={t("settingsInline.projectPage.none")} line={BOAT_REGIONS[str(pl().region)]} onSave={(v) => patchPlace(pl, { region: v })} />}
            </Show>
            <Show when={nodeVersion(str(n().id))}>
              <LRow find="Version" name={t("settingsInline.updates.version")} value={<span class="num">{iso(nodeVersion(str(n().id)))}</span>} />
            </Show>
            {/* Its live usage on a page of its own (read only while that page is open), so this page stays compact. */}
            <Show when={usageOffered()}>
              <LRow find="Resource usage" name={t("settings.machineTelemetry.resourceUsage")} value={online(n()) ? undefined : awaySaid(awayWord(n()))} onOpen={() => props.go("places", [str(n().id), "resource-usage"])} detailKey="resource-usage" />
            </Show>
            <IsolatedVmsRow node={n()} go={props.go} />
          </LRows>
          <Why why={row.why()} />
        </LSection>
        <Show when={place()}>
          {/* A place the hub made for the machine (`auto_node`) is named as it is, renamed by Name above; any other keeps
              a name of its own. */}
          {(pl) => <PlaceWork place={pl()} name={machineName(n())} named={!pl().auto_node} offOn />}
        </Show>
        <Show
          when={place()}
          fallback={
            <LSection find="Access" name={t("settingsInline.detailParts.access")}>
              <LRows>
                <LRow find="Used by" name={t("settingsInline.detailParts.used")} value={<UsedBy row={n()} />} />
              </LRows>
            </LSection>
          }
        >
          {(pl) => <LReachSection target={{ kind: "place", place: str(pl().id) }} row={pl()} name={machineName(n())} />}
        </Show>
        <Show when={hasFeature("disk_retention_ui")}>
          <NodeStorage node={n()} online={online(n())} away={awayWord(n())} hubUp={hubUp()} hub={n().id === localId()} />
        </Show>
        <Show when={hasFeature("spotlight_exclusions_ui") && /^mac/i.test(osOf())}>
          <NodeSpotlight node={n()} online={online(n())} hubUp={hubUp()} />
        </Show>
        <LSection find="Screen and files" name={t("settings.places.screenFiles")}>
          <LRows>
            <LRow find="Computer use" name={t("settings.places.computerUse")} value={cuaState(n(), online(n()), awayWord(n())).word} fault={cuaState(n(), online(n())).fault} onOpen={() => props.go("places", [str(n().id), "computer-use"])} />
            <LRow find="File access" name={t("settings.places.fileAccess")} value={nodeFileAccessValue(fileAccessOf(n()))} onOpen={() => props.go("places", [str(n().id), "file-access"])} />
            <LRow
              find="Remote commands" name={t("settings.places.remoteCommands")}
              value={
                <span class="rcf">
                  <span>{remoteFacts(n()).remote}</span>
                  <Show when={remoteFacts(n()).approvals}>
                    <span class="num">{remoteFacts(n()).approvalWords}</span>
                  </Show>
                </span>
              }
              onOpen={() => props.go("places", [str(n().id), "remote-commands"])}
            />
            {/* A shell on this machine in the standalone Terminal: typing needs remote commands on, watching never does. */}
            <Show when={online(n()) && terminalOffered()}>
              <LRow
                find="Terminal" name={t("settings.places.terminal")}
                value={n().remote_commands ? t("settings.deviceConnections.ready") : t("settings.places.watchOnly")}
                onOpen={() => {
                  leaveSettings();
                  go({ project: null, screen: { kind: "terminal", node: str(n().id) } });
                }}
              />
            </Show>
          </LRows>
        </LSection>
        <KeptHere node={str(n().id)} go={props.go} />
        <Show when={online(n()) && hubUp() && stateOf(n()) !== "off"}>
          <LDanger label={t("settings.places.turnOffMachine")} onPress={() => turnOff(n())} />
        </Show>
      </LPage>
    );
  };

  // ---------------------------------------------------------- where new runs start
  const def = useAct(() => t("settingsInline.form.notChanged"));
  const defaultTarget = () => str(ws()?.default_target) || null;

  const nodeIds = createMemo(() => new Set(nodes().map((n) => str(n.id))));
  // Whether the machines have been read once. Until then a place cannot be told from a paired machine's own: drawn at once,
  // every paired machine stood under "Other machines" for a moment as Places opened.
  const nodesRead = createMemo<boolean>((was) => !!was || nodeRowsLoaded());
  const others = createMemo(() => !nodesRead() ? [] : m.places().filter((p) => kindOf(p) !== "hub" && !(str(p.node) && nodeIds().has(str(p.node)))));
  const localVms = createMemo(() => others().filter((p) => p.where === "vm"));
  // Machines added by address rather than paired (and jobs-only places from before): nodes too, under the paired ones.
  const machines = createMemo(() => others().filter((p) => p.where !== "vm"));
  const ct = () => confirmText();

  /** Calling off a move under way asks first (Delta 2): the hub stays where it is. */
  const [callingOff, setCallingOff] = createSignal(false);
  const callOff = useAct(() => t("settings.places.notCalledOff"));
  const nodeById = (id: string) => nodes().find((n) => str(n.id) === id);
  const placeById = (id: string) => m.places().find((p) => str(p.id) === id && kindOf(p) !== "hub");

  // ---------------------------------------------------------- what the area says of itself, and its pages' names
  createEffect(
    () => {
      const faults = nodes().map((n) => cuaState(n, online(n))).filter((x) => x.fault || x.stands);
      return { waits: faults.length, first: faults[0]?.word ?? "", moving: !!moving(), paused: !hubUp(), places: nodes().length + others().length };
    },
    (v) => void setPlacesNow(v),
  );

  // ---------------------------------------------------------- Places: the hub, where runs start, the machines
  /** Only with a choice of where (two targets a thread can run on), or a default already set that can be cleared. */
  const offersDefault = () => !!targets()?.groups.length && showPlacePicker(targets(), m.places(), defaultTarget(), null);
  const Root = () => (
    <LPage>
      <LSection find="Hub" name={t("settings.updates.hub")} id="hub-h">
        <LRows>
          <LRow
            name={hostName()}
            line={moving() ? t("settings.places.moving", { movingTo: movingTo() }) : hubUp() ? standingLine(desktopStanding(ws())) || t("settingsInline.projectPage.running") : t("settingsInline.projectPage.paused")}
            value={hubUp() ? (withMachine() ? t("settings.places.hubMachine2") : t("settings.places.standaloneHub")) : t("settingsInline.projectPage.paused")}
            label={hostName() === HUB_LABEL() ? HUB_LABEL() : t("settings.places.hub2", { hostName: hostName() })}
            onOpen={() => props.go("places", ["hub"])}
          />
          {/* The hub's own choice, a row of its section; on the phone a section of its own under it (below). */}
          <Show when={!phone() && offersDefault()}>
            <li class="pdef-r" id="pl-def">
              <div class="us-row">
                <span class="us-row-t">
                  <label class="us-row-n" for="pl-def-t">
                    {t("settings.places.whereNewRunsStart")}
                  </label>
                </span>
                <span class="us-row-e">
                  <PlaceTargetPicker id="pl-def-t" value={defaultTarget()} none={t("settings.places.anywhereRoom")} targets={targets()} disabled={def.busy()} onChange={(t) => void def.act("workspace.set_target", { target: t })} />
                </span>
              </div>
              <Why why={def.why()} />
            </li>
          </Show>
        </LRows>
      </LSection>
      <Show when={phone() && offersDefault()}>
        <section class="us-sec pdef" aria-labelledby="def-h" id="pl-def" data-sec-name="Where new runs start">
          <div class="us-sec-h">
            <h2 id="def-h">
              <label for="pl-def-t">{t("settings.places.whereNewRunsStart")}</label>
            </h2>
          </div>
          <div class="us-row pdefr">
            <PlaceTargetPicker id="pl-def-t" class="pdefs" value={defaultTarget()} none={t("settings.places.anywhereRoom")} targets={targets()} disabled={def.busy()} onChange={(t) => void def.act("workspace.set_target", { target: t })} />
          </div>
          <Why why={def.why()} />
        </section>
      </Show>

      {/* One flat ledger as every other section here: its head and hairline, the machines' rows on the ground, and
          Add machine as the head's button on the desktop and the section's last row on the phone (LSection's way). */}
      <section class="us-sec pls-nodes" aria-labelledby="nds-h" id="pl-nodes" data-sec-name="Machines">
        <div class="us-sec-h">
          <span class="us-row-nb">
            <h2 id="nds-h">{t("settingsInline.updates.machines3")}</h2>
            <Help id="nds-h-t" label={t("settingsInline.updates.machines3")} class={["us-help", "us-tip"]}>
              {t("settings.places.machinesRunThreadsTheirCommands")}
            </Help>
          </span>
          <button type="button" class="u-btn us-sec-a" onClick={() => props.go("places", ["add"])}>
            {t("settings.places.addMachine")}
          </button>
        </div>
        <Show when={nodes().length} fallback={machines().length || !nodesRead() ? null : <p class="us-none">{t("settings.places.noMachinesYet")}</p>}>
          <ul class="nds" aria-labelledby="nds-h">
            {/* What each column is, said once; each row still says it to a screen reader (`.ndf-k`). */}
            <Show when={!phone()}>
              <li class="ndh" aria-hidden="true">
                <span />
                <span>{t("settingsInline.places.threads")}</span>
                <span>{t("settings.places.heartbeat")}</span>
                <span>{t("settings.updates.state")}</span>
                <span />
              </li>
            </Show>
            <For each={nodes()} keyed={(n) => str(n.id)}>
              {(n) => <NodeRow n={n()} />}
            </For>
          </ul>
        </Show>
        <Why why={row.why()} />
        <button type="button" class="us-row us-add" onClick={() => props.go("places", ["add"])}>
          <Ic i="i-plus" class="ic s" />
          <span class="us-row-n">{t("settings.places.addMachine")}</span>
        </button>
      </section>

      {/* Machines added by address rather than paired: their own section (7.12, "Other machines"). */}
      <Show when={machines().length}>
        <PlaceGroup id="pl-away" title={t("settingsInline.places.otherMachines")} places={machines()} nav={props.go} />
      </Show>

      {/* Local VMs and containers are set up inside a node, not added here; ones made before stay listed. */}
      <Show when={localVms().length}>
        <PlaceGroup id="pl-vms" title={t("settings.places.localVmsContainers")} places={localVms()} nav={props.go} />
      </Show>

      <Show when={nodes().length}>
        <LSection find="Screen and files" name={t("settings.places.screenFiles")} id="sf-h">
          <LRows>
            <LRow find="Computer use" name={t("settings.places.computerUse")} value={cuaSummary(nodes().map((n) => ({ n, online: online(n) })))} onOpen={() => props.go("places", ["computer-use"])} />
            <LRow find="File access" name={t("settings.places.fileAccess")} value={fileAccessSummary(nodes().map(fileAccessOf))} onOpen={() => props.go("places", ["file-access"])} />
            <LRow find="Remote commands" name={t("settings.places.remoteCommands")} value={remoteCommandsSummary(nodes())} onOpen={() => props.go("places", ["remote-commands"])} />
          </LRows>
        </LSection>
      </Show>

      <SandboxesSection go={props.go} />
    </LPage>
  );
  /**
   * The hub's ways in, as the row "Connection" says them: the relay first, by name (7.12, Connection); the local
   * network while it reaches the hub, else this computer alone.
   */
  const connWays = () => {
    const c = connectionOf(ws());
    const lan = lanReady(c);
    const ways = [c.relayOn ? (c.relayUrl ? t("settings.devices.relay2") : "pill.link") : "", lan ? t("settings.devices.localNetwork2") : t("settings.devices.computer"), c.tsOn && c.tsFound ? "Tailscale" : "", c.custom ? t("settings.devices.address3") : ""].filter(Boolean);
    if (ways.length === 1) return lan ? t("settings.devices.localNetworkOnly") : t("settings.devices.computerOnly");
    if (ways[0] !== "pill.link") ways[0] = ways[0]!.replace(/^./, (l) => l.toUpperCase());
    if (ways.length === 2) return t("settings.places.and", { ways: ways[0], ways2: ways[1]! });
    return t("settings.devices.ways", { n: ways.length });
  };

  // ---------------------------------------------------------- the hub's page
  const HubPage = () => (
    <LPage lead={t("settings.places.machineRunsSystemKeepsRecord")}>
      <LSection find="Hub machine" name={t("settings.places.hubMachine3")} id="hub-m">
        <LRows>
          <LRow name={hostName()} line={str(host().os)} value={hubUp() ? (withMachine() ? t("settings.places.hubMachine2") : t("settings.places.standaloneHub")) : t("settingsInline.projectPage.paused")} />
          <LRow find="State" name={t("settings.updates.state")} value={hubUp() ? t("settingsInline.projectPage.running") : t("settingsInline.projectPage.paused")} end={<span class="phr-a">{hubActs(true)}</span>} />
          <Show when={moving()}>
            <LRow
              find={`Moving to ${movingTo()}`} name={t("settings.places.moving", { movingTo: movingTo() })}
              end={
                <button type="button" class="btn ton" aria-label={t("settings.places.callOffHubsMove")} onClick={() => setCallingOff(true)}>
                  {t("settings.places.callOff")}
                </button>
              }
            />
          </Show>
        </LRows>
      </LSection>
      <LSection find="Threads on this machine" name={t("settings.places.threadsMachine")} id="hub-n">
        <LRows>
          <Show
            when={hasLocal()}
            fallback={
              <LRow
                find="Not running threads" name={t("settings.places.notRunningThreads")}
                end={
                  <Show when={hubUp()}>
                    <button type="button" class="btn pri" disabled={row.busy()} onClick={() => void row.act("node.enable_on_hub", {})}>
                      <Ic i="i-play" class="ic s" />
                      {t("settings.places.runThreadsHere")}
                    </button>
                  </Show>
                }
              />
            }
          >
            <LRow
              name={machineName(local())}
              line={t(busyOn(local()!) === 1 ? "settings.places.threads2.one" : "settings.places.threads2.many", { v: !hubUp() && stateOf(local()!) === "running" ? t("settingsInline.projectPage.paused") : stateOf(local()!) === "running" ? t("settingsInline.projectPage.running") : t("settingsInline.projectPage.paused"), n: busyOn(local()!) })}
              onOpen={() => props.go("places", [localId()])}
            />
            <LRow find="State" name={t("settings.updates.state")} end={<span class="phr-a">{localActs()}</span>} />
          </Show>
        </LRows>
      </LSection>
      <LSection find="Setup" name={t("settingsInline.places.setup")} id="hub-s">
        <LRows>
          <LRow find="Connection" name={t("settingsInline.devices.connection")} value={connWays()} onOpen={() => props.go("places", ["connection"])} />
          <Show when={hasUpdates(ws())}>
            <LRow find="Updates" name={t("settings.updates.updates")} value={updatesLine(ws())} onOpen={() => props.go("updates")} />
          </Show>
          <Show when={hubUp() && !moving()}>
            <LRow find="Move hub" name={t("settings.places.moveHub")} onOpen={() => props.go("places", ["move"])} />
          </Show>
        </LRows>
      </LSection>
      <Why why={row.why()} />
      <Show when={hubUp()}>
        <LDanger label={t("settings.places.turnOffHub2")} onPress={() => setAsk({ kind: "huboff" })} />
      </Show>
    </LPage>
  );

  // ---------------------------------------------------------- computer use and file access, machine by machine
  const CuaList = () => (
    <LPage>
      <LSection find="Machines" name={t("settingsInline.updates.machines3")}>
        <LRows>
          <For each={nodes()} keyed={(n) => str(n.id)}>
            {(n) => <LRow name={machineName(n())} value={cuaListState(n(), online(n()), awayWord(n())).word} fault={cuaListState(n(), online(n())).fault} onOpen={() => props.go("places", [str(n().id), "computer-use"])} />}
          </For>
        </LRows>
      </LSection>
    </LPage>
  );
  // Each machine one row that opens its page: its mark and name, then its facts in columns that line up down the list
  // (Remote commands, Approvals, Connection), as the machines' ledger on Places is (UX-06). Narrow and on a phone the
  // facts take a second line under the name, said without their column names, apart by space alone.
  const RemoteList = () => (
    <LPage>
      <LSection find="Machines" name={t("settingsInline.updates.machines3")}>
        <ul class="us-rows prl">
          <For each={nodes()} keyed={(n) => str(n.id)}>
            {(n) => {
              const f = () => remoteFacts(n());
              return (
                <li data-node={str(n().id)}>
                  <button
                    type="button"
                    class="us-row prl-r"
                    aria-label={t("settings.places.remoteCommands2", { machineName: machineName(n()), remote: f().remote, approvalWords: f().approvalWords, connection: f().connection })}
                    onClick={() => props.go("places", [str(n().id), "remote-commands"])}
                  >
                    <span class="prl-id">
                      <Ic i={osIcon(str(n().os))} class="ic" />
                      <span class="prl-n">{machineName(n())}</span>
                    </span>
                    <span class="prl-f" data-f="remote">
                      <span class="prl-k">{t("settings.places.remoteCommands")}</span>
                      <span class="prl-v" data-quiet={f().on ? undefined : ""}>
                        {f().remote}
                      </span>
                    </span>
                    <span class="prl-f" data-f="approvals">
                      <span class="prl-k">{t("settings.settings.approvals")}</span>
                      <span class="prl-v num" data-quiet={f().approvals ? undefined : ""}>
                        <span class="prl-w">{f().approvals || t("settingsInline.projectPage.none")}</span>
                        <span class="prl-p">{f().approvalWords}</span>
                      </span>
                    </span>
                    <span class="prl-f" data-f="connection">
                      <span class="prl-k">{t("settingsInline.devices.connection")}</span>
                      <span class="prl-v" data-quiet={f().online ? undefined : ""}>
                        {f().connection}
                      </span>
                    </span>
                    <Ic i="i-chev" class="ic s cv" />
                  </button>
                </li>
              );
            }}
          </For>
        </ul>
      </LSection>
    </LPage>
  );
  /** A machine's File access in the list: its folder access and its drives where the hub says the first, else the drives. */
  const filesValue = (n: Row) => {
    const tally = nodeFileAccessValue(fileAccessOf(n));
    if (!hasFeature("folder_access_policy")) return tally;
    return folderAccessValue(inheritedMode(ws() as Row | null, n), fileAccessOf(n));
  };
  const FilesList = () => (
    <LPage>
      <Show when={hasFeature("folder_access_policy")}>
        <WorkspaceFolderAccess />
      </Show>
      <LSection find="Machines" name={t("settingsInline.updates.machines3")}>
        <LRows>
          <For each={nodes()} keyed={(n) => str(n.id)}>
            {(n) => <LRow name={machineName(n())} value={filesValue(n())} onOpen={() => props.go("places", [str(n().id), "file-access"])} />}
          </For>
        </LRows>
      </LSection>
    </LPage>
  );

  /**
   * The page the address names. Only a change of address draws another: a node's heartbeat redraws in place. A node or
   * a place is found as its rows come (P1-3): a fresh mount, a link or a reload draws it once the rows are read, and an
   * id that names neither is the shell's "Not found" (`placesArea.title`).
   */
  const at = createMemo(() => props.path.join("\u0001"));
  const draw = (key: string): JSX.Element => {
    const [a, b, ...rest] = key ? key.split("\u0001") : [];
    if (!a) return <Root />;
    if (a === "hub") return b ? null : <HubPage />;
    if (a === "connection")
      return (
        <LPage>
          <Connection host={hostName()} os={str(host().os)} />
        </LPage>
      );
    if (a === "add")
      return (
        <LPage>
          <AddNode toSandbox={() => props.go("places", ["sandboxes", "add"])} />
        </LPage>
      );
    if (a === "move")
      return (
        <LPage>
          {/* What the hub's machine keeps is fixed as the wizard opens: only once the rows are read (P2-2), and the hub's
              own, never a copy kept from before. */}
          <Once when={nodeRowsLoaded() && status()?.caughtUp === true}>
          <MoveHub nodes={nodes()} localId={localId()} hasLocal={hasLocal()} host={hostName()} online={online} busyOn={busyOn} beat={beat} close={() => props.go("places", ["hub"])} bind={() => {}} />
          </Once>
        </LPage>
      );
    if (a === "computer-use") return b ? null : <CuaList />;
    if (a === "file-access") return b ? null : <FilesList />;
    if (a === "remote-commands") return b ? null : <RemoteList />;
    if (a === "sandboxes") return <SandboxesArea path={[b, ...rest].filter((x): x is string => !!x)} go={props.go} />;
    return (
      <>
        <Show when={nodeById(a)}>
          {(n) =>
            !b ? (
              <NodeRow n={n()} page />
            ) : b === "computer-use" && !rest.length ? (
              <LPage lead={t("settings.places.on2", { machineName: machineName(n()) })}>
                <CuaMachine n={n()} name={machineName(n())} online={() => online(n())} away={awayWord(n())} threads={running()} />
              </LPage>
            ) : b === "file-access" && !rest.length ? (
              <LPage lead={t("settings.places.on2", { machineName: machineName(n()) })}>
                <FileAccessMachine n={n()} name={machineName(n())} online={() => online(n())} away={awayWord(n())} />
              </LPage>
            ) : b === "remote-commands" && !rest.length ? (
              <LPage>
                <RemoteCommandsMachine n={n()} name={machineName(n())} online={() => online(n())} connection={remoteFacts(n()).connection} rules={() => remote().filter((r) => r.node === str(n().id))} />
              </LPage>
            ) : b === "resource-usage" && !rest.length ? (
              // Opened by its address too, and its reader's row may be read only after it is: shown as soon as it is the owner.
              <Show when={usageOffered()}>
                <LPage lead={t("settings.places.on2", { machineName: machineName(n()) })}>
                  <MachineTelemetry nodeId={str(n().id)} online={online(n())} />
                </LPage>
              </Show>
            ) : null
          }
        </Show>
        <Show when={!nodeById(a) && !b ? placeById(a) : undefined}>{(pl) => <PlacePage place={pl()} go={props.go} />}</Show>
      </>
    );
  };

  return (
    <div class={props.path[0] === "sandboxes" ? "u5s" : "plc plc2 s10g u5p"}>
      {(() => {
        const key = at();
        return untrack(() => draw(key));
      })()}
      <Confirm open={!!ask()} title={ct().title} lead={ct().lead} ok={ct().ok} strong busy={cf.busy()} why={cf.why()} onOk={() => void confirm()} onCancel={() => (setAsk(null), cf.setWhy(""))}>
        <Show when={askNode()}>
          {(n) => {
            const list = () => threadsOn(n());
            return (
              <Show when={list().length}>
                <ul class="pcl">
                  <For each={list().slice(0, 4)}>
                    {(thread) => (
                      <li>
                        <Ic i="i-bubble" class="ic s" />
                        <span class="one">{str(thread.title) || t("settingsInline.updates.untitled")}</span>
                      </li>
                    )}
                  </For>
                  <Show when={list().length > 4}>
                    <li class="q">{t("settings.settings.more", { n: list().length - 4 })}</li>
                  </Show>
                </ul>
              </Show>
            );
          }}
        </Show>
        <Show when={ask()?.kind === "huboff" ? affected() : null}>
          {(list) => (
            <Show when={list().length}>
              <ul class="pcl">
                <For each={list()}>
                  {(n) => (
                    <li>
                      <Ic i={osIcon(str(n.os))} class="ic s" />
                      <b class="one">{machineName(n)}</b>
                      <Show when={n.id === localId()}>
                        <span class="ptag">{t("settings.updates.hub")}</span>
                      </Show>
                      <span class="q num">{busyOn(n) ? t(busyOn(n) === 1 ? "settingsInline.places.threads3.one" : "settingsInline.places.threads3.many", { n: busyOn(n) }) : ""}</span>
                      <span class="q">{t("settings.places.pauses")}</span>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          )}
        </Show>
      </Confirm>
      <Confirm
        open={callingOff()}
        title={t("settings.places.callOffMove")}
        lead={t("settings.places.hubStaysMachineTokenMade")}
        ok={t("settings.places.callOffMove2")}
        busy={callOff.busy()}
        why={callOff.why()}
        onOk={() => void callOff.act("workspace.move_hub", {}).then((ok) => ok && setCallingOff(false))}
        onCancel={() => (setCallingOff(false), callOff.setWhy(""))}
      />
    </div>
  );
}

// ------------------------------------------------------------ Places as U5-A's shell mounts it

/** The machines and places the shell titles Places' pages by, and who reads them, whether or not the area is open (P1-1). */
const placeRows = shared(() => {
  const n = useRowsLoaded("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const p = useRowsLoaded("place", () => ({ kind: "place", order: [{ field: "name" }] }));
  const w = useRows("workspace", () => ({ kind: "workspace" }));
  const mine = useRow("member", () => status()?.member ?? null);
  return { mine, nodes: () => n.rows().filter(isMachine), places: () => p.rows().filter((x) => kindOf(x) !== "hub"), loaded: () => n.loaded() && p.loaded(), localId: () => str(w()[0]?.local_node) };
});
/**
 * Whether Resource usage is offered: where the hub has it, and to the owner alone. What a machine's apps use is the
 * owner's alone to read, as the hub holds it: nobody else is led to a page it refuses, nor finds one at its address.
 */
const usageOffered = (): boolean => hasFeature("machine_resource_usage") && placeRows().mine()?.role === "owner";
/** Resource usage's title: the area's own word while who reads it is still being read, as a machine's is (`titleOf`). */
const usageTitle = (): string => (usageOffered() ? t("settings.machineTelemetry.resourceUsage") : hasFeature("machine_resource_usage") && placeRows().mine() === undefined ? t("settingsInline.places.places") : notFound());
/** What the area says of itself on the list of areas, as the area last read it. */
const [placesNow, setPlacesNow] = createSignal({ waits: 0, first: "", moving: false, paused: false, places: -1 }, { ownedWrite: true });

/** The names of Places' pages (`[]` is the area's own); a node's or a place's once the rows are read (P1-3). */
export function placesTitle(path: string[]): string {
  const [a, b, ...rest] = path;
  const plain: Record<string, string> = { hub: t("settings.updates.hub"), connection: t("settingsInline.devices.connection"), add: t("settings.places.addMachine"), move: t("settings.places.moveHub"), "computer-use": t("settings.places.computerUse"), "file-access": t("settings.places.fileAccess"), "remote-commands": t("settings.places.remoteCommands") };
  if (!a) return t("settingsInline.places.places");
  if (a === "sandboxes") return sandboxesTitle(path.slice(1));
  if (plain[a]) return b ? notFound() : plain[a]!;
  const r = placeRows();
  // The hub's own machine by `hubLabel`, as its row and its page name it (UX-24); any other by its name.
  const named = titleOf([...r.nodes(), ...r.places()], r.loaded(), a, t("settingsInline.places.places"), (x) => (str(x.id) === r.localId() ? hubLabel(str(x.name)) : str(x.name)) || t("settingsInline.projectPage.machine"));
  if (named === notFound() || !b) return named;
  if (rest.length) return notFound();
  return b === "computer-use" ? t("settings.places.computerUse") : b === "file-access" ? t("settings.places.fileAccess") : b === "remote-commands" ? t("settings.places.remoteCommands") : b === "resource-usage" ? usageTitle() : notFound();
}

/** Places (Settings 9, Delta 2) with its Cloud sandboxes (Settings 14). */
export const placesArea: AreaDef = {
  Area: (p) => <PlacesArea path={p.path} go={p.go} />,
  title: placesTitle,
  up: (path) => (path[0] === "sandboxes" && path.length > 1 ? ["sandboxes", ...sandboxesUp(path.slice(1))] : path.slice(0, -1)),
  index: () => [
    { words: "hub machine pause resume turn off", name: "Hub", path: ["hub"] },
    { words: "relay pill.link tailscale local network address pairing", name: "Connection", path: ["connection"] },
    { words: "node machine join token install", name: "Add machine", path: ["add"] },
    { words: "move hub machine", name: "Move hub", path: ["move"] },
    { words: "screen permissions accessibility recording preview cursor", name: "Computer use", path: ["computer-use"] },
    { words: "drives folders permissions disk volumes", name: "File access", path: ["file-access"] },
    { words: `${remoteWhat()} shell job machine cloud sandbox always approval standing`, name: "Remote commands", path: ["remote-commands"] },
    ...(hasFeature("spotlight_exclusions_ui") ? [{ words: "spotlight exclusions index search finder code ai folders", name: "Spotlight", path: [] }] : []),
    { words: "where new runs start default place", name: "Where new runs start", path: [] },
    ...sandboxesIndex().map((e) => ({ ...e, path: ["sandboxes", ...e.path.filter((x) => x !== "sandboxes")] })),
  ],
  says: () => {
    const v = placesNow();
    if (v.waits) return v.waits === 1 ? v.first : t("settings.places.needAttention", { waits: v.waits });
    if (v.moving) return t("settings.places.hubMoving");
    if (v.paused) return t("settings.places.hubPaused");
    if (v.places < 0) return "";
    return v.places ? t(v.places === 1 ? "settings.places.places2.one" : "settings.places.places2.many", { n: v.places }) : t("settings.places.noMachinesYet");
  },
  waits: () => placesNow().waits,
  // The nodes' table and the providers' are wide (ruling 25); a page about one thing reads at 760.
  wide: (path) => (path[0] === "sandboxes" ? sandboxesWide(path.slice(1)) : path.length === 0),
};

/** The window's Places tab, until Settings 1: Places and what it leads to. The update banner's "View" opens Updates. */
export function PlacesPart(props: { close?: () => void }): JSX.Element {
  // The window's area path went with the window (Settings 1): a host of this part starts on Places itself.
  const start = untrack(() => (takeUpdatesWanted() ? ["updates"] : ["places"]));
  return <HostedSettings start={start} home="places" areas={hostedAreas} close={props.close} />;
}
export { IntegrationsPart };

// ------------------------------------------------------------ Screen and files: computer use and file access
//
// Settings 9 (UNIFIED_SPEC 7.12, Places): each machine's computer use and its drives, both on the one permission row
// (`PermissionRow.tsx`), whose words are `kit/permission.ts`'s: each `permission_kind` its word and line, and a Linux
// or Windows machine never a macOS word. Computer use is read from the node's row (`computer_use`, `cua`); a machine's
// drives from `files.volumes`, read for every online machine while Places is open and again, fresh, only when "Check
// again" is pressed.

/** The permissions a node reported for computer use (`computer_use.permissions.items`). */
const cuaItems = (n: Row): Row[] => ((((n.computer_use as Row | undefined)?.permissions as Row | undefined)?.items as Row[] | undefined) ?? []);

/**
 * How a machine's computer use stands, in one word (spec 7.12): the first that holds. "Needs permissions" stands in
 * the way but is no fault: needing a permission is never red (ruling 18).
 * `away`: why a machine that is not online is away, as its State says it ("Updating").
 */
export function cuaState(n: Row, online: boolean, away = "Offline"): { word: string; fault?: boolean; stands?: boolean } {
  if (!online) return { word: awaySaid(away) };
  if ((n.cua as Row | undefined)?.enabled === false) return { word: t("settingsInline.advancedWords.off") };
  const st = n.computer_use as Row | undefined;
  if (!st) return { word: CUA_WORDS.checking };
  if (!st.available) return { word: t("settings.places.unavailable") };
  const items = cuaItems(n);
  if (items.some((p) => str(p.state) === "restart_required")) return { word: CUA_WORDS.restart, fault: true };
  if (!st.running && str(st.last_error)) return { word: t("settings.places.didntStart"), fault: true };
  if (items.some((p) => p.required === true && kitState(p.state) === "denied")) return { word: t("settings.places.needsPermissions"), stands: true };
  if (!st.running) return { word: CUA_WORDS.checking };
  return { word: t("settings.deviceConnections.ready") };
}

/** A machine's computer use on the Computer use list: as `cuaState`, and when it is on and ready, whether threads at other places may drive it too. */
export function cuaListState(n: Row, online: boolean, away?: string): { word: string; fault?: boolean; stands?: boolean } {
  const s = cuaState(n, online, away);
  if (s.word !== t("settings.deviceConnections.ready")) return s;
  return { word: (n.cua as Row | undefined)?.remote_enabled === false ? t("settings.places.localOnly") : t("settings.places.remote") };
}

/** The row "Computer use" on Places: the first machine's that needs a look, else on how many machines it is on, or Off. */
export function cuaSummary(list: Array<{ n: Row; online: boolean }>): string {
  const states = list.map((x) => cuaState(x.n, x.online));
  const fault = states.find((s) => s.fault || s.stands);
  if (fault) return fault.word;
  const on = list.filter((x) => (x.n.cua as Row | undefined)?.enabled !== false).length;
  return on ? t(on === 1 ? "settings.places.machines.one" : "settings.places.machines.many", { n: on }) : t("settingsInline.advancedWords.off");
}

/**
 * Every permission a machine reports, as its page lists them: one rule with the access panel (`cua/access.ts`
 * `permissionRow`), its words and the one press the machine can take (Allow for macOS Automation before macOS asked and
 * for Wayland's screen and input), none for a row that reads Checking.
 */
export function cuaRows(n: Row, m: Machine, on: boolean): PermissionRowSays[] {
  return cuaItems(n)
    .filter((p) => !!str(p.name))
    .map((p) => permissionRow(p, m, on));
}

/**
 * The line under a machine's permissions (CU 6.3): only while it is online and a row opens System Settings, naming the
 * app to turn on as the machine names it (`host_app_name`); with no name, where System Settings opens. Never a
 * program's name the machine did not say.
 */
export function cuaLead(n: Row, m: Machine, online: boolean, on: boolean): string {
  if (!online) return "";
  return accessLead(cuaRows(n, m, on), m, str((n.computer_use as Row | undefined)?.host_app_name));
}

/**
 * macOS charges the driver to another app than the node's (the node's `ShapeContext::misattributed`): the driver says
 * its permissions are not its host's, or the bundle it saw as its host is not the one the node named. Restarting
 * computer use is the repair, so the page offers it.
 */
export function cuaMisattributed(st: Row | undefined): boolean {
  if (!st) return false;
  const attr = str(st.attribution).trim();
  const otherSource = !!attr && attr !== "host";
  const seen = str(st.bundle_identity).trim();
  const named = str(st.host_bundle_id).trim();
  const otherBundle = !!seen && !!named && !seen.startsWith("unresolved") && seen !== named;
  return otherSource || otherBundle;
}

/**
 * A computer use row's repair hint from the node (`detail`), drawn under its line on a Mac only: Linux's rows already say
 * it as their line (`cua/access.ts` `plainSays`) and Windows' say it in the kit's own words, so it is never said twice.
 */
export function cuaDetail(p: Row, line: string, os: string): string | undefined {
  const d = plainWords(str(p.detail), "");
  const mac = /^mac/i.test(os.trim()) || os.trim().toLowerCase() === "darwin";
  return mac && d && d !== line.trim() ? d : undefined;
}

/** A volume of `files.volumes` as the permission row reads a place. */
export function volumePlace(v: Row, busy = false): Place {
  const denied = Array.isArray(v.denied) ? (v.denied as Row[]).map((d) => ({ path: str(d.path), permission_kind: str(d.permission_kind) || null })) : null;
  return {
    name: str(v.name) || str(v.path),
    status: str(v.status) || "ready",
    kind: str(v.kind) || undefined,
    path: str(v.path),
    permission_kind: str(v.permission_kind) || null,
    permission_subject: str(v.permission_subject) || null,
    hint: str(v.hint) || null,
    denied,
    busy,
  };
}

/** A machine whose drives were not read yet (P2-2): not "Not asked yet", which is a drive's own state. */
export const NOT_READ = (): string => t("settingsInline.skills.notRead");

/** What a machine's drives come to (spec 7.12, File access): those that need access, can't be read, or all allowed. */
export function volumeTally(vols: Row[] | null | undefined): string {
  if (!vols) return NOT_READ();
  const need = vols.filter((v) => str(v.status) === "needs_permission").length;
  const bad = vols.filter((v) => str(v.status) === "unreadable").length;
  if (need) return t(need === 1 ? "settings.places.needsAccess.one" : "settings.places.needsAccess.many", { need });
  if (bad) return t("settings.places.cantRead", { bad });
  return PLACE_WORDS.ready;
}

/** What is known of a machine's drives: whether it is online, what was last read (none: unread), and whether a read is out. */
export interface NodeFileAccess {
  online: boolean;
  /** Why it is away while it is not online, as its State says it ("Updating"); left out, "Offline". */
  away?: string;
  vols: Row[] | null | undefined;
  loading: boolean;
}

/** A machine's File access in one word: what was read stands while it is read again; "Not read" is unread with no read out (it failed). */
export function nodeFileAccessValue(a: NodeFileAccess): string {
  if (!a.online) return awaySaid(a.away);
  return !a.vols && a.loading ? PLACE_WORDS.checking : volumeTally(a.vols);
}

/** Drives that need a look, as `nodeFileAccessValue` words them; "" for a machine with none known. */
function drivesTrouble(a: NodeFileAccess): string {
  const word = a.online && a.vols ? volumeTally(a.vols) : "";
  return word === PLACE_WORDS.ready ? "" : word;
}

/**
 * The row "File access" on Places: the first online machine that needs a look, else one still read, else one allowed.
 * With none online, why they are away while they all say the same ("Updating"), else "Offline".
 */
export function fileAccessSummary(list: NodeFileAccess[]): string {
  const up = list.filter((a) => a.online);
  if (!up.length) {
    const words = new Set(list.map(nodeFileAccessValue));
    return words.size === 1 ? [...words][0]! : awaySaid();
  }
  const trouble = up.map(drivesTrouble).find(Boolean);
  if (trouble) return trouble;
  const words = up.map(nodeFileAccessValue);
  return [PLACE_WORDS.checking, PLACE_WORDS.ready].find((w) => words.includes(w)) ?? NOT_READ();
}

/** A machine in the File access list where the hub holds folder access: what holds there, then its drives once read. */
export function folderAccessValue(mode: FolderMode, a: NodeFileAccess): string {
  return machineAccessValue(mode, a.online, a.vols ? a.vols.length : null, drivesTrouble(a), a.away);
}

/**
 * Items for the permission row that stay the same objects while what they show changes (P1-1, P1-2): a list is drawn
 * by reference, so an item made again would draw its row again and drop the focus and the pill's word. Each item is
 * made once per id; its fields read the latest through `get`.
 */
export function stableItems<T>(): (list: T[], id: (x: T) => string, make: (id: string, latest: () => T) => PermissionItem) => PermissionItem[] {
  const made = new Map<string, { item: PermissionItem; latest: T }>();
  return (list, id, make) => {
    const seen = new Set<string>();
    const out = list.map((x) => {
      const k = id(x);
      seen.add(k);
      const had = made.get(k);
      if (had) {
        had.latest = x;
        return had.item;
      }
      const box = { latest: x } as { item: PermissionItem; latest: T };
      box.item = make(k, () => box.latest);
      made.set(k, box);
      return box.item;
    });
    for (const k of [...made.keys()]) if (!seen.has(k)) made.delete(k);
    return out;
  };
}

/**
 * The focus goes back to the pill of row `id` in `box` once the rows are drawn again, else to `box`: only where it was
 * lost (on the page's body, or nowhere) or still in `box` (P2-3). Focus the member put elsewhere stays there.
 */
function giveBack(box: HTMLElement | undefined, id: string): void {
  requestAnimationFrame(() => {
    const at = document.activeElement;
    if (at && at !== document.body && !(box && box.contains(at))) return;
    const pill = box?.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"] .u-press`);
    (pill && !pill.hasAttribute("disabled") ? pill : box)?.focus({ preventScroll: true });
  });
}

/** One machine's computer use: its switch and state, Restart, its permissions, the screen in use and the preview. */
function CuaMachine(props: { n: Row; name?: string; online: () => boolean; away: string; threads: Row[] }): JSX.Element {
  const own = useAct(() => t("settingsInline.form.notChanged"));
  const stop = useAct(() => t("settings.places.notStopped"));
  const [asking, setAsking] = createSignal(false);
  const [askStop, setAskStop] = createSignal(false);
  const [stopping, setStopping] = createSignal(false, { ownedWrite: true });
  const id = () => str(props.n.id);
  // The machine as Places names it (`machineName`: the hub's own by `hubLabel`), else its own name.
  const name = () => props.name || str(props.n.name) || t("settings.places.machine2");
  const st = () => props.n.computer_use as Row | undefined;
  const set = () => (props.n.cua ?? {}) as Row;
  const on = () => set().enabled !== false;
  const state = () => cuaState(props.n, props.online(), props.away);
  const here = useThisComputer(id);
  const machine = (): Machine => ({ name: name(), os: str(props.n.os), here: here(), ...macOf(props.n) });
  const lease = () => (st()?.lease ?? {}) as Row;
  const holder = () => str(lease().holder);
  const waitingIds = () => (Array.isArray(lease().queued) ? (lease().queued as unknown[]).map(str) : []);
  // The holder is read by its own row too: a thread driving this machine from another place, between its turns, is in
  // no list of running threads here.
  const holderRow = useRow("thread", () => holder() || null);
  const titleOf = (one: string) => str(props.threads.find((x) => x.id === one)?.title) || (one === holder() ? str(holderRow()?.title) : "") || t("settings.places.thread");
  const cfg = (args: Record<string, unknown>) => own.act("node.cua_configure", { node: id(), ...args });
  // Off asks first only while the screen is in use or awaited: what stops is said.
  const flip = (want: boolean) => (!want && (holder() || waitingIds().length) ? setAsking(true) : void cfg({ enabled: want }));
  // The thread's hold ended: "Stopping" goes with it.
  createEffect(holder, () => void setStopping(false));
  const stopNow = async () => {
    const t = holder();
    if (!t) return setAskStop(false);
    setStopping(true);
    const ok = await stop.act("thread.cua_stop", { thread: t, node: id() });
    setAskStop(false);
    if (!ok) setStopping(false);
  };
  const build = stableItems<Row>();
  let box: HTMLDivElement | undefined;
  // Made once per permission (P1-2): a heartbeat, or a report of the same permissions, redraws no row.
  const items = createMemo((): PermissionItem[] =>
    build(
      cuaItems(props.n).filter((p) => !!str(p.name)),
      (p) => str(p.name),
      (pid, last) => {
        // The latest report of this permission, read where the row reads it: a new report redraws its words (P2-1).
        const latest = () => cuaItems(props.n).find((p) => str(p.name) === pid) ?? last();
        // The panel's own rule (`permissionRow`): the kit's words, and the press the machine says it can take.
        const row = () => permissionRow(latest(), machine(), on());
        const says = () => row().says;
        return {
          id: pid,
          get name() {
            return row().name;
          },
          get says() {
            return says();
          },
          how: true,
          // The node's repair hint (macOS: remove and add again, or restart computer use), under the row's own line.
          get detail() {
            return cuaDetail(latest(), says().line, machine().os);
          },
          get onPress() {
            const press = row().press;
            return props.online() && press ? () => own.act(press, { node: id(), permission: pid }) : undefined;
          },
        };
      },
    ),
  );
  const restartable = () => props.online() && on() && !!st()?.available && (state().word === CUA_WORDS.restart || state().word === t("settings.places.didntStart") || cuaMisattributed(st()));
  const sw = uid("cua");
  return (
    <div class="pcu" data-node={id()} ref={(el) => (box = el)}>
      <LSection find="Status" name={t("settingsInline.updates.status")} id={`${sw}-s`}>
        <LRows>
          <LSwitch find="Computer use" name={t("settings.places.computerUse")} checked={on()} disabled={!props.online() || own.busy()} label={t("settings.places.computerUse2", { name: name() })} onChange={(v) => (flip(v), true)} />
          <LSwitch
            find="Allow from other places" name={t("settings.places.allowOtherPlaces")}
            line={t("settings.places.threadsCloudSandboxesOtherMachines")}
            checked={set().remote_enabled !== false}
            disabled={!props.online() || !on() || own.busy()}
            label={t("settings.places.allowComputerUseOtherPlaces", { name: name() })}
            onChange={(v) => (void cfg({ remote_enabled: v }), true)}
          />
          <LRow find="State" name={t("settings.updates.state")} value={state().word} fault={state().fault} line={(state().fault || state().stands) && str(st()?.last_error) ? str(st()?.last_error) : undefined} />
        </LRows>
        <Show when={restartable() || (props.online() && on() && !!st())}>
          <LActs>
            <Show when={restartable()}>
              <button type="button" class="btn ton" disabled={own.busy()} onClick={() => void own.act("node.cua_restart", { node: id() })}>
                <Ic i="i-loop" class="ic s" />
                {t("settings.places.restartComputerUse")}
              </button>
            </Show>
            <Show when={props.online() && on() && !!st()}>
              <PressPill label={t("settingsInline.places.checkAgain")} name={t("settings.places.checkComputerUseAgain", { name: name() })} busy={CUA_WORDS.checking} onPress={() => own.act("node.cua_refresh", { node: id() })} />
            </Show>
          </LActs>
        </Show>
      </LSection>
      <Show when={items().length}>
        <LSection find="Permissions" name={t("settings.places.permissions")}>
          <PermissionList class="pcup" label={t("settings.places.computerUsePermissions", { name: name() })} lead={cuaLead(props.n, machine(), props.online(), on())} items={items()} />
        </LSection>
      </Show>
      <Show when={props.online() && on() && st()}>
        <LSection find="Screen in use" name={t("settings.places.screenUse")}>
          <LRows>
            <Show when={holder()} fallback={<LRow find="No thread is using the screen" name={t("settings.places.noThreadUsingScreen")} />}>
              <LRow
                name={titleOf(holder())}
                value={stopping() ? t("settings.places.stopping") : undefined}
                end={
                  <Show when={!stopping()}>
                    <button type="button" class="btn ton" disabled={stop.busy()} onClick={() => setAskStop(true)}>
                      <Ic i="i-stop" class="ic s" />
                      {t("settings.places.stopComputerUse")}
                    </button>
                  </Show>
                }
              />
            </Show>
          </LRows>
          <Why why={stop.why()} />
        </LSection>
        <Show when={waitingIds().length}>
          <LSection find="Waiting" name={t("settingsInline.places.waiting")} note={t(waitingIds().length === 1 ? "settingsInline.places.threads3.one" : "settingsInline.places.threads3.many", { n: waitingIds().length })}>
            <LRows>
              <For each={waitingIds()}>{(t) => <LRow name={titleOf(t)} />}</For>
            </LRows>
          </LSection>
        </Show>
        <LSection find="Live preview" name={t("settings.places.livePreview")}>
          <LRows>
            <LSwitch find="Show the preview in threads" name={t("settings.places.showPreviewThreads")} checked={set().pip_enabled !== false} disabled={own.busy()} onChange={(v) => (void cfg({ pip_enabled: v }), true)} />
            <LSwitch find="Minimize when idle" name={t("settings.places.minimizeWhenIdle")} checked={set().auto_minimize_pip_on_idle === true} disabled={own.busy()} onChange={(v) => (void cfg({ auto_minimize_pip_on_idle: v }), true)} />
            <li>
              <div class="us-row">
                <LWords name={t("settings.places.previewUpdates")} nameId={`${sw}-f`} />
                <span class="us-row-e">
                  <SelectIn
                    id={`${sw}-f`}
                    value={String(Number(set().pip_fps ?? 2) || 2)}
                    disabled={own.busy() || set().pip_enabled === false}
                    options={[1, 2, 3, 4, 5].map((f) => ({ value: String(f), name: f === 1 ? t("settings.places.onceSecond") : t("settings.places.timesSecond", { f }) }))}
                    onChange={(v) => void cfg({ pip_fps: Number(v) })}
                  />
                </span>
              </div>
            </li>
            <LSwitch find="Show the agent's cursor" name={t("settings.places.showAgentsCursor")} checked={set().cursor_highlight !== false} disabled={own.busy()} onChange={(v) => (void cfg({ cursor_highlight: v }), true)} />
          </LRows>
        </LSection>
      </Show>
      <Why why={own.why()} />
      <Confirm
        open={asking()}
        title={t("settings.places.turnOffComputerUse", { name: name() })}
        lead={t("settings.places.stopsUsingScreenMachineUntil")}
        ok={t("settings.places.turnOff2")}
        strong
        busy={own.busy()}
        why={own.why()}
        stops={{ groups: [{ name: t("settings.places.usingScreen"), items: holder() ? [titleOf(holder())] : [] }, { name: t("settings.places.waiting2"), items: waitingIds().map(titleOf), note: t("settings.places.wontGetScreen") }] }}
        onOk={() => void cfg({ enabled: false }).then((ok) => ok && setAsking(false))}
        onCancel={() => (setAsking(false), own.setWhy(""))}
      />
      <Confirm
        open={askStop()}
        title={t("settings.places.stopComputerUse2")}
        lead={t("settings.places.goesWithoutScreen", { titleOf: titleOf(holder()) })}
        ok={t("settings.places.stopComputerUse")}
        busy={stop.busy()}
        why={stop.why()}
        onOk={() => void stopNow()}
        onCancel={() => (setAskStop(false), stop.setWhy(""))}
      />
    </div>
  );
}

/** What each machine's drives said when last read, by node: the lists' tallies say it without reading again. */
const [volumesSeen, setVolumesSeen] = createSignal<Map<string, Row[]>>(new Map(), { ownedWrite: true });
/** The system each machine named with its drives, by node. */
const [volumesOs, setVolumesOs] = createSignal<Map<string, string>>(new Map(), { ownedWrite: true });
/** The machines whose drives are being read now. */
const [volumesLoading, setVolumesLoading] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
export { volumesSeen, volumesLoading };

function keepVolumes(nodeId: string, list: Row[], os: string): void {
  setVolumesSeen((m) => new Map(m).set(nodeId, list));
  setVolumesOs((m) => new Map(m).set(nodeId, os));
}

interface VolumesLook {
  fresh: boolean;
  done: Promise<void>;
}
/** The newest read out for each machine. */
const looks = new Map<string, VolumesLook>();
let lookSeq = 0;
/** The latest-begun read kept for each machine: one begun before it that answers after it is dropped. */
const keptLook = new Map<string, number>();

/**
 * Reads a machine's drives into `volumesSeen`; rejects when it can't. One read at a time: a call joins the one out,
 * except that a `fresh` one ("Check again") never settles for a cached one and goes beside it.
 */
export function readNodeVolumes(nodeId: string, fresh: boolean): Promise<void> {
  const out = looks.get(nodeId);
  if (out && (out.fresh || !fresh)) return out.done;
  const seq = ++lookSeq;
  const look: VolumesLook = { fresh, done: Promise.resolve() };
  looks.set(nodeId, look);
  setVolumesLoading((s) => new Set(s).add(nodeId));
  look.done = (async () => {
    try {
      const a = await read<Row>("files.volumes", fresh ? { node: nodeId, fresh: true } : { node: nodeId });
      if (seq < (keptLook.get(nodeId) ?? 0)) return;
      keptLook.set(nodeId, seq);
      keepVolumes(nodeId, (a.volumes as Row[] | undefined) ?? [], str(a.os));
    } finally {
      if (looks.get(nodeId) === look) {
        looks.delete(nodeId);
        setVolumesLoading((s) => new Set([...s].filter((x) => x !== nodeId)));
      }
    }
  })();
  return look.done;
}

/** Reads a machine's drives unasked: what Files already knows of them shows at once, and a failure leaves "Not read". */
function preloadVolumes(nodeId: string): void {
  const known = knownVolumes(nodeId);
  if (!untrack(volumesSeen).has(nodeId) && known && !known.fallback && Array.isArray(known.volumes)) keepVolumes(nodeId, known.volumes as unknown as Row[], str(known.os));
  void readNodeVolumes(nodeId, false).catch(() => {});
}

/**
 * While the caller is mounted, reads the drives of each machine in `online` once each time it comes in reach, and, as
 * the page is shown again (a phone or an iPad back in the app), of those still unread. None is in reach while the
 * hub's line is down (a read would fail at once), and all come in reach anew at each catch-up (`caughtUps`): after an
 * app's return the status holds a quick redial back, so the line says "open" throughout while the reads on it failed.
 */
export function usePreloadVolumes(online: () => string[]): void {
  let reach = new Set<string>();
  let line = -1;
  createEffect(
    () => ({ now: caughtUps(), ids: status()?.line === "open" ? online() : [] }),
    ({ now, ids }) => {
      const was = now === line ? reach : new Set<string>();
      line = now;
      reach = new Set(ids);
      for (const id of reach) if (!was.has(id)) preloadVolumes(id);
    },
  );
  const shown = () => {
    if (document.visibilityState !== "visible") return;
    for (const id of reach) if (!untrack(volumesSeen).has(id)) preloadVolumes(id);
  };
  document.addEventListener("visibilitychange", shown);
  onCleanup(() => document.removeEventListener("visibilitychange", shown));
}

/**
 * What a machine's File access page reads: its drives as last read by anyone (`volumesSeen`), its own looks, and why
 * its last one failed, until a read of this machine answers. `looked` is told the row whose "Check again" ended.
 */
export function useMachineDrives(id: () => string, online: () => boolean, looked: (row: string) => void) {
  // A memo: another machine's answer moves `volumesSeen` too, and an effect on it runs again even for the same drives.
  const vols = createMemo(() => volumesSeen().get(id()) ?? null);
  const os = () => volumesOs().get(id()) ?? "";
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const looking = () => volumesLoading().has(id());
  /** The row whose "Check again" is out: it alone reads "Checking". */
  const [pressed, setPressed] = createSignal<string | null>(null, { ownedWrite: true });
  // A plain flag, read at once: two presses in one tick see the first look under way.
  let out = false;
  let read0 = false;
  const look = async (fresh: boolean, from?: string) => {
    if (out) return;
    out = true;
    read0 = true;
    setPressed(from ?? null);
    setWhy("");
    try {
      await readNodeVolumes(id(), fresh);
    } catch {
      setWhy(t("settings.places.couldntReadMachinesDrives"));
    } finally {
      out = false;
      setPressed(null);
    }
    if (from !== undefined) looked(from);
  };
  // Read as the page opens, and when the machine comes online before it was read.
  createEffect(online, (up) => void (up && !read0 && look(false)));
  // Read since by Places (the line or the machine back, the page shown again): why an earlier read failed goes.
  createEffect(vols, (v) => void (v && setWhy("")));
  return { vols, os, why, looking, pressed, look };
}

/**
 * One machine's drives and folders (`files.volumes`), its page: read as it opens (joining Places' own read while that
 * is out), and shown from `volumesSeen`, so a read made for the lists shows here too. "Check again" reads them again
 * with `fresh: true`, one look at a time (a press while one is out sends nothing); only the pressed row reads
 * "Checking", every row stays the same object, and the focus stays on the pill pressed (P1-1).
 */
function FileAccessMachine(props: { n: Row; name?: string; online: () => boolean; away: string }): JSX.Element {
  const id = () => str(props.n.id);
  // The machine as Places names it (`machineName`: the hub's own by `hubLabel`), else its own name.
  const name = () => props.name || str(props.n.name) || t("settings.places.machine2");
  let box: HTMLDivElement | undefined;
  const { vols, os, why, looking, pressed, look } = useMachineDrives(id, () => props.online(), (row) => giveBack(box, row));
  const here = useThisComputer(id);
  const machine = (): Machine => ({ name: name(), os: os() || str(props.n.os), here: here(), macos: macOf(props.n).macos });
  // As last read: a row that is asked again takes nothing away from over the list or from the other rows.
  const said = createMemo(() => (vols() ?? []).map((v) => placeSays(volumePlace(v), machine())));
  // One line over the list names the switch for every drive. macOS 27.3 has none for Full Disk Access: with such a drive
  // the line would be wrong of it, so each row says its own steps instead, as computer use's rows do.
  const byHand = () => said().some((s) => s.byHand);
  const build = stableItems<Row>();
  const items = createMemo((): PermissionItem[] =>
    build(
      vols() ?? [],
      (v) => str(v.id) || str(v.path),
      (vid, last) => {
        // The latest read of this drive, from `vols()`: "Try again" and "Check again" redraw its words (P2-1).
        const latest = () => (vols() ?? []).find((v) => (str(v.id) || str(v.path)) === vid) ?? last();
        return {
        id: vid,
        get name() {
          return str(latest().name) || str(latest().path);
        },
        get says() {
          return placeSays(volumePlace(latest(), pressed() === vid), machine());
        },
        get how() {
          return byHand();
        },
        onPress: () => look(true, vid),
        };
      },
    ),
  );
  const access = () => hasFeature("folder_access_policy");
  // Under its folder access, why no drive is listed stands under the drives' own name, never as if of that choice.
  const under = (words: () => JSX.Element) => (
    <Show when={access()} fallback={words()}>
      <LSection find="Drives and folders" name={t("settings.places.drivesFolders")}>{words()}</LSection>
    </Show>
  );
  const Failed = () => (
    <p class="q">
      {why()}{" "}
      <button type="button" class="lk" onClick={() => void look(false)}>
        {t("settingsInline.settings.tryAgain")}
      </button>
    </p>
  );
  return (
    <div class="pfab" tabindex="-1" ref={(el) => (box = el)} data-node={id()}>
      {/* Held by the hub, so set while the machine is away too. */}
      <Show when={access()}>
        <MachineFolderAccess n={props.n} name={name()} />
      </Show>
      <Show when={props.online()} fallback={under(() => <LEmpty text={machineAwayWord(props.away)} />)}>
        <Show
          when={vols()}
          fallback={under(() => (
            <Show when={access() && why()} fallback={<LEmpty text={looking() ? PLACE_WORDS.checking : NOT_READ()} />}>
              <Failed />
            </Show>
          ))}
        >
          <LSection find="Drives and folders" name={t("settings.places.drivesFolders")} note={volumeTally(vols())}>
            <PermissionList
              label={t("settings.places.drivesFolders2", { name: name() })}
              lead={!byHand() && said().some((s) => s.steps.length) ? leadLine(machine(), str(vols()?.find((v) => str(v.permission_subject))?.permission_subject)) : ""}
              items={items()}
            />
          </LSection>
        </Show>
        <Show when={why() && (vols() || !access())}>
          <Failed />
        </Show>
      </Show>
    </div>
  );
}

/**
 * A machine's remote commands (RC-2): whether threads at other places may run commands on it, start there or move there
 * (one switch, `remoteWhat`), and the standing approvals that let their commands run there unasked, each with how much it
 * was used and its Revoke. The switch works while the machine is offline (the hub keeps the setting and sends it once it
 * is back, as Status's note says; the switch's own line stays what it covers); approvals stay listed after Off so they
 * can still be revoked, and say they are for commands only where the switch covers threads too. A new approval holds for
 * one project or for threads outside a project.
 */
function RemoteCommandsMachine(props: { n: Row; name?: string; online: () => boolean; connection: string; rules: () => RemoteRule[] }): JSX.Element {
  const m = useModel();
  const own = useAct(() => t("settingsInline.form.notChanged"));
  const ruleAct = useAct(() => t("settingsInline.form.notChanged"));
  const now = useSecond();
  const id = () => str(props.n.id);
  const name = () => props.name || str(props.n.name) || t("settings.places.machine2");
  const on = () => remoteCommandsOn(props.n);
  // Places an Allow was sent for: off offer until their approval is listed or the hub refuses it, so a second tap
  // before the first one's rule arrives never adds the same approval twice.
  const [pending, setPending] = createSignal<ReadonlySet<string>>(new Set());
  // Read at once as well: a signal set by a tap reads as before until the update settles, so a second tap in the same
  // turn would still see the place on offer.
  const sent = new Set<string>();
  const unpend = (...ps: string[]) => {
    for (const p of ps) sent.delete(p);
    setPending((s) => (ps.some((p) => s.has(p)) ? new Set([...s].filter((x) => !ps.includes(x))) : s));
  };
  createEffect(
    () => {
      const kept = new Set(props.rules().map((r) => r.place));
      return [...pending()].filter((p) => kept.has(p));
    },
    (listed) => void (listed.length && unpend(...listed)),
  );
  const options = createMemo(() => approvalOptions(m.projects(), props.rules()).filter((o) => !pending().has(o.value)));
  // The place picked: none until the member picks one ("Choose a project"), and none again after each Allow, so a tap
  // never approves a place no one chose.
  const [pick, setPick] = createSignal("");
  const picked = () => (options().some((o) => o.value === pick()) ? pick() : "");
  // Another machine's page drawn in its place: nothing picked or sent there carries over.
  createEffect(id, () => {
    sent.clear();
    setPending(new Set<string>());
    setPick("");
  });
  const where = (r: RemoteRule) => remotePlaceName(r.place, m.projects());
  const used = (r: RemoteRule) => ruleUse(r.uses, r.lastUsed, now());
  // Each approval's mark, as the place it holds for: the project's own, a house for threads outside a project.
  const mark = (r: RemoteRule) => {
    if (r.place === OUTSIDE) return <Ic i="i-home" class="ic s" />;
    const p = m.projects().find((x) => str(x.id) === r.place);
    return <ProjectIcon name={str(p?.name) || t("settingsInline.places.removedProject")} icon={p?.icon} class="ic s" />;
  };
  const usage = (r: () => RemoteRule) => (
    <span class="rcf prc-use">
      <span class="num">{used(r()).runs}</span>
      <Show when={used(r()).ago}>
        <span class="num">{used(r()).ago}</span>
      </Show>
    </span>
  );
  const revoke = (r: RemoteRule) => void ruleAct.act("rule.remove", { rule: r.id });
  const allow = () => {
    const p = picked();
    if (!p || ruleAct.busy() || sent.has(p)) return;
    sent.add(p);
    setPending((s) => new Set([...s, p]));
    setPick("");
    // Refused: back on offer and picked again, to try once more without picking it anew.
    void ruleAct.act("rule.add", approvalRule(id(), name(), p)).then((ok) => {
      if (ok) return;
      unpend(p);
      setPick((cur) => cur || p);
    });
  };
  const sw = uid("rcm");
  const os = () => str(props.n.os);
  return (
    <>
      {/* The machine the page is about: its mark and name, and whether it is online, as its row on Places says it. */}
      <div class="prc-id">
        <Ic i={osIcon(os())} class="ic" />
        <span class="prc-id-t">
          <span class="prc-id-n">{name()}</span>
          <span class="prc-id-c">{props.connection}</span>
        </span>
      </div>
      <LSection find="Status" name={t("settingsInline.updates.status")} id={`${sw}-s`} note={props.online() ? undefined : t("settings.places.takesEffectReconnect")}>
        <LRows>
          <LSwitch
            find={`Allow ${remoteWhat()}`} name={t("settings.places.allow", { remoteWhat: remoteWhat() })}
            line={remoteThreads() ? t("settings.places.cloudSandboxesOtherMachines") : undefined}
            describedBy={props.online() ? undefined : `${sw}-s-n`}
            checked={on()}
            disabled={own.busy()}
            label={t("settings.places.allow2", { remoteWhat: remoteWhat(), name: name() })}
            onChange={(v) => (void own.act("node.remote_commands_configure", { node: id(), enabled: v }), true)}
          />
        </LRows>
        <Why why={own.why()} />
      </LSection>
      <Show when={on() || props.rules().length > 0}>
        <LSection find="Standing approvals" name={t("settings.places.standingApprovals")} id={`${sw}-a`} note={remoteThreads() ? t("settings.places.commandsOnly") : undefined}>
          <Show when={props.rules().length} fallback={<p class="us-none">{t("settings.places.noneYet")}</p>}>
            <LRows label={t("settings.places.standingApprovals2", { name: name() })}>
              <For each={props.rules()} keyed={(r) => r.id}>
                {(r) => (
                  <LRow
                    name={where(r())}
                    lead={mark(r())}
                    // Its use: under the name on the phone, where beside it a long name would break mid-word; else at the row's end.
                    line={phone() ? usage(r) : undefined}
                    value={phone() ? undefined : usage(r)}
                    data={{ "data-rule": r().id }}
                    // On the phone Revoke is behind a quiet More (#19458), as Active VMs' Stop; the desktop keeps the button.
                    more={phone() ? { label: t("settings.places.more2", { where: where(r()) }), items: [{ value: "revoke", label: t("settings.places.revoke"), danger: true, disabled: ruleAct.busy() }], onSelect: () => revoke(r()) } : undefined}
                    end={
                      phone() ? undefined : (
                        <button type="button" class="u-btn quiet prc-rv" aria-label={t("settings.places.revokeRemoteCommandApproval", { where: where(r()) })} disabled={ruleAct.busy()} onClick={() => revoke(r())}>
                          {t("settings.places.revoke")}
                        </button>
                      )
                    }
                  />
                )}
              </For>
            </LRows>
          </Show>
          <Show when={on() && options().length}>
            <LRows label={t("settings.places.addApproval", { name: name() })} class="prc-add">
              <li>
                <div class="us-row">
                  <LWords name={t("settings.places.addApproval2")} nameId={`${sw}-n`} />
                  <span class="us-row-e">
                    <SelectIn id={`${sw}-n`} value={picked()} options={options()} placeholder={t("settings.places.chooseProject")} disabled={ruleAct.busy()} onChange={setPick} />
                    <button type="button" class="u-btn pri" disabled={ruleAct.busy() || !picked()} onClick={allow}>
                      {t("settingsInline.places.allow3")}
                    </button>
                  </span>
                </div>
              </li>
            </LRows>
          </Show>
          <Why why={ruleAct.why()} />
        </LSection>
      </Show>
    </>
  );
}

/** How a place stands, as its row and its page say it: switched off, away (in Health's words, a fault only when offline), full (with what queues), or nothing. */
function usePlaceState(close: () => void = leaveSettings) {
  const m = useModel();
  const health = useHealth();
  const running = useRows("thread", () => ({ kind: "thread", where: { state: "running" } }));
  const waiting = useRows("queue_entry", () => ({ kind: "queue_entry", where: { "waits_for.kind": "place" } }));
  const healthOf = (n: Row) => machineHealth(health(), n);
  // As the hub counts its slots: a cloud sandbox's run is at no place, and a top-level assistant main thread takes none.
  const runningOn = (p: Row) => runningOnPlace(running(), str(p.id), str(m.workspace()?.assistant_thread) || null);
  const queuedOn = (p: Row) => waitingOnPlace(waiting(), str(p.id));
  const placeLine = (p: Row): { line: string; act?: JSX.Element; bad?: boolean; full?: boolean } => {
    if (p.state === "off") return { line: t("settings.places.switchedOff") };
    const ran = str(p.node) ? healthOf({ id: str(p.node), name: str(p.name) }) : undefined;
    if (ran && !ran.up && placeState(ran) !== "offline") return { line: awaySaid(awayWordOf(ran)), bad: false };
    if (ran && !ran.up) return { line: ran.away_since ? t("settings.places.offlineSince", { hhmm: hhmm(Number(ran.away_since)) }) : t("settings.deviceConnections.offline"), bad: true };
    const n = runningOn(p);
    if (n >= Number(p.at_once ?? 0)) {
      const q = queuedOn(p);
      return {
        full: true,
        line: q ? t("settings.places.fullQueued", { q }) : t("settings.places.full"),
        act: (
          <button type="button" class="lk" aria-label={t("settings.places.queueBehind", { name: str(p.name) })} onClick={() => (close?.(), go({ project: where().project, screen: { kind: "queue" } }))}>
            {t("settings.places.queue2")}
          </button>
        ),
      };
    }
    return { line: "" };
  };
  return { placeLine, runningOn, queuedOn };
}

/** A group of places: a row each, which opens the place's page (`#/settings/places/<place>`). */
function PlaceGroup(props: { id: string; title: string; places: Row[]; nav: GoTo }): JSX.Element {
  const st = usePlaceState();
  return (
    <LSection name={props.title} id={props.id}>
      <Show when={props.places.length} fallback={<LEmpty text={t("settings.places.noneYet")} />}>
        <LRows>
          <For each={props.places} keyed={(p) => str(p.id)}>
            {(acc) => (
              <LRow
                name={str(acc().name)}
                line={(acc().state !== "off" && st.placeLine(acc()).line) || undefined}
                lineFault={st.placeLine(acc()).bad}
                value={threadsLabel({ placeOff: acc().state === "off", up: true, busy: st.runningOn(acc()), cap: Number(acc().at_once ?? 0) })}
                label={`${str(acc().name)}${factComma()}${threadsLabel({ placeOff: acc().state === "off", up: true, busy: st.runningOn(acc()), cap: Number(acc().at_once ?? 0) })}`}
                detailKey={str(acc().id)}
                onOpen={() => props.nav("places", [str(acc().id)])}
              />
            )}
          </For>
        </LRows>
      </Show>
    </LSection>
  );
}

/**
 * A place's page (a machine added by address, a local VM; 7.12, a place's page): "Place" (Name, On, State, Threads,
 * Queue), "Machine" (Kind, Where, Provider, Region), "Work" and "Access", every setting held at once from its own row
 * (no sheet stands in for the page, so Back always leaves the page itself); and "Remove {name}", which asks first with
 * what stops.
 */
function PlacePage(props: { place: Row; go: GoTo }): JSX.Element {
  const st = usePlaceState(leaveSettings);
  const running = useRows("thread", () => ({ kind: "thread", where: { state: "running" } }));
  const acc = () => props.place;
  const patch = usePlacePatch();
  const [asking, setAsking] = createSignal(false);
  const { why, busy, act, setWhy } = useAct(() => t("settingsInline.places.notRemoved"));
  const turn = useAct(() => t("settingsInline.form.notChanged"));
  // On in the place's lane too, its refusal said under the section as before (`turn.why()`).
  const turnPlace = usePlacePatch(turn);
  const node = () => kindOf(acc()) === "node";
  const kindWords = () => (node() ? (acc().where === "here" ? t("settings.places.machineHubsHost") : t("settingsInline.projectPage.machine")) : (PLACE_KIND[kindOf(acc())] ?? KIND[str(acc().where)]));
  const l = () => st.placeLine(acc());
  const here = () => running().filter((t) => t.place === acc().id);
  const remove = async () => {
    if (await act("place.remove", { place: str(acc().id) })) (setAsking(false), props.go("places"));
  };
  return (
    <LPage>
      <LSection find="Place" name={t("settings.places.place")}>
        <LRows>
          <LText find="Name" name={t("settingsInline.devices.name")} value={str(acc().name)} check={(v) => (v ? "" : t("settings.places.giveName"))} onSave={(v) => patch(acc, { name: v })} />
          <LSwitch find="On" name={t("settings.places.on")} checked={acc().state !== "off"} help={HELP.on} onChange={(v) => turnPlace(acc, { state: v ? "on" : "off" }).then((w) => w === true)} />
          <LRow find="State" name={t("settings.updates.state")} value={l().line || (acc().state === "off" ? t("settings.places.switchedOff") : t("settingsInline.projectPage.running"))} fault={l().bad} />
          <LRow find="Threads" name={t("settingsInline.places.threads")} value={acc().state === "off" ? t("settingsInline.advancedWords.off") : slotsLabel(st.runningOn(acc()), Number(acc().at_once ?? 0))} />
          <Show when={l().full}>
            <LRow find="Queue" name={t("settings.places.queue3")} value={st.queuedOn(acc()) ? t("settings.places.waiting3", { queuedOn: st.queuedOn(acc()) }) : t("settings.places.empty")} end={l().act} />
          </Show>
        </LRows>
        <Why why={turn.why()} />
      </LSection>
      <LSection find="Machine" name={t("settingsInline.projectPage.machine")}>
        <LRows>
          {/* What it is, in words: never set here (a place's kind is the hub's to decide). */}
          <LRow find="Kind" name={t("settings.places.kind")} value={kindWords()} />
          <Show when={acc().where !== "here"}>
            <LRow find="Where" name={t("settings.places.where")} value={KIND[str(acc().where)] ?? str(acc().where)} />
          </Show>
          <Show when={str(acc().provider) && acc().provider !== "here"}>
            <LRow find="Provider" name={t("settingsInline.places.provider")} value={str(acc().provider)} />
          </Show>
          {/* A provider's region: this computer has none, unless one was set before. */}
          <Show when={acc().where !== "here" || !!str(acc().region)}>
            <LText find="Region" name={t("settings.places.region")} value={str(acc().region)} none={t("settingsInline.projectPage.none")} line={BOAT_REGIONS[str(acc().region)]} onSave={(v) => patch(acc, { region: v })} />
          </Show>
        </LRows>
      </LSection>
      <PlaceWork place={acc()} name={str(acc().name)} />
      {/* The hub takes no thread, so only a node is used by anyone. */}
      <Show when={node()}>
        <LReachSection target={{ kind: "place", place: str(acc().id) }} row={acc()} name={str(acc().name)} />
      </Show>
      <LDanger label={t("settingsInline.form.remove", { name: str(acc().name) })} disabled={busy()} why={why()} onPress={() => setAsking(true)} />
      <Confirm
        open={asking()}
        title={t("settingsInline.detailParts.remove", { name: str(acc().name) })}
        lead={here().length ? t("settings.places.stopThreadsFirst") : t("settings.places.nothingRunsThereNow")}
        ok={t("settingsInline.settings.remove3")}
        strong
        busy={busy()}
        why={why()}
        stops={{ groups: [{ name: t("settingsInline.places.threads"), items: here().map((one) => str(one.title) || t("settingsInline.updates.untitled")), note: t("settingsInline.projectPage.running") }] }}
        onOk={() => void remove()}
        onCancel={() => (setAsking(false), setWhy(""))}
      />
    </LPage>
  );
}

// ------------------------------------------------------------ Add node

function AddNode(props: { toSandbox: () => void }): JSX.Element {
  const m = useModel();
  const nodeRows = useRows("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const now = useSecond();
  const [multi, setMulti] = createSignal(false);
  const [exp, setExp] = createSignal<"1h" | "24h">("1h");
  const [max, setMax] = createSignal<number | null>(null);
  const [tok, setTok] = createSignal<Row | null>(null, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  // A command being made (the first, a change below, Try again, New command): the one before it is off the screen.
  const [loading, setLoading] = createSignal(false, { ownedWrite: true });
  let gone = false;
  onCleanup(() => void (gone = true));
  const id = uid("an");
  const enrollment = () => (((m.workspace()?.enrollments as Row[] | undefined) ?? []).find((e) => e.id === tok()?.enrollment) ?? null) as Row | null;
  let n = 0;
  const mint = async (args: Record<string, unknown>) => {
    await null;
    const mine = ++n;
    const was = tok();
    setWhy("");
    setLoading(true);
    try {
      const got = await asked<Row>("node.join_token", args);
      // The token this ask replaces is of no more use once it is off the screen: nothing joins with it.
      const replaced = () => {
        const e = (((m.workspace()?.enrollments as Row[] | undefined) ?? []).find((x) => x.id === was?.enrollment) ?? null) as Row | null;
        if (was?.enrollment && !(Number(e?.uses ?? 0) > 0)) void send("token.revoke", { enrollment: str(was.enrollment) }).answer.catch(() => {});
      };
      // Overtaken by a newer ask, or the page went: the token it made is of use to nobody. The page gone while this,
      // the newest ask, was out: the one it was asked to replace goes too, as it would have on screen.
      if (mine !== n || gone) {
        if (got?.enrollment) void send("token.revoke", { enrollment: str(got.enrollment) }).answer.catch(() => {});
        if (mine === n) replaced();
        return;
      }
      setTok(got);
      replaced();
    } catch (e) {
      if (mine === n) setWhy(t("settings.places.couldntMakeJoinCommandTry"));
    } finally {
      if (mine === n) setLoading(false);
    }
  };
  // A change below makes a new command and stops the one before; so do "Try again" and "New command" (`again`).
  const [again, setAgain] = createSignal(0);
  createEffect(
    () => (multi() ? `m|${exp()}|${max() ?? ""}|${again()}` : `s|${again()}`),
    () => void mint(multi() ? { multi: true, expires: exp(), ...(max() ? { max_uses: max() } : {}) } : {}),
  );
  const [revoking, setRevoking] = createSignal(false);
  const left = () => (tok() ? (Number(tok()!.expires_at) - now()) / 1000 : 0);
  const joined = () => {
    const ids = ((enrollment()?.joined as string[] | undefined) ?? []).map(String);
    return ids.map((j) => nodeRows().find((r) => r.id === j) ?? { id: j, name: j });
  };
  const lines = () => [str(tok()?.install), str(tok()?.join)].filter(Boolean);
  const revoke = async () => {
    const e = str(tok()?.enrollment);
    if (!e) return;
    const a = await send("token.revoke", { enrollment: e }).answer.catch(() => null);
    if (!a?.ok) return void setWhy(plainWords(str((a as { reason?: unknown } | null)?.reason), t("settings.devices.notRevoked")));
    setTok(null);
    setMax(null);
    setMulti(false);
  };
  // Hosted as a page of Places (no drawer round it now): one body, its parts a gap apart (`.plc2 .pdb`).
  return (
    <>
      <div class="pdb pan">
        <p class="q">{t("settings.places.runMacosLinuxMachineConnect")}</p>
        <div class="pdg">
          <h3>{t("settings.places.installJoin")}</h3>
          <Show
            when={!loading() && lines().length}
            fallback={
              <Show when={!loading() && why()} fallback={<Making class="pjw" pending="join" label={t("settings.places.generatingJoinCommand")} />}>
                <p class="q why" role="alert">
                  {why()}{" "}
                  <button type="button" class="lk" onClick={() => setAgain(again() + 1)}>
                    {t("settingsInline.settings.tryAgain")}
                  </button>
                </p>
              </Show>
            }
          >
            <Cmd lines={lines()} label={t("settings.places.copyInstallJoinCommands")} mark={str(tok()?.token) || undefined} />
            <span class="q num" data-ttl>
              {left() > 0 ? t("settings.places.expiresIn", { clock: clock(left()) }) : t("settings.places.expired")}{" "}
              {multi() ? t("settings.places.anyMachineRunsJoinsUntil") : t("settings.places.worksOneMachine")}
            </span>
            <Show when={left() <= 0}>
              <button type="button" class="btn ton" onClick={() => setAgain(again() + 1)}>
                {t("settings.places.newCommand")}
              </button>
            </Show>
            {/* A refused "Revoke token" is said here too, beside the command it left standing (P2-8). */}
            <Why why={why()} />
          </Show>
        </div>
        <div class="ptg">
          <div class="ptgr">
            <span class="kl" id={`${id}-m`}>
              {t("settings.places.allowMultipleMachines")}
            </span>
            <Toggle class="u-switch" checked={multi()} aria-labelledby={`${id}-m`} onCheckedChange={(v: boolean) => setMulti(v)}>
              <i />
            </Toggle>
          </div>
          <Show when={multi()}>
            <div class="ptgb">
              <SegmentedControl class="seg" aria-label={t("settings.places.tokenExpiresAfter")} value={exp()} onValueChange={(v: string | null) => v && setExp(v as "1h" | "24h")}>
                <SegmentedControlItem value="1h">{t("settingsInline.advancedWords.n1Hour")}</SegmentedControlItem>
                <SegmentedControlItem value="24h">{t("settings.settings.n24Hours")}</SegmentedControlItem>
              </SegmentedControl>
              <label class="fld num pmx">
                <span class="sr">{t("settings.places.maxUses")}</span>
                <input
                  type="number"
                  inputmode="numeric"
                  min="1"
                  step="1"
                  placeholder={t("settings.places.maxUses")}
                  value={max() === null ? "" : String(max())}
                  onChange={(e) => {
                    const v = Math.round(Number(e.currentTarget.value));
                    setMax(e.currentTarget.value.trim() && v >= 1 ? v : null);
                  }}
                />
              </label>
              <span class="sp" />
              <button type="button" class="btn ton" onClick={() => setRevoking(true)}>
                <Ic i="i-x" class="ic s" />
                {t("settings.places.revokeToken")}
              </button>
            </div>
          </Show>
        </div>
        <For each={joined()}>
          {(j) => (
            <div class="pfd" data-joined={str(j.id)}>
              <Ic i="i-check" />
              <span>
                <b>{str(j.name)}</b>
                <Show when={str(j.os)}>
                  <span class="q">{str(j.os)}</span>
                </Show>
              </span>
              <span class="q">{t("settings.places.joined")}</span>
            </div>
          )}
        </For>
        <Show when={multi() || !joined().length}>
          <div class="pwt" role="status">
            <span class="run" aria-hidden="true">
              <i />
            </span>
            <span>{joined().length ? t("settings.places.waitingMoreMachines") : t("settings.places.waitingMachine")}</span>
          </div>
        </Show>
        <p class="pas">
          <button type="button" class="lk" onClick={() => props.toSandbox()}>
            {t("settings.places.useCloudSandboxesInstead")}
          </button>
        </p>
      </div>
      <Confirm
        open={revoking()}
        title={t("settings.places.revokeToken2")}
        lead={t("settings.places.machineRunsCommandNowCant")}
        ok={t("settings.places.revokeToken")}
        stops={{ groups: [{ name: t("settings.places.machinesJoined"), items: joined().map((j) => str(j.name)), note: t("settings.places.stayJoined") }] }}
        onOk={() => (setRevoking(false), void revoke())}
        onCancel={() => setRevoking(false)}
      />
    </>
  );
}

// ------------------------------------------------------------ Connection

/** The way a phone pairs through, in a sentence's words (Local network's Pair phone). */
const PAIR_THROUGH = { relay: "pill.link", tailscale: "Tailscale", get custom() { return t("settings.devices.address3"); }, get local() { return t("settings.devices.computer"); } } as const;

function Connection(props: { host: string; os: string }): JSX.Element {
  const m = useModel();
  const c = () => connectionOf(m.workspace());
  const [qr, setQr] = createSignal(false);
  const [lanQr, setLanQr] = createSignal(false);
  const { why, busy, act } = useAct(() => t("settingsInline.form.notChanged"));
  const id = uid("cn");
  const copy = (v: string) => void navigator.clipboard?.writeText(v).catch(() => {});
  const lanOn = () => c().lanOn && !!c().lanFound;
  // A pairing link never goes over the local network (the hub refuses it: the new screen's token would cross it in
  // the clear), nor to 127.0.0.1, which a phone cannot open: the phone pairs the best other way, then adds the local
  // network as a way of its own. With none, Pair phone is not offered here.
  const lanPairVia = () => defaultVia(c());
  // Hosted as a page of Places (no drawer round it now): one body, its parts a gap apart (`.plc2 .pdb`), as Add machine.
  return (
    <div class="pdb">
      <p class="q">{props.host === HUB_LABEL() ? t("settings.places.howScreensReach") : t("settings.places.howScreensReachOn", { host: props.host })}</p>
      <ul class="pcn">
        {/* The relay first (R13): pill.link is the way a screen reaches the hub from anywhere. */}
        <li class="pcnr">
          <RelayControl />
        </li>
        <li>
          <div class="pcnh">
            <Ic i={osIcon(props.os)} />
            <span>
              <b>{t("settings.places.localMachine")}</b>
              <span class="q cd">{c().local}</span>
            </span>
            <span class="chip">{t("settings.places.on")}</span>
          </div>
        </li>
        <li class={c().tsOn && c().tsFound ? undefined : "is-off"}>
          <div class="pcnh">
            <Ic i="i-link" />
            <span>
              <b id={`${id}-t`}>Tailscale</b>
              <span class="q">{c().tsFound ? (c().tsOn ? t("settings.places.on3") : t("settingsInline.advancedWords.off")) : c().tsSetup ? t("settings.devices.notSharingHubYet") : t("settings.devices.notHubsComputer")}</span>
            </span>
            <Toggle class="u-switch" checked={c().tsOn && !!c().tsFound} disabled={!c().tsFound || busy()} aria-labelledby={`${id}-t`} onCheckedChange={(v: boolean) => (v || setQr(false), void act("workspace.set_connection", { tailscale: v }))}>
              <i />
            </Toggle>
          </div>
          <Show when={c().tsOn && c().tsFound}>
            <div class="pcnb">
              <span class="q cd one">{c().tsFound}</span>
              <div class="pcna">
                <button type="button" class="btn ton" onClick={() => copy(c().tsFound)}>
                  <Ic i="i-copy" class="ic s" />
                  {t("settingsInline.places.copyLink")}
                </button>
                <button type="button" class="btn ton" aria-expanded={qr() ? "true" : "false"} aria-controls={`${id}-q`} onClick={() => setQr(!qr())}>
                  <Ic i="i-qr" class="ic s" />
                  {t("settings.places.pairPhone")}
                </button>
              </div>
              <Show when={qr()}>
                <div id={`${id}-q`}>
                  <PairBox via="tailscale" />
                </div>
              </Show>
            </div>
          </Show>
          <Show when={!c().tsFound && c().tsSetup}>
            <div class="pcnb">
              <TailscaleSetup line={c().tsSetup} />
            </div>
          </Show>
        </li>
        <li class={lanOn() ? undefined : "is-off"}>
          <div class="pcnh">
            <Ic i="i-link" />
            <span>
              <b id={`${id}-l`}>{t("settings.devices.localNetwork")}</b>
              <span class="q">{c().lanFound ? (c().lanOn ? t("settings.places.on4") : t("settingsInline.advancedWords.off")) : t("settings.devices.computerOnly")}</span>
            </span>
            <Toggle class="u-switch" checked={lanOn()} disabled={!c().lanFound || busy()} aria-labelledby={`${id}-l`} onCheckedChange={(v: boolean) => (v || setLanQr(false), void act("workspace.set_connection", { lan: v }))}>
              <i />
            </Toggle>
          </div>
          <Show when={lanOn()}>
            <div class="pcnb">
              <span class="q cd one">{c().lanFound}</span>
              <div class="pcna">
                <button type="button" class="btn ton" onClick={() => copy(c().lanFound)}>
                  <Ic i="i-copy" class="ic s" />
                  {t("settings.places.copyAddress")}
                </button>
                <Show when={lanPairVia() !== "local"}>
                  <button type="button" class="btn ton" aria-expanded={lanQr() ? "true" : "false"} aria-controls={`${id}-lq`} onClick={() => setLanQr(!lanQr())}>
                    <Ic i="i-qr" class="ic s" />
                    {t("settings.places.pairPhone")}
                  </button>
                </Show>
              </div>
              <Show when={lanPairVia() === "local"}>
                <p class="q">{t("settings.places.pairPhoneTurnPillLink")}</p>
              </Show>
              <Show when={lanQr() && lanPairVia() !== "local"}>
                <div id={`${id}-lq`} class="pcnq">
                  <p class="q">{t("settings.places.pairsThroughThenAddLocal", { through: PAIR_THROUGH[lanPairVia()] })}</p>
                  <PairBox via={lanPairVia()} />
                </div>
              </Show>
            </div>
          </Show>
          <Show when={!c().lanFound && c().lanSetup}>
            <div class="pcnb">
              <LanSetup setup={c().lanSetup} />
            </div>
          </Show>
        </li>
        <Show when={c().custom}>
          <li>
            <div class="pcnh">
              <Ic i="i-link" />
              <span>
                <b>{t("settings.devices.address2")}</b>
                <span class="q cd one">{c().custom}</span>
              </span>
              <button type="button" class="btn ton" onClick={() => copy(c().custom)}>
                <Ic i="i-copy" class="ic s" />
                {t("settingsInline.places.copyLink")}
              </button>
            </div>
          </li>
        </Show>
      </ul>
      <Why why={why()} />
    </div>
  );
}

// ------------------------------------------------------------ Move hub

type Dest = "node" | "new";
type NewMode = "standalone" | "with_node";
type OldNodeChoice = "keep" | "pause" | "off";
const OLD_WORD: Record<OldNodeChoice, string> = { get keep() { return t("settings.places.keepsRunning"); }, get pause() { return t("settings.places.pauses2"); }, get off() { return t("settings.places.turnsOff"); } };

function Opt(props: { name: string; value: string; current: string; title: string; sub?: string; right?: string; disabled?: boolean; onPick: (v: string) => void }): JSX.Element {
  return (
    <label class={{ popt: true, on: props.current === props.value, dis: !!props.disabled }}>
      <input type="radio" name={props.name} value={props.value} checked={props.current === props.value} disabled={props.disabled} onChange={() => props.onPick(props.value)} />
      <span>
        <b>{props.title}</b>
        <Show when={props.sub}>
          <span class="q">{props.sub}</span>
        </Show>
      </span>
      <Show when={props.right}>
        <span class="q r">{props.right}</span>
      </Show>
    </label>
  );
}

/** Its children from the first moment `when` holds, and kept from then on: a line that drops and catches up again takes no step back. */
function Once(props: { when: boolean; children: JSX.Element }): JSX.Element {
  const open = createMemo<boolean>((was) => !!was || props.when);
  return <Show when={open()}>{props.children}</Show>;
}

function MoveHub(props: { nodes: Row[]; localId: string; hasLocal: boolean; host: string; online: (n: Row) => boolean; busyOn: (n: Row) => number; beat: (n: Row) => string; close: () => void; bind: (cancel: () => void) => void }): JSX.Element {
  const m = useModel();
  const now = useSecond();
  // Whether the machine the hub leaves has a node to keep, pause or turn off: as it was when the wizard opened.
  const skip = untrack(() => !props.hasLocal);
  const local = untrack(() => props.nodes.find((n) => n.id === props.localId));
  const [step, setStep] = createSignal(0);
  const [dest, setDest] = createSignal<Dest>("node");
  const [target, setTarget] = createSignal("");
  const [newMode, setNewMode] = createSignal<NewMode>("standalone");
  const [old, setOld] = createSignal<OldNodeChoice>("keep");
  const [minted, setMinted] = createSignal<Row | null>(null, { ownedWrite: true });
  const [pre, setPre] = createSignal<Row | null>(null, { ownedWrite: true });
  const [checking, setChecking] = createSignal(false, { ownedWrite: true });
  const [starting, setStarting] = createSignal(false, { ownedWrite: true });
  const { why, setWhy } = useAct(() => t("settings.places.notMoved"));
  const others = () => props.nodes.filter((n) => n.id !== props.localId);
  const tgt = () => others().find((n) => n.id === target());
  const destArg = () => (dest() === "node" ? { kind: "node", node: target() } : { kind: "new", mode: newMode() });
  const oldArg = () => (skip ? {} : { old_node: old() });
  const can = () => (step() === 0 ? (dest() === "node" ? !!tgt() && props.online(tgt()!) : true) : step() === 2 ? !!pre()?.ok && !checking() : true);
  const left = () => (minted() ? (Number(minted()!.expires_at) - now()) / 1000 : 0);
  const toName = () => (dest() === "node" ? str(tgt()?.name) : "") || t("settings.places.newMachine2");
  const check = async () => {
    setChecking(true);
    setPre(null);
    setWhy("");
    try {
      setPre(await read<Row>("hub.move_preflight", { dest: destArg(), ...oldArg() }));
    } catch (e) {
      setWhy(plainWords(e instanceof Error ? e.message : "", t("settings.places.couldntCheckTryAgain")));
    } finally {
      setChecking(false);
    }
  };
  const next = () => {
    const to = step() === 0 && skip ? 2 : step() + 1;
    setStep(to);
    if (to === 2) void check();
  };
  const back = () => setStep(step() === 2 && skip ? 0 : step() - 1);
  /** Starts the move: once. A second press while it is on its way, or after, does nothing, and an answer with no token never replaces the one shown. */
  const start = async () => {
    if (starting() || minted()) return;
    setStarting(true);
    setWhy("");
    try {
      const out = await asked<Row>("workspace.move_hub", { dest: destArg(), ...oldArg() });
      if (str(out.token)) setMinted(out);
      else setWhy(t("settings.places.moveUnderWayAlreadyCall"));
    } catch (e) {
      setWhy(plainWords(e instanceof Error ? e.message : "", t("settings.updates.notStarted")));
    } finally {
      setStarting(false);
    }
  };
  // Call off asks first once a move was started (Delta 2): before that there is nothing to call off.
  const [askOff, setAskOff] = createSignal(false);
  const callOff = () => (minted() ? setAskOff(true) : props.close());
  const sureOff = () => {
    void send("workspace.move_hub", {}).answer.catch(() => {});
    setAskOff(false);
    props.close();
  };
  // Escape, the scrim and Close: a move it started stays under way (Places shows it, with Call off).
  props.bind(() => props.close());
  const keepWord = (n: Row) => (stateOf(n) === "running" ? t("settings.places.keepsRunning") : stateOf(n) === "paused" ? t("settings.places.staysPaused") : t("settings.places.staysOff"));
  const steps = () => [t("settings.places.destination"), skip ? t("settings.places.localThreads") : t("settings.places.threads4", { host: props.host }), t("settings.places.preflight"), t("settings.places.cutover")];
  const checks = () => ((pre()?.checks as Row[] | undefined) ?? []);
  const plan = () => ((pre()?.plan as unknown[] | undefined) ?? []).map((p) => (typeof p === "string" ? p : str((p as Row).step ?? (p as Row).said ?? JSON.stringify(p))));
  const from = () => (pre()?.from ?? {}) as Row;
  const toRow = () => (pre()?.to ?? {}) as Row;
  /**
   * Where the snapshot goes: the folder the hub named for it, else one named here for this move, so every command
   * copied names the same real folder and none is left to fill in.
   */
  const snapshot = createMemo(() => {
    const out = minted();
    if (!out) return "";
    const named = str(out.snapshot_folder) || str(out.snapshot);
    if (named) return named;
    const at = new Date(Number(out.made_at) || Date.now());
    const two = (n: number) => String(n).padStart(2, "0");
    return `pill-hub-move-${at.getFullYear()}${two(at.getMonth() + 1)}${two(at.getDate())}-${two(at.getHours())}${two(at.getMinutes())}`;
  });
  const moveIn = () => str(minted()?.join).replaceAll("<snapshot-folder>", snapshot());
  return (
    <>
      <div class="pdb pwz" data-unsaved={step() > 0 || minted() ? "" : undefined}>
        <ol class="pwzs" aria-label={t("settingsInline.updates.steps")}>
          <For each={steps()}>
            {(s, i) => {
              const st = () => (i() === 1 && skip ? "skip" : i() < step() ? "done" : i() === step() ? "cur" : "");
              return (
                <li class={st()} aria-current={i() === step() ? "step" : undefined}>
                  <Show when={st() === "done"}>
                    <Ic i="i-check" class="ic s" />
                  </Show>
                  {/* "Threads on <host>": the one step that gives way on a narrow track, cut short, whole in its title. */}
                  <span class="pwzs-l" title={i() === 1 ? s : undefined}>
                    {s}
                  </span>
                  <Show when={st() === "skip"}>
                    <span class="q">{t("settings.places.skipped")}</span>
                  </Show>
                </li>
              );
            }}
          </For>
        </ol>
        <Show when={step() === 0}>
          <h3>{t("settings.places.whereShouldHubGo")}</h3>
          <fieldset class="popts two">
            <legend class="sr">{t("settings.places.destination")}</legend>
            <Opt name="dest" value="node" current={dest()} title={t("settings.places.existingMachine")} sub={t(others().length === 1 ? "settings.places.machinesPaired.one" : "settings.places.machinesPaired.many", { n: others().length })} onPick={(v) => (setDest(v as Dest), setTarget(""))} />
            <Opt name="dest" value="new" current={dest()} title={t("settings.places.newMachine3")} sub={t("settings.places.installPillThere")} onPick={(v) => (setDest(v as Dest), setTarget(""))} />
          </fieldset>
          {/* The second level, under the destination: its own quiet label and flat rows, never a third and fourth
              option of the same group. With no other machine paired there is nothing to choose: one line says so. */}
          <Show
            when={dest() === "node"}
            fallback={
              <>
                <p class="pwz-sub" aria-hidden="true">
                  {t("settings.places.whatRunThere")}
                </p>
                <fieldset class="popts sub">
                  <legend class="sr">{t("settings.places.whatRunNewMachine")}</legend>
                  <Opt name="mode" value="standalone" current={newMode()} title={t("settings.places.standaloneHub")} sub={t("settings.places.threadsRunOtherMachines")} onPick={(v) => setNewMode(v as NewMode)} />
                  <Opt name="mode" value="with_node" current={newMode()} title={t("settings.places.hubMachine")} sub={t("settings.places.runsThreadsThereToo")} onPick={(v) => setNewMode(v as NewMode)} />
                </fieldset>
              </>
            }
          >
            <Show when={others().length} fallback={<p class="q pwz-empty">{t("settings.places.noOtherMachinePairedYet")}</p>}>
              <p class="pwz-sub" aria-hidden="true">
                {t("settings.places.chooseMachine")}
              </p>
              <fieldset class="popts sub">
                <legend class="sr">{t("settings.places.machineHostHub")}</legend>
                <For each={others()}>
                  {(n) => <Opt name="target" value={str(n.id)} current={target()} title={str(n.name)} sub={str(n.os)} right={props.online(n) ? keepWord(n) : props.beat(n)} disabled={!props.online(n)} onPick={setTarget} />}
                </For>
              </fieldset>
            </Show>
            <Show when={tgt()}>
              {(to) => (
                <p class="pnt">
                  <Ic i="i-check" class="ic s" />
                  <span>
                    <Within words={t(stateOf(to()) === "running" ? "settings.places.becomesHubMachine" : "settings.places.becomesHub", { name: asPart(str(to().name)) })} draw={(v) => <b>{v}</b>} />
                    <Show when={stateOf(to()) === "running" && props.busyOn(to())}>{(n) => <>{" "}{t(n() === 1 ? "settings.places.itsThreadsKeep.one" : "settings.places.itsThreadsKeep.many", { n: n() })}</>}</Show>
                  </span>
                </p>
              )}
            </Show>
          </Show>
        </Show>
        <Show when={step() === 1}>
          <h3>{t("settings.places.threads5", { host: props.host })}</h3>
          <fieldset class="popts">
            <legend class="sr">{t("settings.places.workOldMachine")}</legend>
            <Opt name="old" value="keep" current={old()} title={t("settings.places.keepRunningThreads")} sub={local && props.busyOn(local) ? t(props.busyOn(local) === 1 ? "settings.places.reconnectsNewHubThreads.one" : "settings.places.reconnectsNewHubThreads.many", { n: props.busyOn(local) }) : t("settings.places.reconnectsNewHub")} onPick={(v) => setOld(v as OldNodeChoice)} />
            <Opt name="old" value="pause" current={old()} title={t("settings.places.pauseMachine")} sub={t("settings.places.runningThreadsFinishTakesNo")} onPick={(v) => setOld(v as OldNodeChoice)} />
            <Opt name="old" value="off" current={old()} title={t("settings.places.turnOffMachine")} sub={t("settings.places.runningThreadsStopTurnBack")} onPick={(v) => setOld(v as OldNodeChoice)} />
          </fieldset>
        </Show>
        <Show when={step() === 2}>
          <h3>{checking() ? t("settingsInline.updates.checking") : pre()?.ok ? t("settings.places.readyMove") : t("settings.places.notReadyMove")}</h3>
          <Show when={pre()}>
            <dl class="pfa">
              <div>
                <dt class="q">{t("settings.updates.from")}</dt>
                <dd>
                  <b>{str(from().name) ? hubLabel(str(from().name)) : props.host}</b>
                  <span class="q">{from().has_node ? t("settings.places.hubMachine") : t("settings.places.standaloneHub")}</span>
                </dd>
              </div>
              <div>
                <dt class="q">{t("settings.places.to")}</dt>
                <dd>
                  <b>{str(toRow().name) || str(tgt()?.name) || t("settings.places.newMachine3")}</b>
                  <span class="q">{str(toRow().role)}</span>
                </dd>
              </div>
              <Show when={!skip}>
                <div>
                  <dt class="q">{t("settings.places.threads4", { host: props.host })}</dt>
                  <dd>
                    <b>{OLD_WORD[old()]}</b>
                  </dd>
                </div>
              </Show>
            </dl>
            <ul class="pck" aria-label={t("settings.places.checks")}>
              <For each={checks()}>
                {(c) => (
                  <li class={c.ok ? "ok" : "bad"}>
                    <Ic i={c.ok ? "i-check" : "i-fail"} class="ic s" />
                    <span>{str(c.name)}</span>
                    <span class="q">{str(c.said)}</span>
                  </li>
                )}
              </For>
            </ul>
            <Show when={plan().length}>
              <ol class="ppn2" aria-label={t("settings.places.plan")}>
                <For each={plan()}>{(p) => <li>{p}</li>}</For>
              </ol>
            </Show>
          </Show>
        </Show>
        <Show when={step() === 3}>
          <Show
            when={minted()}
            fallback={
              <>
                <h3>{t("settings.places.startMove")}</h3>
                <p class="q">{t("settings.places.getOneTimeTokenThree")}</p>
              </>
            }
          >
            <h3>{t("settings.places.moveHub2", { toName: toName() })}</h3>
            <ol class="prb" aria-label={t("settings.places.cutover")}>
              <li>
                <span>{t("settings.places.hub3")}</span>
                <Cmd lines={[`pill-hub snapshot export ${snapshot()}`]} label={t("settings.places.copyExportCommand")} />
              </li>
              <li>
                <span>
                  <Within words={t("settings.places.copyTo", { file: asPart(snapshot()), name: toName() })} draw={(v) => <code>{v}</code>} />
                </span>
              </li>
              <li>
                <span>{t("settings.places.on5", { toName: toName() })}</span>
                <Cmd lines={[str(minted()!.install), moveIn(), "pill-hub run"].filter(Boolean)} label={t("settings.places.copyMoveCommands")} mark={str(minted()!.token) || undefined} />
                <Show when={moveIn().includes("--existing-node")}>
                  <span class="q">{t("settings.places.thenRestartPillThereMove")}</span>
                </Show>
              </li>
            </ol>
            <span class="q num" data-ttl>
              {left() > 0 ? t("settings.places.tokenExpires", { clock: clock(left()) }) : t("settings.places.tokenExpired")}
            </span>
          </Show>
        </Show>
        <Why why={why()} />
      </div>
      <div class="pdf">
        <Show
          when={step() === 3 && minted()}
          fallback={
            <button type="button" class="btn ton" onClick={() => (step() ? back() : props.close())}>
              {step() ? t("settingsInline.places.back") : t("settingsInline.form.cancel")}
            </button>
          }
        >
          <button type="button" class="btn ton" onClick={callOff}>
            {t("settings.places.callOffMove2")}
          </button>
        </Show>
        <span class="sp" />
        <Show
          when={step() === 3}
          fallback={
            <button type="button" class="btn pri" disabled={!can()} onClick={next}>
              {t("settingsInline.places.continue")}
            </button>
          }
        >
          <Show
            when={minted()}
            fallback={
              <button type="button" class="btn pri" disabled={starting()} aria-busy={starting() ? "true" : undefined} onClick={() => void start()}>
                <Ic i="i-swap" class="ic s" />
                {t("settings.places.startMove2")}
              </button>
            }
          >
            <button type="button" class="btn pri" onClick={props.close}>
              {t("settingsInline.form.done")}
            </button>
          </Show>
        </Show>
      </div>
      <Confirm
        open={askOff()}
        title={t("settings.places.callOffMove")}
        lead={t("settings.places.hubStaysMachineTokenMade2")}
        ok={t("settings.places.callOffMove2")}
        onOk={sureOff}
        onCancel={() => setAskOff(false)}
      />
    </>
  );
}

/**
 * Opens an unsent brief for an agent to build something (an integration, a channel plugin, a sandbox plugin): the
 * settings window closes and the new thread waits, Not sent, until the member presses Start. Nothing is sent here.
 */
export function BuildWithAgent(props: { label: string; brief: () => Brief; close?: () => void; class?: string; sub?: string }): JSX.Element {
  // A ledger row (`us-row`) is drawn as its sibling `LRow`s are: the words on the column's start edge, no mark before
  // them, and the chevron on its end edge.
  const row = () => !!props.class?.split(/\s+/).includes("us-row");
  return (
    <button
      type="button"
      class={props.class ?? "btn"}
      onClick={() => {
        const b = props.brief();
        props.close?.();
        discussBrief(b);
      }}
    >
      <Show
        when={row()}
        fallback={
          <Show
            when={props.sub}
            fallback={
              <>
                <Ic i="i-plus" class="ic s" />
                {props.label}
              </>
            }
          >
            <Ic i="i-compose" />
            <span class="asn">
              <b>{props.label}</b>
              <span class="q">{props.sub}</span>
            </span>
            <Ic i="i-chev" class="ic s" />
          </Show>
        }
      >
        <span class="us-row-t">
          <span class="us-row-nb">
            <span class="us-row-n">{props.label}</span>
          </span>
          <Show when={props.sub}>
            <span class="us-row-s">{props.sub}</span>
          </Show>
        </span>
        <span class="us-row-e">
          <Ic i="i-chev" class="ic s" />
        </span>
      </Show>
    </button>
  );
}

/**
 * A machine's "Integrations kept here" (INTEGRATIONS_UNIFIED_SPEC 2): each connection that runs on it, and for an
 * entry that keeps each profile on its own machine (Your Browser) only the profiles on this one, named under it; each
 * with its state word, each opening its page. A plugin read on it is listed too. Nothing kept, no section.
 */
function KeptHere(props: { node: string; go: GoTo }): JSX.Element {
  const catalog = useCatalog();
  const plugins = usePlugins();
  const machines = useMachines();
  const r = integrationRows();
  const kept = createMemo(() => {
    const m = machines();
    const built = r.connections().flatMap((k) => {
      const e = entryOf(catalog(), k.integration_id);
      if (!e || e.tier === "remote") return [];
      const all = [...profilesNow(e, k, r.profiles().filter((p) => p.integration_id === k.integration_id), m)];
      const own = eachMachine(e) && all.length;
      const here = own ? all.filter((p) => profileMachine(k, p) === props.node) : all;
      if (own ? !here.length : k.default_node_id !== props.node) return [];
      const s = integrationHealth(e, k, here, m, Date.now(), (p) => browserOnline(e.id, p), hasFeature("vault_lease"), machines.loaded());
      return [{ e, k, ps: here, state: s }];
    });
    // Dia is a browser of Your Browser: the two are one row here, as in the Added list.
    const folded = foldBackends(catalog(), built).map((b) => ({
      key: b.e.id,
      name: b.e.name,
      line: unifiedChildrenOf(b.e.id).length ? backendsProfilesSay(b.members) : b.ps.length ? profilesSay(b.ps) : "",
      s: b.state,
      path: [b.e.id],
    }));
    const mine = plugins()
      .filter((p) => p.node === props.node)
      .map((p) => ({ key: `plugin:${p.id}`, name: p.name, line: "", s: pluginHealth(p, m, machines.loaded()), path: ["plugins", p.id] }));
    return [...folded, ...mine];
  });
  return (
    <Show when={kept().length}>
      <LSection find="Integrations kept here" name={t("settings.places.integrationsKeptHere")}>
        <LRows>
          <For each={kept()} keyed={(x) => x.key}>
            {(x) => <LRow name={x().name} line={withReason(x().line, statusShort(x().s)) || undefined} value={x().s.word || undefined} fault={x().s.fault} onOpen={() => props.go("integrations", x().path)} detailKey={`int:${x().key}`} />}
          </For>
        </LRows>
      </LSection>
    </Show>
  );
}

/** boat.dev regions by their code, as the provider names them. */
const BOAT_REGIONS: Record<string, string> = { get fra1() { return t("settings.places.frankfurt"); }, get iad1() { return t("settings.places.virginia"); }, get sin1() { return t("settings.places.singapore"); } };
