// The open ask's brief as a ledger (Asks v2, slice 4): one label column of 112px and the agent's words beside it on one
// reading axis, at most 620px, at reading size in the text colour, never greyed and never cut. In order: Updated (only
// when the asker changed it), Why, "3 questions" (an index, each a way down to its question, only when there are
// several), the parts the agent named under their own names (or About), then what the ask rests on as a second group:
// Measured, Not checked, Plan (each step with its "Stops if"), Attached. Only the rows an ask has. A label stays in view
// while a long row scrolls past it.

import { For, Show, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Words } from "../md/Words";
import { ago, cap, str } from "../ui";
import type { Sink } from "../review/Review";
import { Evidence } from "./AskAttached";
import { Figures } from "./Figures";
import { attachmentKeys } from "./attachmentKind";
import { sectionsOf } from "./ledger";
import { withoutViewLead } from "./lead";
import { sameContent } from "./sameContent";

const UNMEASURED: Record<string, string> = { projected: "Projected", not_checked: "Not checked", pending: "Pending" };

/** A question as the index lists it: its number and its heading. */
export type Indexed = { part: string; n: number; heading: string };

/** The ledger's story: Updated, Why, the questions' index, the parts the agent named. */
/** `told`: the ask's own part says what its context would (a share's terms, as the hub keeps them), so its words are left out. */
/** `noteTo`: where notes on a picture in its words go once opened (the ask's open part, or its thread's draft). */
export function Ledger(props: { ask: Row; id: string; questions: Indexed[]; onJump: (part: string, by: "pointer" | "key") => void; changesOpen?: boolean; told?: boolean; noteTo?: Sink | string | null }): JSX.Element {
  const sections = createMemo(() => props.told ? [] : sectionsOf(withoutViewLead(str(((props.ask.brief ?? {}) as Row).context), props.ask.raised)), { equals: sameContent });
  // The ask's context draws the pictures the hub keeps (`Words` `hubImages`); a wiki's only from the ask's own project.
  const project = () => str(props.ask.project) || undefined;
  const updates = createMemo(() => [...((props.ask.updates as Row[] | undefined) ?? [])].reverse());
  const update = () => updates()[0];
  /** The questions' index: from three on, since two stand in view under each other as they are. */
  const indexed = () => props.questions.length > 2;
  const when = (at: unknown) => ((t) => (t === "now" ? "Just now" : `${t} ago`))(ago(Number(at)));
  // The index comes after Why, so the member knows why before what is asked; with no Why, first.
  const why = () => sections().filter((s) => s.label === "Why");
  const rest = () => sections().filter((s) => s.label !== "Why");
  const row = (label: string, body: JSX.Element, cls = "") => (
    <div class={`akl-r${cls ? ` ${cls}` : ""}`}>
      <dt>{label}</dt>
      <dd>{body}</dd>
    </div>
  );
  return (
    <Show when={update() || sections().length || indexed()}>
      <dl class="akl" aria-label="About this ask">
        <Show when={update()}>
          {(u) =>
            row(
              "Updated",
              <>
                <p class="akl-p">{str(u().reason)}</p>
                <p class="akl-n q num">{when(u().at)}</p>
                {/* Every change its asker made, newest first: what each one did, in a line each. */}
                <details class="aupd akl-ch" open={props.changesOpen}>
                  <summary>{updates().length === 1 ? "What changed" : `All ${updates().length} changes`}</summary>
                  <ol>
                    <For each={updates()}>
                      {(c) => (
                        <li>
                          <p class="aupd-r">{str(c.reason)}</p>
                          <Show when={Array.isArray(c.summary) && (c.summary as unknown[]).length > 0}>
                            <ul>
                              <For each={(c.summary as unknown[]).map(str)}>{(line) => <li>{line}</li>}</For>
                            </ul>
                          </Show>
                          <span class="q num">{when(c.at)}</span>
                        </li>
                      )}
                    </For>
                  </ol>
                </details>
              </>,
              "akl-up",
            )
          }
        </Show>
        <For each={why()}>{(s, i) => row(s.label, <Words text={s.text} id={`${props.id}-why-${i()}`} class="akm akl-w" hubImages project={project()} noteTo={props.noteTo ?? null} />)}</For>
        <Show when={indexed()}>
          {row(
            `${props.questions.length} questions`,
            <ol class="akl-qi">
              <For each={props.questions}>
                {(q) => (
                  <li>
                    <span class="n num">{q.n}</span>
                    <button type="button" class="lk" onClick={(e) => props.onJump(q.part, e.detail > 0 ? "pointer" : "key")}>
                      {q.heading}
                    </button>
                  </li>
                )}
              </For>
            </ol>,
            "akl-ix",
          )}
        </Show>
        <For each={rest()}>{(s, i) => row(s.label, <Words text={s.text} id={`${props.id}-s-${i()}`} class="akm akl-w" hubImages project={project()} noteTo={props.noteTo ?? null} />)}</For>
      </dl>
    </Show>
  );
}

/** What the ask rests on, as the ledger's second group: Measured, Not checked, Plan, Attached. Only the rows it has. */
export function Backing(props: { ask: Row; id: string; thread: string | null; onPage: (page: string) => void; to: Sink | string | null }): JSX.Element {
  const brief = () => (props.ask.brief ?? {}) as Row;
  const figures = () => (brief().figures as Row[] | undefined) ?? [];
  const plan = () => (brief().plan as Row[] | undefined) ?? [];
  const unmeasured = () => (brief().not_measured as Row[] | undefined) ?? [];
  const attached = () => (props.ask.attachments as Row[] | undefined) ?? [];
  return (
    <Show when={figures().length || plan().length || unmeasured().length || attached().length}>
      <dl class="akl akl-bk" aria-label="What it rests on">
        <Show when={figures().length}>
          <div class="akl-r">
            <dt>Measured</dt>
            <dd>
              <Figures figures={figures()} caption="Measured" class="akl-fg" />
            </dd>
          </div>
        </Show>
        <Show when={unmeasured().length}>
          <div class="akl-r">
            <dt>Not checked</dt>
            <dd>
              <ul class="akl-nm">
                <For each={unmeasured()}>
                  {(u) => (
                    <li>
                      <b>{UNMEASURED[str(u.kind)] ?? cap(str(u.kind).replace(/_/g, " "))}</b> {str(u.text)}
                    </li>
                  )}
                </For>
              </ul>
            </dd>
          </div>
        </Show>
        <Show when={plan().length}>
          <div class="akl-r">
            <dt>Plan</dt>
            <dd>
              <ol class="akl-pl">
                <For each={plan()}>
                  {(step, i) => (
                    <li>
                      <span class="n num">{i() + 1}</span>
                      <div>
                        <p>{str(step.text)}</p>
                        <Show when={str(step.stops_if)}>
                          <p class="q akl-st">{/^stops/i.test(str(step.stops_if)) ? str(step.stops_if) : `Stops if ${str(step.stops_if)}`}</p>
                        </Show>
                      </div>
                    </li>
                  )}
                </For>
              </ol>
            </dd>
          </div>
        </Show>
        <Show when={attached().length}>
          <div class="akl-r">
            {/* Its own class: the label's padding rules end on it, never on a bare `dt` right of a `:has()` (css-has-perf.test.mjs). */}
            <dt class="akl-atk">Attached</dt>
            <dd>
              <ul class="lge akl-at">
                <For each={attachmentKeys(attached())} keyed={(e) => e.key}>
                  {(e) => <Evidence item={e().item} thread={props.thread} onPage={props.onPage} to={props.to} n={e().n} of={attached().length} />}
                </For>
              </ul>
            </dd>
          </div>
        </Show>
      </dl>
    </Show>
  );
}
