// About this view (Sidebar Pages S4, Surface 3): where it sits, its address, its version and when it last changed, the
// thread that made it (opened by its name), its datasets with how each stands, and its actions with whether each may run
// on its machine.
// Labelled rows, never prose; no id is shown but through Copy ID.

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
import { now, str } from "../ui";
import { dataWord, pendingActions, titleOf, whenWords, type ViewDataset, type ViewRow } from "./model";

/** `sets`: the View's datasets and how each stands; with none (not read yet, never filled, or a hub that offers none of it) they are only named. */
export function AboutSheet(props: { open: boolean; view: ViewRow; sets: readonly ViewDataset[] | null; onClose: () => void }): JSX.Element {
  const m = useModel();
  const nodes = useRows("node", () => ({ kind: "node" }));
  const thread = useRow("thread", () => props.view.created_by_thread);
  const machine = (id: string | null) => (id ? str(nodes().find((n) => n.id === id)?.name) || "A machine" : "No machine");
  const sidebar = () => (props.view.project ? str(m.projects().find((p) => p.id === props.view.project)?.name) || "A project" : "Home");
  const waiting = createMemo(() => new Set(pendingActions(props.view).map((a) => a.name)));
  const named = () => props.view.actions.map((a) => a.dataset).filter((d): d is string => !!d);
  const facts = (): Fact[] => [
    { k: "Sidebar", v: sidebar() },
    { k: "Address", v: <code class="vw-code">{props.view.slug}</code> },
    { k: "Version", v: `v${props.view.version}` },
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
    ...(props.sets?.length ? [] : [{ k: "Data", v: named().join(", ") || "None" }]),
  ];
  const copyId = async () => toast((await copyText(props.view.id)) ? "Copied" : "Copying did not work. Select it and copy by hand.");
  return (
    <Sheet open={props.open} title="About this view" label={`About ${titleOf(props.view)}`} onClose={props.onClose} class="vw-sheet vw-about" foot={<Btn icon="i-copy" onClick={() => void copyId()}>Copy ID</Btn>}>
      <Facts facts={facts()} label="About this view" />
      <Show when={props.sets?.length}>
        <h3 class="vw-h3">Data</h3>
        <ul class="u-list vw-ledger" aria-label="Data">
          <For each={props.sets ?? []} keyed={(d) => d.name}>
            {(d) => (
              <li class="vw-lrow">
                <span class="vw-lt">
                  <span class="vw-ln">{d().name}</span>
                  <span class="vw-ls">{d().waiting ? "Waits for its machine" : dataWord(d().state)}</span>
                </span>
                <span class="vw-le">
                  <span class="vw-tag" title={d().at ? fullTime(d().at) : undefined}>
                    {whenWords(d().at, now())}
                  </span>
                </span>
              </li>
            )}
          </For>
        </ul>
      </Show>
      <Show when={props.view.actions.length}>
        <h3 class="vw-h3">Actions</h3>
        <ul class="u-list vw-ledger" aria-label="Actions">
          <For each={props.view.actions}>
            {(a) => (
              <li class="vw-lrow">
                <span class="vw-lt">
                  <span class="vw-ln">{a.name}</span>
                  <span class="vw-ls">{machine(a.target_node)}</span>
                </span>
                <span class="vw-le">
                  <span class="vw-tag">{!a.target_node ? "No machine" : waiting().has(a.name) ? "Waits for approval" : "Approved"}</span>
                </span>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </Sheet>
  );
}
