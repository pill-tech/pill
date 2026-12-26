// What a queued thread's wait reads as (B44), for its live end (thread/SlotWait.tsx) and the Desk's line beside the
// owner. The words are the Queue's own (queue/waits.ts).

import { createMemo } from "solid-js";
import type { Row } from "@pill/sync";
import { useRows } from "../sync";
import { str } from "../ui";
import { WAITING, entryOf, placeInQueue, slotWords } from "../queue/waits";
import type { WaitFacts } from "../queue/waits";
import { useSandboxNow } from "../queue/sandboxNow";

export type SlotWaitWords = { entry: Row | undefined; reason: string; what: string; runNext: boolean; place: number };

/** Its entry not on the device yet: what it waits for is not known, so nothing is claimed. */
const UNKNOWN: SlotWaitWords = { entry: undefined, reason: WAITING, what: "", runNext: false, place: 0 };

/**
 * The words a queued thread's wait reads as. `queued`: whether the thread is in the queue now; its rows are read only
 * while it is, and nothing is kept once it is not.
 *
 * `queued` is read through a memo: it is worked out from the whole thread row, which is a new object on every write
 * (a message queued to it, say). Read straight, each write would re-run the lists' effects, drop their watches and
 * bring the rows back a moment later, the thread's entry missing meanwhile, and the live end would take its Run next
 * / Up next button out and put a new one back, losing the focus on it. Through the memo the lists change only when the
 * thread enters or leaves the queue.
 *
 * While the thread stays queued, the last wait read is also kept through a moment its entry is missing all the same
 * (a reconnect, a resync): the same object, so nothing that reads it runs again. Forgotten once the thread leaves the
 * queue or another thread is shown, and never brought back.
 */
export function useSlotWait(thread: () => string, queued: () => boolean): () => SlotWaitWords {
  const live = createMemo(() => queued());
  const of = (kind: string, where?: Record<string, string>) => useRows(kind, () => (live() ? { kind, ...(where ? { where } : {}) } : null));
  const entries = of("queue_entry");
  const places = of("place");
  const roles = of("role");
  const models = of("model");
  const resources = of("resource");
  const compartments = of("compartment");
  const projects = of("project");
  const accounts = of("account");
  const workspace = of("workspace");
  const running = of("thread", { state: "running" });
  // The hub's live counts, asked for only while the wait is for a cloud sandbox.
  const sandboxNow = useSandboxNow(() => live() && (entryOf(entries(), thread())?.waits_for as Row | undefined)?.kind === "sandbox");
  const byId = (rows: Row[]) => new Map(rows.map((r) => [str(r.id), r]));
  const facts = createMemo<WaitFacts>(() => ({
    places: byId(places()),
    roles: byId(roles()),
    models: models(),
    resources: resources(),
    compartments: compartments(),
    accounts: accounts(),
    hubState: str(workspace()[0]?.hub_state),
    projectState: (id) => str(projects().find((p) => p.id === id)?.state),
    running: running(),
    ownAssistant: str(workspace()[0]?.assistant_thread) || null,
    projectName: (id) => str(projects().find((p) => p.id === id)?.name) || "Home",
    sandboxes: (workspace()[0]?.sandbox_providers as Row[] | undefined) ?? [],
    sandboxNow: sandboxNow(),
  }));
  return createMemo<SlotWaitWords>((prev) => {
    const id = thread();
    if (!live()) return UNKNOWN;
    const all = entries();
    const entry = entryOf(all, id);
    if (entry) return { entry, ...slotWords(entry, facts()), place: placeInQueue(all, entry) };
    // Its entry missing for a moment: the last read, while it is this thread's.
    const was = (prev?.entry?.who ?? {}) as Row;
    return was.kind === "thread" && str(was.thread) === id ? prev! : UNKNOWN;
  });
}
