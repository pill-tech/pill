// The rows an open picker shows: the catalogue as it was when it opened, so a row never moves under the pointer. One
// opened before the catalogue came (a fresh load, its chip already drawn from the saved model) has none yet: it takes
// the first rows that come, and keeps those. Its reads are only Solid's own, so the node tests run it with no page.

import { createEffect, createSignal, untrack } from "solid-js";
import type { Accessor } from "solid-js";

export interface OpenRows<R> {
  /** The rows kept for this open: none until the catalogue has some. */
  rows: Accessor<readonly R[]>;
  /** The picker opens: the catalogue's rows as they are now. */
  take: () => void;
}

/** `now` is watched only while the picker is open with no rows: never shut, nor once it has some. */
export function openRows<R>(open: Accessor<boolean>, now: () => readonly R[]): OpenRows<R> {
  const [rows, setRows] = createSignal<readonly R[]>([]);
  createEffect(
    () => (open() && !rows().length ? now() : null),
    (come) => {
      if (come?.length) setRows(come);
    },
  );
  return { rows, take: () => setRows(untrack(now)) };
}
