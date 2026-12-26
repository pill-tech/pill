// The parts Appearance adds to Settings' own: the palette grid, the accent row, the typeface picker and the size stepper
// (wiki design/appearance-and-theming/ui-and-palettes/screens, section 1). A choice in each is a radio: one stop of the
// Tab key, the arrows move and choose.

import { For, Show, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/solid/popover";
import { loadFaces } from "../../appearance/faces";
import type { Face } from "../../appearance/faces";
import { ACCENTS, accentOn } from "../../appearance/palettes";
import { typedHex } from "../../appearance/themeRows";
import type { Hex, Palette, Shade } from "../../appearance/types";
import { phone } from "../../kit/frame";
import { Sheet } from "../../kit/Sheet";
import { Ic } from "../../ui";
import { LWords } from "../Form";
import { LMore } from "../DetailParts";
import { radioStep } from "./radio";

/** Walks the radios of `box` on a key: the next takes the keyboard and is chosen. */
function walkRadios(e: KeyboardEvent, box: HTMLElement, cols: number): void {
  if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
  const all = [...box.querySelectorAll<HTMLElement>("[role=radio]")];
  const at = all.indexOf(e.target as HTMLElement);
  if (at < 0) return;
  const to = radioStep(e.key, at, all.length, cols, getComputedStyle(box).direction === "rtl");
  if (to === null) return;
  e.preventDefault();
  all[to]!.focus();
  if (to !== at) all[to]!.click();
}
/** How many columns a grid is drawn in now. */
const colsOf = (box: HTMLElement): number => Math.max(1, getComputedStyle(box).gridTemplateColumns.split(" ").filter(Boolean).length);

/** Rests before a palette or an accent pointed at is shown in the preview, so a pointer passing over shows none. */
const REST_MS = 150;

/** What a mouse resting on a choice shows, and what it leaves: a finger's press never does. */
export function tryOnMove<T>(show: (v: T | null) => void): { enter: (e: PointerEvent, v: T) => void; leave: () => void } {
  let t: ReturnType<typeof setTimeout> | undefined;
  const stop = () => {
    clearTimeout(t);
    t = undefined;
  };
  onCleanup(stop);
  return {
    enter: (e, v) => {
      if (e.pointerType !== "mouse") return;
      stop();
      t = setTimeout(() => show(v), REST_MS);
    },
    leave: () => (stop(), show(null)),
  };
}

/** One mode of a palette in small: its panel with a line of text on it, and three of its code colors, on its ground. */
function Half(props: { p: Palette; shade: Shade }): JSX.Element {
  const m = () => props.p[props.shade];
  return (
    <span class="ap-half" style={{ background: m().ground }}>
      <span class="ap-loz" style={{ background: m().panel }}>
        <i style={{ background: m().text }} />
      </span>
      <span class="ap-bars">
        <i style={{ background: m().key }} />
        <i style={{ background: m().string }} />
        <i style={{ background: m().name }} />
      </span>
    </span>
  );
}

export interface Tile {
  palette: Palette;
  /** A theme of the member's own: its id, and it has a More. */
  own?: string;
}
const spokenName = (t: Tile): string => (t.own || t.palette.id === "pill" ? t.palette.name : `${t.palette.name}, ${t.palette.variants.dark} and ${t.palette.variants.light}`);

/** Every palette as a two-tone capsule and its name: Dark on the left, Light on the right, both always shown. */
export function PaletteGrid(props: {
  tiles: readonly Tile[];
  value: string;
  onPick: (id: string) => void;
  onTry: (p: Palette | null) => void;
  onMore: (id: string, act: string) => void;
  /** No room for another theme: Duplicate waits. */
  full: boolean;
  /** Not to be changed now (`acts.ts` `syncedLive`). */
  disabled?: boolean;
}): JSX.Element {
  let box: HTMLDivElement | undefined;
  const rest = tryOnMove<Palette>((p) => props.onTry(p));
  return (
    <div class="ap-tray">
      <div class="ap-grid" role="radiogroup" aria-label="Palette" ref={(el) => (box = el)} onKeyDown={(e) => walkRadios(e, box!, colsOf(box!))} onPointerLeave={() => rest.leave()}>
        <For each={props.tiles} keyed={(t) => t.palette.id}>
          {(t) => {
            const on = () => props.value === t().palette.id;
            return (
              <div class="ap-tile-w" role="none">
                <button
                  type="button"
                  class="ap-tile"
                  role="radio"
                  aria-checked={on() ? "true" : "false"}
                  aria-label={spokenName(t())}
                  tabindex={on() ? 0 : -1}
                  disabled={props.disabled}
                  onPointerEnter={(e) => rest.enter(e, t().palette)}
                  onClick={() => on() || props.onPick(t().palette.id)}
                >
                  <span class="ap-cap" aria-hidden="true">
                    <Half p={t().palette} shade="dark" />
                    <Half p={t().palette} shade="light" />
                  </span>
                  <span class="ap-tile-n">
                    <span class="ap-tile-t">{t().palette.name}</span>
                    <Show when={on()}>
                      <Ic i="i-check" class="u-ic" />
                    </Show>
                  </span>
                </button>
                <Show when={t().own}>
                  {(id) => (
                    <LMore
                      label={`More for ${t().palette.name}`}
                      items={[
                        { value: "edit", label: "Edit", icon: "i-edit" },
                        { value: "duplicate", label: "Duplicate", icon: "i-copy", disabled: props.full || props.disabled },
                        { value: "export", label: "Export", icon: "i-dl" },
                        "-",
                        { value: "delete", label: "Delete", danger: true, disabled: props.disabled },
                      ]}
                      onSelect={(act) => props.onMore(id(), act)}
                    />
                  )}
                </Show>
              </div>
            );
          }}
        </For>
      </div>
    </div>
  );
}

/** A color as it is typed: kept once the field is left or Enter is pressed; what is no color goes back. */
export function HexField(props: { label: string; value: Hex; onPick: (c: Hex) => void; muted?: boolean; id?: string }): JSX.Element {
  const take = (el: HTMLInputElement) => {
    const c = typedHex(el.value);
    el.value = c ?? props.value;
    if (c && c !== props.value) props.onPick(c);
  };
  return (
    <input
      id={props.id}
      class="u-input mono ap-hex"
      type="text"
      aria-label={props.label}
      value={props.value}
      data-auto={props.muted ? "" : undefined}
      maxlength={9}
      autocomplete="off"
      autocapitalize="off"
      autocorrect="off" spellcheck="false"
      onFocus={(e) => e.currentTarget.select()}
      onChange={(e) => take(e.currentTarget)}
      onKeyDown={(e) => {
        if (e.key === "Enter" && !e.isComposing) (e.preventDefault(), take(e.currentTarget));
        else if (e.key === "Escape" && e.currentTarget.value !== props.value) (e.preventDefault(), e.stopPropagation(), (e.currentTarget.value = props.value));
      }}
    />
  );
}

/**
 * The system's color picker under a capsule of the color. `onDrag` hears every color passed, more than once each: no
 * event says which one is taken, as WebKit fires `change` for each of them (`ColorInputType::didChooseColor`), not once
 * as the picker closes.
 */
export function ColorWell(props: { label: string; value: Hex; onDrag: (c: Hex) => void }): JSX.Element {
  const passed = (e: { currentTarget: HTMLInputElement }) => props.onDrag(e.currentTarget.value.toUpperCase());
  return (
    <span class="ap-well">
      <span class="ap-well-c" style={{ background: props.value }} aria-hidden="true" />
      <input type="color" aria-label={props.label} value={props.value.toLowerCase()} onInput={passed} onChange={passed} />
    </span>
  );
}

const MODES: ReadonlyArray<readonly [Shade, string]> = [
  ["dark", "Dark"],
  ["light", "Light"],
];

/** The member's own accent: the system's picker, a hex field, and the fill each mode draws. */
function CustomAccent(props: { value: Hex; palette: Palette; onDrag: (c: Hex) => void; onPick: (c: Hex) => void }): JSX.Element {
  return (
    <div class="ap-cust">
      <div class="ap-cust-r">
        <ColorWell label="Accent color" value={props.value} onDrag={props.onDrag} />
        <HexField label="Accent hex" value={props.value} onPick={props.onPick} />
      </div>
      <For each={MODES}>
        {([shade, name]) => {
          const got = () => accentOn(props.value, props.palette[shade], shade);
          return (
            <div class="ap-cust-m">
              <span>{name}</span>
              <Show when={got()?.moved}>
                <span class="u-chip">Adjusted</span>
              </Show>
              <span class="ap-cust-f" style={{ background: got()?.fill ?? props.palette[shade].button, color: got()?.on ?? props.palette[shade].on_button }}>
                {got()?.fill ?? props.palette[shade].button}
              </span>
            </div>
          );
        }}
      </For>
    </div>
  );
}

/** How long a color picker rests on a color before it is taken. */
const TAKEN_MS = 350;

/** The quiet accents, the monochrome button first and the member's own last; the row ends in the chosen one's name. */
export function AccentRow(props: { value: string | null; palette: Palette; shade: Shade; onPick: (accent: string | null) => void; onTry: (accent: string | null | undefined) => void; disabled?: boolean }): JSX.Element {
  let box: HTMLDivElement | undefined;
  const [open, setOpen] = createSignal(false);
  /** The color in the popover before it is taken: a drag tells the hub nothing. */
  const [held, setHeld] = createSignal<Hex | null>(null);
  const rest = tryOnMove<{ accent: string | null }>((v) => (held() ? undefined : props.onTry(v ? v.accent : undefined)));
  const custom = () => (props.value?.startsWith("#") ? props.value : null);
  const m = () => props.palette[props.shade];
  const named = () => (custom() ? "Custom" : (ACCENTS.find((a) => a.id === props.value)?.name ?? "Default"));
  // What the popover starts from: the member's own, else the accent in use, else Indigo.
  const from = (): Hex => custom() ?? ACCENTS.find((a) => a.id === (props.value ?? "indigo"))?.[props.shade].fill ?? ACCENTS[0]!.dark.fill;
  // Shown at once as the picker passes it, and taken once: when it rests, or as what holds the picker goes.
  let due: Hex | null = null;
  let t: ReturnType<typeof setTimeout> | undefined;
  const settle = () => {
    clearTimeout(t);
    const c = due;
    due = null;
    if (c !== null && c !== props.value) props.onPick(c);
  };
  const taken = () => {
    settle();
    setHeld(null);
    props.onTry(undefined);
  };
  onCleanup(() => untrack(settle));
  const show = (o: boolean) => {
    if (!o) taken();
    setOpen(o);
  };
  const drag = (c: Hex) => {
    due = c;
    clearTimeout(t);
    t = setTimeout(taken, TAKEN_MS);
    setHeld(c);
    props.onTry(c);
  };
  const take = (c: Hex) => {
    due = c;
    taken();
  };
  const body = () => <CustomAccent value={held() ?? from()} palette={props.palette} onDrag={drag} onPick={take} />;
  const cap = () => {
    const got = () => (custom() ? accentOn(custom(), m(), props.shade) : null);
    return (
      <span class="ap-acc-c" aria-hidden="true" data-own={got() ? undefined : ""} style={got() ? { background: got()!.fill, color: got()!.on } : undefined}>
        <Ic i={got() ? "i-check" : "i-plus"} class="u-ic" />
      </span>
    );
  };
  const words = () => ({ class: "ap-acc", "aria-label": custom() ? `Custom accent, ${custom()}, chosen` : "Custom accent", title: "Custom" });
  return (
    <li>
      <div class="us-row ap-acc-h">
        <LWords name="Accent" nameId="ap-acc-n" />
        <span class="us-row-e">
          <span class="us-row-v">{named()}</span>
        </span>
      </div>
      <div class="ap-accs" onPointerLeave={() => rest.leave()}>
        <div class="ap-accs-r" role="radiogroup" aria-labelledby="ap-acc-n" ref={(el) => (box = el)} onKeyDown={(e) => walkRadios(e, box!, colsOf(box!))}>
          <For each={[null, ...ACCENTS]}>
            {(a) => {
              const id = a?.id ?? null;
              const on = () => props.value === id;
              const got = () => accentOn(id, m(), props.shade);
              return (
                <button
                  type="button"
                  class="ap-acc"
                  role="radio"
                  aria-checked={on() ? "true" : "false"}
                  aria-label={a?.name ?? "Default"}
                  title={a?.name ?? "Default"}
                  // With none of these chosen (the member's own is): the first takes the Tab key.
                  tabindex={on() || (id === null && !ACCENTS.some((x) => x.id === props.value)) ? 0 : -1}
                  disabled={props.disabled}
                  onPointerEnter={(e) => rest.enter(e, { accent: id })}
                  onClick={() => on() || props.onPick(id)}
                >
                  <span class="ap-acc-c" aria-hidden="true" style={got() ? { background: got()!.fill, color: got()!.on } : { background: `linear-gradient(to right, ${m().text} 50%, ${m().float} 50%)`, color: m().ground }} data-split={id === null ? "" : undefined}>
                    <Show when={on()}>
                      <Ic i="i-check" class="u-ic" />
                    </Show>
                  </span>
                </button>
              );
            }}
          </For>
        </div>
        <Show
          when={!phone()}
          fallback={
            <>
              <button type="button" {...words()} aria-haspopup="dialog" disabled={props.disabled} onClick={() => show(true)}>
                {cap()}
              </button>
              <Sheet open={open()} title="Custom accent" class="ap-sheet" onClose={() => show(false)}>
                {body()}
              </Sheet>
            </>
          }
        >
          <Popover open={open()} onOpenChange={show}>
            <PopoverTrigger {...words()} disabled={props.disabled}>{cap()}</PopoverTrigger>
            <PopoverContent class="u-menu u-kit u-on-float ap-pop" side="bottom" align="end" sideOffset={4} collisionPadding={8} aria-label="Custom accent">
              {body()}
            </PopoverContent>
          </Popover>
        </Show>
      </div>
    </li>
  );
}

/**
 * A typeface: a row that opens a list where every choice is written in itself, with a specimen under it, as no native list
 * can. A menu beside the row, a sheet on the phone. Opening it asks for the files; until one is in, its row stands in the
 * page's own face at the same height.
 */
export function FacePicker<V extends string>(props: { name: string; value: V; faces: ReadonlyArray<Face<V>>; specimen: string; onPick: (v: V) => void; disabled?: boolean }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const now = () => props.faces.find((f) => f.value === props.value) ?? props.faces[0]!;
  const show = (o: boolean) => {
    if (o) loadFaces(props.faces);
    setOpen(o);
  };
  const take = (v: V) => {
    if (v !== props.value) props.onPick(v);
  };
  const row = () => (
    <>
      <LWords name={props.name} />
      <span class="us-row-e">
        <span class="us-row-v" style={{ "font-family": now().stack }}>
          {now().name}
        </span>
        <Ic i="i-down" class="ic s" />
      </span>
    </>
  );
  const list = () => {
    let box: HTMLDivElement | undefined;
    return (
      <div class="ap-faces" role="radiogroup" aria-label={props.name} ref={(el) => (box = el)} onKeyDown={(e) => (e.key === "Enter" ? (e.preventDefault(), show(false)) : walkRadios(e, box!, 1))}>
        <For each={props.faces}>
          {(f) => {
            const on = () => f.value === props.value;
            return (
              <button type="button" class="ap-face" role="radio" aria-checked={on() ? "true" : "false"} aria-label={f.name} tabindex={on() ? 0 : -1} onClick={(e) => (take(f.value), e.detail > 0 && show(false))}>
                <span class="ap-face-w" style={{ "font-family": f.stack }}>
                  <span class="ap-face-n">{f.name}</span>
                  <span class="ap-face-s">{props.specimen}</span>
                </span>
                <Show when={on()}>
                  <Ic i="i-check" class="u-ic" />
                </Show>
              </button>
            );
          }}
        </For>
      </div>
    );
  };
  return (
    <li>
      <Show
        when={!phone()}
        fallback={
          <>
            <button type="button" class="us-row us-long" aria-haspopup="dialog" disabled={props.disabled} onClick={() => show(true)}>
              {row()}
            </button>
            <Sheet open={open()} title={props.name} class="ap-sheet" initialFocus="[role=radio][aria-checked=true]" onClose={() => show(false)}>
              {list()}
            </Sheet>
          </>
        }
      >
        <Popover open={open()} onOpenChange={show}>
          <PopoverTrigger class="us-row us-long" disabled={props.disabled}>{row()}</PopoverTrigger>
          <PopoverContent class="u-menu u-kit u-on-float ap-pop ap-pop-faces" side="bottom" align="end" sideOffset={4} collisionPadding={8} aria-label={props.name}>
            {list()}
          </PopoverContent>
        </Popover>
      </Show>
    </li>
  );
}

/** A size over its own steps: smaller, the size now, larger. Each end turns its button off. `keys`: named on hover. */
export function SizeStep(props: { name: string; value: number; steps: readonly number[]; onPick: (v: number) => void; keys?: { less: string; more: string } }): JSX.Element {
  const at = () => props.steps.indexOf(props.value);
  const tip = (word: string, key?: string) => (key ? `${word}, ${key}` : word);
  return (
    <li>
      <div class="us-row">
        <LWords name={props.name} nameId="ap-size-n" />
        <span class="us-row-e">
          <span class="us-step" role="group" aria-labelledby="ap-size-n">
            <button type="button" class="u-ib" aria-label="Smaller" title={tip("Smaller", props.keys?.less)} disabled={at() <= 0} onClick={() => props.onPick(props.steps[at() - 1]!)}>
              <Ic i="i-minus" class="u-ic" />
            </button>
            <output class="ap-step-n" aria-live="polite">{`${props.value}%`}</output>
            <button type="button" class="u-ib" aria-label="Larger" title={tip("Larger", props.keys?.more)} disabled={at() >= props.steps.length - 1} onClick={() => props.onPick(props.steps[at() + 1]!)}>
              <Ic i="i-plus" class="u-ic" />
            </button>
          </span>
        </span>
      </div>
    </li>
  );
}
