// Where a new thread starts, switched in place (New thread, New discussion): a pill beside the title names it (Home, or
// the project with its icon) and opens the list. Desktop: a popover under the pill with a search field, Home, then the
// projects, walked with the arrow keys; Cmd+J (Ctrl+J) opens and closes it from anywhere on the screen. Phone: the
// `Start in` sheet from the foot, the same search and list. Picking another place moves what is typed (its words, its
// files, its citations, whether it was spoken) to the new place's draft (`transferDraft`) and opens it there, in place
// of this screen.

import "../design/new-start.css";
import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/solid/popover";
import "../i18n/catalogs/en/shell";
import { t } from "../i18n/t";
import { isImeComposing } from "../kit/ime";
import { go, phone } from "../route";
import { useModel } from "../model";
import { Ic, ProjectIcon, str } from "../ui";
import { Kbd } from "../kit/Button";
import { Sheet } from "../kit/Sheet";
import { hasDraft, newDraftKey, transferDraft } from "../drafts";
import { toast } from "../kit/Toast";
import { hapticTick } from "../platform/haptics";
import { mayAutoFocusPointer } from "../thread/Composer";
import { startPlaces } from "./newTarget";
import type { StartPlace } from "./newTarget";
import { pillFocus } from "./pickerFocus";

export { startPlaces };
export type { StartPlace };

/** The shortcut's modifier as this device writes it. */
const modKey = () => (typeof navigator !== "undefined" && /Mac|iPhone|iPad|iPod/i.test(navigator.platform || navigator.userAgent) ? "\u2318" : "Ctrl");

/** The list's search, and the frame it is drawn in: the popover, the phone's sheet. */
const FIELD = ".ntp .ntp-s input";
const FRAME = ".ntp.ntp-pop, .ntp-sheet";

/**
 * Moves to a new thread in `to`, taking the draft along when `to` holds none of its own. Where `to` already has one,
 * the words stay where they were typed, and a toast says where (Minor 15).
 */
export function switchStart(from: string | null, to: string | null, fromName = t("common.home")): void {
  if (from === to) return;
  const moved = transferDraft(newDraftKey(from), newDraftKey(to));
  if (!moved && hasDraft(newDraftKey(from)) && hasDraft(newDraftKey(to))) toast(t("shell.pick.draftKept", { place: fromName }));
  go({ project: to, screen: { kind: "new" } }, { replace: true });
}

/** A place's mark, Home's too: one tile, so every name starts on the same line (`.ntp-lead`, design/in-app.css). */
function Lead(props: { p: StartPlace }): JSX.Element {
  return (
    <span class="ntp-lead" aria-hidden="true">
      <Show when={props.p.id} fallback={<Ic i="i-home" class="ic s" />}>
        <ProjectIcon name={props.p.name} icon={props.p.icon} class="ntp-pic" />
      </Show>
    </span>
  );
}

/**
 * After a pick with a mouse the new composer takes the focus, as on any new thread. Under a finger it never does (its
 * keyboard would rise over the screen), so the new pill takes it, as the Inbox's does.
 */
const toPill = pillFocus(".th.fresh .ntp-pill", ".ntp, .u-sheet");

/** `quiet`: on a phone, the words of the head's state line, `Start in` and the place, with no fill until pressed (`design/in-app.css`). */
export function NewTargetPicker(props: { project: string | null; quiet?: boolean }): JSX.Element {
  const m = useModel();
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  // Whether the shortcut opened it: a keyboard is at hand then, whatever the screen's pointer. Until it closes.
  const [byKey, setByKey] = createSignal(false, { ownedWrite: true });
  const [query, setQuery] = createSignal("", { ownedWrite: true });
  const [at, setAt] = createSignal(0, { ownedWrite: true });
  const here = createMemo<StartPlace>(() => {
    const p = m.projects().find((x) => str(x.id) === props.project);
    return p ? { id: str(p.id), name: str(p.name) || t("common.project"), icon: p.icon } : { id: null, name: t("common.home") };
  });
  const options = createMemo(() => startPlaces(m.projects(), query()));
  /** An option brought into sight, no further than it takes; the first with its group's name over it. */
  const reveal = (i: number) => {
    if (i === 0) document.querySelector<HTMLElement>(".ntp .ntp-l")?.scrollTo({ top: 0 });
    else document.querySelector<HTMLElement>(`.ntp .ntp-l [data-i="${i}"]`)?.scrollIntoView({ block: "nearest" });
  };
  /**
   * Whether the search takes the focus as the list opens: opened by the shortcut, or under a mouse. Under a finger the
   * list's own frame has it (`"content"`), so no keyboard slides up over the projects; a tap on the search still does.
   */
  const toField = () => byKey() || (!phone() && mayAutoFocusPointer());
  // The place in force under the keyboard, and in sight, each time the list opens, whatever was searched for before.
  createEffect(open, (o) => {
    if (!o) return void setByKey(false);
    const field = toField();
    setQuery("");
    const i = Math.max(0, startPlaces(m.projects(), "").findIndex((p) => p.id === props.project));
    setAt(i);
    requestAnimationFrame(() => {
      if (field) document.querySelector<HTMLInputElement>(FIELD)?.focus();
      reveal(i);
    });
  });
  // A search starts again at the top, and in sight there however far down the list was: set as it is typed, never by an
  // effect on the words, which would also run as opening clears them and move the highlight off the place in force.
  const search = (words: string) => {
    setQuery(words);
    setAt(0);
    requestAnimationFrame(() => reveal(0));
  };
  const pick = (p: StartPlace | undefined) => {
    if (!p) return;
    setOpen(false);
    if (p.id === props.project) return;
    if (phone()) hapticTick();
    toPill.picked();
    switchStart(props.project, p.id, here().name);
  };
  // The arrows alone scroll the list: a mouse passing over a row half in sight never moves it from under the pointer.
  const step = (by: 1 | -1) => {
    const n = options().length;
    setAt((i) => (n ? (i + by + n) % n : 0));
    requestAnimationFrame(() => reveal(at()));
  };
  const onKey = (e: KeyboardEvent) => {
    if (isImeComposing(e)) return;
    if (e.key === "ArrowDown") (e.preventDefault(), step(1));
    else if (e.key === "ArrowUp") (e.preventDefault(), step(-1));
    else if (e.key === "Enter") (e.preventDefault(), pick(options()[at()]));
    else if (e.key === "Escape") (e.preventDefault(), setOpen(false));
  };
  // The same keys with the focus on the list's own frame, as a finger's opening leaves it. The frame's alone: the
  // search's keys are its own (above), and Close keeps Enter.
  const frameKey = (e: KeyboardEvent) => {
    if (open() && !e.defaultPrevented && !e.metaKey && !e.ctrlKey && !e.altKey && (e.target as Element | null)?.matches?.(FRAME)) onKey(e);
  };
  // Cmd+J (Ctrl+J) while a new thread is on screen.
  const shortcut = (e: KeyboardEvent) => {
    // By the key's place, so a keyboard of another language opens it too.
    if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey || e.code !== "KeyJ") return;
    e.preventDefault();
    setByKey(!open());
    setOpen((o) => !o);
  };
  document.addEventListener("keydown", shortcut);
  document.addEventListener("keydown", frameKey);
  onCleanup(() => {
    document.removeEventListener("keydown", shortcut);
    document.removeEventListener("keydown", frameKey);
  });
  onSettled(() => {
    if (toPill.arrived() && !mayAutoFocusPointer()) toPill.focus();
  });

  const optionOf = (p: StartPlace, i: number) => (
    <button
      type="button"
      id={`ntp-o-${i}`}
      data-i={i}
      data-place={p.id ?? ""}
      role="option"
      tabindex={-1}
      aria-selected={at() === i ? "true" : "false"}
      class={{ "ntp-o": true, on: at() === i, cur: p.id === props.project }}
      onPointerMove={() => setAt(i)}
      onClick={() => pick(p)}
    >
      <Lead p={p} />
      <span class="ntp-n" dir="auto">
        {p.name}
      </span>
      <Show when={!p.id}>
        <span class="ntp-m">{t("common.newThread")}</span>
      </Show>
      <Show when={p.id === props.project}>
        <Ic i="i-check" class="ic s ntp-c" />
        <span class="sr">{t("shell.pick.current")}</span>
      </Show>
    </button>
  );
  // Home stands alone; the projects are a group of their own, named for a screen reader and drawn with their name.
  const home = () => options().filter((p) => !p.id);
  const projects = () => options().filter((p) => !!p.id);
  const list = () => (
    <>
      <div class="ntp-s">
        <Ic i="i-search" class="ic s" />
        <input
          type="text"
          role="combobox"
          aria-expanded={open() ? "true" : "false"}
          aria-autocomplete="list"
          aria-controls="ntp-l"
          aria-activedescendant={options().length ? `ntp-o-${at()}` : undefined}
          placeholder={t("shell.pick.switch")}
          aria-label={t("shell.pick.search")}
          value={query()}
          onInput={(e) => search(e.currentTarget.value)}
          onKeyDown={onKey}
          autocomplete="off"
          autocorrect="off"
          spellcheck="false"
        />
        <Show when={!phone()}>
          <Kbd keys={[modKey(), "J"]} />
        </Show>
      </div>
      <div class="ntp-l" id="ntp-l" role="listbox" aria-label={t("shell.pick.startIn")}>
        <Show when={options().length} fallback={<p class="ntp-none">{t("shell.pick.none")}</p>}>
          <For each={home()}>{(p) => optionOf(p, 0)}</For>
          <Show when={projects().length}>
            <div class="ntp-g" role="group" aria-label={t("common.projects")}>
              <span class="ntp-lbl" aria-hidden="true">
                {t("common.projects")}
              </span>
              <For each={projects()}>{(p, i) => optionOf(p, i() + home().length)}</For>
            </div>
          </Show>
        </Show>
      </div>
    </>
  );

  const pill = () => (
    <>
      <Show when={props.quiet}>
        <span class="ntp-in">{t("shell.pick.startIn")}</span>
      </Show>
      <Lead p={here()} />
      <span class="ntp-pn" dir="auto">
        {here().name}
      </span>
      <Ic i="i-down" class="ic s ntp-chev" />
    </>
  );

  return (
    <Show
      when={!phone()}
      fallback={
        <>
          <button type="button" class={{ "ntp-pill": true, "ntp-quiet": props.quiet === true, open: open() }} aria-haspopup="dialog" aria-expanded={open() ? "true" : "false"} aria-label={t("shell.pick.startInNamed", { place: here().name })} onClick={() => setOpen(true)}>
            {pill()}
          </button>
          <Sheet open={open()} title={t("shell.pick.startIn")} onClose={() => setOpen(false)} class="ntp-sheet" initialFocus={toField() ? FIELD : "content"}>
            <div class="ntp">{list()}</div>
          </Sheet>
        </>
      }
    >
      <Popover open={open()} onOpenChange={(o: boolean) => setOpen(o)}>
        <PopoverTrigger class={open() ? "ntp-pill open" : "ntp-pill"} aria-label={t("shell.pick.startInNamed", { place: here().name })} title={t("shell.pick.switchKey", { key: `${modKey()}J` })}>
          {pill()}
        </PopoverTrigger>
        <PopoverContent class="ntp ntp-pop upop" side="bottom" align="start" sideOffset={6} collisionPadding={8} initialFocus={toField() ? FIELD : "content"} aria-label={t("shell.pick.startIn")}>
          {list()}
        </PopoverContent>
      </Popover>
    </Show>
  );
}
