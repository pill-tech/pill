// The Deliverable Overlay: any file opened over the screen it was opened from (an ask's attachment, a review block, a
// file a thread names, a picture in a page, a diagram), in the same Deliverable Surface every file opens in, never a
// viewer of its own. Expanded on a desktop and a tablet, the phone's own layout on a phone. What is behind it is inert
// and Escape (or Back, or Done) goes back to it, through the file's close steps first (`PinFrame`).
//
// Notes made on it go where its opener says (`noteSinkBridge.ts`): with an ask's answer, whose `Send notes (N)` counts
// them at once, or on a thread's draft. Its foot says how many there are, steps through a gallery (`< 1 of N >`), and
// Done goes back.

import { Show, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { onLeave, phone } from "../route";
import { toast } from "../kit/Toast";
import { Btn, IconBtn } from "../kit/Button";
import { PinFrame } from "../asks/PinFrame";
import { allowZoom } from "../shell/viewport";
import { DeliverableView } from "./DeliverableView";
import type { DeliverablePlacement } from "./adapterContract";
import type { DeliverableSaveCheck } from "./DeliverableSurface";
import { guardInPlace } from "./inPlaceLeave";
import { noteCount } from "./noteSinkBridge";
import { closeDeliverableOverlay, overlayOpen, overlayShown, type OverlayOpen } from "./overlayStore";
import { giveFocusBack } from "../shell/focusBack";
import { expandFrom, shrinkTarget, takeOrigin } from "../shell/spatialTransition";
import { pullAway } from "../kit/pullAway";
import "./DeliverableOverlay.css";

export { openDeliverableOverlay, closeDeliverableOverlay } from "./overlayStore";
export type { OverlayRequest, OverlayNav } from "./overlayStore";

/** A count as a token: `0 notes`, `1 note`, `2 notes`. */
export const notesToken = (n: number) => (n === 1 ? "1 note" : `${n} notes`);

/** A file's own name, as its target says it (a path's last part). */
function targetName(t: OverlayOpen["target"]): string | null {
  if (t.kind === "local" || t.kind === "artifact") return t.name || null;
  if (t.kind === "node") return t.path.split(/[\\/]/).pop() || null;
  return null;
}

/** The foot's button a gallery was stepped with: the next file's foot takes focus on it, so Next can be pressed again. */
let steppedWith: "Previous" | "Next" | null = null;

/** Where the overlay is drawn, once in the app. */
export function DeliverableOverlayHost(): JSX.Element {
  return (
    <Show when={overlayShown()} keyed>
      {(o) => <OverlayFrame open={o} />}
    </Show>
  );
}

function OverlayFrame(props: { open: OverlayOpen }): JSX.Element {
  const o = props.open;
  const placement = (): DeliverablePlacement => (phone() ? "mobile" : "fullpage");
  /** The revision picked in the bar's `Rev N ▾` (one overlay per file: another file starts from its own). */
  const [pickedRev, setPickedRev] = createSignal<string | null>(null, { ownedWrite: true });
  /** The revision the opener named, if any: Back to latest past it names the head itself, never falls back to it. */
  const namedRev = o.target.kind === "deliverable" ? (o.target.rev ?? null) : null;
  const sink = o.noteSink ?? null;
  const nav = o.nav && o.nav.of > 1 ? o.nav : null;
  /** The file's close steps (an Office save): run before Escape or Done go back. */
  let check: (() => Promise<boolean>) | null = null;
  /** Its save state: null when nothing in it is unsaved. */
  let save: DeliverableSaveCheck | null = null;
  /** The screen under it was left, and the file with it. */
  let left = false;
  let leaving = false;
  const leave = async (done: boolean) => {
    if (leaving) return;
    leaving = true;
    try {
      if (check && !(await check())) return;
    } catch {
      // A close step that failed keeps the file open, as the surface's own Back does.
      return;
    } finally {
      leaving = false;
    }
    // Its screen left while the steps ran (the browser's Back): closed with it already, and Done leads nowhere more.
    if (left) return;
    const n = sink ? noteCount(sink) : 0;
    closeDeliverableOverlay(o);
    if (done && n > 0) o.after?.();
  };
  // Whichever way the screen under it is left (the browser's Back, a link), its close steps run first.
  onCleanup(guardInPlace({ open: () => true, save: () => save, check: () => check }));
  // Left all the same, the file goes with that screen: it was opened from there, its notes go there, and what it would
  // shrink onto or give the focus back to is on its way out.
  onCleanup(
    onLeave(() => {
      left = true;
      closeDeliverableOverlay(o, { landed: true });
    }),
  );
  /** The surface's own Back ran its close steps already. */
  const back = () => closeDeliverableOverlay(o);
  const step = (by: number, from?: "Previous" | "Next") => {
    if (!nav) return;
    steppedWith = from ?? null;
    nav.go((nav.at + by + nav.of) % nav.of);
  };
  let root: HTMLDivElement | undefined;
  // What the overlay is called for a screen reader: its title, else the file's own name, else "File".
  const label = o.title || targetName(o.target) || "File";
  // The button it was stepped with, taken as it is made: its foot is drawn once the file's surface is, so the button
  // takes focus as it comes, never looked for before it is there.
  const want = steppedWith;
  steppedWith = null;
  const focusAs = (name: "Previous" | "Next") => (el: HTMLButtonElement) => {
    if (want !== name) return;
    let tries = 0;
    const go = () => {
      if (el.isConnected) return el.focus({ preventScroll: true });
      if (++tries < 30) requestAnimationFrame(go);
    };
    queueMicrotask(go);
  };
  // Opened afresh from a chip, a picture or a card, it grows out of it (Wave N9b): its clip opens from there as it is
  // drawn, its controls never scaled. Mounted at once either way; a gallery's step takes no origin.
  const from = takeOrigin();
  onSettled(() => {
    if (root && from) expandFrom(root, from, { radius: 12 });
  });
  // Under a finger it can be pulled away, back into what it was opened from (`kit/pullAway.ts`).
  onSettled(() => {
    if (!root) return;
    return pullAway(root, {
      held: () => root?.querySelector<HTMLElement>("section.dlv") ?? null,
      home: () => shrinkTarget(o.shrinkEl?.deref()) ?? shrinkTarget(o.opener),
      unsaved: () => !!save && save() !== null,
      steps: async () => !check || (await check()),
      leave: (landed) => {
        closeDeliverableOverlay(o, { landed });
        return true;
      },
    });
  });
  // A picture or a page can be pinched closer while it is open.
  onSettled(() => {
    allowZoom(true);
    return () => allowZoom(false);
  });
  // Focus comes into it as it opens (keys land on it, never on the screen gone inert behind): on Previous or Next when a
  // gallery was stepped with one, else on the overlay, unless the file took it already.
  onSettled(() => {
    if (!root) return;
    const btn = want ? root.querySelector<HTMLElement>(`.dlo-nav [aria-label="${want}"]`) : null;
    if (btn) btn.focus({ preventScroll: true });
    else if (!root.contains(document.activeElement)) root.focus({ preventScroll: true });
  });
  // Focus goes back to what opened the first of them (a chip, a picture, a row) once it closes, as a dialog's does;
  // never while another file is opened in its place (a gallery's step), nor to a composer's words where that raises the
  // software keyboard (a chip pressed leaves the focus in the words, so they are its opener).
  onSettled(() => () => {
    if (left || overlayOpen()) return;
    queueMicrotask(() => giveFocusBack(o.back));
  });
  // The arrow keys step through a gallery, never out of a field, a control or the file itself (a PDF's pages).
  onSettled(() => {
    if (!nav) return;
    const keys = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.altKey || e.metaKey || e.ctrlKey) return;
      const t = e.target;
      if (t instanceof HTMLElement) {
        if (t.isContentEditable || ["INPUT", "TEXTAREA", "SELECT", "BUTTON"].includes(t.tagName) || t.closest(".dla, [role=menu]")) return;
        // A dialog inside the file's (its own menus' sheets) keeps them; the overlay, a dialog itself, does not.
        const dlg = t.closest("[role=dialog]");
        if (dlg && dlg !== root) return;
      }
      if (e.key === "ArrowLeft") step(-1);
      else if (e.key === "ArrowRight") step(1);
      else return;
      e.preventDefault();
    };
    window.addEventListener("keydown", keys);
    return () => window.removeEventListener("keydown", keys);
  });
  const count = createMemo(() => (sink ? noteCount(sink) : 0));
  // Always a foot of its own: Done goes back, never a steer bar sending from here (the opener's answer or draft does).
  const foot = (
    <div class="dlo-foot" role="group" aria-label="File">
      <Show when={nav}>
        {(n) => (
          <span class="dlo-nav">
            <IconBtn icon="i-arrow-l" label="Previous" ref={focusAs("Previous")} onClick={() => step(-1, "Previous")} />
            <span class="dlo-tok num" aria-live="polite">{`${n().at + 1} of ${n().of}`}</span>
            <IconBtn icon="i-go" label="Next" ref={focusAs("Next")} onClick={() => step(1, "Next")} />
          </span>
        )}
      </Show>
      <Show when={sink}>
        <span class="dlo-tok dlo-count num" aria-live="polite" data-zero={count() === 0 ? "" : undefined}>
          {notesToken(count())}
        </span>
      </Show>
      <span class="dlo-gap" />
      <Btn kind="pri" class="dlo-done" onClick={() => void leave(true)}>
        Done
      </Btn>
    </div>
  );
  return (
    <div
      class="dlo"
      data-context={o.context ?? "thread"}
      role="dialog"
      aria-modal="true"
      aria-label={label}
      tabindex="-1"
      ref={(el) => (root = el)}
    >
      <PinFrame placement="fullpage" onEscape={() => void leave(false)}>
        <DeliverableView
          target={o.target}
          // Version history in the overlay too (a deliverable's): the revision picked shows in place; the head's own
          // row, or Back to latest, follows the head again.
          rev={pickedRev()}
          onPickRevision={o.target.kind === "deliverable" ? (r, opts) => setPickedRev(opts?.latest && !namedRev ? null : r.id) : undefined}
          placement={placement()}
          context={o.context ?? "thread"}
          backLabel={o.backLabel ?? "Back"}
          onClose={back}
          closeCheck={(c) => (check = c)}
          saveCheck={(c) => (save = c)}
          noteSink={sink}
          titleOverride={o.title ?? null}
          mimeOverride={o.mime ?? null}
          // Nothing to show it beside: the overlay is over the screen it came from.
          canShowBeside={false}
          foot={foot}
          onSaid={(w) => toast(w)}
        />
      </PinFrame>
    </div>
  );
}

export default DeliverableOverlayHost;
