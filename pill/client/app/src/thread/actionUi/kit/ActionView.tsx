// An action opened: what it was about and what it was given on one strip, why it failed, then what came back in the shape
// it has. Raw, at the strip's end, turns the same drawer to the call and its answer as they were, word for word. When it
// ran is on the action's own line, just over this: here it is said in Raw alone.
//
// What failed has no answer, only why: but a command that failed is opened for what it printed, so its console stays.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { overflowFor } from "../../../md/Code";
import { Ic } from "../../../ui";
import type { ActionPresentation, Status } from "../types";
import { say, statusSaid } from "../words";
import { reasonOf } from "../reason";
import { Block, Copy, Delta, Facts } from "./parts";
import { SectionView } from "./sections";
import { shows } from "../shows";

/** A person's two letters, from their name; none for a number. */
const letters = (name: string): string => {
  const parts = name.split(/[^\p{L}]+/u).filter(Boolean);
  return (parts.length > 1 ? parts[0]![0]! + parts.at(-1)![0]! : (parts[0] ?? "").slice(0, 2)).toUpperCase();
};

function Person(props: { name: string; address: string }): JSX.Element {
  return (
    <span class="na-person">
      <span class="na-face" aria-hidden="true">
        <Show when={letters(props.name)} fallback={<Ic i="i-user" class="ic s" />}>
          {letters(props.name)}
        </Show>
      </span>
      <bdi class="na-subj">{props.name}</bdi>
      <Show when={props.address !== props.name}>
        <span class="na-addr" dir="ltr">{props.address}</span>
      </Show>
    </span>
  );
}

/** Why it failed: the fault's one mark, what went wrong, and under it what more was said. */
function Reason(props: { text: string }): JSX.Element {
  const said = createMemo(() => reasonOf(props.text));
  return (
    <div class="na-err">
      <span class="na-g" aria-hidden="true">
        <Ic i="i-fault" />
      </span>
      <p class="na-t" dir="auto">{said().what}</p>
      <Show when={said().more}>
        <p class="na-snip" dir="auto">{said().more}</p>
      </Show>
    </div>
  );
}

function RawBlock(props: { label: string; text: string; tail?: boolean; command?: boolean; code?: boolean }): JSX.Element {
  return (
    <section class="na-rawb">
      <header class="na-rawh">
        <h4>{props.label}</h4>
        <Copy text={props.text} />
      </header>
      <Block text={props.text} most={16} tail={props.tail} command={props.command} code={props.code ? props.label : undefined} />
    </section>
  );
}

/**
 * `said`: the words of the line this opened from, as they are kept (English), so nothing they say whole is said again.
 * `when`: how long it took, where it took any time; when it ran is on the line. `files`: what opens the files it was on,
 * where the view has none of its own. `find`: words Find opened it for: Raw, which holds every one, where the view does
 * not show them.
 */
export function ActionView(props: { id: string; view: ActionPresentation; said: string; output: string; when: string; failed: boolean; reason: string; files?: JSX.Element; find?: string; onOpenFile?: (path: string, node?: string) => void }): JSX.Element {
  const v = () => props.view;
  const [raw, setRaw] = createSignal(false, { ownedWrite: true });
  let byFind = false;
  createEffect(
    () => (props.find ? !shows(props.view, props.reason, props.failed, props.find) : false),
    (hidden) => {
      if (hidden) byFind = true;
      else if (!byFind) return;
      else byFind = false;
      setRaw(hidden);
    },
  );
  const sections = createMemo(() => (props.failed ? v().sections.filter((s) => s.kind === "console") : v().sections));
  const subject = createMemo(() => (v().subject && !props.said.includes(v().subject!.text) ? v().subject : null));
  // `Sent an email` has said Sent: how it stands is said where the line's words do not.
  const told = (status: Status) => props.said.toLowerCase().includes(status);
  // What was written is code where it changed a file of it: a post and a letter are read, so theirs wrap.
  const code = () => v().sections.some((s) => s.kind === "diff" && overflowFor(s.path) === "scroll");
  return (
    <div class="ald na" id={props.id} data-raw={raw() ? "" : undefined}>
      <div class="na-h">
        <div class="na-strip">
          <Show when={v().person}>{(p) => <Person name={p().name} address={p().address} />}</Show>
          <Show when={subject()}>
            {(s) => (
              <Show
                when={s().href}
                fallback={
                  <span class={s().query ? "na-query" : s().command ? "na-subj na-cmd" : "na-subj"}>
                    <Show when={s().query}>
                      <Ic i="i-search" class="ic s" />
                    </Show>
                    <bdi class={s().mono ? "na-mono" : undefined} dir={s().mono ? "ltr" : undefined}>{s().text}</bdi>
                  </span>
                }
              >
                <a class="na-subj na-link" href={s().href} target="_blank" rel="noopener noreferrer">
                  <bdi>{s().text}</bdi>
                  <Ic i="i-open" class="ic s" />
                </a>
              </Show>
            )}
          </Show>
          {props.files}
          <Show when={v().chip?.delta}>{(d) => <Delta added={d().added} removed={d().removed} />}</Show>
          <Facts facts={v().facts.filter((f) => !f.once || !props.said.includes(f.v))} />
          <Show when={!told(v().status ?? "sent") && !v().sections.some((s) => s.kind === "bubble") && v().status}>
            {(status) => (
              <span class="na-status">
                <Ic i="i-check" class="ic s" />
                {statusSaid(status())}
              </span>
            )}
          </Show>
        </div>
        <button type="button" class="na-btn na-raw" aria-pressed={raw() ? "true" : "false"} onClick={() => ((byFind = false), setRaw(!raw()))}>
          {say("thread.native.raw")}
        </button>
      </div>
      <Show when={props.failed && !raw() && props.reason}>
        <Reason text={props.reason} />
      </Show>
      <Show
        when={raw()}
        fallback={
          <>
            <Show when={!props.failed && v().tally?.length}>
              <p class="na-tally num">
                <For each={v().tally}>{(s) => <span><bdi>{s}</bdi></span>}</For>
              </p>
            </Show>
            {/* By its place: read again as it runs, what is drawn keeps its nodes, what was selected in them and what was opened. */}
            <For each={sections()} keyed={false}>
              {(s) => (
                <div class="na-sec" data-kind={s().kind}>
                  <SectionView s={s()} told={told} said={(words) => props.said.includes(words)} onOpenFile={props.onOpenFile} />
                </div>
              )}
            </For>
          </>
        }
      >
        <div class="na-sec" data-kind="raw">
          <Show when={v().raw.command ?? v().raw.input}>{(s) => <RawBlock label={v().raw.command ? say("thread.native.command") : say("thread.native.input")} text={s()} command={!!v().raw.command} />}</Show>
          <Show when={!v().raw.command}>
            <For each={v().raw.written}>{(w) => <RawBlock label={w.k} text={w.v} code={code()} />}</For>
          </Show>
          <Show when={(v().raw.printed?.output ?? props.output).trim()}>
            <RawBlock label={say("thread.pane.output")} text={(v().raw.printed?.output ?? props.output).trimEnd()} tail={props.failed} />
          </Show>
          <Show when={v().raw.printed?.errors.trim()}>
            <RawBlock label={say("thread.native.errors")} text={v().raw.printed!.errors.trimEnd()} />
          </Show>
          <Show when={v().raw.printed?.rest}>{(rest) => <RawBlock label={say("thread.native.run")} text={rest()} />}</Show>
          <Show when={props.when}>
            <p class="na-at num">{props.when}</p>
          </Show>
        </div>
      </Show>
    </div>
  );
}
