// "Advanced": what a section of Settings or a sheet rarely needs, shut until asked for (dec_01MAF7DBMNG9TETBV58MMXEAJN).
// One quiet pill that opens its rows in place, flat on the ground it stands on. The search of Settings opens the one a
// row it found is in (`openAdvanced`) before it brings the row into view.

import { Show, createEffect, createSignal, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { lessMotion } from "../appearance/motion";
import { Ic } from "../ui";
import "../design/advanced.css";

/** The part a find asked for, by its button's id, until that part is drawn and opens. */
const [asked, setAsked] = createSignal<string | null>(null, { ownedWrite: true });

/** Opens the Advanced part `id`, now or as its page is drawn; null lets go of one asked for and never drawn. */
export const openAdvanced = (id: string | null): void => void setAsked(id);

export function Advanced(props: { id: string; /** The section it is of, for a screen reader where a page has several. */ of?: string; /** What stands in it, said while it is shut. */ says?: string; children: JSX.Element }): JSX.Element {
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  createEffect(
    () => asked() === props.id,
    (wanted) => {
      if (!wanted) return;
      setOpen(true);
      setAsked(null);
    },
  );
  // The last thing in a sheet opens under its foot: brought up once its rows are drawn. A page's open in view already.
  const press = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    const pane = open() ? null : e.currentTarget.closest<HTMLElement>(".u-sheet-b");
    setOpen(!open());
    if (pane) requestAnimationFrame(() => pane.scrollTo({ top: pane.scrollHeight, behavior: lessMotion() ? "auto" : "smooth" }));
  };
  const says = () => (open() ? "" : (props.says ?? ""));
  return (
    <div class="adv" data-open={open() ? "" : undefined}>
      <button
        type="button"
        class="adv-t"
        id={props.id}
        aria-expanded={open() ? "true" : "false"}
        aria-controls={open() ? `${props.id}-b` : undefined}
        aria-label={["Advanced", props.of, says()].filter(Boolean).join(", ")}
        onClick={press}
      >
        <span>Advanced</span>
        <Show when={says()}>
          <span class="adv-s">{says()}</span>
        </Show>
        <Ic i="i-chev" class="u-ic" />
      </button>
      <Show when={open()}>
        <div class="adv-b" id={`${props.id}-b`}>
          {props.children}
        </div>
      </Show>
    </div>
  );
}

/**
 * A value drawn as it was last sent until the device's copy of its row reaches the revision the hub took it at
 * (`Done.rev`), else the row's own: a switch turns at once, and a command that replaces several fields is built on the
 * last one sent (`latest`), so two changes in a row never undo each other. `put` draws a value and gives back what to
 * call with its answer: the revision it was applied at, or null when it was refused.
 */
export function useSent<V extends string | number | boolean | object>(kept: Accessor<V>, rev: Accessor<number>) {
  type Sent = { value: V; applied: number } | null;
  const [sent, setSent] = createSignal<Sent>(null, { ownedWrite: true });
  // The same, read at once: a signal written is read back only once the page has caught up with it.
  let held: Sent = null;
  let last = 0;
  const hold = (s: Sent) => {
    held = s;
    setSent(() => s);
  };
  const standing = (s: Sent): V => (s && rev() < s.applied ? s.value : kept());
  return {
    /** What to draw. */
    value: (): V => standing(sent()),
    /** What the next change is built on: the last value sent, though it was sent in this very moment. */
    latest: (): V => untrack(() => standing(held)),
    put(value: V): (applied: number | null) => void {
      const mine = ++last;
      hold({ value, applied: Infinity });
      return (applied) => {
        if (mine === last) hold(applied === null ? null : { value, applied });
      };
    },
  };
}
