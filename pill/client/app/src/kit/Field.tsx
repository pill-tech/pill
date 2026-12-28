// Fields and choices (spec 5.1; ruling 34): a text field with its label and a line of help, a segmented control (the
// library's SegmentedControl: a choice a whole --u-tap high under a finger and on the phone's frame, 4 under its track to
// a mouse on the desktop's, pressed over the track's whole height), and a switch (the library's Switch, its row the target). One value from a longer list is the native
// select (`Select.tsx`, ruling 41); a model is the model picker (`ModelPicker.tsx`).

import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { Switch } from "@ui-sdk/solid/switch";
import { Ic } from "../ui";
import "./frame";

let fields = 0;
/** An id unique in the page. */
export const fieldId = (base = "u-f") => `${base}${(++fields).toString(36)}`;

export interface FieldProps {
  label: string;
  /** The label is a screen reader's alone: what stands round the field names it to the eye. */
  labelHidden?: boolean;
  value: string;
  onInput: (v: string) => void;
  /** A line under the field: help, or what is wrong with it (`error`). */
  hint?: string;
  error?: string;
  type?: "text" | "url" | "email" | "tel" | "password" | "number";
  /** A password's Show and Hide, at the field's end: whether it shows now is its owner's, who covers it again. */
  reveal?: { on: boolean; set: (on: boolean) => void };
  placeholder?: string;
  /** Code, a path, a key (ruling 49). */
  mono?: boolean;
  multiline?: boolean;
  required?: boolean;
  disabled?: boolean;
  id?: string;
  ref?: (el: HTMLInputElement | HTMLTextAreaElement) => void;
}

export function Field(props: FieldProps): JSX.Element {
  const id = props.id ?? fieldId();
  const said = () => props.error || props.hint || "";
  const common = () => ({
    id,
    class: props.mono ? "u-input mono" : "u-input",
    value: props.value,
    placeholder: props.placeholder,
    required: props.required,
    disabled: props.disabled,
    "aria-describedby": said() ? `${id}-h` : undefined,
    "aria-invalid": props.error ? ("true" as const) : undefined,
    autocomplete: props.type === "password" ? "new-password" : "off",
    autocapitalize: "off" as const,
    // A multi-line field that is not mono is prose (a description, what an agent is told): the keyboard's autocorrect helps.
    autocorrect: props.multiline && !props.mono ? undefined : ("off" as const),
    spellcheck: "false" as const,
  });
  return (
    <div class="u-field" data-state={props.error ? "error" : undefined}>
      <label for={id} class={props.labelHidden ? "u-sr" : undefined}>
        {props.label}
      </label>
      <Show
        when={props.multiline}
        fallback={
          <Show when={props.reveal} fallback={<input {...common()} type={props.type ?? "text"} ref={(el) => props.ref?.(el)} onInput={(e) => props.onInput(e.currentTarget.value)} />}>
            {(r) => (
              <div class="u-reveal">
                <input {...common()} type={r().on ? "text" : "password"} ref={(el) => props.ref?.(el)} onInput={(e) => props.onInput(e.currentTarget.value)} />
                {/* The press leaves the caret, and a phone's keyboard, where they are. Its name says what a press does
                    now, so it has no `aria-pressed` too: "Hide password, pressed" would say it is hidden. */}
                <button type="button" class="u-reveal-b" aria-label={r().on ? "Hide password" : "Show password"} data-on={r().on ? "" : undefined} aria-controls={id} disabled={props.disabled} onMouseDown={(e) => e.preventDefault()} onClick={() => r().set(!r().on)}>
                  <Ic i={r().on ? "i-eye-off" : "i-eye"} class="u-ic" />
                </button>
              </div>
            )}
          </Show>
        }
      >
        <textarea {...common()} ref={(el) => props.ref?.(el)} onInput={(e) => props.onInput(e.currentTarget.value)} />
      </Show>
      <p class="u-field-h" id={`${id}-h`} role={props.error ? "alert" : undefined}>
        <Show when={props.error}>
          <Ic i="i-fault" class="u-ic" />
        </Show>
        {/* Its own way to read, so its full stop stays at its own end; nothing at all with nothing to say (`:empty`). */}
        <Show when={said()}>
          <bdi>{said()}</bdi>
        </Show>
      </p>
    </div>
  );
}

/** One choice of a `Seg`. `icon`: a mark before its words, for a state it is in (a grant that waits). */
export interface SegOption<T extends string> {
  value: T;
  name: string;
  icon?: string;
}
/** One choice of two to four that fit on one line, one always chosen. */
export function Seg<T extends string>(props: { label: string; value: T; options: ReadonlyArray<SegOption<T>>; onChange: (v: T) => void; disabled?: boolean; class?: string }): JSX.Element {
  return (
    <SegmentedControl
      class={props.class ? `u-seg ${props.class}` : "u-seg"}
      aria-label={props.label}
      value={props.value}
      disabled={props.disabled}
      onValueChange={(v: string | null) => v !== null && v !== props.value && props.onChange(v as T)}
    >
      {/* By its value: one whose words or mark change keeps its button, and the focus on it. */}
      <For each={props.options} keyed={(o) => o.value}>
        {(o) => (
          <SegmentedControlItem value={o().value}>
            <Show when={o().icon}>{(i) => <Ic i={i()} class="u-ic" />}</Show>
            {o().name}
          </SegmentedControlItem>
        )}
      </For>
    </SegmentedControl>
  );
}

/**
 * On or off, at once: the row (its name and a line of help) is the target; the switch is its sign. The row is a
 * `<label>` round the switch, as the lab's `U.toggle` is, so a press anywhere on it presses the switch (Review 1, P2-2).
 * Its words are each a `<bdi>`: an English line keeps its full stop at its own end on a right-to-left page.
 */
export function Toggle(props: { label: string; hint?: string; /** Said under it of its last press, and the id of what of that describes the switch. */ note?: JSX.Element; describedBy?: string; checked: boolean; onChange: (on: boolean) => void; disabled?: boolean; busy?: boolean; class?: string }): JSX.Element {
  const id = fieldId("u-t");
  return (
    <label class={props.class ? `u-toggle ${props.class}` : "u-toggle"} data-disabled={props.disabled ? "" : undefined}>
      <span class="u-toggle-t">
        <span class="u-toggle-n" id={id}>
          <bdi>{props.label}</bdi>
        </span>
        <Show when={props.hint}>
          <span class="u-toggle-s" id={`${id}-h`}>
            <bdi>{props.hint}</bdi>
          </span>
        </Show>
        {props.note}
      </span>
      <Switch
        class="u-switch"
        checked={props.checked}
        disabled={props.disabled}
        aria-labelledby={id}
        aria-describedby={[props.hint ? `${id}-h` : "", props.describedBy ?? ""].filter(Boolean).join(" ") || undefined}
        aria-busy={props.busy ? "true" : undefined}
        onCheckedChange={(v: boolean) => props.onChange(v)}
      >
        <i />
      </Switch>
    </label>
  );
}
