// The asks whose answer the member has just given and which is not sent yet: something goes ahead of it (a pinned file is
// checked against the hub first, `AskPin.tsx`), and the screen has moved on already. Until the answer is sent the copy
// still holds the ask open, so it is kept out of what waits here: the Inbox never lists it, counts it, or steps to it.
// Sent, the copy draws it answered itself (`predict.ts`); not sent (the file changed, Undo, the line down), it waits
// again. A leaf: it knows no engine and no screen.

import { createSignal } from "solid-js";

const [leaving, setLeaving] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });

/** Whether the ask's answer is given and still on its way to be sent. Read in a tracked scope, wakes it when that changes. */
export const isLeaving = (ask: string): boolean => leaving().has(ask);

/** The member answered `ask`, and its answer goes once what is ahead of it has. */
export function leave(ask: string): void {
  setLeaving((was) => (was.has(ask) ? was : new Set([...was, ask])));
}

/** The answer went, or never will: the copy alone says how the ask stands. */
export function stay(ask: string): void {
  setLeaving((was) => {
    if (!was.has(ask)) return was;
    const next = new Set(was);
    next.delete(ask);
    return next;
  });
}
