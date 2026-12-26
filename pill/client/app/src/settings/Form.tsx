// The settings' own small form parts: the info tip, a sheet that adds or
// changes a thing (its rows, the hub's refusal in its words, its buttons),
// and the fields a sheet is made of. Every part of Settings draws its add
// and edit forms from these, so they read and behave as one.

import { For, Show, createEffect, createSignal, onCleanup, onSettled } from "solid-js";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/solid/popover";
import { Switch } from "@ui-sdk/solid/switch";
import {
  Combobox,
  ComboboxChip,
  ComboboxChipRemove,
  ComboboxChips,
  ComboboxContent,
  ComboboxEmpty,
  ComboboxInput,
  ComboboxItem,
  ComboboxItemIndicator,
  ComboboxList,
  ComboboxTrigger,
  ComboboxValue,
} from "@ui-sdk/solid/combobox";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { send } from "../sync";
import type { PageHandle } from "../sync";
import { Select } from "../Select";
import { Ic, iso, str } from "../ui";
import { plainWords } from "../shell/refusals";
import { createPressModel } from "../kit/pressModel";
import type { PressState } from "../kit/pressModel";
import { optionsFound, wordsFound } from "./find";
// The kit's frame on the root (html[data-u-at]): the phone's measures of the switch and the rows hang on it.
import "../kit/frame";
import { Sheet as KitSheet } from "../kit/Sheet";
import { Search as KitSearch } from "../kit/Search";
import { CopyButton } from "../kit/Code";
import { toast } from "../kit/Toast";
import { Seg } from "../kit/Field";
import { heldSteps } from "./writeLane";

let tips = 0;
/** An id for a tip or a label, unique in the page. */
export const uid = (base: string) => `${base}-${(++tips).toString(36)}`;

/**
 * The one info icon of the app: a toggletip (ui-sdk's popover) that says what a setting does, out of the form's way.
 * A tap or click opens it until Escape or a tap elsewhere; a mouse hovering the mark opens it too, and it stays while
 * the pointer crosses onto it (WCAG 1.4.13).
 */
export function Help(props: { id: string; label: string; children: JSX.Element; /** Extra classes: the button's, then the tip's. */ class?: [string, string] }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  // Opened by a mouse resting on the mark: the tip shows and focus stays where it was (no ring on its "Learn more").
  // Opened by a click, a tap or the keyboard: focus moves into it as a popover's does.
  const [hovered, setHovered] = createSignal(false);
  let closing: ReturnType<typeof setTimeout> | undefined;
  const stay = () => {
    clearTimeout(closing);
    closing = undefined;
  };
  const enter = (e: PointerEvent) => {
    if (e.pointerType !== "mouse") return;
    stay();
    setHovered(true);
    setOpen(true);
  };
  const leave = (e: PointerEvent) => {
    if (e.pointerType !== "mouse" || !hovered()) return;
    stay();
    closing = setTimeout(() => (setHovered(false), setOpen(false)), 200);
  };
  onCleanup(stay);
  return (
    <Popover open={open()} onOpenChange={(o: boolean) => (setHovered(false), stay(), setOpen(o))}>
      <PopoverTrigger class={props.class ? `inf ${props.class[0]}` : "inf"} aria-label={`${props.label} help`} aria-describedby={open() ? props.id : undefined} data-open={open() ? "" : undefined} onPointerEnter={enter} onPointerLeave={leave}>
        <Ic i="i-tip" />
      </PopoverTrigger>
      <PopoverContent class={props.class ? `tipp upop ${props.class[1]}` : "tipp upop"} id={props.id} initialFocus={hovered() ? "none" : "auto"} side="bottom" align="start" sideOffset={6} collisionPadding={8} aria-label={props.label} onPointerEnter={(e: PointerEvent) => e.pointerType === "mouse" && stay()} onPointerLeave={leave}>
        {props.children}
      </PopoverContent>
    </Popover>
  );
}

/** A heading with its tip beside it. */
export function Titled(props: { title: string; help?: string; level?: 2 | 3; id?: string }): JSX.Element {
  const tid = uid("tt");
  return (
    <span class="ilb hlp" data-has-inf={props.help ? "" : undefined}>
      {props.level === 3 ? <h3 id={props.id}>{props.title}</h3> : <h2 id={props.id}>{props.title}</h2>}
      <Show when={props.help}>
        <Help id={tid} label={props.title}>
          {props.help}
        </Help>
      </Show>
    </span>
  );
}

/**
 * Commands a form or a row sends, each awaited: a refusal is said in place, in the hub's words, until the next
 * one goes. Done is shown by the record itself (the row changes, comes or goes).
 */
/** `say`: the hub's reason as this screen says it, or "" for the fallback. */
export function useAct(fallback: string, say?: (reason: string) => string) {
  const [why, setWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  /** How the last refusal was said, as the record names it (`why`): a client keys off it, never off the words. */
  const [rejected, setRejected] = createSignal<string>("");
  // The revision the hub applied the last write that held at (its answer's `rev`): a row of the device's that is still
  // below it has not had that write's echo yet (settings/writeLane.ts).
  let applied = 0;
  /** `from`: the row a whole list was edited from; the hub refuses the change if that row moved on since. */
  const act = async (name: string, args: Record<string, unknown>, from?: { kind: string; row: Row }) => {
    setWhy("");
    setRejected("");
    setBusy(true);
    try {
      const expect = from ? [{ row: { kind: from.kind, id: str(from.row.id ?? from.row.name) }, rev: Number(from.row.rev ?? 0) }] : undefined;
      const a = await send(name, args, expect ? { expect } : undefined).answer;
      if (a.ok) applied = Number((a as { rev?: unknown }).rev ?? 0) || 0;
      if (!a.ok) {
        setRejected(str(a.rejected?.why));
        const reason = str((a as { reason?: unknown }).reason);
        setWhy(a.rejected?.why === "expect" ? "Changed elsewhere. Try again." : (say ? say(reason) : plainWords(reason, fallback)) || fallback);
      }
      return a.ok;
    } catch {
      // Never reached the hub, or its answer was lost: said, not left busy.
      setWhy(fallback);
      return false;
    } finally {
      setBusy(false);
    }
  };
  return { why, busy, act, setWhy, rejected, rev: () => applied };
}

export function Why(props: { why: string }): JSX.Element {
  return (
    <Show when={props.why}>
      <p class="q why" role="alert">
        {props.why}
      </p>
    </Show>
  );
}

/**
 * A form that adds or changes one thing: its rows, a refusal, Cancel and its own button. `class`: its own, after `stf`.
 * `holdCancel`: Cancel waits too, while what was sent must finish where it was started (Connect pill-router's moves).
 */
export function Sheet(props: { title?: string; label: string; ok: string; why: string; busy?: boolean; can?: boolean; class?: string; onSubmit: () => void; onCancel?: () => void; holdCancel?: boolean; noOk?: boolean; children: JSX.Element }): JSX.Element {
  return (
    <form
      class={props.class ? `stf ${props.class}` : "stf"}
      aria-label={props.label}
      onSubmit={(e) => {
        e.preventDefault();
        if (props.can !== false && !props.busy) props.onSubmit();
      }}
    >
      <Show when={props.title}>
        <h3>{props.title}</h3>
      </Show>
      <div class="stfb">{props.children}</div>
      <Why why={props.why} />
      <div class="set stfa">
        <Show when={props.onCancel}>
          <button type="button" class="btn ton" disabled={props.holdCancel} onClick={() => props.onCancel!()}>
            Cancel
          </button>
        </Show>
        <Show when={!props.noOk}>
          <button type="submit" class="btn pri" disabled={props.busy || props.can === false}>
            {props.ok}
          </button>
        </Show>
      </div>
    </form>
  );
}

/**
 * One row of a sheet, a setting of the ledger (UNIFIED_SPEC 7.12; settings.md "Layout"): its label (and tip), a quiet
 * line under the label (`hint`), then what sets it. On the desktop the control column starts on one edge for every row
 * of a page; on the phone a Select, a segmented control or a field goes under its label, on the label's start edge. A
 * refusal (`why`) is the failure line under the control, in the hub's words, until the next press.
 */
export function FormRow(props: { label: string; help?: string; hint?: string; why?: string; id: string; children: JSX.Element }): JSX.Element {
  return (
    <div class="stfr" data-state={props.why ? "error" : undefined}>
      <span class="ilb" data-has-inf={props.help ? "" : undefined}>
        <span class="kl" id={props.id}>
          {props.label}
        </span>
        <Show when={props.help}>
          <Help id={`${props.id}-t`} label={props.label}>
            {props.help}
          </Help>
        </Show>
        <Show when={props.hint}>
          <span class="stfh" id={`${props.id}-h`}>
            {props.hint}
          </span>
        </Show>
      </span>
      <div class="stfv" role="group" aria-labelledby={props.id} aria-describedby={props.hint ? `${props.id}-h` : undefined}>
        {props.children}
        <Show when={props.why}>
          <Why why={props.why!} />
        </Show>
      </div>
    </div>
  );
}

/** `why` names the element that says what is wrong with the value: the field is then invalid and described by it. */
export function TextIn(props: { id: string; value: string; onInput: (v: string) => void; placeholder?: string; type?: string; inputMode?: "url" | "text" | "numeric"; list?: string; required?: boolean; code?: boolean; why?: string }): JSX.Element {
  return (
    <label class={props.code ? "fld cd" : "fld"}>
      <input
        type={props.type ?? "text"}
        inputmode={props.inputMode}
        value={props.value}
        placeholder={props.placeholder}
        list={props.list}
        aria-labelledby={props.id}
        aria-invalid={props.why ? "true" : undefined}
        aria-describedby={props.why}
        // A token or a key is the hub's to keep, not the browser's: no offer to save it, no password manager fill.
        autocomplete={props.type === "password" ? "new-password" : "off"}
        data-1p-ignore={props.type === "password" ? "true" : undefined}
        data-lpignore={props.type === "password" ? "true" : undefined}
        data-bwignore={props.type === "password" ? "true" : undefined}
        data-form-type={props.type === "password" ? "other" : undefined}
        autocapitalize="off"
        autocorrect="off"
        spellcheck="false"
        required={props.required}
        onInput={(e) => props.onInput(e.currentTarget.value)}
      />
    </label>
  );
}

/** A whole number field; empty is `null`. `unit` names what the number counts. */
export function NumIn(props: { id: string; value: number | null; onInput: (v: number | null) => void; placeholder?: string; min?: number; max?: number; unit?: string }): JSX.Element {
  return (
    <span class="nin">
      <label class="fld num">
        <input
          type="number"
          inputmode="numeric"
          min={String(props.min ?? 0)}
          max={props.max === undefined ? undefined : String(props.max)}
          step="1"
          value={props.value === null ? "" : String(props.value)}
          placeholder={props.placeholder}
          aria-labelledby={props.id}
          // Typed as it is, kept inside min and max once the field is left: clamping mid-typing turns "1" of "15" into the floor.
          onInput={(e) => {
            const raw = e.currentTarget.value.trim();
            const n = Math.round(Number(raw));
            props.onInput(raw === "" || !Number.isFinite(n) ? null : n);
          }}
          onChange={(e) => {
            const raw = e.currentTarget.value.trim();
            const n = Math.round(Number(raw));
            if (raw === "" || !Number.isFinite(n)) return;
            const lo = props.min ?? 0;
            const kept = Math.min(props.max ?? Number.POSITIVE_INFINITY, Math.max(lo, n));
            if (kept !== n) e.currentTarget.value = String(kept);
            props.onInput(kept);
          }}
        />
      </label>
      <Show when={props.unit}>
        <span class="q">{props.unit}</span>
      </Show>
    </span>
  );
}

/**
 * On or off, at once (ruling 34): the library's `Switch` in the kit's one look (`.u-switch`, its knob the `<i>`), 32 by
 * 20 on the desktop and 40 by 24 with a 44px tap on the phone. Named by the row's label (`id`) or by `label`. While
 * what it sent is out (`busy`) it waits as K21 says: `aria-disabled`, dimmed, the focus kept, a press doing nothing.
 */
export function SwitchIn(props: { id?: string; label?: string; checked: boolean; onChange: (on: boolean) => void; disabled?: boolean; busy?: boolean; describedBy?: string; class?: string }): JSX.Element {
  return (
    <Switch
      class={props.class ? `u-switch ${props.class}` : "u-switch"}
      checked={props.checked}
      disabled={props.disabled}
      aria-disabled={props.busy ? "true" : undefined}
      aria-labelledby={props.id}
      aria-label={props.id ? undefined : props.label}
      aria-describedby={props.describedBy}
      aria-busy={props.busy ? "true" : undefined}
      onCheckedChange={(on: boolean) => props.busy || props.onChange(on)}
    >
      <i />
    </Switch>
  );
}

/** One value from a list (ruling 41): the app's native select, a pill with the system's own list on both frames. */
export function SelectIn(props: { id: string; value: string; options: Array<{ value: string; name: string }>; onChange: (v: string) => void; disabled?: boolean; placeholder?: string; fault?: boolean; missing?: { value: string; name: string } }): JSX.Element {
  return <Select aria-labelledby={props.id} value={props.value} options={props.options} disabled={props.disabled} placeholder={props.placeholder} fault={props.fault} missing={props.missing} onChange={props.onChange} />;
}

/**
 * A button that answers a press in place (ruling 31; K21; the unified Settings' pill): the grey pill, never the primary
 * one. Pressed, it says its `after` word ("Opened", "Asked", "Copied") for two seconds, or, while what it sent is out,
 * its `busy` word ("Checking", "Stopping"), `aria-busy` and dimmed by `aria-disabled` with the focus kept, until the
 * answer or 15 seconds (`kit/pressModel.ts`). From the press until its label returns it keeps the width it had, so
 * nothing beside it moves; then its width is free again for a label that changes. It says the new word politely.
 * `onPress` may return a promise: the busy word holds until it settles. No spinner.
 */
export function PressPill(props: { label: string; name?: string; after?: string; busy?: string; disabled?: boolean; class?: string; onPress: () => unknown; ref?: (el: HTMLButtonElement) => void }): JSX.Element {
  const [state, setState] = createSignal<PressState>({ word: null, waiting: false, held: false });
  const [width, setWidth] = createSignal<number | null>(null);
  const model = createPressModel(setState);
  let el: HTMLButtonElement | undefined;
  onCleanup(() => model.stop());
  // The width is held from a press until the label returns.
  createEffect(
    () => state().held,
    (held) => void (held || setWidth(null)),
  );
  const pressed = () => {
    if (props.disabled || state().waiting) return;
    const was = el ? Math.ceil(el.getBoundingClientRect().width) : null;
    // The model's own state, written at once: the signal reads its committed value until the next flush (R1).
    if (model.press(() => props.onPress(), { after: props.after, busy: props.busy }) && model.state().held && was) setWidth(was);
  };
  return (
    <>
      <button
        type="button"
        class={props.class ? `u-btn u-press ${props.class}` : "u-btn u-press"}
        ref={(b) => {
          el = b;
          props.ref?.(b);
        }}
        style={width() === null ? undefined : { width: `${width()}px` }}
        aria-label={props.name}
        aria-busy={state().waiting ? "true" : undefined}
        aria-disabled={state().waiting ? "true" : undefined}
        disabled={props.disabled}
        onClick={pressed}
      >
        <span>{state().word ?? props.label}</span>
      </button>
      <span class="u-sr" role="status" aria-live="polite">
        {state().word ?? ""}
      </span>
    </>
  );
}

/** The add row at a list's foot: what it adds, and the button that opens its sheet. */
export function AddBar(props: { what: string; help?: string; onAdd: () => void }): JSX.Element {
  const id = uid("ab");
  return (
    <div class="srcadd stad">
      <span class="ilb hlp" data-has-inf={props.help ? "" : undefined}>
        <b id={id}>{props.what}</b>
        <Show when={props.help}>
          <Help id={`${id}-t`} label={props.what}>
            {props.help}
          </Help>
        </Show>
      </span>
      <button type="button" class="btn" aria-describedby={id} onClick={() => props.onAdd()}>
        Add
      </button>
    </div>
  );
}

/** Pairs of names, as a channel's secrets: each the plugin's name and the kept secret's. */
export function Pairs(props: { id: string; value: Array<{ name: string; secret_ref: string }>; onChange: (v: Array<{ name: string; secret_ref: string }>) => void; left: string; right: string }): JSX.Element {
  const put = (i: number, k: "name" | "secret_ref", v: string) => props.onChange(props.value.map((p, j) => (j === i ? { ...p, [k]: v } : p)));
  return (
    <div class="prs">
      {/* Matched by place, not identity: an edit replaces its pair, and a rebuilt row would lose the field's focus. */}
      <For each={props.value} keyed={false}>
        {(p, i) => (
          <div class="prr">
            <label class="fld">
              <span class="sr">{props.left}</span>
              <input type="text" value={p().name} placeholder={props.left} autocorrect="off" spellcheck="false" autocomplete="off" onInput={(e) => put(i, "name", e.currentTarget.value)} />
            </label>
            <label class="fld">
              <span class="sr">{props.right}</span>
              <input type="text" value={p().secret_ref} placeholder={props.right} autocorrect="off" spellcheck="false" autocomplete="off" onInput={(e) => put(i, "secret_ref", e.currentTarget.value)} />
            </label>
            <button type="button" class="ib" aria-label={`Remove ${p().name || props.left}`} onClick={() => props.onChange(props.value.filter((_, j) => j !== i))}>
              <Ic i="i-x" class="ic s" />
            </button>
          </div>
        )}
      </For>
      <button type="button" class="lk" onClick={() => props.onChange([...props.value, { name: "", secret_ref: "" }])}>
        Add a secret
      </button>
    </div>
  );
}

/**
 * A toggle drawn as the board's chips: which of a list are picked. `more`: the list read a page at a time, "Load more"
 * after its chips while the hub has more.
 */
export function Picks(props: { label: string; options: Array<{ value: string; name: string }>; value: string[]; onChange: (v: string[]) => void; more?: PageHandle }): JSX.Element {
  return (
    <ul class="chips pks" aria-label={props.label}>
      <For each={props.options}>
        {(o) => {
          const on = () => props.value.includes(o.value);
          return (
            <li>
              <button type="button" class={on() ? "chip on" : "chip"} aria-pressed={on() ? "true" : "false"} onClick={() => props.onChange(on() ? props.value.filter((v) => v !== o.value) : [...props.value, o.value])}>
                {o.name}
              </button>
            </li>
          );
        }}
      </For>
      <Show when={props.more?.hasMore()}>
        <li>
          <button type="button" class="pgm" aria-busy={props.more!.state().loading ? "true" : "false"} onClick={() => props.more!.more()}>
            {props.more!.label()}
          </button>
        </li>
      </Show>
    </ul>
  );
}

/**
 * Where a pick list opens. `lift`: how far over its field the field's name (`label`) starts, where the name stands above
 * the field (a phone, a narrow card; 0 beside it): a list above the field clears the name by it (r5a-settings.css
 * `--spk-lift`), whichever way ui-sdk then turns it. `side`: over a phone's Dock (`.u-dock`), as ui-sdk measures to the
 * window's foot and knows nothing of the Dock, so a field low on the screen had its list over the Dock's labels. Above
 * only when the list (44px rows, 320 at most) does not fit between the field and the Dock and there is more room over
 * the field and its name.
 */
function placeOf(field: HTMLElement | undefined, label: HTMLElement | null, rows: number): { side: "top" | "bottom"; lift: number } {
  if (!field) return { side: "bottom", lift: 0 };
  const box = field.getBoundingClientRect();
  const name = label?.getBoundingClientRect();
  const lift = name?.height && name.bottom <= box.top ? Math.ceil(box.top - name.top) : 0;
  const dock = document.querySelector<HTMLElement>(".u-dock")?.getBoundingClientRect();
  if (!dock?.height) return { side: "bottom", lift };
  const under = dock.top - box.bottom - 16;
  return { side: under < Math.min(320, rows * 44 + 8) && box.top - lift - 16 > under ? "top" : "bottom", lift };
}

/**
 * Several picked from a list that may run to hundreds (projects): the picked ones as chips, then a field that
 * searches the rest. `id`: the id of the label that names it.
 */
export function SearchPicks(props: { id: string; what: string; placeholder: string; options: Array<{ value: string; name: string }>; value: string[]; onChange: (v: string[]) => void }): JSX.Element {
  const nameOf = (v: string) => props.options.find((o) => o.value === v)?.name ?? v;
  // The list opens against the whole pill (chips, search and chevron), not the chips box inside its padding: as wide
  // as the pill, flush with its left edge, a clear gap under it.
  const [wrap, setWrap] = createSignal<HTMLDivElement>();
  const [at, setAt] = createSignal<{ side: "top" | "bottom"; lift: number }>({ side: "bottom", lift: 0 }, { ownedWrite: true });
  return (
    <Combobox multiple keepQuery onOpenChange={(open: boolean) => open && setAt(placeOf(wrap(), document.getElementById(props.id), props.options.length))} value={props.value} itemToLabel={nameOf} onValueChange={(v) => props.onChange(Array.isArray(v) ? ([...v] as string[]) : [])}>
      <div class="spk" ref={setWrap}>
        <ComboboxChips class="spk-f">
          <ComboboxValue>
            {(state: { value: unknown; labels: string[] }) => (
              <For each={(state.value as string[] | null) ?? []}>
                {(v, i) => (
                  <ComboboxChip class="spk-c" value={v}>
                    <span class="one">{state.labels[i()] ?? nameOf(v)}</span>
                    <ComboboxChipRemove class="spk-x" aria-label={`Remove ${state.labels[i()] ?? nameOf(v)}`}>
                      <Ic i="i-x" class="ic s" />
                    </ComboboxChipRemove>
                  </ComboboxChip>
                )}
              </For>
            )}
          </ComboboxValue>
          <ComboboxInput class="spk-i" aria-labelledby={props.id} placeholder={props.placeholder} autocorrect="off" spellcheck="false" />
        </ComboboxChips>
        <ComboboxTrigger class="ib spk-t" aria-label={`Show ${props.what}`}>
          <Ic i="i-down" class="ic s" />
        </ComboboxTrigger>
      </div>
      <ComboboxContent class="spk-p upop" style={{ "--spk-lift": `${at().lift}px` }} side={at().side} align="start" sideOffset={8} collisionPadding={8} anchor={wrap() ?? null}>
        <ComboboxEmpty class="spk-e">No match</ComboboxEmpty>
        <ComboboxList class="spk-l">
          <For each={props.options}>
            {(o) => (
              <ComboboxItem class="spk-o" value={o.value} label={o.name}>
                <span class="one">{o.name}</span>
                <ComboboxItemIndicator class="spk-k">
                  <Ic i="i-check" class="ic s" />
                </ComboboxItemIndicator>
              </ComboboxItem>
            )}
          </For>
        </ComboboxList>
      </ComboboxContent>
    </Combobox>
  );
}

// ------------------------------------------------------------ the ledger's controls (UNIFIED_SPEC 7.12, "The parts")
//
// Each is a row of a section (an `li` inside DetailParts' `LRows`): its words on the column's start edge and the one
// control it ends with on the column's end edge. A choice, a switch and a count are sent as they are made; a text
// when "Save" is pressed. A write from a row that is refused puts the row back to what is saved and says so in a
// toast; a write from a sheet keeps the sheet open and says it under its field. The sheets and the confirm are the
// kit's (`kit/Sheet.tsx`); the select is the app's native one (ruling 41); the switch is `SwitchIn` (ruling 34).

/** A row's words: its name (and the help mark at its end), and at most one second line. */
export function LWords(props: { name: JSX.Element | string; /** A chip beside the name: "This device". */ tag?: string; line?: JSX.Element | string; lineFault?: boolean; help?: string; nameId?: string; lineId?: string }): JSX.Element {
  return (
    <span class="us-row-t">
      <span class="us-row-nb">
        <span class="us-row-n" id={props.nameId}>
          {props.name}
        </span>
        <Show when={props.tag}>
          <span class="u-chip us-row-tag">{props.tag}</span>
        </Show>
        <Show when={props.help}>
          <Help id={uid("us-h")} label={typeof props.name === "string" ? props.name : "Setting"} class={["us-help", "us-tip"]}>
            {props.help}
          </Help>
        </Show>
      </span>
      <Show when={props.line !== undefined && props.line !== ""}>
        <span class={props.lineFault ? "us-row-s fault" : "us-row-s"} id={props.lineId}>
          {iso(props.line)}
        </span>
      </Show>
    </span>
  );
}

/** What a write from a row answers: `true` when it held, else the words of its refusal (or `false` for "Not saved"). */
export type Wrote = boolean | string;
const said = (w: Wrote, fallback: string) => (w === true ? "" : typeof w === "string" && w ? w : fallback);

/**
 * A text kept by itself (a name, an address, a key, a sentence). The row says it, or "Not set", and opens a sheet with
 * the one field and "Save". What is wrong is said under the field and the sheet stays open. With a most (`most`) the
 * count shows from four fifths on ("32 of 40") and typing stops there. A sentence is shown under the row's name,
 * three lines at most, and in its sheet Enter makes a new line and Cmd Enter saves. A key is never shown again: its
 * row says "Saved", its field starts empty and is not offered to a password manager, and an empty field saves nothing.
 */
export function LText(props: {
  name: string;
  value: string;
  onSave: (v: string) => Promise<Wrote> | Wrote;
  kind?: "text" | "key" | "sentence";
  /** The most characters it holds. */
  most?: number;
  line?: string;
  placeholder?: string;
  /** What the row says with nothing: "Not set". */
  none?: string;
  /** What is wrong with what was typed, or "": the sheet stays open and says so. */
  check?: (v: string) => string;
  help?: string;
  mono?: boolean;
  disabled?: boolean;
}): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const [typed, setTyped] = createSignal("");
  const [wrong, setWrong] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const key = () => props.kind === "key";
  const area = () => props.kind === "sentence";
  const none = () => props.none ?? "Not set";
  const shown = () => (key() ? (props.value ? "Saved" : none()) : props.value || none());
  const fid = uid("us-t");
  const start = () => {
    setTyped(key() ? "" : props.value);
    setWrong("");
    setOpen(true);
  };
  const count = () => (props.most && typed().length >= props.most * 0.8 ? `${typed().length} of ${props.most}` : "");
  const save = async () => {
    if (busy()) return;
    const v = typed().trim();
    const bad = props.check?.(v) ?? "";
    if (bad) return void setWrong(bad);
    if (key() && !v) return;
    if (v === props.value) return void setOpen(false);
    setBusy(true);
    try {
      const w = await props.onSave(v);
      const no = said(w, "Not saved. Try again.");
      if (no) setWrong(no);
      else setOpen(false);
    } catch {
      setWrong("Couldn't reach your hub. Try again.");
    } finally {
      setBusy(false);
    }
  };
  const keyed = (e: KeyboardEvent) => {
    if (e.key !== "Enter" || e.isComposing) return;
    if (area() && !(e.metaKey || e.ctrlKey)) return;
    e.preventDefault();
    void save();
  };
  const field = () => ({
    id: fid,
    class: props.mono || key() ? "u-input mono" : "u-input",
    value: typed(),
    placeholder: props.placeholder,
    maxlength: props.most,
    "aria-describedby": `${fid}-h`,
    "aria-invalid": wrong() ? ("true" as const) : undefined,
    autocomplete: key() ? "new-password" : "off",
    autocapitalize: "off" as const,
    // A sentence is prose: the keyboard's autocorrect helps. A name, a key or a path keeps what was typed.
    autocorrect: area() ? undefined : ("off" as const),
    spellcheck: "false" as const,
    "data-1p-ignore": key() ? "true" : undefined,
    "data-lpignore": key() ? "true" : undefined,
    "data-form-type": key() ? "other" : undefined,
    "data-bwignore": key() ? "true" : undefined,
  });
  return (
    <li>
      <Show
        when={props.help}
        fallback={
          <button type="button" class="us-row" aria-haspopup="dialog" disabled={props.disabled} onClick={start}>
            <span class="us-row-t">
              <span class="us-row-n">{props.name}</span>
              <Show when={area()} fallback={<Show when={props.line}>{(l) => <span class="us-row-s">{iso(l())}</span>}</Show>}>
                <span class="us-row-s us-row-text">{iso(props.value || props.line || none())}</span>
              </Show>
            </span>
            <span class="us-row-e">
              <Show when={!area()}>
                <span class="us-row-v">{iso(shown())}</span>
              </Show>
              <Ic i="i-chev" class="ic s" />
            </span>
          </button>
        }
      >
        {/* With a help mark the row is no button of its own (a button holds no button): the mark, a press on the rest
            of the row, and its own control that opens the sheet, named by the row, as LRow draws it. */}
        <div class="us-row us-press" onClick={(e) => !props.disabled && !(e.target as Element).closest(".inf, button, a") && start()}>
          <LWords name={props.name} line={area() ? props.value || props.line || none() : props.line} help={props.help} />
          <span class="us-row-e">
            <Show when={!area()}>
              <span class="us-row-v">{iso(shown())}</span>
            </Show>
          </span>
          <button type="button" class="u-ib us-row-go" aria-label={props.name} aria-haspopup="dialog" disabled={props.disabled} onClick={start}>
            <Ic i="i-chev" class="ic s" />
          </button>
        </div>
      </Show>
      <KitSheet
        open={open()}
        title={props.name}
        onClose={() => setOpen(false)}
        initialFocus={`#${fid}`}
        foot={
          <button type="button" class="u-btn pri" disabled={key() && !typed().trim()} aria-disabled={busy() ? "true" : undefined} aria-busy={busy() ? "true" : undefined} onClick={() => void save()}>
            Save
          </button>
        }
      >
        <div class="u-field us-solo" data-state={wrong() ? "error" : undefined}>
          <label for={fid} class="u-sr">
            {props.name}
          </label>
          <Show when={area()} fallback={<input {...field()} type={key() ? "password" : "text"} class={`${field().class}${key() ? " us-secret" : ""}`} onInput={(e) => (setWrong(""), setTyped(e.currentTarget.value))} onKeyDown={keyed} />}>
            <textarea {...field()} class={`${field().class} us-area`} rows={6} onInput={(e) => (setWrong(""), setTyped(e.currentTarget.value))} onKeyDown={keyed} />
          </Show>
          <p class="u-field-h" id={`${fid}-h`} role={wrong() ? "alert" : undefined}>
            {wrong() || count()}
          </p>
        </div>
      </KitSheet>
    </li>
  );
}

/** A choice's option: its value, its words, and a second line in a long choice's sheet. */
export interface LOption {
  value: string;
  name: string;
  hint?: string;
  /** What else a long choice's search finds it by, never drawn. */
  keywords?: string;
  /** In a long choice: a chip beside its name, and what its row ends with before the check (a zone's offset). */
  tag?: string;
  end?: string;
  /** It follows something else (Auto-detect): once chosen, the row says its name without its `end`. */
  follows?: boolean;
  /** Offered but not choosable (a cap more than the machine gives). */
  disabled?: boolean;
}

/** A write from a row: sent at once; refused, the row goes back to what is saved and a toast says so. */
function rowWrite(fallback: string) {
  const [busy, setBusy] = createSignal(false);
  const run = async (w: () => Promise<Wrote> | Wrote) => {
    setBusy(true);
    try {
      const no = said(await w(), fallback);
      if (no) toast({ text: no, tone: "fault" });
    } catch {
      toast({ text: "Couldn't reach your hub. Try again.", tone: "fault" });
    } finally {
      setBusy(false);
    }
  };
  return { busy, run };
}

/**
 * A choice: one of a short list, applied at once. The row ends in the app's native select (ruling 41), which on the
 * phone runs from the row's start under its words (settings2.css). With nothing chosen it says `none` ("Choose a
 * provider"), in the fault colour only where the page waits on it (`fault`). A saved value the list lacks is a
 * choice of its own (`missing`).
 */
export function LChoice(props: {
  name: string;
  value: string;
  options: readonly LOption[];
  onChange: (v: string) => Promise<Wrote> | Wrote;
  line?: string;
  help?: string;
  none?: string;
  fault?: boolean;
  disabled?: boolean;
  /** The refusal's words in the toast; left out, "Not saved". */
  refused?: string;
  /** Two or three short choices: all of them on the row, one press each, never behind a list. */
  seg?: boolean;
}): JSX.Element {
  const id = uid("us-c");
  const { busy, run } = rowWrite(props.refused ?? "Not saved");
  // The value shown: the saved one, unless a write is out (it is then what was chosen, until the answer).
  const [chosen, setChosen] = createSignal<string | null>(null);
  const value = () => chosen() ?? props.value;
  // While a write is out the choice waits (K21): dimmed, the focus kept, and a change put back as it was.
  const pick = (v: string, el?: HTMLSelectElement) => {
    if (busy()) return void (el && (el.value = value()));
    if (v === props.value) return;
    setChosen(v);
    void run(() => props.onChange(v)).finally(() => setChosen(null));
  };
  const shown = () => props.options.find((o) => o.value === value())?.name ?? props.none ?? "";
  if (props.seg)
    return (
      <li>
        <div class="us-row us-segrow" aria-busy={busy() ? "true" : undefined}>
          <LWords name={props.name} nameId={id} line={props.line} help={props.help} />
          <span class="us-row-e" data-disabled={props.disabled ? "" : undefined}>
            <Seg label={props.name} value={value()} options={props.options} disabled={props.disabled} onChange={(v) => pick(v)} />
          </span>
        </div>
      </li>
    );
  return (
    <li>
      <div class="us-row us-pick" aria-busy={busy() ? "true" : undefined}>
        <LWords name={props.name} nameId={id} line={props.line} help={props.help} />
        {/* Dimmed while the choice cannot be changed (#19458): said so, as its select says it by `:disabled`. */}
        <span class="us-row-e" data-disabled={props.disabled ? "" : undefined}>
          {/* On the phone the whole row is the control: the choice in words, and the native select over the row. */}
          <span class={props.fault && !props.options.some((o) => o.value === value()) ? "us-row-v us-pick-v fault" : "us-row-v us-pick-v"} aria-hidden="true">
            {iso(shown())}
          </span>
          <Ic i="i-down" class="ic s us-pick-c" />
          <Select class={busy() ? "us-wait" : undefined} aria-labelledby={id} value={value()} options={props.options} placeholder={props.none} fault={props.fault} disabled={props.disabled} onChange={pick} />
        </span>
      </div>
    </li>
  );
}

/**
 * A long choice: a list past eight that is searched. The row ends in what is chosen and opens a sheet with the search
 * field and the list, a check at the chosen one's end, the chosen one in sight as it opens. Choosing closes the sheet
 * and applies at once, as Enter does the first one found (nothing typed, it chooses nothing); Close changes nothing. With
 * nothing found: "No match". `pinTop`: the list opens at its top, for
 * one whose first options are the likely ones (this device's time zone); the row still says the chosen one.
 */
export function LLongChoice(props: {
  name: string;
  value: string;
  options: readonly LOption[];
  onChange: (v: string) => Promise<Wrote> | Wrote;
  /** The search field's name: "Search time zones". */
  search: string;
  /** Opens at the list's top, not at the chosen one. */
  pinTop?: boolean;
  line?: string;
  lineFault?: boolean;
  help?: string;
  none?: string;
  fault?: boolean;
  disabled?: boolean;
  refused?: string;
}): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const [q, setQ] = createSignal("");
  const { busy, run } = rowWrite(props.refused ?? "Not saved");
  const [chosen, setChosen] = createSignal<string | null>(null);
  const value = () => chosen() ?? props.value;
  const at = () => props.options.find((o) => o.value === value());
  const shown = () => at()?.name ?? (value() || props.none || "");
  const listId = uid("us-l");
  const hits = () => optionsFound(props.options, q());
  const pick = (v: string) => {
    setOpen(false);
    if (v === props.value) return;
    setChosen(v);
    void run(() => props.onChange(v)).finally(() => setChosen(null));
  };
  let list: HTMLUListElement | undefined;
  const opened = () => {
    if (busy()) return;
    setQ("");
    setOpen(true);
    // The chosen one in sight as the sheet opens.
    if (!props.pinTop) requestAnimationFrame(() => list?.querySelector<HTMLElement>('[aria-checked="true"]')?.scrollIntoView({ block: "center" }));
  };
  return (
    <li>
      <button type="button" class="us-row us-long" aria-haspopup="dialog" disabled={props.disabled} aria-disabled={busy() ? "true" : undefined} aria-busy={busy() ? "true" : undefined} onClick={opened}>
        <LWords name={props.name} line={props.line} lineFault={props.lineFault} />
        <span class="us-row-e">
          <span class={props.fault && !at() ? "us-row-v fault" : "us-row-v"}>
            {iso(shown())}
            <Show when={!at()?.follows && at()?.end}>{(end) => <span class="us-row-o"> {end()}</span>}</Show>
          </span>
          <Ic i="i-down" class="ic s" />
        </span>
      </button>
      <KitSheet open={open()} title={props.name} class="us-long-sh" onClose={() => setOpen(false)} initialFocus=".u-search input">
        <KitSearch label={props.search} value={q()} onInput={setQ} controls={listId} onEnter={() => q().trim() && hits()[0] && pick(hits()[0]!.value)} />
        <Show when={!hits().length}>
          <p class="us-none" role="status">
            No match
          </p>
        </Show>
        <ul class="us-rows us-checks" id={listId} role="radiogroup" aria-label={props.name} ref={(el) => (list = el)}>
          {/* Keyed by value: an option list built again (a usage tick, ~420 zones) keeps its rows and the focus in them. */}
          <For each={hits()} keyed={(o) => o.value}>
            {(o) => (
              <li role="none">
                <button type="button" class="us-row" role="radio" aria-checked={o().value === value() ? "true" : "false"} disabled={o().disabled} onClick={() => pick(o().value)}>
                  <LWords name={o().name} tag={o().tag} line={o().hint} />
                  <span class="us-row-e">
                    <Show when={o().end}>{(end) => <span class="us-row-o">{end()}</span>}</Show>
                    <Ic i="i-check" class="ic s" />
                  </span>
                </button>
              </li>
            )}
          </For>
        </ul>
      </KitSheet>
    </li>
  );
}

/**
 * A switch: on or off, applied at once. The switch is named by the row's name and described by its second line; a
 * press anywhere on the row but its help mark is the switch's, and the mark never moves it.
 */
export function LSwitch(props: { name: string; checked: boolean; onChange: (on: boolean) => Promise<Wrote> | Wrote; line?: string; help?: string; label?: string; disabled?: boolean; refused?: string; /** What else describes it (a section's note). */ describedBy?: string }): JSX.Element {
  const id = uid("us-w");
  const { busy, run } = rowWrite(props.refused ?? "Not saved");
  const [chosen, setChosen] = createSignal<boolean | null>(null);
  const on = () => chosen() ?? props.checked;
  const flip = (v: boolean) => {
    setChosen(v);
    void run(() => props.onChange(v)).finally(() => setChosen(null));
  };
  return (
    <li>
      <div class="us-row us-tog" onClick={(e) => !(e.target as Element).closest("button, a, .inf, [role=switch]") && !props.disabled && !busy() && flip(!on())}>
        <LWords name={props.name} nameId={id} line={props.line} lineId={props.line ? `${id}-s` : undefined} help={props.help} />
        <span class="us-row-e">
          <SwitchIn id={props.label ? undefined : id} label={props.label} checked={on()} busy={busy()} disabled={props.disabled} describedBy={[props.line ? `${id}-s` : "", props.describedBy ?? ""].filter(Boolean).join(" ") || undefined} onChange={flip} />
        </span>
      </div>
    </li>
  );
}

/**
 * A count: a whole number between two bounds, "One fewer", the number, "One more". The arrow keys step it. `bare`: the
 * stepper alone, for a row of another kit's end, named by `name` as its label; `unit`: its unit beside it, quiet, for
 * the number shown ("1 word", "40 words"), never read aloud twice.
 */
export function LCount(props: { name: string; value: number; min: number; max: number; onChange: (n: number) => void; line?: string; disabled?: boolean; bare?: boolean; unit?: (n: number) => string }): JSX.Element {
  const id = uid("us-n");
  // At a bound its button cannot be pressed; nothing here waits, so the native `disabled` is right for it.
  const atMin = () => !!props.disabled || props.value <= props.min;
  const atMax = () => !!props.disabled || props.value >= props.max;
  const step = (
    <span class="us-step" role="group" aria-labelledby={props.bare ? undefined : id} aria-label={props.bare ? props.name : undefined}>
      <button type="button" class="u-ib" aria-label="One fewer" disabled={atMin()} onClick={() => set(props.value - 1)}>
        <Ic i="i-minus" class="u-ic" />
      </button>
      <input
        class="u-input us-step-n"
        type="text"
        inputmode="numeric"
        aria-labelledby={props.bare ? undefined : id}
        aria-label={props.bare ? props.name : undefined}
        value={String(props.value)}
        autocomplete="off"
        disabled={props.disabled}
        onChange={(e) => set(e.currentTarget.value.trim() ? Number(e.currentTarget.value) : NaN, e.currentTarget)}
        onKeyDown={(e) => {
          if (e.key === "ArrowUp") (e.preventDefault(), set(props.value + 1));
          else if (e.key === "ArrowDown") (e.preventDefault(), set(props.value - 1));
        }}
      />
      {/* Under a finger, at rest, its number is drawn here, centred between the buttons. */}
      <span class="us-step-v" aria-hidden="true">
        {String(props.value)}
      </span>
      <button type="button" class="u-ib" aria-label="One more" disabled={atMax()} onClick={() => set(props.value + 1)}>
        <Ic i="i-plus" class="u-ic" />
      </button>
    </span>
  );
  const unit = props.unit && (
    <span class="us-step-u" aria-hidden="true">
      {props.unit(props.value)}
    </span>
  );
  const set = (n: number, el?: HTMLInputElement) => {
    // An emptied box, or one that holds no number, puts back what is saved and sends nothing.
    if (!Number.isFinite(n)) return void (el && (el.value = String(props.value)));
    const next = Math.max(props.min, Math.min(props.max, Math.round(n)));
    if (el) el.value = String(next);
    if (next !== props.value) props.onChange(next);
  };
  if (props.bare) return unit ? [step, unit] : step;
  return (
    <li>
      <div class="us-row">
        <LWords name={props.name} nameId={id} line={props.line} />
        <span class="us-row-e">{step}</span>
      </div>
    </li>
  );
}

/**
 * A count written from its row (an `LCount`): shown at once as stepped, then what is saved. Refused, the row goes back
 * to what is saved and a toast says why (the ledger's write rule; `refused`, its words when the hub gave none). While a
 * step is still out the row keeps the latest stepped, so a step pressed between two echoes is never lost (the writes go
 * one after another). A number set elsewhere past `max` (an agent's) is kept and steps down from where it is, never
 * jumping to `max`. Places' and Sandboxes' counts (#22644 M8).
 *
 * A step's echo, or a page read again before its write answers (Sandboxes'), keeps the latest stepped shown only while
 * it says a value stepped; a value set elsewhere meanwhile shows at once (`heldSteps`, #23779 Minor 3).
 */
export function HeldCount(props: { name: string; saved: number; min: number; max: number; line?: string; disabled?: boolean; refused?: string; bare?: boolean; unit?: (n: number) => string; write: (n: number) => Promise<Wrote> }): JSX.Element {
  const [shown, setShown] = createSignal<number | null>(null, { ownedWrite: true });
  // The steps sent since none was out: until the last answers, a saved value among them is a step's own.
  const steps = heldSteps();
  // The hub's answer arrives with the row: from then on the row says what is saved. Solid 2 runs this again for the same
  // value whenever the row it is read from changes (another field's echo, a poll): only a value that moved is read
  // (`Object.is`, so NaN read again is no move either).
  // Invariant (#24080 n1): a caller's write that holds must reach `saved` (or the field unmount), since a `saved` that
  // did not move never clears `shown`: a held step whose echo never comes stays shown.
  createEffect(
    () => props.saved,
    (saved, was) => void (steps.keeps(saved, was) || setShown(null)),
  );
  const change = async (n: number) => {
    setShown(n);
    steps.sent(n);
    const w = await props.write(n).finally(() => steps.answered());
    if (w === true) return;
    setShown(null);
    toast({ text: typeof w === "string" && w ? w : (props.refused ?? "Not changed"), tone: "fault" });
  };
  return <LCount name={props.name} value={shown() ?? props.saved} min={props.min} max={countCeiling(props.max, props.saved)} line={props.line} disabled={props.disabled} bare={props.bare} unit={props.unit} onChange={(n) => void change(n)} />;
}

/** A count's ceiling: `max`, or a number saved past it (an agent's), never a saved value that is no number (NaN). */
export const countCeiling = (max: number, saved: number): number => (Number.isFinite(saved) ? Math.max(max, saved) : max);

/**
 * Some of a list: a row that says which are chosen ("Atlas and Northwind", "3 projects", or `none`) and opens a sheet
 * where each is ticked, with "Done". "Done" waits until `least` are chosen; a list past eight has a search field.
 * Close changes nothing.
 */
export function LSubset(props: {
  name: string;
  options: readonly LOption[];
  value: readonly string[];
  onChange: (v: string[]) => void;
  none: string;
  many?: string;
  least?: number;
  search?: string;
  line?: string;
  disabled?: boolean;
  /** Its list opens as the row is drawn (a choice of "some" opens its list first). */
  openFirst?: boolean;
  /** Left by Close, so nothing was chosen. */
  onDismiss?: () => void;
  /** The list read a page at a time: "Load more" under it while the hub has more. */
  more?: PageHandle;
  /** Its list opened or closed (a list read a page at a time reads only while it is open). */
  onOpenChange?: (open: boolean) => void;
}): JSX.Element {
  const [open, setOpen] = createSignal(false);
  createEffect(open, (o) => void props.onOpenChange?.(o));
  onCleanup(() => props.onOpenChange?.(false));
  onSettled(() => {
    if (props.openFirst) (setPicked([...props.value]), setOpen(true));
  });
  const [picked, setPicked] = createSignal<string[]>([]);
  const [q, setQ] = createSignal("");
  const names = () => props.options.filter((o) => props.value.includes(o.value)).map((o) => o.name);
  const words = () => {
    const n = names();
    if (!n.length) return props.none;
    if (n.length < 3) return n.join(" and ");
    return props.many ? `${n.length} ${props.many}` : `${n[0]}, ${n[1]} and ${n.length - 2} more`;
  };
  const hits = () => (q().trim() ? props.options.filter((o) => wordsFound(`${o.name} ${o.hint ?? ""}`, q().trim().toLowerCase())) : props.options);
  const flip = (v: string) => setPicked(picked().includes(v) ? picked().filter((x) => x !== v) : [...picked(), v]);
  const done = () => {
    setOpen(false);
    props.onChange(props.options.map((o) => o.value).filter((v) => picked().includes(v)));
  };
  const dismiss = () => {
    setOpen(false);
    props.onDismiss?.();
  };
  return (
    <li>
      <button type="button" class="us-row" aria-haspopup="dialog" disabled={props.disabled} onClick={() => (setPicked([...props.value]), setQ(""), setOpen(true))}>
        <LWords name={props.name} line={props.line} />
        <span class="us-row-e">
          <span class="us-row-v">{iso(words())}</span>
          <Ic i="i-chev" class="ic s" />
        </span>
      </button>
      <KitSheet
        open={open()}
        title={props.name}
        onClose={dismiss}
        foot={
          <button type="button" class="u-btn pri" disabled={picked().length < (props.least ?? 0)} onClick={done}>
            Done
          </button>
        }
      >
        <Show when={props.options.length > 8}>
          <KitSearch label={props.search ?? "Search"} value={q()} onInput={setQ} />
        </Show>
        <Show when={!hits().length}>
          <p class="us-none" role="status">
            No match
          </p>
        </Show>
        <ul class="us-rows us-checks" role="group" aria-label={props.name}>
          <For each={hits()} keyed={(o) => o.value}>
            {(o) => (
              <li>
                <button type="button" class="us-row" role="checkbox" aria-checked={picked().includes(o().value) ? "true" : "false"} onClick={() => flip(o().value)}>
                  <LWords name={o().name} line={o().hint} />
                  <span class="us-row-e">
                    <Ic i="i-check" class="ic s" />
                  </span>
                </button>
              </li>
            )}
          </For>
        </ul>
        <Show when={props.more?.hasMore()}>
          <button type="button" class="pgm" aria-busy={props.more!.state().loading ? "true" : "false"} onClick={() => props.more!.more()}>
            {props.more!.label()}
          </button>
        </Show>
      </KitSheet>
    </li>
  );
}

/**
 * A code line: what the member copies as it is (a command, an address, a public key), the code face on a flat step,
 * "Copy" at its end, which answers in place (ruling 31). Never an id or a wire name.
 */
export function LCode(props: { text: string; label: string }): JSX.Element {
  return (
    <div class="us-code" role="group" aria-label={props.label}>
      <code>{props.text}</code>
      <CopyButton text={() => props.text} label="Copy" />
    </div>
  );
}
