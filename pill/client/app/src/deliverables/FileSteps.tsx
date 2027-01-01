// The way out of a file and along the files it stands among (wiki ux/deliverable-navigation): `×`, `‹`, `›` and `2 / 5`,
// one group at the start of every Deliverable bar, the surface's and the one that stands in for it while a file opens.
// Which files those are is the host's to say (a thread's, an ask's pins, a folder's rows, a gallery); what a step carries
// from one file to the next is the way it was pressed, so the focus is put where the reader left it (`stepHold`).

import { Show, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
import "../i18n/catalogs/en/deliverables";
import { t } from "../i18n/t";
import { pageFocus } from "../thread/parked";

export type StepDir = 1 | -1;
/** What took a step: a key (or a screen reader's press), or a pointer. */
export type StepBy = "key" | "pointer";
export interface HeldStep {
  dir: StepDir;
  by: StepBy;
}

/** The files this one stands among, and where it is in them. */
export interface FileSiblings {
  at: number;
  total: number;
  /** False where the list is not all of it (a long thread's, a folder with more to read): a count would be wrong. */
  counted: boolean;
  /** This file's name, as the list has it: said before the file itself is read. */
  name: string;
  /** The neighbours' names, for the buttons' tips. */
  before?: string;
  after?: string;
  /** A step leaves this file mounted as it is (an ask's pin): it closes nothing, so no close step runs. */
  keeps?: boolean;
  onStep: (dir: StepDir, by: StepBy) => void;
  /** The step this file was reached by, while the focus is still to be put; `done` once it is. */
  heldStep?: (done: boolean) => HeldStep | null;
}

export const hasBefore = (s: FileSiblings | null | undefined): boolean => !!s && s.at > 0;
export const hasAfter = (s: FileSiblings | null | undefined): boolean => !!s && s.at < s.total - 1;
/** Steps are drawn only where there is somewhere to go: never a dead pair over one file. */
export const stepsDrawn = (s: FileSiblings | null | undefined): s is FileSiblings => !!s && s.total > 1;
/** `2 / 5`; "" where the list's length is not known. */
export const placeAmong = (s: FileSiblings | null | undefined): string => (stepsDrawn(s) && s.counted ? t("deliverables.bar.at", { at: String(s.at + 1), of: String(s.total) }) : "");

/**
 * What a host keeps of a step, from the file left to the file shown. It is the one stepped to that takes it (`heldFor`):
 * the one left is still drawn for a moment, and reads its own place again as the screen changes.
 */
export function stepHold(): { put: (dir: StepDir, by: StepBy, to: string) => void; heldFor: (file: string) => (done: boolean) => HeldStep | null; drop: () => void } {
  let held: (HeldStep & { to: string }) | null = null;
  return {
    put: (dir, by, to) => void (held = { dir, by, to }),
    heldFor: (file) => (done) => {
      if (held?.to !== file) return null;
      const was = held;
      if (done) held = null;
      return was;
    },
    drop: () => void (held = null),
  };
}

// The two below read the walk as one that may be gone: a file handed on to a screen with none (a pinned View) reads again
// here before its `Show` takes them away, and one throw there stops every redraw.

/** The count, as wide as the walk's longest (`data-most`), so nothing after it moves from 9 to 10. Said by the group's label. */
export function FileCount(props: { siblings: FileSiblings | null | undefined; class: string }): JSX.Element {
  const most = () => String(props.siblings?.total ?? "");
  return (
    <Show when={placeAmong(props.siblings)}>
      <span class={`${props.class} num`} aria-hidden="true" data-most={t("deliverables.bar.at", { at: most(), of: most() })}>
        <bdi dir="ltr">{placeAmong(props.siblings)}</bdi>
      </span>
    </Show>
  );
}

function FileSteps(props: { siblings: FileSiblings | null | undefined; onStep: (dir: StepDir, by: StepBy) => void }): JSX.Element {
  // A key's press of a button is a click of no count, as a screen reader's is.
  const press = (dir: StepDir) => (e: MouseEvent) => props.onStep(dir, e.detail === 0 ? "key" : "pointer");
  const label = () => {
    const s = props.siblings;
    return s?.counted ? t("deliverables.bar.fileOf", { at: String(s.at + 1), of: String(s.total) }) : t("deliverables.bar.files");
  };
  return (
    <span class="dlv-sibs" role="group" aria-label={label()}>
      <button type="button" class="dlv-icon-btn" data-step="-1" aria-label={t("deliverables.bar.previousFile")} title={props.siblings?.before || t("deliverables.bar.previousFile")} disabled={!hasBefore(props.siblings)} onClick={press(-1)}>
        <Ic i="i-back" />
      </button>
      <button type="button" class="dlv-icon-btn" data-step="1" aria-label={t("deliverables.bar.nextFile")} title={props.siblings?.after || t("deliverables.bar.nextFile")} disabled={!hasAfter(props.siblings)} onClick={press(1)}>
        <Ic i="i-forward" />
      </button>
      <FileCount siblings={props.siblings} class="dlv-sibs-n" />
    </span>
  );
}

/** `×`, where the bar's start has it. */
export function FileClose(props: { label?: string; onClose: () => void }): JSX.Element {
  const label = () => props.label ?? t("deliverables.close");
  return (
    <button type="button" class="dlv-icon-btn dlv-close" aria-label={label()} title={label()} onClick={() => props.onClose()}>
      <Ic i="i-x" />
    </button>
  );
}

/** The group at the bar's start: `×` (left out in the Side Panel, whose own stands at the end), then the steps. */
export function FileLead(props: { onClose?: () => void; closeLabel?: string; siblings?: FileSiblings | null; onStep: (dir: StepDir, by: StepBy) => void }): JSX.Element {
  return (
    <Show when={props.onClose || stepsDrawn(props.siblings)}>
      <span class="dlv-lead">
        <Show when={props.onClose}>
          <FileClose label={props.closeLabel} onClose={() => props.onClose?.()} />
        </Show>
        <Show when={stepsDrawn(props.siblings)}>
          <FileSteps siblings={props.siblings} onStep={props.onStep} />
        </Show>
      </span>
    </Show>
  );
}

/** Focus nobody holds: on the page itself, on the box the file stands in (the Overlay as it opens), or on a step just switched off. */
const loose = (on: Element | null, bar: Node): boolean => !on || on === document.body || on.contains(bar) || on.matches("[data-step]:disabled");

/** The step of `bar` that has the focus, as a key's, for the bar that takes this one's place; null where none has. */
export function stepFocused(bar: HTMLElement | null | undefined): HeldStep | null {
  const on = pageFocus();
  const dir = bar && on && bar.contains(on) ? on.getAttribute("data-step") : null;
  return dir ? { dir: dir === "1" ? 1 : -1, by: "key" } : null;
}

/**
 * The focus put in `bar` after a step: by a key, on the button pressed (the other one at an end of the walk); by a
 * pointer, on the file's name, so the file come to is read out. Never taken from where the reader has moved since.
 */
export function focusStep(bar: HTMLElement | null | undefined, step: HeldStep, among: FileSiblings | null | undefined): void {
  if (!bar || !loose(pageFocus(), bar)) return;
  const at = (sel: string) => bar.querySelector<HTMLElement>(sel);
  const drawn = (b: HTMLElement | null) => !!b && b.getClientRects().length > 0;
  // Which way is open is the walk's to say: the button may not be switched off yet.
  const open = (dir: StepDir) => (dir === 1 ? hasAfter(among) : hasBefore(among));
  const steps = step.by === "key" ? ([step.dir, -step.dir] as StepDir[]).filter(open).map((dir) => at(`.dlv-sibs [data-step="${dir}"]`)) : [];
  [...steps, at(".dlv-title")].find(drawn)?.focus({ preventScroll: true });
}

/** What is modal over a file: its own keys, wherever the focus is. */
const MODAL = '[role="dialog"][aria-modal="true"], [role="alertdialog"], dialog[open], [role="menu"]';

/** Whether an arrow pressed now is the walk's: nothing has the focus, or the Overlay, the frame over a thread, the file's name, `×` or a step has. */
function walks(file: HTMLElement): boolean {
  if (file.closest("[inert]")) return false;
  const on = pageFocus();
  if (on && on !== document.body) return on.matches(".dlo, .dlp") ? on.contains(file) : file.contains(on) && on.matches(".dlv-title, .dlv-close, [data-step]");
  return ![...document.querySelectorAll(MODAL)].some((m) => !m.contains(file) && !m.closest("[inert]") && m.getClientRects().length > 0);
}

/**
 * Left and Right step along the files while `file` covers what it was opened from (`on`), mirrored right to left. Heard on
 * the document and taken at the ends too: a Quick review under the file hears them on the window, and would move on.
 */
export function useStepKeys(file: () => HTMLElement | null | undefined, on: () => FileSiblings | null | undefined, step: (dir: StepDir, by: StepBy) => void): void {
  if (typeof document === "undefined") return;
  const onKey = (e: KeyboardEvent) => {
    if ((e.key !== "ArrowLeft" && e.key !== "ArrowRight") || e.defaultPrevented || e.altKey || e.metaKey || e.ctrlKey || e.shiftKey) return;
    const el = file();
    const among = on();
    if (!el || !among || !walks(el)) return;
    e.preventDefault();
    const dir: StepDir = (e.key === "ArrowRight") !== (getComputedStyle(el).direction === "rtl") ? 1 : -1;
    if (dir === 1 ? hasAfter(among) : hasBefore(among)) step(dir, "key");
  };
  document.addEventListener("keydown", onKey);
  onCleanup(() => document.removeEventListener("keydown", onKey));
}
