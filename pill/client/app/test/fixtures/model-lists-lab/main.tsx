// The long list alone (settings/virtualList.tsx, the real one), its rows of heights said here: under a header, over an "Add"
// row and a footer, in a pane that scrolls, as Settings has it. `?heights=` even, mixed or grouped (`tall`); `plain` draws every
// row, to compare with. `__lab` changes the list and the row kept drawn; read by test/model-lists-browser.test.mjs.

import { render } from "@solidjs/web";
import { For, createSignal, flush } from "solid-js";
import { VirtualRows } from "../../../src/settings/virtualList";

const q = new URLSearchParams(location.search);
type Row = { id: string };
const tall: Record<string, (i: number) => number> = {
  even: () => 66,
  /** One in seven has a longer name, one in twenty-three what it can do under it. */
  mixed: (i) => 66 + (i % 7 === 3 ? 20 : 0) + (i % 23 === 5 ? 24 : 0),
  /** A provider's models are alike and stand together: sixty short ones, then sixty tall ones. */
  grouped: (i) => (Math.floor(i / 60) % 2 ? 90 : 66) + (i % 5 === 2 ? 20 : 0),
};
const height = tall[q.get("heights") ?? "mixed"]!;
const all: Row[] = Array.from({ length: 2000 }, (_, i) => ({ id: `m${i}` }));

const [rows, setRows] = createSignal<readonly Row[]>(all.slice(0, Number(q.get("n") ?? 460)), { ownedWrite: true });
const [keep, setKeep] = createSignal("", { ownedWrite: true });

const row = (r: () => Row) => (
  <li data-model={r().id} style={{ height: `${height(Number(r().id.slice(1)))}px` }}>
    {r().id} <button type="button">On</button>
  </li>
);

render(
  () => (
    <>
      <div class="cut">
        <i />
        <header>
          <input type="search" />
        </header>
        <ul>
          {q.has("plain") ? <For each={rows()}>{(r) => row(() => r)}</For> : (
            <VirtualRows each={rows()} by={(r) => r.id} keepKey={keep()}>
              {row}
            </VirtualRows>
          )}
          <li class="acx-addrow">Add a model</li>
        </ul>
      </div>
      <footer>Disconnect</footer>
    </>
  ),
  document.querySelector(".main")!,
);

const lab = {
  /** The rows from now on: the first `n`, or every `by`th of them. */
  list: (n: number, by = 1) => {
    setRows(all.slice(0, n).filter((_, i) => i % by === 0));
    flush();
  },
  keep: (id: string) => {
    setKeep(id);
    flush();
  },
};
export type Lab = typeof lab;
(globalThis as unknown as { __lab: Lab }).__lab = lab;
