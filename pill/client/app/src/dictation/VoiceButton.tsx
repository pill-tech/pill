// The mic: tap to speak, tap again to stop; the words land at the cursor.

import { Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { place } from "../route";
import { link, lowBandwidthMode, slowRelayOf, status, useRow } from "../sync";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/voice";
import { Ic } from "../ui";
import { askAhead, cancel, clearSaid, liveLevel, owner, phase, registerMic, said, setSetupHint, since, toggle } from "./record";
import { escapeIsBars } from "./escape";
import { appLocked } from "../shell/appLockState";
import { consumeDictationStart, dictationWaiting, onShareHandoff } from "../platform/shareHandoff";
import type { HandoffPlace } from "../platform/shareHandoff";
import { spokenFromOf } from "./context";
import type { SpokenFrom, SpokenFromArgs } from "./context";
import { lessMotion } from "../appearance/motion";
import { onPark, useParked } from "../thread/parked";

let made = 0;
/** A new mic's owner id: a composer makes its own, to know the recording it draws over its words is its mic's. */
export const newMicId = (): string => `mic-${(++made).toString(36)}`;

/** Opens Settings on Dictation; set by the settings module so this one stays free of it. */
let openSetup: () => void = () => {};
export const onDictationSetup = (open: () => void) => (openSetup = open);
/** Opens Settings on Dictation, with the hint that it needs setting up. */
export const askDictationSetup = () => (setSetupHint(true), openSetup());

const clock = (ms: number) => {
  const s = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};

/** An inline mic on the page (not `quiet`: no composer's bar draws its recording), by its owner id: its row and its button. */
const inline = new Map<string, { el: HTMLElement; button: () => HTMLButtonElement | undefined }>();

/**
 * Escape while an inline mic records, starts or writes its words down (a Deliverable note's field has no bar of its own,
 * `VoiceComposerBar`): the recording's first, as the bar's is, so the field keeps its words and its host (Find, the Notes
 * sheet, a pinned frame, full screen) stays open; the next Escape, the mic at rest, is the host's. A menu, a popover or a
 * dialog over the mic closes first (`escapeIsBars`). Heard on the window before anything of the page's: added as this
 * module loads. A mic at rest (its status shown too) never takes it.
 */
function heard(e: KeyboardEvent): void {
  // keyCode 229: an IME's key in WebKit, where `isComposing` is not always set (as shell/inlineRename.ts:33-35 `composing`).
  if (e.key !== "Escape" || e.isComposing || e.keyCode === 229 || phase() === "idle") return;
  const who = owner();
  const mic = who ? inline.get(who) : undefined;
  if (!mic || !mic.el.isConnected) return;
  const at = e.target instanceof Element ? e.target : null;
  if (!escapeIsBars(mic.el, at)) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  // The focus in the mic (on its ×, gone with the recording) stays with it: on its button, never let fall to the page.
  const held = document.activeElement;
  const inMic = !!held && mic.el.contains(held);
  cancel();
  flush();
  const now = document.activeElement;
  if (inMic && (!now || now === document.body || !now.isConnected || mic.el.contains(now))) mic.button()?.focus({ preventScroll: true });
}
if (typeof window !== "undefined") window.addEventListener("keydown", heard, true);

/** Where a mic is ([`spokenFromOf`]), the screen being the one open now. */
export const spokenFrom = (args: SpokenFromArgs): SpokenFrom => spokenFromOf(args, place);

/**
 * Four small bars inside a recording mic, following how loud the member speaks: drawn a frame at a time only while it
 * records, straight onto the bars (no signal, no timer at rest).
 */
function MiniMeter(): JSX.Element {
  const bars: HTMLSpanElement[] = [];
  const shape = [0.55, 1, 0.8, 0.45];
  let raf = 0;
  let last = 0;
  const frame = (t: number) => {
    raf = requestAnimationFrame(frame);
    if (t - last < 60) return;
    last = t;
    const v = liveLevel(Date.now());
    bars.forEach((b, i) => (b.style.transform = `scaleY(${Math.max(0.2, Math.min(1, v * shape[i]! * 1.25 + 0.15)).toFixed(3)})`));
  };
  const reduced = lessMotion();
  if (!reduced) raf = requestAnimationFrame(frame);
  onCleanup(() => cancelAnimationFrame(raf));
  return (
    <span class="vbm" aria-hidden="true">
      {shape.map(() => (
        <span ref={(el: HTMLSpanElement) => bars.push(el)} />
      ))}
    </span>
  );
}

/**
 * `onActive`: told whether this mic is recording or still writing its words down (and false once it goes), so a field
 * that folds away stays drawn under a dictation and never cancels it. `dismiss`: a count its field raises as the
 * member types in it, sends it or closes it; each rise puts away what the mic said last (`.vbw`, why nothing came).
 * `onSetup`: what a press does with no model set to write speech down, left out `askDictationSetup`: a window over the
 * page that stays as the page changes closes itself first, never left standing over Settings.
 */
export function VoiceButton(props: {
  onText: (text: string) => void;
  class?: string;
  project?: string;
  thread?: string;
  scoped?: boolean;
  id?: string;
  quiet?: boolean;
  describedBy?: string;
  onActive?: (active: boolean) => void;
  /**
   * `"in-app"`: the In-app chat's own mic, the only one a Shortcut's dictation for the In-app chat starts by itself
   * (never a selection's ask box drawn over it). Left out: a new thread's composer's, on the new-thread screen.
   */
  handoff?: "in-app";
  dismiss?: number;
  onSetup?: () => void;
}): JSX.Element {
  const me = props.id ?? newMicId();
  let button: HTMLButtonElement | undefined;
  // An inline mic takes Escape while its recording goes (`heard`); a composer's (`quiet`) leaves it to its bar.
  const own = (el: HTMLSpanElement) => {
    if (!props.quiet) inline.set(me, { el, button: () => button });
  };
  onCleanup(() => inline.delete(me));
  createEffect(
    () => props.dismiss ?? 0,
    (n) => {
      if (n > 0) clearSaid(me);
    },
  );
  // Where a staged recording (`record.ts` `stage`) gives its words: as a real one would.
  onCleanup(registerMic(me, (w) => props.onText(w)));
  // Read once the hub's line has started: a mic drawn before it (a deliverable's page of its own) reads no row and
  // offers Settings, never a read of a line that is not there.
  const row = useRow("dictation", () => (link() > 0 ? "dictation" : null));
  // The line open now where it is a slow one, 0 on any other: what a press needs to know of the hub is asked ahead of it.
  const slowLine = createMemo(() => {
    const s = status();
    return s?.line === "open" && s.features && slowRelayOf(s, lowBandwidthMode()) ? link() : 0;
  });
  createEffect(
    () => ({ line: slowLine(), row: row() }),
    (now) => {
      if (now.line > 0) askAhead(now.row);
    },
  );
  const mine = () => owner() === me;
  const on = () => mine() && phase() === "recording";
  const busy = () => mine() && (phase() === "working" || phase() === "starting");
  const [now, setNow] = createSignal(Date.now());
  // The clock ticks only while this mic records: an idle mic keeps no timer. On a memo, so the interval is
  // armed once per recording, not again at every read of what it depends on.
  const recording = createMemo(on);
  createEffect(recording, (rec) => {
    if (!rec) return;
    const t = setInterval(() => setNow(Date.now()), 500);
    return () => clearInterval(t);
  });
  // Whether this mic records or writes down now, told to whoever asked; false again as it goes.
  const active = createMemo(() => on() || busy());
  // Told, never returned: an effect's return is its cleanup.
  createEffect(active, (a) => {
    props.onActive?.(a);
  });
  onCleanup(() => {
    props.onActive?.(false);
    if (mine()) cancel();
    // Its field gone (a reply or an edit closed): nothing it said stays behind it.
    clearSaid(me);
  });
  // Its thread put out of sight (another opened over it) ends a recording as its going does: never a mic left on unseen.
  onPark(useParked(), () => {
    if (untrack(mine)) cancel();
    clearSaid(me);
  });
  // "Dictate to Pill" (a Shortcut, Siri, the Action Button; `platform/shareHandoff.ts`): the mic of the composer it
  // opened starts by itself, once. Only a composer's mic (`quiet`: its bar draws the wave) of a new thread or the In-app
  // chat's own (`handoff`; never a thread's, a scoped one, a selection's nor a comment box's), only once the dictation
  // setting has been read,
  // and never behind the App lock: a request that comes while locked is never queued, and the lock engaging drops one
  // queued (`clearDictationStart`), so none is ever held across an unlock. Checked here too, in depth.
  const handoffPlace = (): HandoffPlace | null => {
    if (!props.quiet || props.thread || props.scoped) return null;
    const at = place();
    if (props.handoff === "in-app") return at.screen.kind === "in-app" ? { kind: "in-app" } : null;
    if (at.screen.kind === "new") return { kind: "new", project: at.project ?? null };
    return null;
  };
  const [handoffs, setHandoffs] = createSignal(0, { ownedWrite: true });
  onCleanup(onShareHandoff(() => setHandoffs((n) => n + 1)));
  createEffect(
    () => {
      handoffs();
      const where = handoffPlace();
      return !appLocked() && phase() === "idle" && row() !== undefined && where && dictationWaiting(where) ? where : null;
    },
    (where) => {
      if (!where) return;
      // Out of the drawing, and checked again then: the lock or another mic may have come in between.
      queueMicrotask(() => {
        if (appLocked() || phase() !== "idle" || !consumeDictationStart(where)) return;
        void toggle(me, row(), props.onText, askDictationSetup, spokenFrom({ project: props.project, thread: props.thread, scoped: props.scoped }));
      });
    },
  );
  const label = () => t(on() ? "voice.dictation.stopWrite" : busy() ? "voice.dictation.writing" : "voice.dictation.speak");
  return (
    <span ref={own} class={{ vb: true, on: on(), busy: busy() }} data-mic={me}>
      <Show when={on()}>
        {/* A composer's mic (`quiet`) is hidden while its bar draws the wave: no second frame loop for it. */}
        <Show when={!props.quiet}>
          <MiniMeter />
        </Show>
        <span class="vbt num" role="timer" aria-live="off">
          {clock(now() - since())}
        </span>
        <button type="button" class="ib" aria-label={t("voice.dictation.cancelRecording")} onClick={() => cancel()}>
          <Ic i="i-x" class="ic s" />
        </button>
      </Show>
      <button
        ref={(el: HTMLButtonElement) => (button = el)}
        type="button"
        class={props.class ?? "ib"}
        data-tip={label()}
        aria-label={label()}
        aria-pressed={on() ? "true" : "false"}
        aria-describedby={props.describedBy}
        disabled={busy() || (phase() !== "idle" && !mine())}
        onClick={() =>
          void toggle(
            me,
            row(),
            props.onText,
            () => (props.onSetup ?? askDictationSetup)(),
            spokenFrom({ project: props.project, thread: props.thread, scoped: props.scoped }),
          )
        }
      >
        <Ic i={on() ? "i-stop" : "i-mic"} class={on() ? "ic sq" : undefined} />
      </button>
      <Show when={!props.quiet && said()?.owner === me}>
        {/* Shown, it is brought into view as little as needed: a composer opens a band for it at its foot, which may lie
            past the end of a list that scrolls (a reply at the foot of Notes). */}
        <span class="vbw" role="status" ref={(el: HTMLSpanElement) => queueMicrotask(() => el.isConnected && el.scrollIntoView?.({ block: "nearest", inline: "nearest" }))}>
          {said()!.why}
        </span>
      </Show>
    </span>
  );
}
