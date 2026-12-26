// The Vault password's fields (VP-2), one set for every place it is typed: Settings' gate and sheets, an ask's part, and
// the `secrets.pill.link` form.
//
// - `ProofField`: the password, or the recovery key in its place, in one borderless box with its Show (and, where given,
//   its one action) inside it.
// - `NewPasswordFields`: a new password, typed twice.
// - `RecoveryKey`: the recovery key, told once: shown, copied, and said to be saved before it goes.
//
// What is typed lives in its field alone: never in a signal, a store, a draft, the outbox or a log. The caller takes it
// once with `read()` and empties the field with `wipe()` as it sends; a field gone from the page is emptied, and one
// left while shown is covered again. Never a password field: no browser offers to keep what opens the vault.

import { For, Show, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "./bits";
import { confirmProblem, keyGroups, newPasswordProblem } from "./vaultWords";

export type Proof = { password: string } | { recovery_key: string };

export interface ProofHandle {
  /** What was typed, now, once; null while nothing is. */
  read(): Proof | null;
  wipe(): void;
  focus(): void;
}

/** One covered line of text, in its box: how it is typed, shown and emptied. */
export function CoveredLine(props: {
  id: string;
  name: string;
  mono?: boolean;
  busy?: boolean;
  fault?: boolean;
  describedBy?: string;
  /** Whether it holds something, each time that changes. */
  onFilled: (filled: boolean) => void;
  onEnter?: () => void;
  onLeave?: () => void;
  ref: (el: HTMLInputElement) => void;
  children?: JSX.Element;
}): JSX.Element {
  let el: HTMLInputElement | undefined;
  const [shown, setShown] = createSignal(false);
  const [holds, setHolds] = createSignal(false);
  const cover = () => document.hidden && setShown(false);
  document.addEventListener("visibilitychange", cover);
  onCleanup(() => {
    document.removeEventListener("visibilitychange", cover);
    if (el) el.value = "";
  });
  const read = () => {
    const on = !!el?.value;
    setHolds(on);
    if (!on) setShown(false);
    props.onFilled(on);
  };
  return (
    <div class="vpf-box" data-state={props.fault ? "error" : undefined} data-busy={props.busy ? "" : undefined}>
      <input
        id={props.id}
        ref={(x) => {
          el = x;
          x.setAttribute("spellcheck", "false");
          // Emptied by its owner (`wipe`), it says so as if it had been typed.
          x.addEventListener("vpf-wiped", read);
          props.ref(x);
        }}
        class={props.mono ? "vpf-in vpf-mono" : "vpf-in"}
        type="text"
        data-covered={shown() ? undefined : ""}
        autocomplete="off"
        autocapitalize="off"
        autocorrect="off"
        enterkeyhint="go"
        data-1p-ignore=""
        data-lpignore="true"
        data-bwignore=""
        data-form-type="other"
        readonly={props.busy}
        aria-invalid={props.fault ? "true" : undefined}
        aria-describedby={props.describedBy}
        onInput={read}
        onBlur={() => props.onLeave?.()}
        onKeyDown={(e) => {
          if (e.key !== "Enter" || e.isComposing) return;
          e.preventDefault();
          props.onEnter?.();
        }}
      />
      <Show when={holds()}>
        <button type="button" class="vpf-eye" aria-label={shown() ? `Hide ${props.name}` : `Show ${props.name}`} aria-pressed={shown() ? "true" : "false"} aria-controls={props.id} onClick={() => setShown((on) => !on)}>
          <Ic i={shown() ? "i-eye-off" : "i-eye"} class="u-ic" />
        </button>
      </Show>
      {props.children}
    </div>
  );
}

export const wipeOf = (el: HTMLInputElement | undefined) => {
  if (!el) return;
  el.value = "";
  el.dispatchEvent(new Event("vpf-wiped"));
};

/** What is wrong, under its field; nothing drawn while nothing is. `end`: what stands at its end (the tries left). */
export function Why(props: { id: string; why: string | undefined; end?: string }): JSX.Element {
  return (
    <p class="vpf-why" id={props.id} role={props.why ? "alert" : undefined} hidden={!props.why}>
      <Ic i="i-fault" class="u-ic" />
      <span>{props.why}</span>
      <Show when={props.end}>
        <span class="vpf-why-e">{props.end}</span>
      </Show>
    </p>
  );
}

export interface ProofFieldProps {
  id: string;
  /** The password's own name here: `Vault password` left out. */
  label?: string;
  busy?: boolean;
  why?: string;
  /** Beside what was wrong: the tries left. */
  whyEnd?: string;
  onFilled?: (filled: boolean) => void;
  /** Typed in again: what was wrong with the last one is over. */
  onEdit?: () => void;
  onEnter?: () => void;
  handleRef?: (h: ProofHandle) => void;
  /** Its one action, inside its box. */
  children?: JSX.Element;
}

export function ProofField(props: ProofFieldProps): JSX.Element {
  let el: HTMLInputElement | undefined;
  const [recovery, setRecovery] = createSignal(false);
  // Beside the signal, whose new value is read only once its update has run.
  let byKey = false;
  const name = () => (recovery() ? "Recovery key" : (props.label ?? "Vault password"));
  const handle: ProofHandle = {
    read: () => (el?.value ? (byKey ? { recovery_key: el.value } : { password: el.value }) : null),
    wipe: () => wipeOf(el),
    focus: () => el?.focus(),
  };
  props.handleRef?.(handle);
  const swap = () => {
    // One is never sent as the other: what was typed goes.
    wipeOf(el);
    byKey = !byKey;
    setRecovery(byKey);
    props.onEdit?.();
    el?.focus();
  };
  return (
    <div class="vpf" data-proof={recovery() ? "recovery" : "password"}>
      <label class="vpf-l" for={props.id}>
        {name()}
      </label>
      <CoveredLine
        id={props.id}
        name={name().toLowerCase()}
        mono={recovery()}
        busy={props.busy}
        fault={!!props.why}
        describedBy={`${props.id}-h`}
        ref={(x) => (el = x)}
        onFilled={(on) => {
          props.onFilled?.(on);
          if (on) props.onEdit?.();
        }}
        onEnter={props.onEnter}
      >
        {props.children}
      </CoveredLine>
      <Why id={`${props.id}-h`} why={props.why} end={props.whyEnd} />
      <button type="button" class="vpf-alt" disabled={props.busy} onClick={swap}>
        {recovery() ? "Use password" : "Use recovery key"}
      </button>
    </div>
  );
}

export interface NewPasswordHandle {
  /** The new password, when both are right; else null, and what is wrong is said under its field. */
  read(): string | null;
  wipe(): void;
  focus(): void;
}

export function NewPasswordFields(props: { id: string; busy?: boolean; /** Both hold something. */ onFilled?: (filled: boolean) => void; onEnter?: () => void; handleRef?: (h: NewPasswordHandle) => void }): JSX.Element {
  let first: HTMLInputElement | undefined;
  let again: HTMLInputElement | undefined;
  const [firstWhy, setFirstWhy] = createSignal("");
  const [againWhy, setAgainWhy] = createSignal("");
  const filled = () => props.onFilled?.(!!first?.value && !!again?.value);
  props.handleRef?.({
    read: () => {
      const a = first?.value ?? "";
      const one = newPasswordProblem(a);
      const two = one ? "" : confirmProblem(a, again?.value ?? "");
      setFirstWhy(one);
      setAgainWhy(two);
      if (one) first?.focus();
      else if (two) again?.focus();
      return one || two ? null : a;
    },
    wipe: () => {
      wipeOf(first);
      wipeOf(again);
      setFirstWhy("");
      setAgainWhy("");
    },
    focus: () => first?.focus(),
  });
  return (
    <>
      <div class="vpf" data-key="new">
        <label class="vpf-l" for={`${props.id}-new`}>
          New password
        </label>
        <CoveredLine
          id={`${props.id}-new`}
          name="new password"
          busy={props.busy}
          fault={!!firstWhy()}
          describedBy={`${props.id}-new-h`}
          ref={(x) => (first = x)}
          onFilled={() => (filled(), setFirstWhy(""))}
          onLeave={() => first?.value && setFirstWhy(newPasswordProblem(first.value))}
          onEnter={() => again?.focus()}
        />
        <Why id={`${props.id}-new-h`} why={firstWhy()} />
      </div>
      <div class="vpf" data-key="confirm">
        <label class="vpf-l" for={`${props.id}-again`}>
          Confirm password
        </label>
        <CoveredLine
          id={`${props.id}-again`}
          name="password again"
          busy={props.busy}
          fault={!!againWhy()}
          describedBy={`${props.id}-again-h`}
          ref={(x) => (again = x)}
          onFilled={() => (filled(), setAgainWhy(""))}
          onLeave={() => again?.value && first?.value && setAgainWhy(confirmProblem(first.value, again.value))}
          onEnter={props.onEnter}
        />
        <Why id={`${props.id}-again-h`} why={againWhy()} />
      </div>
    </>
  );
}

/**
 * The recovery key, told once: whole and in order, its groups in even columns, with its Copy; then the word that it was
 * saved, which its owner's way on waits for (`onSaved`). The hyphens are in the text, for a selection to copy, and not
 * drawn: the columns part the groups, and the hub reads a key typed with none (`vault_lock.rs`, `recovery_read`).
 */
export function RecoveryKey(props: { id: string; value: string; saved: boolean; onSaved: (on: boolean) => void }): JSX.Element {
  const [copied, setCopied] = createSignal<"" | "done" | "no">("");
  let code: HTMLElement | undefined;
  let back: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(back));
  const copy = async () => {
    clearTimeout(back);
    try {
      await navigator.clipboard.writeText(props.value);
      setCopied("done");
      back = setTimeout(() => setCopied(""), 2000);
    } catch {
      // No clipboard here: selected instead, for the keys to copy.
      setCopied("no");
      if (code) getSelection()?.selectAllChildren(code);
    }
  };
  return (
    <div class="vpf-key" data-vault="recovery-key">
      <div class="vpf-key-b">
        <code class="vpf-key-c" ref={(x) => (code = x)}>
          <For each={keyGroups(props.value)}>
            {(g, i) => (
              <span class="vpf-key-g">
                <Show when={i()}>
                  <span class="vpf-key-d">-</span>
                </Show>
                {g}
              </span>
            )}
          </For>
        </code>
        <button type="button" class="u-btn vpf-copy" data-copied={copied() === "done" ? "" : undefined} onClick={() => void copy()}>
          <Ic i={copied() === "done" ? "i-check" : "i-copy"} class="u-ic" />
          <span aria-live="polite">{copied() === "done" ? "Copied" : "Copy"}</span>
        </button>
      </div>
      <p class="vpf-key-l">Opens your vault if you forget the password. It won't be shown again.</p>
      <p class="vpf-why" role="alert" hidden={copied() !== "no"}>
        <Ic i="i-fault" class="u-ic" />
        <span>Not copied. The key is selected</span>
      </p>
      <label class="vpf-ck" for={`${props.id}-saved`}>
        <input id={`${props.id}-saved`} type="checkbox" checked={props.saved} onChange={(e) => props.onSaved(e.currentTarget.checked)} />
        <span class="vpf-ck-b" aria-hidden="true">
          <Ic i="i-check" class="u-ic" />
        </span>
        <span>I saved this recovery key</span>
      </label>
    </div>
  );
}
