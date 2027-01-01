// A thread whose turn waits in the queue (state `queued`): at the live end of the thread, in place of Thinking, why
// it waits in plain words, how full what it waits for is, where it stands in the queue and for how long, with Run
// next, View queue and Cancel wait. The words are the Queue's own (queue/waits.ts).

import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import type { SlotWaitWords } from "./useSlotWait";
import { go } from "../route";
import { send } from "../sync";
import { Ic, now, ran, str } from "../ui";
import { plainWords } from "../shell/refusals";
import { droppedHere } from "./pending";
import { giveBack, takeBackOf } from "./takeBack";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";

export { useSlotWait } from "./useSlotWait";

/**
 * `queued`: the thread's queued messages; `composer`: the thread has one (a discussion), so the member's messages
 * the turn waited with go back to its draft when the wait is cancelled.
 */
export function SlotWait(props: { thread: string; project: string | null; queued: Row[]; composer: boolean; wait: SlotWaitWords }): JSX.Element {
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const who = () => ({ kind: "thread", thread: props.thread });
  const waited = () => {
    const at = Number(props.wait.entry?.entered_at ?? 0);
    return at > 0 ? ran(Math.max(0, now() - at)) : "";
  };
  const upNext = () => !!props.wait.entry?.run_next;
  const refused = (a: unknown, fallback: string) => setWhy(plainWords((a as { reason?: unknown } | null)?.reason ?? a, fallback));
  const runNext = () => {
    if (upNext()) return;
    setWhy("");
    void send("queue.run_next", { who: who() })
      .answer.then((a) => a.ok || refused(a, t("thread.wait.notNext")))
      .catch((e: unknown) => refused(e, t("thread.wait.notNext")));
  };
  // The wait is taken out of the queue (the thread rests), then the member's messages it waited with come back to the
  // composer as a draft: left queued, they would ask for a turn again. A member's message a draft cannot hold (a view's
  // choices, one that came through a channel, one with files) stays queued, in the composer's Queued strip. The hub's,
  // a routine's, a view's and another thread's never come back: they stay queued too, drawn inline in the thread
  // (`pending.ts::isInlineQueued`), not in the strip. Whatever stays goes with the thread's next turn: the hub's sweep,
  // its node coming back and a hub restart all leave the thread at rest, until something new is queued for it or it is
  // run. Focus goes to the composer, or to the thread's title, as the line leaves.
  const cancel = async () => {
    setWhy("");
    const fallback = t("thread.wait.notCancelled");
    const a = await send("queue.cancel", { who: who() }).answer.catch((e: unknown) => ({ ok: false, reason: e }));
    if (!a.ok) return refused(a, fallback);
    if (props.composer) {
      const { taken, back } = takeBackOf(props.thread, props.queued);
      const out = await Promise.all(
        taken.map((m) => {
          droppedHere(str(m.id));
          return send("thread.queued_cancel", { thread: props.thread, message: str(m.id) })
            .answer.then((x) => x.ok)
            .catch(() => false);
        }),
      );
      // Only what left the queue comes back: one still there goes to the turn it asks for.
      const left = taken.filter((_, i) => out[i]);
      if (left.length) giveBack(left.length === taken.length ? back : takeBackOf(props.thread, left).back);
    }
    queueMicrotask(() => {
      const to = document.querySelector<HTMLElement>(".th:not([data-parked]) #msg") ?? document.querySelector<HTMLElement>("#th-title");
      if (to && !to.hasAttribute("tabindex") && to.id === "th-title") to.setAttribute("tabindex", "-1");
      to?.focus();
    });
  };
  return (
    <section class="live in slw" aria-labelledby={`slw-${props.thread}`}>
      <span class="slw-i" aria-hidden="true">
        <Ic i="i-clock" class="ic s" />
      </span>
      <p class="slw-h">
        <span class="slw-r" id={`slw-${props.thread}`} role="status">
          {props.wait.reason}
        </span>
        <Show when={waited()}>
          <span class="slw-t num">
            <span class="sr">{t("thread.wait.for")}</span>
            {waited()}
          </span>
        </Show>
      </p>
      <Show when={props.wait.what || props.wait.place > 0}>
        <p class="slw-f">
          <Show when={props.wait.what}>
            <span class="one">{props.wait.what}</span>
          </Show>
          <Show when={props.wait.place > 0}>
            <span class="num">{t("thread.wait.place", { n: props.wait.place })}</span>
          </Show>
        </p>
      </Show>
      <p class="slw-a">
        {/* One button, so focus stays on it once it is said to run next. Offered only where the queue's order helps. */}
        <Show when={props.wait.runNext || upNext()}>
          <button type="button" class={upNext() ? "btn slw-nx" : "btn"} aria-disabled={upNext() ? "true" : undefined} onClick={runNext}>
            {t(upNext() ? "thread.wait.upNext" : "thread.wait.runNext")}
          </button>
        </Show>
        <button type="button" class="btn" onClick={() => go({ project: props.project, screen: { kind: "queue" } })}>
          {t("thread.wait.viewQueue")}
        </button>
        <button type="button" class="btn" onClick={() => void cancel()}>
          {t("thread.wait.cancel")}
        </button>
      </p>
      <Show when={why()}>
        <p class="why slw-w" role="alert">
          {why()}
        </p>
      </Show>
    </section>
  );
}
