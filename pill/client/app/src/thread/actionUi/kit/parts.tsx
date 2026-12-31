// The small parts every drawer is made of: a fact, a pill, a list that shows its first rows, a block that shows its
// first lines.

import { For, Show, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { EntityChip } from "../../../attach/EntityChip";
import { isEntityId, kindOfId } from "../../../attach/entityIds";
import { copyText } from "../../../clipboard";
import { prefsInForce } from "../../../appearance/store";
import { joinFacts } from "../../../i18n/join";
import { Ic } from "../../../ui";
import { outputClip } from "../../blocks";
import type { Fact, RowChip } from "../types";
import { say } from "../words";

/** The collapsed line's chip: what it was about, then how much came back. Where both do not fit, what it was about is left
 * out whole, never cut (`.na-chip`). Read out with the line it is on. */
export function LineChip(props: { chip: RowChip }): JSX.Element {
  return (
    <Show when={props.chip.delta} fallback={
      <span class="na-chip">
        <Show when={props.chip.target}>{(t) => <span class="na-chip-t"><bdi>{t()}</bdi></span>}</Show>
        <Show when={props.chip.count}>{(c) => <span class="na-chip-n"><bdi>{c()}</bdi></span>}</Show>
      </span>
    }>
      {(d) => (
        <span class="na-chip">
          <span class="na-chip-n">
            <Delta added={d().added} removed={d().removed} />
          </span>
        </span>
      )}
    </Show>
  );
}

/** A change's lines, as Git writes them; said in words to who hears them. */
export function Delta(props: { added: number; removed: number }): JSX.Element {
  return (
    <span class="na-delta" dir="ltr">
      <span class="na-add" aria-hidden="true">{`+${props.added}`}</span>
      <span class="na-del" aria-hidden="true">{`−${props.removed}`}</span>
      <span class="sr">{joinFacts([say("thread.native.added", { n: props.added }), say("thread.native.removed", { n: props.removed })])}</span>
    </span>
  );
}

/** Words, with a change's lines in them (`+128 −19`) as a change's are everywhere: in their colours, and said in words. */
export function Said(props: { text: string }): JSX.Element {
  const parts = createMemo(() => (props.text.includes("−") ? props.text.split(/(\+\d{1,9} −\d{1,9})(?!\d)/) : [props.text]));
  return (
    <For each={parts()} keyed={false}>
      {(p, at) => (
        <Show when={at % 2 ? /^\+(\d+) −(\d+)$/.exec(p()) : null} fallback={p()}>
          {(d) => <Delta added={Number(d()[1])} removed={Number(d()[2])} />}
        </Show>
      )}
    </For>
  );
}

/** Words with code between backticks in them, as whoever wrote them marked it: set as code, its marks left out. */
export function Ticked(props: { text: string }): JSX.Element {
  const parts = createMemo(() => props.text.split(/`([^`\n]{1,200})`/));
  return (
    <For each={parts()} keyed={false}>
      {(p, at) => (
        <Show when={at % 2} fallback={p()}>
          <code class="na-tick">{p()}</code>
        </Show>
      )}
    </For>
  );
}

/** An id, a path or an address: where it does not fit it breaks after a `:` or a `/`, its words whole while they can be. */
export function Parted(props: { text: string }): JSX.Element {
  return <For each={props.text.split(/(?<=[:/])(?![:/])/)}>{(p) => <>{p}<wbr /></>}</For>;
}

/** What a press opens: its words, and the open mark after the last of them, on whichever line that is. `mono`: code, a path. */
export function Opens(props: { text: string; mono?: boolean }): JSX.Element {
  return (
    <>
      <span class="na-opens">
        <bdi class={props.mono ? "na-mono" : undefined} dir={props.mono ? "ltr" : undefined}><Parted text={props.text} /></bdi>
      </span>
      <Ic i="i-open" class="ic s" />
    </>
  );
}

/** A command, each flag of it whole: a line may break after any hyphen, and `--` left at a line's end reads as an
 * argument of its own. */
export function Shell(props: { text: string }): JSX.Element {
  const parts = createMemo(() => props.text.split(/(?<!\S)(--?\w[\w-]{0,30}|--(?!\S))/));
  return (
    <For each={parts()}>
      {(p, at) => (
        <Show when={at() % 2} fallback={p}>
          <span class="na-flag">{p}</span>
        </Show>
      )}
    </For>
  );
}

/** A thread, a task or anything else the record keeps, by its own name and a press that opens it, in place of its id. One
 * there is none of here is `fallback`, else nothing: nobody reads an id, and Raw has it. */
export function Named(props: { id: string; fallback?: JSX.Element }): JSX.Element {
  return <EntityChip kind={kindOfId(props.id) ?? ""} id={props.id} fallback={props.fallback} />;
}

/** What it was given, each its name and its value. */
export function Facts(props: { facts: Fact[] }): JSX.Element {
  return (
    <For each={props.facts} keyed={false}>
      {(f) => (
        <Show when={!isEntityId(f().v)} fallback={<Named id={f().v} />}>
          <span class="na-fact">
            <Show when={f().k}>
              <span class="na-k">{f().k}</span>
            </Show>
            <Show when={f().mono} fallback={<bdi class="na-v">{f().v}</bdi>}>
              <bdi class="na-v na-mono" dir="ltr">
                <Parted text={f().v} />
              </bdi>
            </Show>
          </span>
        </Show>
      )}
    </For>
  );
}

/** A quiet pill under a list or a block: the rest of it, or less again. */
export function More(props: { open: boolean; all: string; onPress: () => void }): JSX.Element {
  return (
    <button type="button" class="na-btn na-more" aria-expanded={props.open ? "true" : "false"} onClick={() => props.onPress()}>
      {props.open ? say("thread.pane.showLess") : props.all}
    </button>
  );
}

/** Whether `count` of anything is more than is shown at first, and whether the rest is; one or two past `most` are simply shown. */
export function useLong(count: () => number, most: number) {
  const [open, setOpen] = createSignal(false);
  const long = () => count() > most + 2;
  return { long, open, toggle: () => setOpen(!open()) };
}

/** The first `most` of a list and the rest a tap away. */
export function useFirst<T>(rows: () => readonly T[], most: number) {
  const list = useLong(() => rows().length, most);
  const shown = createMemo(() => (list.long() && !list.open() ? rows().slice(0, most) : rows()));
  return { ...list, shown };
}

/** Copies a block whole, and says so in its place for a moment. */
export function Copy(props: { text: string }): JSX.Element {
  const [done, setDone] = createSignal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(timer));
  const press = async () => {
    const ok = await copyText(props.text);
    clearTimeout(timer);
    setDone(ok);
    if (ok) timer = setTimeout(() => setDone(false), 1600);
  };
  return (
    <button type="button" class="na-btn na-copy" onClick={() => void press()}>
      <Ic i={done() ? "i-check" : "i-copy"} class="ic s" />
      {done() ? say("common.copied") : say("common.copy")}
    </button>
  );
}

/** Words as a program wrote them, cut to a screen: its last lines where `tail`, as a command says how it went there.
 * They wrap, a `command` never inside a flag; `code`, the name of lines of code (a patch), keeps each whole and scrolls sideways, as all code here does
 * unless the member has long lines wrap. */
export function Block(props: { text: string; most?: number; tail?: boolean; prompt?: boolean; command?: boolean; code?: string }): JSX.Element {
  const whole = createMemo(() => !!props.code && prefsInForce().code_wrap !== true);
  const [all, setAll] = createSignal(false);
  const clip = createMemo(() => outputClip(props.text, props.tail === true, props.most ?? 12));
  const shown = () => (all() ? props.text : clip().text);
  return (
    <div class="na-code">
      <pre class="na-pre" data-prompt={props.prompt ? "" : undefined} data-scroll-x={whole() ? "" : undefined} tabindex={whole() ? "0" : undefined} role={whole() ? "group" : undefined} aria-label={whole() ? props.code : undefined} dir="ltr">
        <Show when={props.command} fallback={shown()}>
          <Shell text={shown()} />
        </Show>
      </pre>
      <Show when={clip().cut}>
        <More open={all()} all={say("thread.pane.showAllLines", { n: clip().lines })} onPress={() => setAll(!all())} />
      </Show>
    </div>
  );
}
