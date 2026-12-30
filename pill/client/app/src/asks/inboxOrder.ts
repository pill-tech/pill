// The Inbox's order as whatever is open in it reads it (`AskView.tsx`, `AccessRequestCard.tsx`): what waits, integration
// access requests first and then the asks, as the list has them, and what comes next from here, told to `askWarm.ts` so
// it is ready before it is gone to.

import { createEffect, createMemo } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import type { Model } from "../model";
import { integrationRows } from "../settings/integrations/rows";
import type { InboxScopeId } from "./inboxScope";
import { isLeaving } from "./leaving";
import { isQueueActedOn, waitingQueueIds } from "./reviewQueue";
import { WARM_MOST, wantNext } from "./askWarm";

const sameIds = (a: readonly string[], b: readonly string[]) => a.length === b.length && a.every((id, i) => id === b[i]);

/** The open access requests the device lists, but one whose answer was just given (`leaving.ts`). */
export const waitingRequests = (): Row[] => (integrationRows().requests() as unknown as Row[]).filter((r) => !isLeaving(String(r.id)));

/** Everything that waits in the Inbox of `where`, in the list's order. */
export const inboxOrder = (m: Pick<Model, "asks" | "askThreads" | "projectOf">, where: InboxScopeId): Accessor<string[]> => createMemo(() => waitingQueueIds(m.asks(), m.askThreads(), m.projectOf, where, waitingRequests()), { equals: sameIds });

/** What an answer to `id` goes on to in `order`, the nearest first: those after it, then those above it. */
export const comesAfter = (id: string, order: readonly string[]): string[] => {
  const i = order.indexOf(id);
  return i < 0 ? [] : [...order.slice(i + 1), ...order.slice(0, i)].filter((x) => !isQueueActedOn(x));
};

/** While `id` is on screen, opened from the list, what comes after it is read and drawn ahead. */
export function readyNext(id: () => string, order: Accessor<readonly string[]>, queued: () => boolean, parked: Accessor<boolean>): void {
  const next = createMemo((): readonly string[] => (queued() ? comesAfter(id(), order()).slice(0, WARM_MOST) : []), { equals: sameIds });
  createEffect(
    () => (parked() ? null : next()),
    (ids) => void (ids && wantNext(ids)),
  );
}

/**
 * How an ask's pane stands (`AskPanes.tsx`), as `data-parked` says it: undefined on screen, `ready` drawn ahead of its turn,
 * laid out and hidden where it will be shown, "" left, which nothing draws. A pane is drawn for one visit: once shown it is
 * never ready again.
 */
export function parkedAs(parked: Accessor<boolean>): Accessor<"ready" | "" | undefined> {
  let shown = false;
  return createMemo(() => {
    if (parked()) return shown ? "" : "ready";
    shown = true;
    return undefined;
  });
}
