// About this view (Sidebar Pages S4, Surface 3): where it sits, its address, its version and when it last changed, the
// thread that made it (opened by its name), its datasets with how each stands, and its actions with whether each may run
// on its machine.
// Flat groups a tone over the sheet, the View's facts on one rail, its datasets and its actions: labelled rows, never
// prose; what a machine reads (an address, a dataset, an action) is in the code face; no id is shown but through Copy ID.

import { For, Show, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Sheet } from "../kit/Sheet";
import { Btn } from "../kit/Button";
import { Facts, type Fact } from "../kit/Row";
import { toast } from "../kit/Toast";
import { copyText } from "../clipboard";
import { useModel } from "../model";
import { openThread } from "../route";
import { useRow, useRows } from "../sync";
import { fullTime } from "../times";
import { Ic, now, str } from "../ui";
import { dataWord, freshnessOf, pendingActions, titleOf, whenWords, type ViewAction, type ViewDataset, type ViewRow } from "./model";

const NO_DATA = dataWord("never-ran");

/** What a machine reads, left to right on any page. */
const Code = (props: { children: JSX.Element }): JSX.Element => (
  <code class="vw-code" dir="ltr">
    {props.children}
  </code>
);

/** `sets`: the View's datasets and how each stands; with none (not read yet, never filled, or a hub that offers none of it) they are only named. */
export function AboutSheet(props: { open: boolean; view: ViewRow; sets: readonly ViewDataset[] | null; onClose: () => void }): JSX.Element {
  const m = useModel();
  const nodes = useRows("node", () => ({ kind: "node" }));
  const thread = useRow("thread", () => props.view.created_by_thread);
  const machine = (id: string) => str(nodes().find((n) => n.id === id)?.name) || "A machine";
  const sidebar = () => (props.view.project ? str(m.projects().find((p) => p.id === props.view.project)?.name) || "A project" : "Home");
  const waiting = createMemo(() => new Set(pendingActions(props.view).map((a) => a.name)));
  const datasets = createMemo(() => [...new Set(props.view.actions.map((a) => a.dataset).filter((d): d is string => !!d))]);
  const state = (a: ViewAction) => (!a.target_node ? "No machine" : waiting().has(a.name) ? "Waits for approval" : "Approved");
  const stands = (d: ViewDataset) => (d.waiting ? "Waits for its machine" : dataWord(d.state));
  /** When its data last came, never when a refresh failed; else that it has none, unless that is how it stands. */
  const filled = (d: ViewDataset) => (d.at ? freshnessOf(d.at, now()) : stands(d) === NO_DATA ? "" : NO_DATA);
  const settled = (d: ViewDataset) => !d.waiting && (d.state === "fresh" || d.state === "refreshing");
  const facts = (): Fact[] => [
    { k: "Sidebar", v: sidebar() },
    { k: "Address", v: <Code>{props.view.slug}</Code> },
    { k: "Version", v: <span class="num">{`v${props.view.version}`}</span> },
    { k: "Last updated", v: <span title={fullTime(props.view.updated_at)}>{whenWords(props.view.updated_at, now())}</span> },
    ...(props.view.created_by_thread
      ? [
          {
            k: "Made in",
            v: (
              <button type="button" class="vw-link" onClick={() => (props.onClose(), openThread(props.view.created_by_thread!, props.view.project))}>
                {str(thread()?.title).trim() || "Its thread"}
              </button>
            ),
          },
        ]
      : []),
    ...(props.sets?.length
      ? []
      : [
          {
            k: "Data",
            v: datasets().length ? (
              <ul class="vw-names">
                <For each={datasets()}>
                  {(d) => (
                    <li>
                      <Code>{d}</Code>
                    </li>
                  )}
                </For>
              </ul>
            ) : (
              "None"
            ),
          },
        ]),
  ];
  const copyId = async () => toast((await copyText(props.view.id)) ? "Copied" : "Copying did not work. Select it and copy by hand.");
  return (
    <Sheet open={props.open} title="About this view" label={`About ${titleOf(props.view)}`} onClose={props.onClose} class="vw-sheet vw-about" foot={<Btn icon="i-copy" onClick={() => void copyId()}>Copy ID</Btn>}>
      <div class="vw-set u-on-float">
        <Facts facts={facts()} label="About this view" />
      </div>
      <Show when={props.sets?.length}>
        <h3 class="vw-h3">
          Data <span class="vw-n num">{props.sets?.length}</span>
        </h3>
        <ul class="vw-ledger vw-set u-on-float" aria-label="Data">
          <For each={props.sets ?? []} keyed={(d) => d.name}>
            {(d) => (
              <li class="vw-lrow">
                <span class="vw-lt">
                  <span class="vw-ln">
                    <Code>{d().name}</Code>
                  </span>
                  <Show when={filled(d())}>
                    {(words) => (
                      <span class="vw-ls num">
                        <span title={d().at ? fullTime(d().at) : undefined}>{words()}</span>
                      </span>
                    )}
                  </Show>
                </span>
                <span class="vw-le">
                  <span class="u-chip" data-needs={settled(d()) ? undefined : ""}>
                    <Show when={d().state === "failed"}>
                      <Ic i="i-fault" class="u-ic" />
                    </Show>
                    {stands(d())}
                  </span>
                </span>
              </li>
            )}
          </For>
        </ul>
      </Show>
      <Show when={props.view.actions.length}>
        <h3 class="vw-h3">
          Actions <span class="vw-n num">{props.view.actions.length}</span>
        </h3>
        <ul class="vw-ledger vw-set u-on-float" aria-label="Actions">
          <For each={props.view.actions}>
            {(a) => (
              <li class="vw-lrow">
                <span class="vw-lt">
                  <span class="vw-ln">
                    <Code>{a.name}</Code>
                  </span>
                  <Show when={a.target_node}>{(id) => <span class="vw-ls">{machine(id())}</span>}</Show>
                </span>
                <span class="vw-le">
                  <span class="u-chip" data-needs={state(a) === "Approved" ? undefined : ""}>
                    {state(a)}
                  </span>
                </span>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </Sheet>
  );
}
