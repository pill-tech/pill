// What waits for the next turn while one streams (`inlineNext` in Thread.tsx): the thread's foot, directly above the
// background group (Tray.tsx), under the same one hairline, never in the scrolling flow. Folded it is one button with
// a chevron, "Queued" and the count, the twin of the group's own line (32px on the desktop, 44px on the phone and under
// a finger). It starts folded each time a thread is opened, and again once the queue for the next turn empties, so what
// is queued later starts folded too. Open, its rows (the quiet rows the transcript copies will be, `data-q`, never
// `data-k`) sit in a list that scrolls inside itself; where the thread has no room for one of them, in a sheet
// (footRoom.ts). When the focused row leaves (removed, or taken by the next turn)
// the section's own line takes the focus; when the section goes with the focus in it, the composer (`onGone`).
//
// Never a `role` or `aria-live` here (the foot holds none: ui-sdk keeps a live region and its ancestors live behind a
// modal); a row says itself by its own heading and button.

import { For, Show, createEffect, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { t } from "../i18n/t";
import { FootSheet } from "./FootSheet";
import { fadeEnd } from "./footFade";
import type { FootRoom } from "./footRoom";
import "../i18n/catalogs/en/composer";

let made = 0;

export function QueuedNext<T extends { key: string }>(props: {
  thread: string;
  items: T[];
  /** One row, as the flow draws a queued one (`data-q`). */
  row: (item: () => T) => JSX.Element;
  /** Gives the composer the focus, when the section goes with the focus in it. */
  onGone: () => void;
  /** Where its list opens: the foot, or a sheet. */
  room: FootRoom;
  /** The composer's field, for the sheet's focus once the section is gone. */
  field: () => HTMLElement | null;
}): JSX.Element {
  const id = `th-qnext-${++made}`;
  const [sheet, setSheet] = createSignal(false, { ownedWrite: true });
  // Never both: a list its room comes back to under the sheet is drawn once that closes.
  const open = () => !sheet() && props.room.drawn("queued");
  const fold = () => untrack(() => props.room).fold("queued");
  const press = () => {
    if (open()) props.room.press("queued", false);
    else if (props.room.fits()) props.room.press("queued", true);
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
  // Emptied: folded again, so what is queued next starts folded.
  createEffect(
    () => props.items.length === 0,
    (empty) => void (empty && fold()),
  );
  let head: HTMLButtonElement | undefined;
  // The row the focus is on, by its `data-q`, or "head": when it leaves, the section's line takes the focus; when the
  // whole section goes, the composer.
  let focused: string | null = null;
  createEffect(
    () => props.items.map((i) => i.key).join(" "),
    () => {
      if (focused === null) return;
      if (focused === "head" ? props.items.length > 0 : props.items.some((i) => i.key === focused)) return;
      focused = null;
      queueMicrotask(() => {
        if (props.items.length === 0) props.onGone();
        else head?.focus({ preventScroll: true });
      });
    },
  );
  let list: HTMLDivElement | undefined;
  createEffect(open, (on) => {
    if (on && list) return fadeEnd(list);
    // Drawn folded where its room went, the focus on one of its rows: the line has it.
    if (!on && focused !== null && focused !== "head" && head?.isConnected) head.focus({ preventScroll: true });
  });
  const onFocusIn = (e: FocusEvent) => {
    const row = (e.target as Element | null)?.closest?.("[data-q]");
    focused = row ? row.getAttribute("data-q") : "head";
  };
  const onFocusOut = (e: FocusEvent) => {
    const to = e.relatedTarget as Node | null;
    if (to && (e.currentTarget as Element).contains(to)) return;
    // Gone from the page with the focus in it: kept, so the list's change can hand the focus on. Blink says focusout
    // from inside removeChild, before the node is taken out (still connected then): with nothing to go to, read it a
    // moment later, once the removal is done (as Tray.tsx's Stop and DevicesStep.tsx do). Still focused then (the window
    // or app away), it is still ours.
    const from = e.target as Element | null;
    if (to === null) {
      queueMicrotask(() => {
        if (!from || (from.isConnected && document.activeElement !== from)) focused = null;
      });
      return;
    }
    focused = null;
  };
  return (
    <>
      <Show when={props.items.length > 0}>
        <section class="th-qnext" aria-label={t("composer.box.queued")} onFocusIn={onFocusIn} onFocusOut={onFocusOut} data-open={open() ? "" : undefined}>
          <button
            type="button"
            class="th-qnext-h"
            ref={(el) => (head = el)}
            aria-expanded={open() ? "true" : "false"}
            aria-controls={open() ? id : undefined}
            aria-haspopup={!open() && !props.room.fits() ? "dialog" : undefined}
            onClick={press}
          >
            <Ic i="i-chev" class="ic s chv" />
            {/* One run of text, so the line and its name say "Queued 2", never "Queued2". */}
            <span class="th-qnext-t">
              {t("composer.box.queued")} <span class="th-qnext-n num">{props.items.length}</span>
            </span>
          </button>
          <Show when={open()}>
            <div class="th-qnext-l" id={id} ref={(el) => (list = el)}>
              <For each={props.items} keyed={(t) => t.key}>
                {(t) => props.row(t)}
              </For>
            </div>
          </Show>
        </section>
      </Show>
      {/* A row that opens its sender's thread moves the address, which closes the sheet (K18); a file, a picture or a long
          paste in its words does not, and has it close first (kit/sheetAway.ts). */}
      <FootSheet
        open={sheet()}
        title={`${t("composer.box.queued")} ${props.items.length}`}
        keys={props.items.map((i) => i.key)}
        onClose={() => setSheet(false)}
        returnTo={() => (head?.isConnected ? head : props.field())}
      >
        <For each={props.items} keyed={(t) => t.key}>
          {(t) => props.row(t)}
        </For>
      </FootSheet>
    </>
  );
}
