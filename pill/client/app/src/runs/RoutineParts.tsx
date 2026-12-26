// Routines 2 (spec 7.11 and section 9): the parts the Routines screens share and the kit has no part for. The health
// line (an icon and a word, never a colour alone), the labelled picker row (a label over its control, then its hint, or
// its refusal in the hint's place), a program read word for word in the kit's code block (K1, compact), and a page's
// section drawn from the data `words.ts` gives it. Kept here, beside the screens, so the kit stays as it is.

import { For, Match, Show, Switch, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic, iso } from "../ui";
import { Code } from "../kit/Code";
import { Btn, Chip } from "../kit/Button";
import type { Row } from "@pill/sync";
import { steps } from "./standing";
import { beforeLastWord } from "./words";
import type { Health, HealthIcon, Names, OutcomeIcon, PageRow, PageSection, PageValue } from "./words";

/** The sprite of a watcher's health. */
export const HEALTH_ICON: Readonly<Record<HealthIcon, string>> = { stop: "i-stop", power: "i-power", pulse: "i-pulse", pause: "i-pause", loop: "i-loop", fault: "i-fault" };
/** The sprite of a run's outcome. */
export const OUTCOME_ICON: Readonly<Record<OutcomeIcon, string>> = { running: "i-play", done: "i-check", skipped: "i-minus", missed: "i-clock", failed: "i-fault", tested: "i-pass" };

/**
 * A watcher's health: a 16px icon and one word, then what it is doing, quiet. The fault colour goes on the icon
 * (`mark: "icon"`, the list) or on the word (`mark: "word"`, the page), never on both, and only once it has crashed.
 * A screen reader hears "Watcher:" first.
 */
export function HealthLine(props: { health: Health; mark?: "icon" | "word"; detail?: boolean; class?: string }): JSX.Element {
  const fault = () => !!props.health.fault;
  const on = () => props.mark ?? "icon";
  return (
    <span class={["rt-hl", props.class ?? ""].filter(Boolean).join(" ")} data-fault={fault() ? on() : undefined}>
      <Ic i={HEALTH_ICON[props.health.icon]} class="u-ic rt-hl-i" />
      <span class="rt-hl-w">
        <span class="u-sr">Watcher: </span>
        {props.health.word}
      </span>
      <Show when={props.detail !== false && props.health.detail}>
        <span class="rt-q rt-hl-d">{props.health.detail}</span>
      </Show>
    </span>
  );
}

/** The ids a control names its hint or refusal by. */
export const hintId = (id: string) => `${id}-h`;
/** The id a control names its label's quiet fact by. */
export const asideId = (id: string) => `${id}-a`;

/**
 * A labelled row of the form: the label over its control (a field and a picker run the column; a control of parts
 * keeps its own width), then its hint, or its refusal in the hint's place with the fault icon. The control itself sets
 * `aria-describedby={hintId(id)}` and `aria-invalid` (`invalid(error)`). `aside`: a fact its value is read by, quiet at
 * the label (the workspace's time zone, by a routine's times), named by `asideName` to a screen reader; empty, none.
 */
export function PickRow(props: { id: string; label: string; aside?: string; asideName?: string; hint?: string; error?: string; group?: boolean; children: JSX.Element; class?: string }): JSX.Element {
  const said = () => props.error || props.hint || "";
  return (
    <div class={["u-field rt-pick", props.class ?? ""].filter(Boolean).join(" ")} data-state={props.error ? "error" : undefined} data-field={props.id} role={props.group ? "group" : undefined} aria-labelledby={props.group ? `${props.id}-l` : undefined}>
      <Show
        when={props.group}
        fallback={
          <Show when={props.aside && props.asideName} fallback={<label for={props.id} id={`${props.id}-l`}>{props.label}</label>}>
            <div class="rt-pick-h">
              <label for={props.id} id={`${props.id}-l`}>
                {props.label}
              </label>
              <span class="rt-pick-a" id={asideId(props.id)}>
                <span class="u-sr">{props.asideName} </span>
                {iso(props.aside)}
              </span>
            </div>
          </Show>
        }
      >
        <span class="rt-pick-l" id={`${props.id}-l`}>
          {props.label}
        </span>
      </Show>
      {props.children}
      <Show when={said()}>
        <p class="u-field-h" id={hintId(props.id)}>
          <Show when={props.error}>
            <Ic i="i-fault" class="u-ic" />
          </Show>
          {said()}
        </p>
      </Show>
    </div>
  );
}

/** What a control in a `PickRow` says for its state. */
export const invalid = (error?: string): "true" | undefined => (error ? "true" : undefined);

/** A program, an error or what a run carried, word for word: the kit's code block, compact (8 lines past 12). `wrap`: a
 *  message read as words (a run's Error) wraps on the block's width rather than scrolling sideways. */
export function Block(props: { text: string; caption: string; copy: string; name: string; numbered?: boolean; wrap?: boolean }): JSX.Element {
  return <Code code={props.text} sub={props.caption} copyLabel={props.copy} label={props.name} compact numbered={props.numbered} wrap={props.wrap} class="rt-code" />;
}

/**
 * Facts about one thing, keyed by their names: the kit's facts markup (`dl.u-facts`, a row a `div`, `.long` for a block,
 * `dd.u-facts-h` for help), drawn so that a row whose value changes keeps its elements. A routine's row changes on every
 * run and every watcher report: a program opened with "Show all N lines", its Copy and the focus inside it stay.
 * `value` is called once a row, with an accessor that always reads that row as it is now.
 */
export function KeyedFacts<T>(props: {
  items: readonly T[];
  key: (x: T) => string;
  long?: (x: T) => boolean | undefined;
  help?: (x: T) => string | undefined;
  value: (x: () => T) => JSX.Element;
  label?: string;
}): JSX.Element {
  const byKey = createMemo(() => new Map(props.items.map((x) => [props.key(x), x] as const)));
  const keys = createMemo(() => props.items.map((x) => props.key(x)));
  return (
    <dl class="u-facts" aria-label={props.label}>
      <For each={keys()}>
        {(k) => {
          // The row as it is now; the last seen while the list lets go of a row that has just left it.
          let last: T = byKey().get(k) as T;
          const item = (): T => {
            const now = byKey().get(k);
            if (now !== undefined) last = now;
            return last;
          };
          return (
            <div class={props.long?.(item()) ? "long" : undefined}>
              <dt>{k}</dt>
              <dd>{props.value(item)}</dd>
              <Show when={props.help?.(item())}>{(h) => <dd class="u-facts-h">{h()}</dd>}</Show>
            </div>
          );
        }}
      </For>
    </dl>
  );
}

type Of<K extends PageValue["kind"]> = Extract<PageValue, { kind: K }>;

/**
 * One row's value, as `words.ts` describes it, drawn again only when its kind changes: a program's block keeps its
 * state while its text or caption change under it. `open`: a thread "Goes to" names, opened by the screen.
 */
function Value(props: { row: PageRow; open?: (thread: string) => void }): JSX.Element {
  const kind = createMemo(() => props.row.value.kind);
  const v = <K extends PageValue["kind"]>(_k: K) => props.row.value as Of<K>;
  return (
    <Switch>
      <Match when={kind() === "text"}>
        <Show
          when={v("text").open && props.open}
          fallback={
            <span class={v("text").icon ? "rt-ico" : undefined} data-fault={v("text").fault ? "word" : undefined}>
              <Show when={v("text").icon}>
                <Ic i={v("text").icon === "laptop" ? "i-laptop" : "i-cloud"} class="u-ic" />
              </Show>
              <Show when={v("text").tag} fallback={iso(v("text").text)}>
                {(tag) => (
                  <>
                    {beforeLastWord(v("text").text)[0]}
                    <span class="rt-last">
                      {beforeLastWord(v("text").text)[1]}
                      <span class="u-sr">, </span> <Chip class="rt-tag">{tag()}</Chip>
                    </span>
                  </>
                )}
              </Show>
            </span>
          }
        >
          <button type="button" class="tgo rt-link" data-thread-id={v("text").open?.thread} onClick={() => props.open?.(v("text").open?.thread ?? "")}>
            {v("text").text}
          </button>
        </Show>
      </Match>
      <Match when={kind() === "keys"}>
        <span class="rt-keys">
          <For each={v("keys").names}>{(k) => <code>{k}</code>}</For>
          <span class="rt-q">{v("keys").text}</span>
        </span>
      </Match>
      <Match when={kind() === "chips"}>
        <span class="rt-keys">
          <For each={v("chips").items}>{(k) => <Chip>{k}</Chip>}</For>
        </span>
      </Match>
      <Match when={kind() === "code"}>
        <Block text={v("code").text} caption={v("code").caption} copy={v("code").copy} name={v("code").name} numbered />
      </Match>
      <Match when={kind() === "quote"}>
        <Show when={v("quote").lead}>
          <p class="rt-lede">{v("quote").lead}</p>
        </Show>
        <blockquote class="rt-say">{v("quote").text}</blockquote>
      </Match>
      <Match when={kind() === "health"}>
        <span class="rt-watch">
          <HealthLine health={v("health").health} mark="word" detail={!v("health").crashed} />
        </span>
      </Match>
    </Switch>
  );
}

/**
 * A page's section: its head, then its rows as facts (a name and its value; a block beside its name, under it in a
 * narrow pane), or the sentences it says when it has none. A crashed watcher's row ends in "Turn off and on". Rows are
 * keyed by their names, so a routine that changes under the page keeps what is open and focused in it.
 */
export function Section(props: { section: PageSection; id: string; restart?: () => void; open?: (thread: string) => void; children?: JSX.Element }): JSX.Element {
  const crashed = (r: PageRow) => r.value.kind === "health" && r.value.crashed;
  return (
    <section class="u-sec rt-sec" data-sec={props.section.key} aria-labelledby={props.id}>
      <h2 id={props.id}>{props.section.title}</h2>
      <Show when={props.section.rows.length > 0} fallback={<For each={props.section.none}>{(line) => <p class="rt-none">{line}</p>}</For>}>
        <KeyedFacts
          items={props.section.rows}
          key={(r) => r.label}
          long={(r) => r.long}
          help={(r) => r.help}
          label={props.section.title}
          value={(row) => (
            <>
              <Value row={row()} open={props.open} />
              <Show when={crashed(row()) && props.restart}>
                <span class="rt-acts">
                  <Btn icon="i-power" onClick={() => props.restart!()}>
                    Turn off and on
                  </Btn>
                </span>
              </Show>
            </>
          )}
        />
      </Show>
      {props.children}
    </section>
  );
}

/** What a run goes through, one word a step: "Check › Hive". */
export function Steps(props: { r: Row; names: Names }): JSX.Element {
  return (
    <span class="rt-steps rt-1l">
      <For each={steps(props.r, props.names)} keyed={(s) => s.word}>
        {(s, i) => (
          <>
            <Show when={i() > 0}>
              <Ic i="i-chev" class="u-ic rt-then" />
              <span class="u-sr">, then </span>
            </Show>
            <span>{iso(s().word)}</span>
          </>
        )}
      </For>
    </span>
  );
}
