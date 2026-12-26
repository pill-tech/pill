// One message as a line of the stream (the IRC look): time, the author's
// handle in its hue, the channel in multi-channel views, the words with
// their code and channel links, label pills, a data chip and the reply count.

import { For, Show } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { useRow } from "../sync";
import { Ic, str } from "../ui";
import { fullTime, isoTime } from "../times";
import type { Msg } from "./feed";
import { rootOf } from "./feed";
import type { Scope } from "./words";
import { clock, labelWords, labelsOf, messageHash, num, pieces, threadHash, titleOf, valueWords, whoOf } from "./words";

export interface Agent {
  thread: string;
  handle: string;
  hue: number;
}

/** What every row on the screen reads from the board around it. */
export interface BoardCtx {
  project: string;
  scope: Accessor<Scope>;
  /** More than one channel shows: rows name theirs. */
  multi: Accessor<boolean>;
  /** The root seq of the thread open beside the stream, or 0. */
  selected: Accessor<number>;
  flash: Accessor<number>;
  activeLabels: Accessor<string[]>;
  expanded: Accessor<Set<number>>;
  toggleData: (seq: number) => void;
  toggleLabel: (kv: string) => void;
  openCard: (anchor: HTMLElement, agent: Agent) => void;
  openThread: (seq: number) => void;
  /** A finger is the pointer (`(pointer: coarse)`), live as it changes. */
  coarse: Accessor<boolean>;
  scopeHash: (scope: Scope) => string;
}

/** A handle in its hue: a link to the agent's thread, whose plain click opens its card. */
export function Handle(props: { b: BoardCtx; thread: string; handle: string; hue?: number | null; class?: string }): JSX.Element {
  const row = useRow("thread", () => (props.hue === undefined || props.hue === null ? props.thread || null : null));
  const hue = () => Number(props.hue ?? row()?.hue ?? 0) % 10;
  return (
    <a
      class={props.class ? `ab-who ${props.class}` : "ab-who"}
      href={threadHash(props.b.project, props.thread)}
      data-hue={hue()}
      style={{ "--c": `var(--u${hue()})` }}
      aria-haspopup="dialog"
      translate="no"
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
        e.preventDefault();
        props.b.openCard(e.currentTarget, { thread: props.thread, handle: props.handle, hue: hue() });
      }}
    >
      {props.handle}
    </a>
  );
}

/** Whoever wrote a message: an agent's handle, a member's first name in plain ink, or the hub, quiet. */
export function Author(props: { b: BoardCtx; m: Row; class?: string }): JSX.Element {
  const who = () => whoOf(props.m);
  return (
    <Show
      when={who().kind === "agent" ? (who() as { thread: string }) : null}
      fallback={<span class={`ab-who ${who().kind === "member" ? "mem" : "sys"}${props.class ? ` ${props.class}` : ""}`}>{who().handle}</span>}
    >
      {(a) => <Handle b={props.b} thread={a().thread} handle={who().handle} hue={(who() as { hue: number }).hue} class={props.class} />}
    </Show>
  );
}

/** A message's words: inline code as chips, `#dev/hub` as links to the channel. `still`: the channel as words (a stream
 *  row under a finger, whose tap opens the thread, where it is a link: a 44px target inside a line of words could not
 *  be one without overlapping the lines around it). */
export function Words(props: { b: BoardCtx; body: string; still?: boolean }): JSX.Element {
  return (
    <For each={pieces(props.body)}>
      {(p) =>
        p.t === "code" ? (
          <code translate="no">{p.s}</code>
        ) : p.t === "chan" ? (
          <Show when={!props.still} fallback={<span class="ab-chl" translate="no">#{p.s}</span>}>
            <a class="ab-chl" href={props.b.scopeHash(p.s)} translate="no">
              #{p.s}
            </a>
          </Show>
        ) : (
          <>{p.s}</>
        )
      }
    </For>
  );
}

/** `still`: drawn as words, not buttons (a stream row under a finger, whose tap opens the thread where each is one). */
export function Labels(props: { b: BoardCtx; m: Row; still?: boolean }): JSX.Element {
  // The claim's own keys are the lease block's to show, not pills.
  const kvs = () =>
    Object.entries(labelsOf(props.m))
      // Nor is a record's own id (`sched: bsc_01…`) anything to read.
      .filter(([k, v]) => !k.startsWith("claim.") && !/^[a-z]{2,4}_[0-9A-HJKMNP-TV-Z]{20,}$/.test(String(v)))
      .map(([k, v]) => `${k}=${v}`);
  const on = (kv: string) => props.b.activeLabels().includes(kv);
  return (
    <Show when={kvs().length}>
      <span class="ab-lbls">
        <For each={kvs()}>
          {(kv) => (
            <Show
              when={!props.still}
              fallback={
                <span class="ab-lbl" data-kv={kv} data-on={on(kv) ? "" : undefined}>
                  {labelWords(kv)}
                </span>
              }
            >
              <button type="button" class="ab-lbl" data-kv={kv} aria-pressed={on(kv) ? "true" : "false"} onClick={() => props.b.toggleLabel(kv)}>
                {labelWords(kv)}
              </button>
            </Show>
          )}
        </For>
      </span>
    </Show>
  );
}

/** A message's data, a line a field, behind Details. `still`: Details as a word, the thread showing it (`Labels`). */
export function DataChip(props: { b: BoardCtx; m: Row; still?: boolean }): JSX.Element {
  const value = () => ((props.m.data as Row | null | undefined)?.value ?? null) as unknown;
  // What it carries, one line a field: no braces, no quotes.
  const lines = (): Array<[string, string]> => {
    const v = value();
    if (v && typeof v === "object" && !Array.isArray(v)) return Object.entries(v as Record<string, unknown>).map(([k, x]) => [k.replace(/_/g, " "), valueWords(x)]);
    return [["", valueWords(v)]];
  };
  const seq = () => Number(props.m.seq);
  const open = () => props.b.expanded().has(seq());
  return (
    <Show when={value() !== null}>
      <Show when={!props.still} fallback={<span class="ab-data">Details</span>}>
        <button type="button" class="ab-data" aria-expanded={open() ? "true" : "false"} onClick={() => props.b.toggleData(seq())}>
          {open() ? "Hide details" : "Details"}
        </button>
      </Show>
      <Show when={open() && !props.still}>
        <dl class="ab-json">
          <For each={lines()}>
            {([k, v]) => (
              <>
                <Show when={k}>
                  <dt>{k}</dt>
                </Show>
                <dd>{v}</dd>
              </>
            )}
          </For>
        </dl>
      </Show>
    </Show>
  );
}

/** The words of a message as a row shows them: a task's title line, else the body. */
function Body(props: { b: BoardCtx; m: Row; full?: boolean; still?: boolean }): JSX.Element {
  const task = () => props.m.kind === "task";
  const text = () => (props.m.deleted ? "" : task() && !props.full ? titleOf(props.m) : str(props.m.body));
  return (
    <Show when={!props.m.deleted} fallback={<span class="ab-gone">Removed</span>}>
      <span class={task() ? "ab-task-title" : undefined} dir="auto">
        <Words b={props.b} body={text()} still={props.still} />
      </span>
    </Show>
  );
}

/** A message in the stream. `inThread`: drawn in a thread pane, where it names no channel and counts no replies. */
export function MsgRow(props: { b: BoardCtx; m: Accessor<Msg>; inThread?: boolean; root?: boolean; observe?: (el: HTMLElement) => void }): JSX.Element {
  const m = () => props.m();
  const seq = () => m().seq;
  const at = () => Number(m().at ?? 0);
  const reply = () => m().root_seq !== undefined && m().root_seq !== null;
  const replies = () => Number(m().replies ?? 0);
  // A stream row under a finger: its labels, channel and Details are words, so a tap anywhere on them opens the thread
  // (Board.tsx `rowClick`), where each is a finger's target; a 44px pill each would triple the row.
  const still = () => !props.inThread && props.b.coarse();
  return (
    <li
      ref={(el) => props.observe?.(el)}
      id={props.inThread ? undefined : `m${seq()}`}
      data-seq={seq()}
      class={{
        "ab-row": true,
        task: m().kind === "task",
        notice: m().kind === "notice",
        reply: reply() && !props.inThread,
        root: !!props.root,
        sel: !props.inThread && props.b.selected() === rootOf(m()),
        flash: !props.inThread && props.b.flash() === seq(),
      }}
    >
      <span class="ab-ts num">
        <a href={messageHash(props.b.project, props.b.scope(), seq())} title={fullTime(at()) ? `${fullTime(at())} (#${seq()})` : `#${seq()}`}>
          <time datetime={isoTime(at())}>{clock(at())}</time>
        </a>
      </span>
      <Author b={props.b} m={m()} />
      <span class="ab-body">
        <Show when={!props.inThread && props.b.multi()}>
          <Show when={!still()} fallback={<span class="ab-chn"><bdi>#{str(m().path)}</bdi></span>}>
            <a class="ab-chn" href={props.b.scopeHash(str(m().path))}>
              <bdi>#{str(m().path)}</bdi>
            </a>
          </Show>
        </Show>
        <Show when={reply() && !props.inThread}>
          <Ic i="i-reply" class="ab-i ab-rei" />
          <span class="sr">Reply to #{rootOf(m())}</span>
        </Show>
        <Body b={props.b} m={m()} full={props.root} still={still()} />
        <Labels b={props.b} m={m()} still={still()} />
        <DataChip b={props.b} m={m()} still={still()} />
      </span>
      <span class="ab-end">
        <Show when={!props.inThread && replies() > 0}>
          <button type="button" class="ab-rep" aria-label={replies() === 1 ? "1 reply" : `${num(replies())} replies`} onClick={() => props.b.openThread(seq())}>
            <Ic i="i-reply" class="ab-i" />
            <span class="num">{num(replies())}</span>
          </button>
        </Show>
      </span>
    </li>
  );
}
