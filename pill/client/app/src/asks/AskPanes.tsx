// The Inbox's column where an ask is open: the ask on screen, and the next ones drawn already, out of sight
// (`askPanesModel.ts`), so the ask after an answer is on screen in the same frame as the press: only shown, never made.
// Out of sight a pane is parked, as a thread's is (`thread/parked.ts`): it takes no key and no focus, plays and reads out
// nothing, counts no words as read, and draws none of the files it pins (their list is read, `AskPin.tsx`). One made ready
// stands laid out where it will be shown, under the one on screen (`parkedAs`, ask-view.css); one left is not drawn at all.

import { For, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { ParkedContext } from "../thread/parked";
import { phone } from "../route";
import { AskView } from "./AskView";
import { nextAsks, wantNext, whenIdle } from "./askWarm";
import { NO_ASK_PANES, openPane, readyPanes } from "./askPanesModel";
import type { AskPane, AskPanesState } from "./askPanesModel";

/** How many of the next asks are drawn ahead: a desktop's (an iPad's too), and a phone's. */
export const READY_DESKTOP = 2;
export const READY_PHONE = 1;

function Pane(props: { pane: AskPane; live: () => AskPane | null }): JSX.Element {
  const parked = createMemo(() => props.live() !== props.pane);
  return (
    <ParkedContext value={parked}>
      <AskView id={props.pane.id} />
    </ParkedContext>
  );
}

export function AskPanes(props: { id: string | null | undefined }): JSX.Element {
  /** The page came to rest: what comes next then, and how many of them to draw. Each is worked in once (`seen`). */
  const [rest, setRest] = createSignal<{ n: number; next: readonly string[]; most: number } | null>(null, { ownedWrite: true });
  let seen = 0;
  const panes = createMemo<AskPanesState>((was) => {
    const at = rest();
    const now = openPane(was ?? NO_ASK_PANES, props.id || null);
    if (!at || at.n === seen) return now;
    seen = at.n;
    return readyPanes(now, at.next, at.most);
  });
  // One look at rest at a time, never called off by the next answer: in a run of quick ones the page is at rest only
  // between them, and what comes next is what it is by then.
  let n = 0;
  let waiting = false;
  let gone = false;
  const pump = () => {
    if (waiting) return;
    waiting = true;
    whenIdle(() => {
      waiting = false;
      if (!gone) setRest({ n: ++n, next: untrack(nextAsks), most: untrack(phone) ? READY_PHONE : READY_DESKTOP });
    });
  };
  createEffect(
    () => [panes(), nextAsks()] as const,
    // Drawn one more, or the open one another: looked at again, until there is nothing left to draw.
    ([now]) => (now.live ? pump() : wantNext([])),
  );
  onCleanup(() => {
    gone = true;
    wantNext([]);
  });
  const order = createMemo(() => panes().order, { equals: (a, b) => a.length === b.length && a.every((x, i) => x === b[i]) });
  const live = createMemo(() => panes().live);
  return <For each={order()}>{(pane) => <Pane pane={pane} live={live} />}</For>;
}
