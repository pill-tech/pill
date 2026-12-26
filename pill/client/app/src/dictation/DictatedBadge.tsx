// The quiet mark of a spoken message: a small four-bar waveform and "Dictated". On a sent message it opens a word on
// what that means (the agent was told the words were spoken); on the composer's draft it says the message will go
// signed as dictated, and its × takes the mark off. The signature itself is never shown (`signature.ts`).

import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/solid/popover";
import { Ic } from "../ui";

/** What the mark's word says, heading and body. */
export const DICTATED_HEAD = "Sent with dictation";
export const DICTATED_BODY = "The agent was told this message was spoken, so it can infer speech-to-text typos and ask if anything is unclear.";

/** Four bars, the tall one the pill, in the text's own colour: a waveform at a glance. */
export function WaveMark(props: { class?: string }): JSX.Element {
  return <Ic i="i-wave" class={props.class ?? "wvm"} />;
}

let made = 0;

/**
 * On a sent message: always shown, in its bubble under the words. A press (a click, a tap, Enter) opens a word on
 * what it means; a mouse resting on it says the same in its title.
 */
export function DictatedBadge(props: { class?: string }): JSX.Element {
  const id = `dict-${(++made).toString(36)}`;
  const [open, setOpen] = createSignal(false);
  return (
    <Popover open={open()} onOpenChange={setOpen}>
      <PopoverTrigger
        class={props.class ? `me-dict ${props.class}` : "me-dict"}
        aria-label="Dictated. The agent was told this message was spoken"
        aria-describedby={open() ? id : undefined}
        title={DICTATED_HEAD}
        data-open={open() ? "" : undefined}
      >
        <WaveMark />
        <span class="me-dict-l">Dictated</span>
      </PopoverTrigger>
      <PopoverContent class="tipp upop dict-pop" id={id} side="bottom" align="start" sideOffset={6} collisionPadding={8} aria-label={DICTATED_HEAD}>
        <p class="dict-pop-h">{DICTATED_HEAD}</p>
        <p class="dict-pop-b">{DICTATED_BODY}</p>
      </PopoverContent>
    </Popover>
  );
}

/** On the composer's draft: the words will go signed as dictated; × takes the mark off (they were rewritten by hand). */
export function DictatedPill(props: { onRemove: () => void }): JSX.Element {
  return (
    <span class="vcd-pill" title="This message will be sent as dictated">
      <WaveMark />
      <span class="vcd-l">Dictated</span>
      <button type="button" class="ib vcd-x" aria-label="Remove dictated mark" onClick={() => props.onRemove()}>
        <Ic i="i-x" class="ic s" />
      </button>
    </span>
  );
}

/** A queued message's mark: the waveform alone, named for a screen reader. */
export function DictatedMark(): JSX.Element {
  return (
    <span class="qdict" role="img" aria-label="Dictated" title="Dictated">
      <WaveMark />
    </span>
  );
}

/** A comment given with an answer, spoken: the mark under it, small. */
export function DictatedNote(props: { when: boolean }): JSX.Element {
  return (
    <Show when={props.when}>
      <DictatedBadge class="me-dict-s" />
    </Show>
  );
}
