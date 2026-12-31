// The background group (UNIFIED_SPEC 7.2, the foot and the flow, rule 1; T4; the file keeps the old word, "tray"): one
// line above the composer that counts what the thread delegated and is alive, tool calls in the background, sub-agents,
// helper threads, threads made for another role and second opinions, both what holds the turn and what runs beside it.
// What ends leaves it at once: its end is the line in the flow.
//
// Folded it is one button with a chevron and the count, "2 in the background", or "Waiting on 2 in the background"
// while the thread waits on it (a turn held by one of its rows, or the thread at rest): the one place that wait is said.
// 32px on the desktop and 44px on the phone, under a 1px rule, and absent when nothing is alive. A thread with no
// composer has its Stop at the line's end while a turn waits, beside the line's button, never in it. It starts folded on
// both frames each time a thread is opened (and after a reload), and stays as it was left while the person moves inside
// that thread. Open, it is one row for each, what holds the turn first ("Waiting on it"), then tool calls, then the rest
// in the order the thread started them, in a list that scrolls inside itself, or in a sheet where the thread has no room
// for one of them (footRoom.ts); each row is one target and the group has no control of its own besides that Stop. When the group goes while the focus is in it the composer takes the focus,
// and when the focused row ends the group's own line takes it.

import { For, Show, createEffect, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { openThread } from "../route";
import { announce } from "../shell/Announcer";
import { useParked } from "./parked";
import { Ic } from "../ui";
import { KIND, MODE, STATE, trayHeaderWords, traySayer } from "./blocks";
import type { TrayItem } from "./blocks";
import { t } from "../i18n/t";
import { pair } from "./pair";
import { sheetAway } from "../kit/sheetAway";
import { FootSheet } from "./FootSheet";
import { fadeEnd } from "./footFade";
import type { FootRoom } from "./footRoom";
import "../i18n/catalogs/en/composer";
import "../i18n/catalogs/en/thread";

let made = 0;

export function Tray(props: {
  thread: string;
  items: TrayItem[];
  /** The thread waits on the group: its line says "Waiting on N in the background". */
  waiting?: boolean;
  /** The pane's rows are in (its window, its tool calls, the threads it started): until then nothing is said. */
  ready?: boolean;
  /** Draws Stop at the line's end (a thread with no composer, a turn waiting on the group). */
  stop?: boolean;
  onStop?: () => void;
  /** Opens a tool call's output (the job sheet). */
  onJob: (job: string, from: HTMLElement) => void;
  /** Shows a card of this thread (a second opinion, a sub-agent): opened and focused where it is in the flow. */
  onShow: (block: string) => void;
  /** Gives the composer the focus, when the group goes with the focus in it. */
  onGone: () => void;
  /** Where its list opens: the foot, or a sheet. */
  room: FootRoom;
  /** The composer's field, for the sheet's focus once the group is gone. */
  field: () => HTMLElement | null;
}): JSX.Element {
  const id = `tray-${++made}`;
  const [sheet, setSheet] = createSignal(false, { ownedWrite: true });
  // Never both: a list its room comes back to under the sheet is drawn once that closes.
  const open = () => !sheet() && props.room.drawn("tray");
  const fold = () => untrack(() => props.room).fold("tray");
  const toggle = () => {
    if (open()) props.room.press("tray", false);
    else if (props.room.fits()) props.room.press("tray", true);
    else setSheet(true);
  };
  // Another thread opened in the pane: folded again.
  createEffect(
    () => props.thread,
    (_, was) => {
      if (was === undefined) return;
      fold();
      setSheet(false);
    },
  );
  let head: HTMLButtonElement | undefined;
  // The row the focus is on, by key: when it ends (leaves the list) the group's own line takes the focus; when the
  // whole group goes, the composer.
  let focused: string | null = null;
  createEffect(
    () => props.items.map((i) => i.key).join(" "),
    () => {
      if (focused === null) return;
      const keys = new Set(props.items.map((i) => i.key));
      if (keys.has(focused)) return;
      // On the line or its Stop: kept there while the group stays (the Stop's own going is handled below).
      if ((focused === "head" || focused === "stop") && props.items.length > 0) return;
      focused = null;
      queueMicrotask(() => {
        if (props.items.length === 0) props.onGone();
        else head?.focus({ preventScroll: true });
      });
    },
  );
  let list: HTMLUListElement | undefined;
  createEffect(open, (on) => {
    if (on && list) return fadeEnd(list);
    // Drawn folded where its room went, the focus on one of its rows: the line has it.
    if (!on && focused !== null && focused !== "head" && focused !== "stop" && head?.isConnected) head.focus({ preventScroll: true });
  });
  const onFocusIn = (e: FocusEvent) => {
    const row = (e.target as Element | null)?.closest?.("[data-tray-key]");
    focused = row ? row.getAttribute("data-tray-key") : (e.target as Element | null)?.closest?.(".tray-stop") ? "stop" : "head";
  };
  const onFocusOut = (e: FocusEvent) => {
    const to = e.relatedTarget as Node | null;
    if (to && (e.currentTarget as Element).contains(to)) return;
    // Gone from the page with the focus in it: kept, so the list's change can hand the focus on.
    const from = e.target as Element | null;
    if (to === null && from && !from.isConnected) return;
    focused = null;
  };
  // Said by the app's one announcer (never a live region here: ui-sdk keeps a live region and its ancestors live behind
  // a modal): the thread starting to wait on the group, or its count changing while it waits, as seen live. Never on
  // opening or reloading a thread: what the pane first holds once its rows are in (`ready`) is where it starts from,
  // and what comes in before that is part of opening it. A burst (five sub-agents started at once) is said once, a
  // moment after its last change (`TRAY_SAY_MS`), as the count it settled on (`traySayer`).
  const sayer = traySayer((words) => announce(words));
  const parked = useParked();
  createEffect(
    // Out of sight nothing of it is said, and back on screen it starts from what it then holds, as on opening.
    () => [parked() ? "" : props.thread, !parked() && props.ready !== false, !!props.waiting, props.items.length] as const,
    ([thread, ready, waiting, count]) => sayer.see({ thread, ready, waiting, count }),
  );
  onCleanup(() => sayer.stop());
  // The Stop goes once pressed (the live strip says "Stopping") or once the turn no longer waits on the group: with the
  // focus on it, the group's own line takes the focus; with the group gone too, the composer (or nothing, on a thread
  // with none).
  let stopFocused = false;
  createEffect(
    () => !!props.stop,
    (shown) => {
      if (shown || !stopFocused) return;
      stopFocused = false;
      queueMicrotask(() => {
        // Only when the focus fell to the page with it, never taken from where the person moved it since.
        const at = document.activeElement;
        if (at && at !== document.body) return;
        if (head?.isConnected) head.focus({ preventScroll: true });
        else props.onGone();
      });
    },
  );
  const press = (item: TrayItem, el: HTMLElement) => {
    if (item.job) props.onJob(item.job, el);
    else if (item.thread) openThread(item.thread, item.project ?? null);
    else if (item.block) props.onShow(item.block);
  };
  // From the sheet: it closes first, and what the row opens comes once the page has the focus again.
  const pressInSheet = (item: TrayItem) => {
    const line = head;
    void sheetAway()?.then(() => press(item, line ?? document.body));
  };
  return (
    <>
      <Show when={props.items.length > 0}>
        <section class="tray" aria-label={t("thread.wait.background")} onFocusIn={onFocusIn} onFocusOut={onFocusOut} data-open={open() ? "" : undefined} data-waiting={props.waiting ? "" : undefined}>
          <div class="tray-bar">
            <button
              type="button"
              class="tray-h"
              ref={(el) => (head = el)}
              aria-expanded={open() ? "true" : "false"}
              aria-controls={open() ? id : undefined}
              aria-haspopup={!open() && !props.room.fits() ? "dialog" : undefined}
              onClick={toggle}
            >
              <Ic i="i-chev" class="ic s chv" />
              <span class="tray-n num">{trayHeaderWords(props.items.length, !!props.waiting)}</span>
            </button>
            <Show when={props.stop}>
              <button
                type="button"
                class="btn tray-stop"
                aria-label={t("thread.box.stopTurn")}
                onFocus={() => (stopFocused = true)}
                onBlur={(e) => {
                  // Moved to another control, or to plain text (no `relatedTarget`, the Stop still there a moment later and
                  // no longer focused): it is no longer the Stop's. Kept while the Stop is gone from the page with the focus
                  // on it, or still focused with the window or app away, so the line takes the focus (above).
                  const el = e.currentTarget;
                  if (e.relatedTarget) stopFocused = false;
                  else queueMicrotask(() => void (el.isConnected && document.activeElement !== el && (stopFocused = false)));
                }}
                onClick={() => {
                  // Pressed, it goes ("Stopping" is the live strip's): the group's line takes the focus first.
                  if (head?.isConnected) head.focus({ preventScroll: true });
                  props.onStop?.();
                }}
              >
                {t("composer.box.stop")}
              </button>
            </Show>
          </div>
          <Show when={open()}>
            <ul class="tray-l" id={id} ref={(el) => (list = el)}>
              <TrayRows items={props.items} onPress={press} />
            </ul>
          </Show>
        </section>
      </Show>
      <FootSheet
        open={sheet()}
        title={trayHeaderWords(props.items.length, !!props.waiting)}
        keys={props.items.map((i) => i.key)}
        onClose={() => setSheet(false)}
        returnTo={() => (head?.isConnected ? head : props.field())}
      >
        <ul class="foot-sheet-u">
          <TrayRows items={props.items} onPress={pressInSheet} />
        </ul>
      </FootSheet>
    </>
  );
}

/** The group's rows, each one target: in its list, or in the sheet. */
function TrayRows(props: { items: TrayItem[]; onPress: (item: TrayItem, el: HTMLElement) => void }): JSX.Element {
  return (
    <For each={props.items} keyed={(i) => i.key}>
      {(item) => {
        const bad = () => item().state === "failed" || item().state === "stuck" || item().state === "timed_out";
        // What holds the turn says so; a fault says itself first.
        const word = () => (item().blocking && !bad() ? MODE.holds : (STATE[item().state] ?? STATE.running!));
        return (
          <li data-tray-key={item().key}>
            <button
              type="button"
              class="tray-r"
              aria-haspopup={item().job ? "dialog" : undefined}
              aria-label={pair(pair(item().name, item().who), word())}
              onClick={(e) => props.onPress(item(), e.currentTarget)}
            >
              <Ic i={item().icon ?? KIND[item().kind].icon} class="ic s tray-i" />
              <span class="tray-t">
                <span class={item().kind === "job" && item().code !== false ? "tray-1 one code" : "tray-1 one"} title={item().name}>{item().name}</span>
                <span class="tray-2 one q">{item().who}</span>
              </span>
              <span class={bad() ? "tray-s bad" : "tray-s"}>{word()}</span>
            </button>
          </li>
        );
      }}
    </For>
  );
}
