// The Customize panel (wiki `architecture/sidebar-pages/customizable-and-editable-views/panel`): a View's settings, in its
// block's groups (Show, Layout, Badge), and its last versions, with `Describe a change` at the foot. From 960px of window it
// stands beside the View, its edge dragged; narrower, and on a phone, it is a sheet over the View's foot at one of two
// heights: Compact (its head and foot, the View standing above it) and Half (the View running on under it, not laid out
// again). Neither is a dialog: the View stays live, nothing is dimmed and nothing is made inert.
//
// It is drawn beside the View's page, never in it (`ViewScreen.tsx`), so the View's frame is the same element however the
// panel opens, closes or is dragged. A setting is drawn as pressed and saved at once (`customize.ts`): a value the View
// does not hear (its block is not `live`) reloads its frame where it was scrolled to.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Btn, IconBtn } from "../kit/Button";
import { Field, Seg, Toggle, fieldId } from "../kit/Field";
import { Menu } from "../kit/Menu";
import { Search } from "../kit/Search";
import { Skeleton } from "../kit/States";
import { dismissToast, toast } from "../kit/Toast";
import { sheetDrag, type SheetEl } from "../kit/sheetDrag";
import { beforeLeave, hashOf, previousPlace, withoutPanel, type Place } from "../route";
import { announce } from "../shell/Announcer";
import { appLocked } from "../shell/appLockState";
import { shieldHolder } from "../shell/dragShield";
import { isImeComposing } from "../kit/ime";
import { hasBlockingDialog } from "../shell/newShortcut";
import { plainWords } from "../shell/refusals";
import { send, the } from "../sync";
import { Ic, now } from "../ui";
import type { Block, Control } from "../sidebar-pages/customize";
import { chosen } from "../sidebar-pages/customize";
import { revertView } from "./commands";
import { versionName } from "./HistorySheet";
import { titleOf, whenWords, type ViewRow } from "./model";
import {
  PANEL_LEAST,
  changed,
  customOf,
  groupsIn,
  makeSettings,
  movedTo,
  numberIn,
  optionName,
  panelMost,
  panelWidth,
  plainLabel,
  shownOptions,
  stepOf,
  toggled,
  valueOf,
  widthAfter,
  widthAt,
  type Choices,
  type Sent,
  type Settings,
  type SettingsChange,
} from "./customize";
import "./customize.css";
import "../i18n/catalogs/en/views";
import "../i18n/catalogs/en/viewRows";
import { t } from "../i18n/t";

/**
 * A View's settings changed for everyone who sees it, over none made since they were read. Refused for a change made
 * meanwhile (another device's, an agent's) or a version that has them no more: said as what happened, not in the hub's words.
 */
async function customizeView(page: string, change: SettingsChange): Promise<Sent> {
  const failed = t("views.customize.notSaved");
  try {
    const a = (await send("sidebar_page.customize", { page, ...change }).answer) as { ok: boolean; reason?: unknown; rejected?: { why?: unknown } };
    if (a.ok) return { ok: true };
    const reason = typeof a.reason === "string" ? a.reason : "";
    // Told by its kind, never its words: the only conflict there is for it is another change taken first.
    if (a.rejected?.why === "conflict") return { ok: false, why: t("views.customize.changedElsewhere"), conflict: true };
    if (/this View has no setting|the setting `/.test(reason)) return { ok: false, why: t("views.update.thisViewJustChangedTryAgain") };
    return { ok: false, why: plainWords(reason, failed) };
  } catch {
    return { ok: false, why: failed };
  }
}

/** The one toast a View's settings have: a Reset's Undo gives way to a refusal, and goes with the next change, which it is no Undo for. */
const SAID = "view-settings";

/** Each View's settings with the changes on their way: kept past its screen, so one still out as it is left is still followed. */
const kept = new Map<string, Settings>();
export function settingsFor(page: string): Settings {
  const had = kept.get(page);
  if (had) return had;
  const made = makeSettings({
    row: () => customOf(the().row("sidebar_page", page) as Record<string, unknown> | null | undefined),
    send: (change) => customizeView(page, change),
    refused: (why) => void toast({ id: SAID, text: why || t("views.customize.notSaved"), tone: "fault" }),
  });
  kept.set(page, made);
  return made;
}

/** The panel's id, for the button that opens it. */
export const PANEL_ID = "vw-customize";

export type Detent = "compact" | "half";
/** Under this many letters in all, two or three options stand side by side; past it they are a menu. */
const SEG_LETTERS = 22;
/** From this many options a list has a field to find one in. */
const FIND_FROM = 9;
/** How long a text waits for the next letter before it is saved. */
const TYPED_MS = 600;

export interface CustomizePanelProps {
  view: ViewRow;
  /** The live version's settings; null for a View with none, undefined while its page is read. */
  block: Block | null | undefined;
  settings: Settings;
  form: "side" | "sheet";
  /** The room it shares with the View, and its width beside it: dragged, null for its own again. */
  host: number;
  width: number;
  onWidth: (width: number | null, done: boolean) => void;
  /** Reads the values a setting may be chosen from in the View's own data; null for a source not to be read now. */
  read: (from: NonNullable<Control["from"]>) => Promise<string[] | null>;
  /** Several members see the View: whose its settings are is said. */
  shared: boolean;
  onDescribe: () => void;
  onVersions: () => void;
  /** Whether it is being closed outright now (`onClose`, the bar's own button), so its guard asks for no step first. */
  closing: () => boolean;
  onClose: () => void;
}

export function CustomizePanel(props: CustomizePanelProps): JSX.Element {
  let el: HTMLElement | undefined;
  const sheet = () => props.form === "sheet";
  const controls = createMemo(() => props.block?.controls ?? []);
  const values = createMemo(() => chosen(controls(), props.settings.values(customOf(props.view))));
  const custom = createMemo(() => changed(controls(), values()));
  const versions = createMemo(() => [...props.view.versions].sort((a, b) => b.version - a.version));

  // A View with settings opens at Half, one with none at Compact: known once its page is read, unless it was moved since.
  const [moved, setMoved] = createSignal<Detent | null>(null, { ownedWrite: true });
  const detent = (): Detent => moved() ?? (controls().length ? "half" : "compact");
  const step = (to: Detent) => {
    setMoved(to);
    // Compact, what is under its head is out of reach: a focus in it goes to the head.
    if (to === "compact" && el?.querySelector(".vwc-b")?.contains(document.activeElement)) el.querySelector<HTMLElement>(".vwc-t")?.focus({ preventScroll: true });
  };
  /** A pull down, Escape and Back: Half to Compact, Compact to closed; beside the View, closed. */
  const down = () => (sheet() && detent() === "half" ? step("compact") : props.onClose());

  // Back is a way down too: held at Half, which goes to Compact in its place. Any other place is gone to, the View at a
  // route of its own (a link to it) too: Back goes to the entry it was opened over, or to the View as it is now.
  const under = previousPlace();
  onCleanup(
    beforeLeave((next, from) => {
      if (props.closing() || !untrack(sheet) || untrack(detent) !== "half") return true;
      if (from.screen.kind !== "view" || !from.screen.customize) return true;
      const same = (p: Place | null) => !!p && hashOf(p) === hashOf(next);
      const view = untrack(() => props.view);
      const here = next.screen.kind === "view" && next.screen.slug === view.slug && next.project === (view.project ?? null);
      if (!here || !(same(under) || same(withoutPanel(from)))) return true;
      step("compact");
      return false;
    }),
  );
  onSettled(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || isImeComposing(e) || appLocked() || hasBlockingDialog(document)) return;
      // A menu, a toast or a screen of its own has its own Escape; the View's frame keeps the keys pressed in it.
      const at = e.target instanceof Element ? e.target : null;
      if (at && at !== document.body && !at.closest(".main.vw-host")) return;
      if (at?.closest("[popover], [role=menu], [role=listbox], [role=dialog]")) return;
      e.preventDefault();
      down();
    };
    document.addEventListener("keydown", key);
    return () => document.removeEventListener("keydown", key);
  });

  // The focus starts on its first control, never a field that would bring a finger's keys up over what it is about; on its
  // name while the View's settings are not read yet, and moved on from there alone once they are.
  let waited = false;
  createEffect(() => props.block !== undefined, (known) => {
    const frame = requestAnimationFrame(() => {
      const title = el?.querySelector<HTMLElement>(".vwc-t");
      const at = document.activeElement;
      if (waited && at !== title && at !== document.body) return;
      waited = true;
      if (!known) return title?.focus({ preventScroll: true });
      const first = [...(el?.querySelectorAll<HTMLElement>(".vwc-b :is(button, input, [tabindex='0']):not([disabled], [tabindex='-1'])") ?? [])].find((x) => x.getClientRects().length > 0 && !x.closest("[inert]"));
      (first && !first.matches("input") ? first : title)?.focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(frame);
  });

  // The sheet under a finger, by the kit's own drag: Half pulled down goes to Compact, Compact to gone, and up to Half.
  createEffect(sheet, (on) => {
    if (!on || !el) return;
    const at = el;
    return sheetDrag(at as unknown as SheetEl, {
      onDismiss: () => props.onClose(),
      scrim: () => null,
      stops: () => {
        const all = at.parentElement?.getBoundingClientRect().height ?? 0;
        const css = getComputedStyle(at);
        const px = (name: string) => Number.parseFloat(css.getPropertyValue(name)) || 0;
        const [half, compact] = [(all * (px("--vwc-half") || 56)) / 100, at.querySelector(".vwc-h")!.getBoundingClientRect().height + at.querySelector(".vwc-f")!.getBoundingClientRect().height + at.querySelector(".vwc-grab")!.getBoundingClientRect().height];
        const gap = Math.max(0, Math.round(half - compact));
        return untrack(detent) === "half" ? { taller: 0, shorter: gap } : { taller: gap, shorter: 0 };
      },
      onStop: (to) => {
        step(to === "taller" ? "half" : "compact");
        // At its new height before the drag lets go of it.
        flush();
      },
    });
  });

  const [undoing, setUndoing] = createSignal(false);
  /** The live version undone: the one before it published again, as a revert in History does. */
  const undo = async () => {
    const to = versions()[1]?.version;
    if (!to || undoing()) return;
    setUndoing(true);
    const done = await revertView(props.view.id, to);
    setUndoing(false);
    toast(done.ok ? { text: t("views.history.revertedToVVersion", { version: String(to) }) } : { text: done.why, tone: "fault" });
  };
  const set = (c: Control, value: unknown) => {
    dismissToast(SAID);
    props.settings.set(c, value);
  };
  const reset = () => {
    const back = props.settings.reset(controls());
    toast({ id: SAID, text: t("views.customize.resetDone"), actions: [{ label: t("common.undo"), undo: true, run: back }] });
    // The button goes with what it put back: the focus stays in the panel.
    requestAnimationFrame(() => el?.isConnected && !el.contains(document.activeElement) && el.querySelector<HTMLElement>(".vwc-t")?.focus({ preventScroll: true }));
  };
  /** Where the View is from, and whose its settings are: seen before one is changed. */
  const about = () => {
    const from = props.view.origin?.state === "built_in" ? props.view.origin : null;
    const shared = props.shared ? (props.view.project ? t("views.customize.sharedProject") : t("views.customize.sharedWorkspace")) : "";
    return { from: from ? t("views.customize.builtIn", { version: from.template_version }) : "", shared };
  };
  const GROUP = { show: () => t("views.customize.show"), layout: () => t("views.customize.layout"), badge: () => t("views.customize.badge") };

  return (
    <aside
      ref={(e: HTMLElement) => (el = e)}
      id={PANEL_ID}
      class="vwc u-kit u-on-panel"
      aria-label={t("views.customize.titled", { title: titleOf(props.view) })}
      data-form={props.form}
      data-detent={sheet() ? detent() : undefined}
    >
      <Show when={sheet()} fallback={<Edge host={props.host} width={props.width} onWidth={props.onWidth} />}>
        <button type="button" class="vwc-grab" aria-label={detent() === "half" ? t("views.customize.less") : t("views.customize.more")} onClick={() => el?.dataset.settled === undefined && step(detent() === "half" ? "compact" : "half")} />
      </Show>
      <header class="vwc-h">
        <h2 class="vwc-t" tabindex={-1}>
          {t("views.customize.customize")}
        </h2>
        <Show when={about().from || about().shared}>
          <span class="vwc-lin">
            <span>{about().from}</span>
            <span class="vwc-who">{[about().from && " · ", about().shared].filter(() => !!about().shared).join("")}</span>
          </span>
        </Show>
        <IconBtn icon="i-x" class="vwc-x" label={t("common.close")} onClick={() => props.onClose()} />
      </header>
      <div class="vwc-b" inert={sheet() && detent() === "compact" ? true : undefined}>
        <Show when={props.block !== undefined} fallback={<Skeleton lines={4} />}>
          <For each={groupsIn(controls())} keyed={(g) => g.at}>
            {(g) => (
              <section class="vwc-g" aria-labelledby={`vwc-g-${g().at}`}>
                <h3 id={`vwc-g-${g().at}`}>{GROUP[g().at]()}</h3>
                <For each={g().controls} keyed={(c) => `${c.id} ${c.type}`}>
                  {(c) => <Setting control={c()} value={valueOf(c(), values())} onSet={(v) => set(c(), v)} read={props.read} />}
                </For>
              </section>
            )}
          </For>
          <Show when={custom()}>
            <div class="vwc-end">
              <Btn class="vwc-reset" onClick={reset}>
                {t("views.customize.reset")}
              </Btn>
            </div>
          </Show>
        </Show>
        <Show when={versions().length}>
          <section class="vwc-g vwc-vs" aria-labelledby="vwc-g-changes">
            <h3 id="vwc-g-changes">{t("views.change.changes")}</h3>
            <ul>
              <For each={versions().slice(0, 3)} keyed={(v) => v.version}>
                {(v, i) => (
                  <li class="vwc-row vwc-v">
                    <span class="vwc-vn">{`v${v().version}`}</span>
                    <bdi class="vwc-vw">{plainLabel(versionName(v()))}</bdi>
                    {/* Its place is the row's, whichever way its own words read. */}
                    <span class="vwc-va">
                      <bdi>{whenWords(v().at, now())}</bdi>
                    </span>
                    <Show when={i() === 0 && versions().length > 1}>
                      <Btn class="vwc-undo" disabled={undoing()} aria-busy={undoing() ? "true" : undefined} aria-label={t("views.customize.undoTo", { version: String(versions()[1]!.version) })} onClick={() => void undo()}>
                        {t("common.undo")}
                      </Btn>
                    </Show>
                  </li>
                )}
              </For>
            </ul>
            <button type="button" class="vwc-row vwc-open" onClick={() => props.onVersions()}>
              <span class="vwc-l">{t("views.customize.allVersions")}</span>
              <Ic i="i-chev" class="u-ic vwc-c" />
            </button>
          </section>
        </Show>
      </div>
      <footer class="vwc-f">
        <Btn icon="i-compose" wide onClick={() => props.onDescribe()}>
          {t("views.customize.describe")}
        </Btn>
      </footer>
    </aside>
  );
}

// ------------------------------------------------------------------------------------------------ its edge

/** The panel's edge beside the View: dragged, moved with the arrow keys, and back to its own width with Home or a double press. */
function Edge(props: Pick<CustomizePanelProps, "host" | "width" | "onWidth">): JSX.Element {
  let el: HTMLDivElement | undefined;
  const shield = shieldHolder();
  onCleanup(() => shield(false));
  let drag: { id: number; x0: number; moved: boolean } | null = null;
  const rtl = () => !!el && getComputedStyle(el).direction === "rtl";
  const to = (x: number, done: boolean) => {
    const b = el?.closest(".vw-host")?.getBoundingClientRect();
    if (b) props.onWidth(widthAt(x, b.left, b.width, rtl()), done);
  };
  const end = (e: PointerEvent) => {
    if (!drag || e.pointerId !== drag.id) return;
    const was = drag;
    drag = null;
    shield(false);
    el?.removeAttribute("data-dragging");
    if (was.moved) to(e.clientX, true);
  };
  return (
    <div
      ref={(e: HTMLDivElement) => (el = e)}
      class="vwc-edge"
      role="separator"
      tabindex="0"
      aria-orientation="vertical"
      aria-label={t("views.customize.resize")}
      aria-valuemin={PANEL_LEAST}
      aria-valuemax={panelMost(props.host)}
      aria-valuenow={props.width}
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        try {
          el?.setPointerCapture(e.pointerId);
        } catch {
          // Nothing held: the shield keeps the moves coming here.
        }
        drag = { id: e.pointerId, x0: e.clientX, moved: false };
      }}
      onPointerMove={(e) => {
        if (!drag || e.pointerId !== drag.id) return;
        if (!drag.moved && Math.abs(e.clientX - drag.x0) < 3) return;
        if (!drag.moved) {
          drag.moved = true;
          shield(true);
          el?.setAttribute("data-dragging", "");
        }
        to(e.clientX, false);
      }}
      onPointerUp={end}
      onPointerCancel={end}
      onDblClick={() => props.onWidth(null, true)}
      onKeyDown={(e) => {
        const next = widthAfter(props.width, e.key, e.shiftKey, rtl());
        if (next === null || !props.host) return;
        e.preventDefault();
        props.onWidth(e.key === "Home" ? null : panelWidth(props.host, next), true);
      }}
    />
  );
}

// ------------------------------------------------------------------------------------------------ one setting

interface SettingProps {
  control: Control;
  value: unknown;
  onSet: (value: unknown) => void;
  read: CustomizePanelProps["read"];
}

function Setting(props: SettingProps): JSX.Element {
  const label = () => plainLabel(props.control.label, props.control.id.replace(/_/g, " "));
  // What a setting's own rows are drawn by is its type, which its key holds (a version that changes it draws a new one).
  switch (untrack(() => props.control.type)) {
    case "toggle":
      return <Toggle class="vwc-row vwc-tog" label={label()} checked={props.value === true} onChange={(on) => props.onSet(on)} />;
    case "number":
      return <NumberSetting {...props} label={label()} />;
    case "text":
      return <TextSetting {...props} label={label()} />;
    case "choice":
      return <ChoiceSetting {...props} label={label()} />;
    default:
      return <SetSetting {...props} label={label()} />;
  }
}

/** The options a setting reads from the View's data: read as it is drawn, and again on `again`. Written ones are there at once. */
function useChoices(props: SettingProps): { choices: Accessor<Choices>; again: () => void } {
  const [choices, setChoices] = createSignal<Choices>({ state: "loading" }, { ownedWrite: true });
  let asked = 0;
  onCleanup(() => void asked++);
  const load = (from: Control["from"]) => {
    const mine = ++asked;
    if (!from) return void setChoices({ state: "ready", values: [] });
    setChoices({ state: "loading" });
    props.read(from).then(
      (values) => void (mine === asked && setChoices(values ? { state: "ready", values } : { state: "unavailable" })),
      () => void (mine === asked && setChoices({ state: "unavailable" })),
    );
  };
  createEffect(
    () => JSON.stringify(props.control.from ?? null),
    (from) => load(JSON.parse(from) as Control["from"]),
  );
  return { choices, again: () => load(untrack(() => props.control.from)) };
}

/** What a setting with nothing to choose from says in its value's place; null when there is something. */
const noChoice = (c: Control, choices: Choices, options: readonly string[]): string | null =>
  c.options || options.length ? null : choices.state === "loading" ? t("common.loading") : choices.state === "unavailable" ? t("views.sources.unavailable") : t("views.customize.noOptions");

/** A setting that cannot be chosen now: its name, and why in a word; one whose source did not answer is asked again. */
function NoChoice(props: { label: string; why: string; again?: () => void }): JSX.Element {
  return (
    <div class="vwc-row">
      <span class="vwc-l">{props.label}</span>
      <span class="vwc-val" role="status">
        {props.why}
      </span>
      <Show when={props.again}>
        <IconBtn icon="i-loop" class="vwc-again" label={t("views.customize.readAgain", { label: props.label })} tip={t("views.pinned.tryAgain")} onClick={() => props.again?.()} />
      </Show>
    </div>
  );
}

function ChoiceSetting(props: SettingProps & { label: string }): JSX.Element {
  const { choices, again } = useChoices(props);
  const options = createMemo(() => shownOptions(props.control, choices(), props.value));
  const nameOf = (v: string) => (v === "" ? t("views.list.all") : optionName(props.control, v));
  const value = () => (typeof props.value === "string" ? props.value : "");
  const beside = () => {
    const names = options().map(nameOf);
    return !!props.control.options && names.length > 1 && names.length <= 3 && names.reduce((n, x) => n + Array.from(x).length, 0) <= SEG_LETTERS;
  };
  // An option from data may be let go of for the default, which may be none of them ("": all).
  const rows = () => (props.control.from && !options().includes(String(props.control.default)) ? [String(props.control.default), ...options()] : options());
  const none = () => noChoice(props.control, choices(), options());
  return (
    <Show when={!none()} fallback={<NoChoice label={props.label} why={none() ?? ""} again={choices().state === "unavailable" ? again : undefined} />}>
      <div class="vwc-row">
        <span class="vwc-l">{props.label}</span>
        <Show
          when={beside()}
          fallback={
            <Menu
              label={`${props.label}${t("common.kit.comma")}${nameOf(value())}`}
              triggerClass="vwc-pick"
              trigger={
                <>
                  <span>{nameOf(value())}</span>
                  <Ic i="i-down" class="u-ic" />
                </>
              }
              items={rows().map((v, i) => ({ value: String(i), label: nameOf(v), checked: v === value() }))}
              onSelect={(i) => props.onSet(rows()[Number(i)])}
              align="end"
            />
          }
        >
          <Seg label={props.label} value={value()} options={options().map((v) => ({ value: v, name: nameOf(v) }))} onChange={(v) => props.onSet(v)} />
        </Show>
      </div>
    </Show>
  );
}

function SetSetting(props: SettingProps & { label: string }): JSX.Element {
  const id = fieldId("vwc-s");
  const { choices, again } = useChoices(props);
  const [open, setOpen] = createSignal(false);
  const [typed, setTyped] = createSignal("");
  const value = () => (Array.isArray(props.value) ? (props.value as string[]) : []);
  const options = createMemo(() => shownOptions(props.control, choices(), value()));
  const none = () => noChoice(props.control, choices(), options());
  const data = () => !!props.control.from;
  /** None chosen from data is every one (the settings contract); from a list written out, none. */
  const said = () => {
    const names = value().map((v) => optionName(props.control, v));
    if (!names.length) return data() ? t("views.list.all") : t("views.about.none");
    return !data() && names.length === options().length ? t("views.list.all") : names.join(t("views.list.join"));
  };
  const finding = () => options().length >= FIND_FROM;
  const shown = createMemo(() => {
    const q = finding() ? typed().trim().toLocaleLowerCase() : "";
    return q ? options().filter((v) => optionName(props.control, v).toLocaleLowerCase().includes(q)) : options();
  });
  const ordered = () => props.control.order === true;
  let list: HTMLUListElement | undefined;
  const move = (v: string, to: number, back?: "up" | "down") => {
    const at = value().indexOf(v);
    const next = movedTo(value(), at, to);
    if (next.indexOf(v) === at) return;
    props.onSet(next);
    announce(t("viewRows.slot.moved", { title: optionName(props.control, v), at: String(next.indexOf(v) + 1), total: String(next.length) }));
    // The row goes with its option: the button pressed keeps the focus.
    if (back) requestAnimationFrame(() => list?.querySelector<HTMLElement>(`[data-option="${CSS.escape(v)}"] [data-move="${back}"]`)?.focus({ preventScroll: true }));
  };

  // A row lifted by its grip: where it would land, by the middles of the chosen ones. Put there as it is let go.
  const [lift, setLift] = createSignal<{ v: string; to: number } | null>(null);
  const grip = (v: string) => (e: PointerEvent) => {
    if (e.button !== 0 || value().length < 2) return;
    e.preventDefault();
    const handle = e.currentTarget as HTMLElement;
    try {
      handle.setPointerCapture(e.pointerId);
    } catch {
      // Not held: the moves over the list still come here.
    }
    const on = (m: PointerEvent) => {
      if (m.pointerId !== e.pointerId) return;
      const rows = [...(list?.querySelectorAll<HTMLElement>("[data-option][data-on]") ?? [])].filter((r) => r.dataset.option !== v);
      setLift({ v, to: rows.filter((r) => m.clientY > r.getBoundingClientRect().top + r.offsetHeight / 2).length });
    };
    const off = (m: PointerEvent) => {
      if (m.pointerId !== e.pointerId) return;
      handle.removeEventListener("pointermove", on);
      handle.removeEventListener("pointerup", off);
      handle.removeEventListener("pointercancel", off);
      const at = untrack(lift);
      setLift(null);
      if (m.type === "pointerup" && at) move(v, at.to);
    };
    handle.addEventListener("pointermove", on);
    handle.addEventListener("pointerup", off);
    handle.addEventListener("pointercancel", off);
  };
  /** Where the lifted row's line is drawn: over the row it would push down, or under the last. */
  const landing = (v: string): "before" | "after" | undefined => {
    const l = lift();
    if (!l || l.v === v || !value().includes(v)) return undefined;
    const rest = value().filter((x) => x !== l.v);
    if (value().indexOf(l.v) === l.to) return undefined;
    return rest[l.to] === v ? "before" : l.to === rest.length && rest.at(-1) === v ? "after" : undefined;
  };

  return (
    <Show when={!none()} fallback={<NoChoice label={props.label} why={none() ?? ""} again={choices().state === "unavailable" ? again : undefined} />}>
      <button type="button" class="vwc-row vwc-open" aria-expanded={open() ? "true" : "false"} aria-controls={open() ? id : undefined} onClick={() => (setOpen(!open()), setTyped(""))}>
        <span class="vwc-l">
          {props.label}
          <span class="u-sr">{t("common.kit.comma")}</span>
        </span>
        <bdi class="vwc-val">{said()}</bdi>
        <Ic i="i-down" class="u-ic vwc-c" />
      </button>
      <Show when={open()}>
        <div id={id} class="vwc-set" role="group" aria-label={props.label}>
          <Show when={finding()}>
            <Search value={typed()} onInput={setTyped} label={t("views.customize.find", { label: props.label })} controls={`${id}-l`} />
          </Show>
          <ul id={`${id}-l`} ref={(e: HTMLUListElement) => (list = e)}>
            <Show when={data() && !typed().trim()}>
              <li class="vwc-opt">
                <Check name={t("views.list.all")} on={!value().length} onPress={() => props.onSet([])} />
              </li>
            </Show>
            <For each={shown()} keyed={(v) => v} fallback={<li class="vwc-none">{t("views.customize.noneFound")}</li>}>
              {(v) => {
                const on = () => value().includes(v());
                const at = () => value().indexOf(v());
                return (
                  <li class="vwc-opt" data-option={v()} data-on={on() ? "" : undefined} data-lifted={lift()?.v === v() ? "" : undefined} data-land={landing(v())}>
                    <Check name={optionName(props.control, v())} on={on()} onPress={() => props.onSet(toggled(props.control, value(), v()))} />
                    <Show when={ordered() && on() && !typed().trim() && value().length > 1}>
                      <IconBtn icon="i-up" label={t("views.customize.moveUp", { name: optionName(props.control, v()) })} tip={t("views.list.moveUp")} aria-disabled={at() === 0 ? "true" : undefined} class="vwc-mv" ref={(b) => (b.dataset.move = "up")} onClick={() => move(v(), at() - 1, "up")} />
                      <IconBtn icon="i-arrow-d" label={t("views.customize.moveDown", { name: optionName(props.control, v()) })} tip={t("views.list.moveDown")} aria-disabled={at() === value().length - 1 ? "true" : undefined} class="vwc-mv" ref={(b) => (b.dataset.move = "down")} onClick={() => move(v(), at() + 1, "down")} />
                      <span class="vwc-grip" aria-hidden="true" data-no-sheet-drag="" onPointerDown={grip(v())}>
                        <Ic i="i-grip" class="u-ic" />
                      </span>
                    </Show>
                  </li>
                );
              }}
            </For>
          </ul>
        </div>
      </Show>
    </Show>
  );
}

function Check(props: { name: string; on: boolean; onPress: () => void }): JSX.Element {
  return (
    <button type="button" class="vwc-ck" role="checkbox" aria-checked={props.on ? "true" : "false"} onClick={() => props.onPress()}>
      <span class="vwc-tick" aria-hidden="true">
        <Show when={props.on}>
          <Ic i="i-check" class="u-ic" />
        </Show>
      </span>
      <bdi>{props.name}</bdi>
    </button>
  );
}

function NumberSetting(props: SettingProps & { label: string }): JSX.Element {
  let input: HTMLInputElement | undefined;
  /** Whether what is in the field was typed since it was last taken: else it shows what the setting is, focused or not. */
  let typing = false;
  const value = () => (typeof props.value === "number" ? props.value : 0);
  const unit = () => (props.control.unit ? plainLabel(props.control.unit) : "");
  const put = (n: number) => {
    const next = numberIn(props.control, n);
    typing = false;
    // What was typed is what was taken: held to its bounds, or as it was.
    if (input) input.value = String(next ?? value());
    if (next !== null && next !== value()) props.onSet(next);
  };
  const read = () => (!input || input.value.trim() === "" ? Number.NaN : Number(input.value.replace(",", ".")));
  /** A step from what the field shows: a number typed and not taken yet too. */
  const by = (dir: 1 | -1) => put((numberIn(props.control, read()) ?? value()) + dir * stepOf(props.control));
  const typed = () => void (typing && put(read()));
  // Changed elsewhere, or put back by a refusal: shown, unless it is being typed in.
  createEffect(value, (n) => void (input && !typing && (input.value = String(n))));
  return (
    <div class="vwc-row" role="group" aria-label={props.label}>
      <span class="vwc-l">{props.label}</span>
      <span class="vwc-num">
        <IconBtn icon="i-minus" label={t("views.customize.fewer", { label: props.label })} tip={t("views.customize.decrease")} aria-disabled={value() <= (props.control.min ?? -Infinity) ? "true" : undefined} onClick={() => by(-1)} />
        <input
          ref={(e: HTMLInputElement) => ((input = e), (e.value = String(untrack(value))))}
          class="vwc-num-i"
          type="text"
          inputmode={(props.control.min ?? -1) < 0 ? "text" : "decimal"}
          role="spinbutton"
          aria-label={[props.label, unit()].filter(Boolean).join(t("common.kit.comma"))}
          aria-valuenow={value()}
          aria-valuemin={props.control.min}
          aria-valuemax={props.control.max}
          autocomplete="off"
          size={Math.max(2, String(value()).length)}
          onInput={() => (typing = true)}
          onBlur={typed}
          onKeyDown={(e) => {
            if (isImeComposing(e)) return;
            if (e.key === "Enter") return void typed();
            if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
            e.preventDefault();
            by(e.key === "ArrowUp" ? 1 : -1);
          }}
        />
        <Show when={unit()}>
          <bdi class="vwc-unit">{unit()}</bdi>
        </Show>
        <IconBtn icon="i-plus" label={t("views.customize.greater", { label: props.label })} tip={t("views.customize.increase")} aria-disabled={value() >= (props.control.max ?? Infinity) ? "true" : undefined} onClick={() => by(1)} />
      </span>
    </div>
  );
}

function TextSetting(props: SettingProps & { label: string }): JSX.Element {
  const value = () => (typeof props.value === "string" ? props.value : "");
  // What was typed here since it was last saved, over what is kept. Saved, the field shows what is kept again: the change
  // is drawn there at once, and one refused, or another's, is seen with the focus still in it.
  const [typed, setTyped] = createSignal<string | null>(null, { ownedWrite: true });
  let words: string | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const save = () => {
    clearTimeout(timer);
    timer = undefined;
    const now = words;
    words = null;
    if (now !== null && now !== untrack(value)) props.onSet(now);
    setTyped(null);
  };
  // Closed, or left for another screen, with a letter just typed: saved as it stands.
  onCleanup(save);
  return (
    <div class="vwc-text" onFocusOut={save}>
      <Field
        label={props.label}
        value={typed() ?? value()}
        onInput={(v) => {
          words = v;
          setTyped(v);
          clearTimeout(timer);
          timer = setTimeout(save, TYPED_MS);
        }}
      />
    </div>
  );
}
