// Someone a group's chat cannot name (Someone, or a bare handle), named from the header over their messages: the name is
// a button with a quiet pencil; pressed, a field in its place. One header is open at a time, held by the run it stands
// over (`at`, one of its messages' keys), never by who wrote it: two people both called Someone, or one person's many runs, open only the one
// pressed. What was typed is held here, not in the field, so a header drawn again keeps it. Used by the Assistant's chat
// (Approved.tsx) and the channel's (ChannelChat.tsx), which each save as their People do.
//
// Who is named goes only into what is saved (`SenderLabel.target`): a provider's own id is never drawn or said here.

import { Show, createSignal } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { ensureFieldVisible } from "../shell/scrollWithin";
import { GROUP_MEMBER_NAME_MOST } from "./group";
import type { SenderLabel } from "./group";

/** The header being named in one chat, if any: which, what is typed, why the hub refused it, and whether it is saving. */
export interface SenderNaming {
  at: Accessor<string | null>;
  text: Accessor<string>;
  why: Accessor<string>;
  busy: Accessor<boolean>;
  open(at: string): void;
  type(text: string): void;
  close(): void;
  /** Saves what is typed: the field closed for it (saved, or nothing typed), the hub refused it, or nothing came of it here
   * (a save under way, or the field gone meanwhile). */
  commit(who: SenderLabel): Promise<"closed" | "refused" | "none">;
  /** Whether the field was just opened, once: it takes the focus then, never as its header is drawn again. */
  opened(): boolean;
  /** Where the open field is drawn, or was last: another run's header once an older message joined its run. */
  seat: NameSeat;
}

/** The field as it is drawn now, all of it (`box`), and the run it stands over: kept, as each goes from the page before it is asked for. */
export interface NameSeat {
  field?: HTMLInputElement;
  box?: Element | null;
  run?: HTMLElement | null;
}

/** Whether the header of a run (`at`, the key of its first message; `keys`, of each) is the one being named. */
export const namedAt = (open: string | null, at: string, keys?: readonly string[]): boolean => open !== null && (open === at || !!keys?.includes(open));

const tidy = (text: string) => text.trim().replace(/\s+/g, " ");

/**
 * One chat's naming. `save` sends the name and answers why it was refused, or null; `refused` says a refusal that came
 * once its field was gone (closed, another opened, or the chat left: its host closes this as it goes). `moved` hears a
 * field open (`true`, before it is drawn) and the last one close, for a chat that keeps its own scroll.
 */
export function senderNaming(save: (who: SenderLabel, name: string) => Promise<string | null>, refused: (why: string) => void, moved?: (open: boolean) => void): SenderNaming {
  const [at, setAt] = createSignal<string | null>(null, { ownedWrite: true });
  const [text, setText] = createSignal("", { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  // Kept beside the signals, which are read back only once they settle: two presses in a beat send one name.
  let typed = "";
  let saving = false;
  let fresh = false;
  let shown = false;
  // Which opening this is: an answer to an earlier one touches nothing of the field open now.
  let turn = 0;
  const reset = (next: string | null) => {
    turn++;
    const was = shown;
    shown = next !== null;
    if (shown || was) moved?.(shown);
    typed = "";
    saving = false;
    fresh = next !== null;
    setText("");
    setWhy("");
    setBusy(false);
    setAt(next);
  };
  return {
    at,
    text,
    why,
    busy,
    open: (key) => reset(key),
    close: () => reset(null),
    type: (value) => {
      typed = value;
      setText(value);
      setWhy("");
    },
    commit: async (who) => {
      if (saving) return "none";
      const name = tidy(typed);
      if (!name) return (reset(null), "closed");
      const mine = turn;
      saving = true;
      setBusy(true);
      setWhy("");
      const no = await save(who, name);
      if (mine !== turn) {
        if (no) refused(no);
        return "none";
      }
      if (!no) return (reset(null), "closed");
      saving = false;
      setBusy(false);
      setWhy(no);
      return "refused";
    },
    opened: () => {
      const was = fresh;
      fresh = false;
      return was;
    },
    seat: {},
  };
}

let made = 0;

/** `at`: the run's key, its first message's; `keys`: every message's in it, so the field outlives an older one joining it. */
export function SenderName(props: { naming: SenderNaming; at: string; keys?: readonly string[]; who: SenderLabel }): JSX.Element {
  const id = `sn-${++made}`;
  const n = () => props.naming;
  let trigger: HTMLButtonElement | undefined;
  let field: HTMLInputElement | undefined;
  const cancel = () => {
    n().close();
    queueMicrotask(() => trigger?.focus({ preventScroll: true }));
  };
  // The field, drawn: focused as it opens; drawn again in another run's header while the keys were on it (an older
  // message joined its run), they go on in it, the caret where it was, unless they have moved on meanwhile.
  const drawn = (el: HTMLInputElement) => {
    field = el;
    const { seat } = n();
    const { field: old, box } = seat;
    const held = (on: Element | null) => !!on && (on === old || !!box?.contains(on));
    const opened = n().opened();
    const again = !opened && held(document.activeElement);
    const caret = again && old ? ([old.selectionStart, old.selectionEnd, old.selectionDirection ?? "none"] as const) : null;
    seat.field = el;
    queueMicrotask(() => {
      if (seat.field !== el) return;
      seat.box = el.closest(".sn-e");
      seat.run = el.closest<HTMLElement>("[data-key]");
      const on = document.activeElement;
      if (!opened && !(again && (!on || on === document.body || held(on)))) return;
      el.focus({ preventScroll: true });
      if (caret) el.setSelectionRange(...caret);
      // Taller than the name it takes the place of: one opened at the very top of what is on screen is brought whole into it.
      if (opened) ensureFieldVisible(el, { margin: 0 });
    });
  };
  const commit = async () => {
    const empty = !tidy(field?.value ?? "");
    // Held from before the answer: the new name can land first, and this header, its `naming` with it, is gone by then.
    const naming = n();
    const out = await naming.commit(props.who);
    if (out === "none") return;
    // Where the field is now, or was as it went: not always where it was pressed.
    const { field: now, box, run } = naming.seat;
    const on = document.activeElement;
    const lost = !on || on === document.body || !!box?.contains(on);
    // Refused: Save, off while it was sent, let go of the focus pressed on it. It goes to the field, to mend the name.
    if (out === "refused") return void (lost && now?.focus({ preventScroll: true }));
    if (empty) return void queueMicrotask(() => trigger?.focus({ preventScroll: true }));
    // Named, the button goes with its field: the keys stay on the run itself, unless they have moved on meanwhile.
    if (!run || !lost) return;
    run.tabIndex = -1;
    run.addEventListener("blur", () => run.removeAttribute("tabindex"), { once: true });
    run.focus({ preventScroll: true });
  };
  // A press on Save or Cancel leaves the focus in the field: a phone's keyboard stays up until it closes.
  const hold = (e: PointerEvent) => e.preventDefault();
  return (
    <Show
      when={namedAt(n().at(), props.at, props.keys)}
      fallback={
        <button type="button" class="sn-b" aria-label={`Name ${props.who.name}`} title="Name this person" ref={(el) => (trigger = el)} onClick={() => n().open(props.at)}>
          <b class="anon" dir="auto" aria-hidden="true">
            {props.who.name}
          </b>
          <Ic i="i-edit" class="ic" />
        </button>
      }
    >
      <span class="sn-e" aria-busy={n().busy() ? "true" : undefined}>
        <input
          ref={drawn}
          class="sn-in"
          type="text"
          dir="auto"
          aria-label={`Name for ${props.who.name}`}
          placeholder={props.who.nameless ? "Name" : props.who.name}
          maxlength={GROUP_MEMBER_NAME_MOST}
          enterkeyhint="done"
          autocomplete="off"
          autocorrect="off"
          spellcheck="false"
          value={n().text()}
          readonly={n().busy()}
          aria-invalid={n().why() ? "true" : undefined}
          aria-describedby={n().why() ? `${id}-why` : undefined}
          onInput={(e) => n().type(e.currentTarget.value)}
          onKeyDown={(e) => {
            // A key that ends a composition (an IME's Enter, its Escape) is the keyboard's own.
            if (e.isComposing) return;
            if (e.key === "Enter") (e.preventDefault(), void commit());
            else if (e.key === "Escape") (e.preventDefault(), e.stopPropagation(), cancel());
          }}
        />
        <button type="button" class="sn-s" disabled={n().busy() || !tidy(n().text())} onPointerDown={hold} onClick={() => void commit()}>
          Save
        </button>
        <button type="button" class="sn-x" aria-label="Cancel" title="Cancel" onPointerDown={hold} onClick={cancel}>
          <Ic i="i-x" class="ic" />
        </button>
        <Show when={n().why()}>
          <span class="sn-why" role="alert" id={`${id}-why`}>
            {n().why()}
          </span>
        </Show>
      </span>
    </Show>
  );
}
