// The sheet and the confirm (spec 5.1; ruling 19), on the library's Dialog and AlertDialog. A centred window on the
// desktop, a sheet from the foot on the phone with its grab, its title and Close. Focus moves in as it opens and goes
// back to what opened it as it closes, by any way out. The settings' `Drawer` and `Confirm` (settings/Overlay.tsx) stay
// as they are: Settings moves onto these in its own slices.
//
// Confirm (ruling 19): what destroys or interrupts asks first. The safe button comes first and has the focus; Escape
// and a press outside answer with it. While its action is out, the action waits with the focus kept (K21).
//
// Both keep the one toast alive beside them (K19: it stands over an open sheet), and both close when the address
// changes under them (K18).
//
// The library mounts and unmounts the window itself (its content is drawn while it is shown, and goes once its way
// out has run), so its `finalFocus="none"` is read as it closes and it moves no focus: the focus back is this kit's
// alone (`useOpener`). What the caller draws inside is drawn only while `open`, so a body that reads what opened it
// (`open={!!x()}` over `x()!.name`) is never drawn closed; the empty window is hidden as its way out starts
// (`[data-ending-style]`), gone at once as before. What is seen leaving is a picture of it, taken as it closes
// (`useLeaving`, kit/leaving.ts): nothing waits for it, and the page under it is live from the first frame.

import { Show, createEffect, createMemo, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { AlertDialog, AlertDialogBackdrop, AlertDialogContent, AlertDialogDescription, AlertDialogTitle } from "@ui-sdk/solid/alert-dialog";
import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle } from "@ui-sdk/solid/dialog";
import { focusLost, focusNow, focusQuietly, holdUndo, raisesKeyboard } from "../shell/focusBack";
import { refocus } from "../shell/refocus";
import { Ic } from "../ui";
import { t } from "../i18n/t";
import { Btn } from "./Button";
import { fieldId } from "./Field";
import { addressMoved, addressNow, onAddressChange, phone } from "./frame";
import { useLeaving } from "./leaving";
import { sheetDrag } from "./sheetDrag";
import { TOAST_HOST } from "./Toast";

/** What a modal keeps out of its inert page: the toast. */
const KEEP = [TOAST_HOST];

// The control that opened a sheet: the focused one, or else the button last pressed (Safari, and a click made by a
// script, leave the focus on the page itself), as `settings/Overlay.tsx` finds it.
let pressed: HTMLElement | null = null;
let pressedAt = 0;
if (typeof document !== "undefined") {
  document.addEventListener(
    "click",
    (e) => {
      const at = e.target instanceof Element ? e.target.closest<HTMLElement>("button, [role=button], a[href]") : null;
      if (at && !at.closest(".u-sheet")) {
        pressed = at;
        pressedAt = performance.now();
      }
    },
    true,
  );
}
function openerNow(): HTMLElement | null {
  if (pressed?.isConnected && performance.now() - pressedAt < 1000) return pressed;
  const at = document.activeElement;
  if (at instanceof HTMLElement && at !== document.body && !at.closest(".u-sheet")) return at;
  return pressed?.isConnected ? pressed : null;
}

/**
 * The focus handed to `to` as a closed sheet's page lets it (its page is inert until then), and held there for a few
 * frames against anything else that moves it: the dialog reads its `finalFocus="none"` and moves none, so this is a
 * guard, not a fight. A press or a key meanwhile is the person's, but for a key pressed while nothing has the focus yet
 * (⌘ on its way to ⌘Z): that one moves on only what it moved the focus to. The first hand-off brings `to` into view,
 * nearest edge only: a control under a long list (the phone's "Attach a plugin") is never focused off-screen. `again`
 * names it anew where it is drawn anew meanwhile (what the sheet changed answers as it closes).
 *
 * Tried first as soon as what closed the sheet has run, before any key can come (`focusNow`), as `refocus` does
 * (shell/refocus.ts).
 */
function handTo(to: HTMLElement, again?: () => HTMLElement | null, frames = 90): void {
  let theirs = false;
  let keyed = false;
  let shown = false;
  const mine = (e: Event) => {
    if (e.type === "keydown" && !shown && focusLost()) keyed = true;
    else theirs = true;
  };
  const opts = { capture: true } as const;
  window.addEventListener("pointerdown", mine, opts);
  window.addEventListener("keydown", mine, opts);
  const letGo = holdUndo(() => to);
  const done = () => {
    letGo();
    window.removeEventListener("pointerdown", mine, opts);
    window.removeEventListener("keydown", mine, opts);
  };
  let held = 0;
  const step = (left: number) => {
    if (theirs || (keyed && !shown && !focusLost() && document.activeElement !== to)) return done();
    if (!to.isConnected) {
      const now = again?.();
      if (!now?.isConnected) return done();
      to = now;
    }
    if (document.activeElement === to) held++;
    else {
      held = 0;
      if (!to.closest("[inert]")) focusQuietly(to, () => to.focus({ preventScroll: true }));
    }
    // Once, the first frame it holds the focus: handed it here, or holding it already.
    if (!shown && document.activeElement === to) {
      shown = true;
      to.scrollIntoView({ block: "nearest" });
    }
    if (held >= 8 || left === 0) return done();
    requestAnimationFrame(() => step(left - 1));
  };
  queueMicrotask(() => {
    if (!theirs && focusNow(to)) to.focus({ preventScroll: true });
    requestAnimationFrame(() => step(frames));
  });
}

/**
 * Keeps what opened it as `open()` turns on, and gives it the focus back once it turns off: to what `instead` names, when
 * it names one (the opener taken away by what was asked, its place said by the caller), else to the opener.
 *
 * Unmade while still open (a caller's `<Show when={asking()}><Confirm open …/></Show>`, a screen that drops its sheet)
 * gives it back the same way, unless the address moved under it: a sheet unmade by a move to another screen leaves the
 * focus to that screen. Checked again a frame on, as a step back through the history lands after its press.
 *
 * What `instead` names has it even with no opener to go back to: a sheet opened by an answer, once the button pressed for
 * it has gone (the setup guide's Add), has none.
 *
 * A field that opened it (a composer's words, a chip in them pressed) is left alone where its focus would raise the
 * software keyboard (`raisesKeyboard`).
 */
function useOpener(open: () => boolean, instead?: () => HTMLElement | null): void {
  let opener: HTMLElement | null = null;
  let openedAt = "";
  let quiet = false;
  let up = false;
  const giveBack = () => {
    if (!up) return;
    up = false;
    const named = instead ? untrack(instead) : null;
    const to = opener;
    opener = null;
    if (named) handTo(named, instead && (() => untrack(instead)));
    else if (!quiet) refocus(to);
  };
  createEffect(open, (o) => {
    if (o) {
      up = true;
      opener = openerNow();
      quiet = !!opener && raisesKeyboard(opener);
      openedAt = addressNow();
    } else giveBack();
  });
  onCleanup(() => {
    if (!up || addressMoved(openedAt)) return void (opener = null);
    const at = openedAt;
    // The opener is read before the frame: what `instead` names may be unmade with the sheet's own owner.
    const named = instead ? untrack(instead) : null;
    const to = opener;
    opener = null;
    const back = named ?? (quiet ? null : to);
    if (!back) return;
    const letGo = holdUndo(() => back);
    requestAnimationFrame(() => {
      letGo();
      if (addressMoved(at)) return;
      if (named?.isConnected) handTo(named);
      else if (!quiet) refocus(to);
    });
  });
}

/**
 * A phone sheet's grab: drawn at its top, and the sheet it stands in pulled down by a finger and let go is dismissed
 * (kit/sheetDrag.ts), as its Close or a press on the scrim dismisses it, unless `canDismiss` says not now (a Confirm
 * whose action is out): then no drag starts, and one let go once it turned so springs back. `scrim` finds the scrim to
 * clear as it goes; left out, the sheet's own (the `.u-scrim` drawn just before it), else the page's last one.
 */
export function SheetGrab(props: { onDismiss: () => void; canDismiss?: () => boolean; scrim?: (sheet: HTMLElement) => HTMLElement | null }): JSX.Element {
  let grab: HTMLDivElement | undefined;
  onSettled(() => {
    const sheet = grab?.parentElement;
    if (!sheet) return;
    return sheetDrag(sheet, {
      onDismiss: () => props.onDismiss(),
      canDismiss: () => (props.canDismiss ? props.canDismiss() : true),
      scrim: () => (props.scrim ? props.scrim(sheet) : scrimOf(sheet)),
    });
  });
  return <div ref={(el) => (grab = el)} class="u-grab" aria-hidden="true" />;
}
/** The sheet's own scrim: the library draws it just before the sheet; stacked sheets never clear another's. */
function scrimOf(sheet: HTMLElement): HTMLElement | null {
  const before = sheet.previousElementSibling;
  if (before instanceof HTMLElement && before.matches(".u-scrim")) return before;
  const all = document.querySelectorAll<HTMLElement>(".u-scrim");
  return all[all.length - 1] ?? null;
}

export interface SheetProps {
  open: boolean;
  /** Its title: words, or words with a name set in the code face. */
  title: JSX.Element;
  onClose: () => void;
  /**
   * The address changed under it (Back, a route switch): left out, `onClose`. A sheet whose Close means more than
   * leaving (a write waiting on Inbox, kept for the next visit) says so here.
   */
  onAway?: () => void;
  /** What stands before the title: the trail of a step inside the sheet (More, then Health), no part of its name. */
  lead?: JSX.Element;
  /** Its name, where the title alone does not say it. */
  label?: string;
  /** The id of what describes it (`aria-describedby`): words in `children` to be read out as it opens, wherever the focus starts. */
  describedBy?: string;
  /** 720 wide on the desktop, not 480. */
  wide?: boolean;
  /** The buttons at its foot: the safe one first. */
  foot?: JSX.Element;
  /** Where the focus starts: a selector inside it. Left out, Close. */
  initialFocus?: string;
  /** Where the focus goes as it closes, as `Confirm`'s: nothing named, or left out, back to what opened it. */
  returnTo?: () => HTMLElement | null;
  class?: string;
  /** On a phone, whether it may be pulled down now; not, it springs back. Left out, always. */
  canDrag?: () => boolean;
  /** Whether a press outside may close it now: not, and the press does nothing. Escape and Close still do. Handed the press. Left out, always. */
  canPressOut?: (e?: Event) => boolean;
  /** Whether its Close is drawn now: not, while leaving would lose what is told once. Left out, always. */
  canClose?: () => boolean;
  children: JSX.Element;
}

export function Sheet(props: SheetProps): JSX.Element {
  const tid = fieldId("u-sh");
  // `open` read once, by a memo the sheet owns: a caller's `open={a && b}` compiles to a getter that makes a memo on each
  // read, and a read from an effect's callback (the address change below) may not make one (Solid 2.0 halts).
  const isOpen = createMemo(() => !!props.open);
  let win: HTMLElement | undefined;
  useLeaving(
    isOpen,
    () => win,
    () => (phone() ? "sheet" : "window"),
    scrimOf,
  );
  useOpener(isOpen, () => props.returnTo?.() ?? null);
  onAddressChange(() => isOpen() && (props.onAway ?? props.onClose)());
  const changed = (o: boolean, why: { reason: string; event?: Event; cancel: () => void }) => {
    if (o) return;
    if (why.reason === "outside-press" && !(props.canPressOut?.(why.event) ?? true)) return why.cancel();
    props.onClose();
  };
  return (
    <Dialog open={props.open} onOpenChange={changed} persistentElements={KEEP}>
      <DialogBackdrop class="u-scrim" />
      <DialogContent
        class={["u-sheet u-sheet-in u-kit u-on-panel", props.class ?? ""].filter(Boolean).join(" ")}
        data-wide={props.wide ? "" : undefined}
        initialFocus={props.initialFocus ?? ".u-sheet-x"}
        finalFocus="none"
        aria-labelledby={props.label ? undefined : tid}
        aria-label={props.label}
        aria-describedby={props.describedBy}
        ref={(el: HTMLElement) => (win = el)}
      >
        <Show when={isOpen()}>
          <Show when={phone()}>
            <SheetGrab onDismiss={() => props.onClose()} canDismiss={() => props.canDrag?.() ?? true} />
          </Show>
          <div class="u-sheet-h">
            {props.lead}
            <DialogTitle id={tid}>{props.title}</DialogTitle>
            <Show when={props.canClose?.() ?? true}>
              <DialogClose class="u-ib u-sheet-x" aria-label={t("common.close")} title={t("common.close")} data-tip-keys="Esc">
                <Ic i="i-x" class="u-ic" />
              </DialogClose>
            </Show>
          </div>
          <div class="u-sheet-b">{props.children}</div>
          <Show when={props.foot}>
            <div class="u-sheet-f">{props.foot}</div>
          </Show>
        </Show>
      </DialogContent>
    </Dialog>
  );
}

export interface ConfirmProps {
  open: boolean;
  /** The question: "Remove routine?" */
  title: string;
  /**
   * What follows the question, as one paragraph that describes the confirm (`aria-describedby`). `""` where the title
   * says it all: no paragraph is drawn and the confirm is described by none.
   */
  lead: string;
  /** The id of what describes the confirm in the lead's place, where its facts stand as rows in `children`. */
  describedBy?: string;
  /**
   * The action's word: "Remove routine". `""` where the action cannot be taken now (refused for good, its reason in
   * `why`): no action is drawn, only the safe button, which takes the focus.
   */
  ok: string;
  /** The safe button's word; left out, "Cancel". */
  safe?: string;
  /** The action destroys something: its words in the fault colour. */
  danger?: boolean;
  busy?: boolean;
  /** Why the action was refused, after a press. */
  why?: string;
  onOk: () => void;
  onCancel: () => void;
  /**
   * Where the focus goes as it closes, when not back to what opened it: a control the caller names once the action took
   * its opener away. Nothing named, or left out: its opener, as every sheet.
   */
  returnTo?: () => HTMLElement | null;
  children?: JSX.Element;
}

export function Confirm(props: ConfirmProps): JSX.Element {
  const tid = fieldId("u-cf");
  let safe: HTMLButtonElement | undefined;
  // As Sheet: `open` read once, through a memo the confirm owns, never from an effect's callback.
  const isOpen = createMemo(() => !!props.open);
  let win: HTMLElement | undefined;
  useLeaving(
    isOpen,
    () => win,
    () => (phone() ? "sheet" : "window"),
    scrimOf,
  );
  useOpener(isOpen, () => props.returnTo?.() ?? null);
  onAddressChange(() => isOpen() && props.onCancel());
  // The action taken away while it asks (refused for good): the focus it held goes to the safe button, never the page.
  const actionGone = createMemo(() => isOpen() && !props.ok);
  createEffect(actionGone, (gone) => {
    if (gone) requestAnimationFrame(() => safe?.isConnected && document.activeElement !== safe && safe.focus());
  });
  return (
    <AlertDialog open={props.open} onOpenChange={(o: boolean) => !o && props.onCancel()} persistentElements={KEEP}>
      <AlertDialogBackdrop class="u-scrim" onClick={() => !props.busy && props.onCancel()} />
      <AlertDialogContent class="u-sheet u-sheet-in u-kit u-on-panel u-confirm" initialFocus={() => safe ?? null} finalFocus="none" aria-labelledby={tid} aria-describedby={props.lead ? `${tid}-d` : props.describedBy} ref={(el: HTMLElement) => (win = el)}>
        <Show when={isOpen()}>
          <Show when={phone()}>
            <SheetGrab onDismiss={() => props.onCancel()} canDismiss={() => !props.busy} />
          </Show>
          <div class="u-sheet-h">
            <AlertDialogTitle id={tid}>{props.title}</AlertDialogTitle>
          </div>
          <div class="u-sheet-b">
            {/* A title that says it all has no lead: no empty paragraph, nothing to describe it by. */}
            <Show when={props.lead}>
              <AlertDialogDescription class="u-sheet-d" id={`${tid}-d`}>
                {props.lead}
              </AlertDialogDescription>
            </Show>
            {props.children}
            <Show when={props.why}>
              <p class="u-note fault" role="alert">
                <Ic i="i-fault" class="u-ic" />
                <span>{props.why}</span>
              </p>
            </Show>
          </div>
          <div class="u-sheet-f">
            <Btn ref={(el) => (safe = el)} onClick={() => props.onCancel()}>
              {props.safe ?? t("common.cancel")}
            </Btn>
            <Show when={props.ok}>
              <Btn kind={props.danger ? "danger" : "pri"} aria-disabled={props.busy ? "true" : undefined} aria-busy={props.busy ? "true" : undefined} onClick={() => !props.busy && props.onOk()}>
                {props.ok}
              </Btn>
            </Show>
          </div>
        </Show>
      </AlertDialogContent>
    </AlertDialog>
  );
}
