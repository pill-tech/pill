// Copy a thread's, task's, outcome's, ask's or notice's ID to reference it elsewhere (a thread, a message): one button wherever the
// thing is shown, and one quiet toast for the whole app that says it was copied. The ID itself is never on screen.

import { Show, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { t } from "./i18n/t";
import { Ic } from "./ui";
import { toast } from "./kit/Toast";
import { wordsBy } from "./kit/wordsBy";
import { copyEntityId, onCopied } from "./clipboard";
import type { EntityKind } from "./clipboard";

const LABEL: Record<EntityKind, string> = wordsBy({ thread: "common.app.copyId.thread", task: "common.app.copyId.task", outcome: "common.app.copyId.outcome", ask: "common.app.copyId.ask", notice: "common.app.copyId.notice" });

/** How long the button shows its tick after a copy, and the toast stays. */
const TICK_MS = 1600;
const TOAST_MS = 2000;

/**
 * A press on the button is never the start of its row's drag: the nearest draggable row stops being one until that
 * press (that pointer, its main button) ends or is cancelled.
 */
export function holdDrag(e: PointerEvent): void {
  if (e.button !== 0) return;
  const row = (e.currentTarget as HTMLElement).parentElement?.closest<HTMLElement>("[draggable='true']");
  if (!row) return;
  const press = e.pointerId;
  row.draggable = false;
  const back = (up: PointerEvent) => {
    if (up.pointerId !== press) return;
    row.draggable = true;
    window.removeEventListener("pointerup", back, true);
    window.removeEventListener("pointercancel", back, true);
  };
  window.addEventListener("pointerup", back, true);
  window.addEventListener("pointercancel", back, true);
}

/**
 * Copies an ID. `small`: the row's size of icon, where it sits on a list row; a header's is the full size its
 * neighbours have. `tile`: a swiped row's action, named under its icon (small too). `onDone`: after a copy, as a
 * swiped row's actions close. A press on it never opens or drags the row it sits on.
 */
export function CopyIdButton(props: {
  id: string;
  kind: EntityKind;
  label?: string;
  class?: string;
  small?: boolean;
  tile?: boolean;
  /** -1 in a list the keyboard moves through by its rows, for all but the row it is on. */
  tabindex?: number;
  onDone?: () => void;
}): JSX.Element {
  const [copied, setCopied] = createSignal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(timer));
  const name = () => LABEL[props.kind];
  const copy = async () => {
    const ok = await copyEntityId(props.kind, props.id);
    clearTimeout(timer);
    setCopied(ok);
    if (ok) timer = setTimeout(() => setCopied(false), TICK_MS);
    props.onDone?.();
  };
  return (
    <button
      type="button"
      class={`${props.class ?? "ib"} cpi`}
      tabindex={props.tabindex}
      aria-label={props.label ?? name()}
      title={copied() ? t("common.copied") : name()}
      data-copied={copied() ? "true" : undefined}
      onPointerDown={(e: PointerEvent) => {
        holdDrag(e);
        e.stopPropagation();
      }}
      onClick={(e: MouseEvent) => {
        e.stopPropagation();
        void copy();
      }}
    >
      <Ic i={copied() ? "i-check" : "i-copy"} class={props.small || props.tile ? "ic s" : "ic"} />
      <Show when={props.tile}>
        <span class="ral" aria-hidden="true">
          {copied() ? t("common.copied") : t("common.copyId")}
        </span>
      </Show>
    </button>
  );
}

/**
 * The one toast copies speak through: what was copied, in words, for a moment, in the kit's stack (`kit/Toast.tsx`).
 * Copies in a row change the one card in place. Mounted once, in `App`; it draws nothing of its own.
 */
export function CopyToast(): JSX.Element {
  const stop = onCopied((text, ok) => {
    toast({ id: "copy-id", text, icon: ok ? "i-copy" : "i-fault", tone: ok ? "neutral" : "fault", duration: TOAST_MS });
  });
  onCleanup(stop);
  return null;
}
