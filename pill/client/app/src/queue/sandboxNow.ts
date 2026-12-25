// How many cloud sandboxes are awake now and how many may be, as the hub counts them (`places.list`'s `sandbox_jobs`):
// what the Queue and a thread's slot-wait line say of a wait for one. Read only while something on the page needs it,
// again every few seconds while the app is in view. Settings has its own read (settings/Sandboxes.tsx), in its own
// chunk: neither the Queue nor a thread pulls it in.

import { createEffect, createMemo, createSignal } from "solid-js";
import type { Row } from "@pill/sync";
import { link, read } from "../sync";

const POLL_MS = 5_000;
const [now, setNow] = createSignal<Row | null>(null, { ownedWrite: true });
let shown = 0;
let timer: ReturnType<typeof setInterval> | undefined;
let reading = false;

async function look(): Promise<void> {
  if (reading || document.hidden) return;
  reading = true;
  try {
    const a = await read<Row>("places.list");
    setNow((a?.sandbox_jobs as Row | undefined) ?? null);
  } catch {
    // Asked again at the next tick, or as the line opens: until then what was last read stands.
  } finally {
    reading = false;
  }
}

/** The hub's counts, read while `needed` says so; null until the first answer. */
export function useSandboxNow(needed: () => boolean): () => Row | null {
  const on = createMemo(() => needed());
  createEffect(on, (yes) => {
    if (!yes) return;
    void look();
    if (shown++ === 0) timer = setInterval(() => void look(), POLL_MS);
    return () => {
      if (--shown === 0) clearInterval(timer);
    };
  });
  createEffect(link, () => void (on() && look()), { defer: true });
  return now;
}
