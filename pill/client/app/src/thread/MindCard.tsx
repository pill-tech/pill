// One card shell for every other mind a thread meets (UNIFIED_SPEC 7.2, T1): a sub-agent, a helper thread, a thread made
// for another role, a second opinion, a question between threads and a question for the member. The shell goes under
// each card and never replaces what the card shows: it gives the card its kind (by icon and word, for a screen reader),
// and a foot only when it has something to hold: its own Stop, or its own actions. A card says no mode word (waiting on
// the member, holding the turn or in the background): its `data-mode`, the thread's header and the tray say it, never a
// colour or a dot.
//
// A card that is a thread, or opens one, opens from anywhere on its face: one button stretched over it (`.mc-hit`), a
// sibling of what the card shows, never around it, so a child row or a fold inside stays its own control above it.
//
// On the phone a card that is a thread (a sub-agent, a helper thread, a thread made for another role) is one link into
// that thread, with no fold, no body and no buttons: while it runs its second line is what it is doing right now, and
// its Stop is inside the thread it opens (R3). Its mark and its status are the ones its card shows on a wider screen, so
// how far it has got reads the same in a hand.

import { Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { phone } from "../route";
import { Ic } from "../ui";
import { KIND, OPEN_THREAD } from "./blocks";
import type { MindKind, Mode } from "./blocks";

export interface MindCardProps {
  kind: MindKind;
  /** Its mode now, for `data-mode` only (a card says no mode word); null once it ended. */
  mode: Mode | null;
  /** Its name for a screen reader: "Sub-agent: Run the tests". */
  label: string;
  /** "Open thread": a card that is a thread, or opens one. */
  onOpen?: (from: HTMLElement) => void;
  /** Its own Stop, on the desktop only while it holds the turn ("Stop thread"). */
  onStop?: () => void;
  stopping?: boolean;
  /** For the phone's one link: its name and what it is doing now. */
  name?: string;
  line?: string;
  /** Its state word, for the phone's link. */
  state?: string;
  /** For the phone's link: the card's own mark (else its kind's) and its status at the end (else a chevron). */
  mark?: () => JSX.Element;
  status?: () => JSX.Element;
  /** What its face says on hover: its status's own (when it started, how long it ran), as the face lies over it. */
  title?: string;
  /** A card's own extra actions at its foot (its Copy ID). */
  actions?: JSX.Element;
  class?: string;
  /** A key the pane finds the card by. */
  scope?: string;
  children: JSX.Element;
}

/** Whether a kind is a thread: on the phone it is one link into it. */
const isThread = (k: MindKind) => k === "subagent" || k === "helper" || k === "made";

export function MindCard(props: MindCardProps): JSX.Element {
  const kind = () => KIND[props.kind];
  const stop = () => (props.mode === "holds" && !!props.onStop && !phone() && kind().stop ? kind().stop : "");
  return (
    <Show
      when={!(phone() && isThread(props.kind) && props.onOpen)}
      fallback={
        <button
          type="button"
          class={`mc mc-link${props.class ? ` ${props.class}` : ""}`}
          data-kind={props.kind}
          data-mode={props.mode ?? undefined}
          data-mc-key={props.scope}
          aria-label={`${props.label}${props.status && props.state ? `, ${props.state}` : ""}. ${OPEN_THREAD}`}
          title={props.title || undefined}
          onClick={(e) => props.onOpen?.(e.currentTarget)}
        >
          <Show when={props.mark} fallback={<Ic i={kind().icon} class="ic s mc-i" />}>
            {(mark) => (
              <span class="mc-i" aria-hidden="true">
                {mark()()}
              </span>
            )}
          </Show>
          <span class="mc-lk">
            <b class="mc-n one">{props.name || props.label}</b>
            <Show when={props.line || (props.status ? "" : props.state)}>{(line) => <span class="mc-l one q">{line()}</span>}</Show>
          </span>
          <Show when={props.status} fallback={<Ic i="i-chev" class="ic s mc-go" />}>
            {(status) => status()()}
          </Show>
        </button>
      }
    >
      {/* A group, never a landmark: a thread can hold dozens of cards. */}
      <div class={`mc${props.class ? ` ${props.class}` : ""}`} role="group" data-kind={props.kind} data-mode={props.mode ?? undefined} data-mc-key={props.scope} aria-label={props.label}>
        <div class="mc-b" data-openable={props.onOpen ? "" : undefined}>
          <Show when={props.onOpen}>
            <button
              type="button"
              class="mc-hit"
              aria-label={`${OPEN_THREAD}: ${props.name || props.label}`}
              title={props.title || undefined}
              onClick={(e) => props.onOpen?.(e.currentTarget)}
            />
          </Show>
          {props.children}
        </div>
        <Show when={stop() || props.actions}>
          <div class="mc-f">
            <span class="mc-a">
              <Show when={stop()}>
                <button type="button" class="btn mc-stop" disabled={props.stopping} aria-busy={props.stopping ? "true" : undefined} onClick={() => props.onStop?.()}>
                  {props.stopping ? "Stopping" : stop()}
                </button>
              </Show>
              {props.actions}
            </span>
          </div>
        </Show>
      </div>
    </Show>
  );
}
