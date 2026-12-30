// The asks whose answer the member has just given and which is not sent yet: something goes ahead of it (a pinned file is
// checked against the hub first, `AskPin.tsx`), and the screen has moved on already. Until the answer is sent the copy
// still holds the ask open, so it is kept out of what waits here: the Inbox never lists it, counts it, or steps to it.
// Sent, the copy draws it answered itself (`predict.ts`); not sent (the file changed, Undo, the line down), it waits
// again. A leaf: it knows no engine and no screen.

import { createSignal } from "solid-js";

/** Each ask that leaves, with the send it leaves by: only that one's end lets it wait again, never an older one's. */
const [leaving, setLeaving] = createSignal<ReadonlyMap<string, object>>(new Map(), { ownedWrite: true });

/** Whether the ask's answer is given and still on its way to be sent. Read in a tracked scope, wakes it when that changes. */
export const isLeaving = (ask: string): boolean => leaving().has(ask);

/** The member answered `ask`, and its answer (`by`, the send's own token) goes once what is ahead of it has. */
export function leave(ask: string, by: object): void {
  setLeaving((was) => (was.get(ask) === by ? was : new Map(was).set(ask, by)));
}

/**
 * The answer went, or never will: the copy alone says how the ask stands. `by`: the send that ended, which lets go of its
 * own hold alone; none, whichever holds it (Undo).
 */
export function stay(ask: string, by?: object): void {
  setLeaving((was) => {
    const holds = was.get(ask);
    if (!holds || (by && holds !== by)) return was;
    const next = new Map(was);
    next.delete(ask);
    return next;
  });
}
