// The Review queue's chrome (Wave N11, `reviewQueue.ts`): on the open ask, the bar in place of its trail and stepper
// (Close, Previous and Next, where the session stands, `2 / 7`, Snooze), and on a desktop's wide pane the keys it takes,
// at that row's end; in the Inbox, the calm panel the session leaves when the last ask has gone (Queue cleared).

import { For, Show, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Menu as UiMenu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/solid/menu";
import type { createMenuController } from "@ui-sdk/solid/menu";
import { Ic, now } from "../ui";
import { presets, snoozeSaid, wakeLabel } from "../shell/settle";
import "./review-queue.css";
import { rqEnterHint, rqMatters, rqOptionInputs } from "./reviewQueue";
import { AllClear } from "./AllClear";
import { plays } from "../kit/pieces";
import { useParked, whileShown } from "../thread/parked";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

// Kept beside the queue's other selectors (`reviewQueue.ts`, pure, so its tests need no page); said here too.
export { RQ_KEYS_IGNORED, rqMatters } from "./reviewQueue";

/** The Snooze menu's controller (`createMenuController`): the view opens it by S, with the focus on its first preset. */
export type SnoozeMenuController = ReturnType<typeof createMenuController<string>>;

/**
 * Snooze's presets, open by its button or by S (`menu`), as the thread header's Snooze says them: on the queue's bar, and
 * in the title's row of one ask expanded (`class`, that row's own).
 */
export function QueueSnooze(props: { thread: string; name: string; menu: SnoozeMenuController; onOpen: (open: boolean) => void; onSnoozed: () => void; phone: boolean; class?: string }): JSX.Element {
  const choices = createMemo(() => presets(now()));
  // Gone while open (its thread gone from the ask, the bar left): closed, and the view never kept thinking it open.
  onCleanup(() => {
    props.menu.close();
    props.onOpen(false);
  });
  return (
    <UiMenu
      controller={props.menu}
      onOpenChange={(o: boolean) => props.onOpen(o)}
      onAction={(v: string) => {
        const p = presets(Date.now()).find((c) => c.id === v);
        props.onOpen(false);
        if (!p) return;
        // Said as Snooze's menu says it: a toast with Undo.
        snoozeSaid([props.thread], p.until, props.name || undefined);
        props.onSnoozed();
      }}
      presentation={props.phone ? "sheet" : "popover"}
    >
      <MenuTrigger class={props.class ?? "ib rq-snz"} aria-label={t("asks.snooze")} title={t("asks.rq.snoozeKey")}>
        <Ic i="i-clock" class="ic s" />
      </MenuTrigger>
      <MenuContent class={props.phone ? "u-menu u-menu-sheet u-on-float rq-snz-m" : "pop upop snz rq-snz-m"} side="bottom" align="end" sideOffset={4} collisionPadding={8}>
        <For each={choices()} keyed={(c) => c.id}>
          {(c) => (
            <MenuItem class={props.phone ? "u-menu-i" : "mi"} value={c().id}>
              <span class={props.phone ? "u-menu-l" : undefined}>{c().label}</span>
              <span class={props.phone ? "u-menu-h num" : "mt num"}>{wakeLabel(c().until)}</span>
            </MenuItem>
          )}
        </For>
      </MenuContent>
    </UiMenu>
  );
}

/** Where an ask stands in the list's order, "3 of 10", and the way to the one before and after it. */
export function QueueSteps(props: { at: number; of: number; onStep: (by: 1 | -1) => void }): JSX.Element {
  return (
    <span class="akv-sp" role="group" aria-label={t("asks.view.asks")}>
      <button type="button" class="ib" aria-label={t("asks.view.previous")} title={t("asks.view.previousKey")} disabled={props.at <= 1} onClick={() => props.onStep(-1)}>
        <Ic i="i-upc" class="ic s" />
      </button>
      <span class="num akv-pos">
        <bdi>{t("asks.view.of", { i: props.at, n: props.of })}</bdi>
      </span>
      <button type="button" class="ib" aria-label={t("asks.view.next")} title={t("asks.view.nextKey")} disabled={props.at >= props.of} onClick={() => props.onStep(1)}>
        <Ic i="i-down" class="ic s" />
      </button>
    </span>
  );
}

export function ReviewQueueBar(props: {
  /** Where the session stands (`reviewQueuePosition`). */
  current: number;
  total: number;
  canPrev: boolean;
  canNext: boolean;
  onStep: (by: 1 | -1) => void;
  onExit: () => void;
  /** The ask's thread, to snooze; none (an ask a View raised): no Snooze. */
  thread: string | null;
  /** The thread's name, for Snooze's toast. */
  threadName: string;
  /** Snooze's menu, opened by its button or by S. */
  snoozeMenu: SnoozeMenuController;
  onSnoozeOpen: (open: boolean) => void;
  onSnoozed: () => void;
  phone: boolean;
}): JSX.Element {
  // Drawn in the order it is read and reached by Tab (never CSS `order`): the way out first, so no toast in the top
  // right corner covers it, then the steps, where the session stands, and Snooze.
  return (
    <span class="rq-bar" role="group" aria-label={t("asks.queue.quick")} data-phone={props.phone ? "" : undefined}>
      <button type="button" class="ib rq-exit" aria-label={t("asks.rq.exitName")} title={t("asks.rq.exitKey")} onClick={() => props.onExit()}>
        <Ic i="i-x" />
      </button>
      <span class="rq-step">
        <button type="button" class="ib rq-prev" aria-label={t("asks.view.previous")} title={t("asks.rq.previous")} disabled={!props.canPrev} onClick={() => props.onStep(-1)}>
          <Ic i="i-back" class="ic s" />
        </button>
        <button type="button" class="ib rq-next" aria-label={t("asks.view.next")} title={t("asks.rq.next")} disabled={!props.canNext} onClick={() => props.onStep(1)}>
          <Ic i="i-forward" class="ic s" />
        </button>
      </span>
      <Show when={!props.phone}>
        <span class="rq-name">{t("asks.queue.quick")}</span>
      </Show>
      {/* Left to right in every language: right to left it would read `36 / 12`. */}
      <span class="num rq-pos" dir="ltr">
        <span class="sr">{t("asks.ask")}{" "}</span>
        {props.current}
        <span aria-hidden="true"> / </span>
        <span class="sr">{" "}{t("asks.rq.of")}{" "}</span>
        {props.total}
      </span>
      <Show when={props.thread}>
        {(t) => <QueueSnooze thread={t()} name={props.threadName} menu={props.snoozeMenu} onOpen={props.onSnoozeOpen} onSnoozed={props.onSnoozed} phone={props.phone} />}
      </Show>
    </span>
  );
}

/**
 * One ask expanded (`askExpand.ts`) from beside the Inbox's list, with room for both: the way back beside it, after its
 * trail, which is the way out. What is done with the ask stays in its title's row. Nothing of a queue: no name, no
 * counter, no steps.
 */
export function SingleAskFocusBar(props: { onBeside: () => void }): JSX.Element {
  return (
    <span class="rq-bar akv-one">
      <button type="button" class="btn akv-col" aria-label={t("asks.rq.beside")} title={t("asks.rq.besideKey")} onClick={() => props.onBeside()}>
        <Ic i="i-beside" class="ic s" />
        <span class="akv-col-w">{t("asks.rq.beside")}</span>
      </button>
    </span>
  );
}

/** `options`: how many 1 to 9 pick from, 9 at most. */
type Seen = { options: number; enter: string | null; note: boolean };

/**
 * The keys the queue takes, on a desktop's wide pane only (`review-queue.css`): each said only where it does something
 * on this ask (1 to 9 with options to pick, Enter with a filled button and What changes? closed (`rqEnterHint`), reading
 * Compare while a pinned file has changed, S with a thread, N with a comment field), read from the ask as drawn.
 * `single`: one ask on its own, with nothing to move to; `beside`: Escape puts it back beside the Inbox's list; `closes`:
 * there is no session to exit, Escape closes the ask.
 */
export function ReviewQueueKeys(props: { root: () => HTMLElement | undefined; answerable: boolean; snoozable: boolean; single?: boolean; beside?: boolean; closes?: boolean }): JSX.Element {
  const [seen, setSeen] = createSignal<Seen>({ options: 0, enter: null, note: false }, { ownedWrite: true, equals: (a, b) => a.options === b.options && a.enter === b.enter && a.note === b.note });
  const parked = useParked();
  const read = () => {
    const root = props.root();
    if (!root) return;
    setSeen({
      options: Math.min(9, rqOptionInputs(root.querySelector("[data-rq-opt-target] fieldset.aop")).length),
      // The filled button Enter would press: nothing with What changes? open (the caret goes there) or a held button (a
      // file still going up). An asker's update not looked at yet is not said here (`rqEnterHint`).
      enter: rqEnterHint(root),
      // A comment's field, never a secret's own (the value pasted, or said in words).
      note: [...root.querySelectorAll(".akb textarea, .akq textarea")].some((f) => !f.closest(".um-secret-wrap, .um-secret-wf")),
    });
  };
  // Read once as it is drawn, ahead of its turn too: it stands laid out there, so its keys are said from its first frame.
  onSettled(read);
  // Followed while it is on screen alone. What changed while it was not is read once it has been painted, never in the
  // frame that shows it.
  // One opened with nothing drawn ahead is followed from the start: its bar comes a moment after it, and Enter is said with it.
  let fresh = !untrack(parked);
  whileShown(parked, () => {
    const root = props.root();
    if (!root) return;
    let frame = fresh ? 0 : requestAnimationFrame(() => (frame = requestAnimationFrame(look)));
    const look = () => {
      frame = 0;
      read();
    };
    // Only the ask's own changes: never a pal drawing itself, the hints themselves, or a menu, a dialog or a modal in or
    // over the ask (as the Inbox's list reads its own, `NeedsYou.tsx`).
    const seenChanges = new MutationObserver((records) => {
      if (!records.some((m) => rqMatters(m, root))) return;
      if (!frame) frame = requestAnimationFrame(look);
    });
    seenChanges.observe(root, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ["data-rq-opt-target", "disabled"] });
    if (fresh) read();
    fresh = false;
    return () => {
      seenChanges.disconnect();
      cancelAnimationFrame(frame);
    };
  });
  return (
    <p class="kh q rq-kh">
      <Show when={props.answerable && seen().options > 0}>
        <span>
          <kbd>1</kbd>
          <Show when={seen().options > 1}>
            –<kbd>{seen().options}</kbd>
          </Show>{" "}
          {t("asks.rq.pick")}
        </span>
      </Show>
      <Show when={props.answerable ? seen().enter : null}>
        {(w) => (
          <span>
            <kbd>Enter</kbd> {w()}
          </span>
        )}
      </Show>
      <Show when={props.snoozable}>
        <span>
          <kbd>S</kbd>{" "}{t("asks.snooze")}
        </span>
      </Show>
      <Show when={props.answerable && seen().note}>
        <span>
          <kbd>N</kbd>{" "}{t("asks.comment")}
        </span>
      </Show>
      <Show when={!props.single}>
        <span>
          <kbd>←</kbd> <kbd>→</kbd>{" "}{t("asks.view.move")}
        </span>
      </Show>
      <span>
        <kbd>Esc</kbd> {props.beside ? t("asks.rq.besideShort") : props.closes ? t("asks.w.close") : t("asks.rq.exit")}
      </span>
    </p>
  );
}

/**
 * The session's end, in the Inbox: All clear (`AllClear.tsx`), what was done as counts (only those that happened), and
 * what is next: View the notices that wait, or Done. Where asks arrived since, or the last one was taken back by its
 * asker, it is not clear: a check, Quick review complete, and Review what waits.
 */
export function ReviewQueueComplete(props: {
  answered: number;
  snoozed: number;
  dismissed: number;
  /** Asks that wait now: arrived since the queue was cleared. */
  waiting: number;
  notices: number;
  /** The last ask left with no move of the member's (its asker took it back): the review is complete, nothing was cleared. */
  remote?: boolean;
  /** Nothing else is in the Inbox: All clear stands alone in it. */
  alone?: boolean;
  onReview: () => void;
  onNotices: () => void;
  onDone: () => void;
}): JSX.Element {
  const tokens = createMemo(() => [
    ...(props.answered > 0 ? [t("asks.rq.answered", { n: props.answered })] : []),
    ...(props.snoozed > 0 ? [t("asks.rq.snoozed", { n: props.snoozed })] : []),
    ...(props.dismissed > 0 ? [t("asks.rq.dismissed", { n: props.dismissed })] : []),
  ]);
  // The heading takes the focus once the Inbox has placed its own (two frames on), so the end is read out: whichever one
  // is drawn (an ask that comes meanwhile turns All clear into what is left to review).
  let frame = 0;
  const said = (el: HTMLHeadingElement) => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => (frame = requestAnimationFrame(() => el.isConnected && el.focus({ preventScroll: true }))));
  };
  onCleanup(() => cancelAnimationFrame(frame));
  const acts = () => (
    <>
      <Show when={props.waiting > 0}>
        <button type="button" class="btn pri" onClick={() => props.onReview()}>
          {t("asks.rq.reviewNew", { n: props.waiting })}
        </button>
      </Show>
      <Show when={props.notices > 0}>
        <button type="button" class="btn" onClick={() => props.onNotices()}>
          {props.notices === 1 ? t("asks.rq.notice1") : t("asks.rq.notices", { n: props.notices })}
        </button>
      </Show>
      <button type="button" class="btn" onClick={() => props.onDone()}>
        {t("asks.finish")}
      </button>
    </>
  );
  return (
    <Show
      when={props.waiting > 0 || props.remote || !plays("handoff")}
      fallback={
        <AllClear tokens={tokens()} alone={props.alone ?? false} heading={said}>
          {/* Nothing under it to go back to: nothing to press, either. */}
          {props.alone ? undefined : acts()}
        </AllClear>
      }
    >
    <section class="rq-done" aria-labelledby="rq-done-h">
      <span class="rq-done-mk" aria-hidden="true">
        <Ic i="i-check" class="ic" />
      </span>
      <div class="rq-done-b">
        <h2 class="rq-done-h" id="rq-done-h" tabindex="-1" ref={said}>
          {t("asks.rq.complete")}
        </h2>
        <Show when={tokens().length > 0}>
          <ul class="rq-done-t" aria-label={t("asks.summary")}>
            <For each={tokens()}>{(t) => <li class="num">{t}</li>}</For>
          </ul>
        </Show>
      </div>
      <div class="rq-done-acts">{acts()}</div>
    </section>
    </Show>
  );
}
