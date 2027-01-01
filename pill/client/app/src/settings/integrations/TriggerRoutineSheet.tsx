// Settings → Integrations: a new routine from one of an integration's triggers (INTEGRATIONS_UNIFIED_SPEC 7.5; the
// preview's `int-4-sheets.js`, the routine sheet). Its words are the Routines builder's own, so the two read as one.
//
// The trigger it is made from (fixed: a row under the integration's mark, with how it is watched: "Live", or "Checked
// every 60 seconds"; never an inbound address), its name (the trigger's, to start), what the agent is told when it wakes,
// where it runs (the places that can use the integration), and an optional script that decides whether each run goes
// ahead, with what "goes ahead" means (it printed something, or it exited with 0). A script waits for the member's
// approval in Inbox before it ever runs. What the check asks comes in at the sheet's end, and is brought into sight.
//
// A routine watches one profile: with several, the sheet asks which, of those the place it runs in may use. A trigger that
// takes no check (`Trigger.whole`) is offered none.
//
// Where nothing can use the integration yet, the sheet says only that, and how to change it: once the profiles and the
// access are known. Before then a place may only look as if it could not, so the sheet stands and Create waits. Once
// said it stays said, and the place it starts in stays: a line that drops, or access given to another place, never
// changes the sheet under the member.

import { Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Btn, Field, Sheet, toast } from "../../kit";
import { LChoice, LSwitch, Why } from "../Form";
import { LRow, LRows } from "../DetailParts";
import { plainWords } from "../../shell/refusals";
import { go } from "../../route";
import { NO_PROFILE, createdId, integrationRows, routineFromTrigger } from "./api";
import type { GoesAhead } from "./api";
import { accessOf, howSays, policyFor, shownProfileName } from "./catalog";
import type { AccessPolicyRow, Entry, ProfileRow, Trigger } from "./types";
import { placesUsing, usePlaces } from "./AccessSheet";
import type { PlaceRef } from "./AccessSheet";
import { IntegrationIcon } from "./parts";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";

/** What a missing part of the routine says, in order: the first one stops it. */
export function routineMissing(f: { name: string; says: string; check: boolean; script: string }): { field: "name" | "says" | "script"; text: string } | null {
  if (!f.name.trim()) return { field: "name", text: t("settingsInline.triggerRoutineSheet.giveRoutineName") };
  if (!f.says.trim()) return { field: "says", text: t("settingsInline.triggerRoutineSheet.sayWhatAgentShouldDo") };
  if (f.check && !f.script.trim()) return { field: "script", text: t("settingsInline.triggerRoutineSheet.writeCheckTurnOff") };
  return null;
}

/** The toast once it is made: a check waits for the member's approval. */
export const routineMade = (check: boolean): string => (check ? t("settingsInline.triggerRoutineSheet.routineCreatedCheckWaitsApproval") : t("settingsInline.triggerRoutineSheet.routineCreated"));

/** What "Goes ahead when" offers (7.5), each with what it means. */
export const GOES_AHEAD: ReadonlyArray<{ value: GoesAhead; name: string; line: string }> = [
  { value: "output", get name() { return t("settingsInline.triggerRoutineSheet.printsSomething"); }, get line() { return t("settingsInline.triggerRoutineSheet.printingNothingSkipsRunExit"); } },
  { value: "exit_code", get name() { return t("settingsInline.triggerRoutineSheet.exits0"); }, get line() { return t("settingsInline.triggerRoutineSheet.exit1SkipsRunAny"); } },
];

/** The place a routine starts in: the first project that can use it, else Personal & Home. */
export const firstPlace = (can: readonly PlaceRef[]): string => (can.find((p) => p.key !== "home") ?? can[0])?.key ?? "";

/** Where it starts, and whether both lists had come when that was worked out. */
export interface Start {
  key: string;
  known: boolean;
}
/**
 * The place it starts in (`firstPlace`): once worked out from both lists it stays, while that place can still use it, and
 * while either list is read again.
 */
export const startIn = (was: Start | undefined, can: readonly PlaceRef[], known: boolean): Start =>
  was?.known && (!known || can.some((p) => p.key === was.key)) ? was : { key: firstPlace(can), known };
/** Whether nothing can use the integration: as last known, so a line that drops never turns the sheet into the other. */
export const noneCan = (was: boolean | undefined, can: readonly PlaceRef[], known: boolean): boolean => (known ? !can.length : !!was);

/** The profiles a routine in a place may watch: those the place is given (the hub refuses any other). */
export const profilesAt = (place: PlaceRef | undefined, policies: readonly AccessPolicyRow[], integration: string, profiles: readonly ProfileRow[]): ProfileRow[] =>
  place ? accessOf(policyFor(policies, place.place, integration), profiles).map((x) => x.p) : [];

export interface TriggerRoutineSheetProps {
  open: boolean;
  onClose: () => void;
  entry: Entry;
  trigger: Trigger;
  profiles: readonly ProfileRow[];
}

export function TriggerRoutineSheet(props: TriggerRoutineSheetProps): JSX.Element {
  const rows = integrationRows();
  const places = usePlaces();
  const can = createMemo(() => placesUsing(places(), rows.policies(), props.entry.id, props.profiles));

  const [name, setName] = createSignal("");
  const [says, setSays] = createSignal("");
  const [where, setWhere] = createSignal("");
  const [watched, setWatched] = createSignal("");
  const [check, setCheck] = createSignal(false);
  const [goes, setGoes] = createSignal<GoesAhead>("output");
  const [script, setScript] = createSignal("");
  const [miss, setMiss] = createSignal<ReturnType<typeof routineMissing>>(null);
  const [why, setWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  let nameEl: HTMLInputElement | HTMLTextAreaElement | undefined;
  let saysEl: HTMLInputElement | HTMLTextAreaElement | undefined;
  let scriptEl: HTMLInputElement | HTMLTextAreaElement | undefined;
  let goesEl: HTMLUListElement | undefined;

  // Each opening starts from the trigger's own name, and from no place chosen: the first that can use it stands (`at`).
  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      setName(props.trigger.name);
      setSays("");
      setWhere("");
      setWatched("");
      setCheck(false);
      setGoes("output");
      setScript("");
      setMiss(null);
      setWhy("");
    },
  );

  /** Which places can use it is known: not before both lists have come. */
  const known = () => rows.profilesLoaded() && rows.policiesLoaded();
  const waits = () => busy() || !known();
  const none = createMemo((was?: boolean) => noneCan(was, can(), known()));
  const start = createMemo((was?: Start) => startIn(props.open ? was : undefined, can(), known()));
  /** The place chosen, while it can use it; else the one to start in. */
  const at = () => can().find((p) => p.key === where()) ?? can().find((p) => p.key === start().key);
  const offered = createMemo(() => profilesAt(at(), rows.policies(), props.entry.id, props.profiles));
  /** The one chosen, while the place chosen may use it; else its first. */
  const profile = () => offered().find((p) => p.id === watched()) ?? offered()[0];
  const called = (p: ProfileRow | undefined) => (p ? shownProfileName(props.entry.id, p) : "");

  /** A check turned on: what it asks, below the fold on a phone, comes into sight whole; in a short window, its script. */
  const showCheck = () => {
    goesEl?.scrollIntoView({ block: "nearest" });
    scriptEl?.scrollIntoView({ block: "nearest" });
  };

  const create = async () => {
    // Never over a list still on its way: an integration with a profile not known of yet would seem to have none.
    if (waits()) return;
    const m = routineMissing({ name: name(), says: says(), check: check(), script: script() });
    setMiss(m);
    setWhy("");
    if (m) {
      const el = m.field === "name" ? nameEl : m.field === "says" ? saysEl : scriptEl;
      el?.focus({ preventScroll: true });
      el?.scrollIntoView({ block: "nearest" });
      return;
    }
    const pl = at();
    const project = pl && pl.place.kind === "project" ? pl.place.project : undefined;
    const named = name().trim();
    setBusy(true);
    const a = await routineFromTrigger({
      integration: props.entry.id,
      profile: profile()?.id ?? NO_PROFILE,
      trigger: props.trigger.id,
      name: named,
      project,
      text: says().trim(),
      script: check() ? script() : undefined,
      goesAhead: goes(),
    });
    setBusy(false);
    if (!a.ok) return void setWhy(plainWords(a.reason, t("settingsInline.triggerRoutineSheet.notCreated")) || t("settingsInline.triggerRoutineSheet.notCreated"));
    const made = routineMade(check());
    // View routine opens it among the routines of the place it runs in, where the answer names the new row.
    const id = createdId(a.output);
    props.onClose();
    toast({ text: made, subtitle: named, actions: id ? [{ label: t("settingsInline.triggerRoutineSheet.viewRoutine"), run: () => go({ project: project ?? null, screen: { kind: "runs", id } }) }] : undefined });
  };

  return (
    <Show
      when={!none()}
      fallback={
        <Sheet open={props.open} title={t("settingsInline.triggerRoutineSheet.newRoutine")} onClose={props.onClose} class="um-int-sheet" foot={<Btn onClick={() => props.onClose()}>{t("settingsInline.setupSheet.close")}</Btn>}>
          <p class="um-int-say">{t("settingsInline.triggerRoutineSheet.nothingCanUseYetGive", { name: props.entry.name })}</p>
        </Sheet>
      }
    >
      <Sheet
        open={props.open}
        title={t("settingsInline.triggerRoutineSheet.newRoutine")}
        onClose={props.onClose}
        class="um-int-sheet um-int-run-sh"
        initialFocus=".um-int-says textarea"
        foot={
          <>
            <Btn onClick={() => props.onClose()}>{t("settingsInline.form.cancel")}</Btn>
            <Btn kind="pri" aria-busy={busy() ? "true" : undefined} aria-disabled={waits() ? "true" : undefined} onClick={() => void create()}>
              {busy() ? t("settingsInline.triggerRoutineSheet.creating") : t("settingsInline.detail.createRoutine2")}
            </Btn>
          </>
        }
      >
        <div class="um-int-setup">
          <LRows label={t("settingsInline.triggerRoutineSheet.trigger")}>
            <LRow lead={<IntegrationIcon id={props.entry.id} />} name={t("settingsInline.triggerRoutineSheet.on", { name: props.trigger.name, name2: props.entry.name })} line={howSays(props.trigger)} />
          </LRows>
          <div class="um-int-group">
            <Field label={t("settingsInline.devices.name")} value={name()} onInput={setName} error={miss()?.field === "name" ? miss()!.text : undefined} ref={(el) => (nameEl = el)} />
            <div class="um-int-says">
              <Field
                label={t("settingsInline.triggerRoutineSheet.says")}
                multiline
                value={says()}
                onInput={setSays}
                placeholder={t("settingsInline.triggerRoutineSheet.lookIntoTellMeWhat")}
                hint={t("settingsInline.triggerRoutineSheet.whatAgentToldWhenWakes")}
                error={miss()?.field === "says" ? miss()!.text : undefined}
                ref={(el) => (saysEl = el)}
              />
            </div>
          </div>
          <LRows label={t("settingsInline.triggerRoutineSheet.whereRuns")}>
            <Show when={can().length > 1} fallback={<LRow find="Runs in" name={t("settingsInline.triggerRoutineSheet.runs")} value={can()[0]?.name ?? ""} />}>
              <LChoice find="Runs in" name={t("settingsInline.triggerRoutineSheet.runs")} value={at()?.key ?? ""} options={can().map((p) => ({ value: p.key, name: p.name }))} onChange={(v) => (setWhere(v), true)} />
            </Show>
            <Show when={props.profiles.length > 1}>
              <Show when={offered().length > 1} fallback={<LRow find="Profile" name={t("settingsInline.accessRequestCard.profile")} value={called(profile())} />}>
                <LChoice find="Profile" name={t("settingsInline.accessRequestCard.profile")} value={profile()?.id ?? ""} options={offered().map((p) => ({ value: p.id, name: called(p) }))} onChange={(v) => (setWatched(v), true)} />
              </Show>
            </Show>
            <Show when={!props.trigger.whole}>
              <LSwitch find="Check before each run" name={t("settingsInline.triggerRoutineSheet.checkBeforeEachRun")} line={t("settingsInline.triggerRoutineSheet.scriptDecidesWhetherRunGoes")} checked={check()} onChange={(on) => (setCheck(on), on && requestAnimationFrame(showCheck), true)} />
            </Show>
          </LRows>
          <Show when={check()}>
            <div class="um-int-group">
              <Field
                label={t("settingsInline.triggerRoutineSheet.script")}
                mono
                multiline
                value={script()}
                onInput={setScript}
                placeholder="#!/usr/bin/env bash"
                hint={t("settingsInline.triggerRoutineSheet.shownWordWordWhenApproved")}
                error={miss()?.field === "script" ? miss()!.text : undefined}
                ref={(el) => (scriptEl = el)}
              />
            </div>
            <LRows label={t("settingsInline.triggerRoutineSheet.goesAheadWhen")} ref={(el) => (goesEl = el)}>
              <LChoice
                find="Goes ahead when" name={t("settingsInline.triggerRoutineSheet.goesAheadWhen")}
                line={GOES_AHEAD.find((g) => g.value === goes())?.line}
                value={goes()}
                options={GOES_AHEAD.map((g) => ({ value: g.value, name: g.name }))}
                onChange={(v) => (setGoes(v as GoesAhead), true)}
              />
            </LRows>
          </Show>
          <Why why={why()} />
        </div>
      </Sheet>
    </Show>
  );
}
