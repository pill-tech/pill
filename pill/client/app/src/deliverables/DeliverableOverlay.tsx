// The Deliverable Overlay: any file opened over the screen it was opened from (an ask's attachment, a review block, a
// file a thread names, a picture in a page, a diagram), in the same Deliverable Surface every file opens in, never a
// viewer of its own. Expanded on a desktop and a tablet, the phone's own layout on a phone. What is behind it is inert
// and Escape (or Back, or Done) goes back to it, through the file's close steps first (`PinFrame`).
//
// Notes made on it go where its opener says (`noteSinkBridge.ts`): with an ask's answer, whose `Send notes (N)` counts
// them at once, or on a thread's draft. Its foot says how many there are, and Done goes back; with nowhere for notes to
// go there is no foot. The bar has `×`, and the steps through a gallery.

import { Show, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { onLeave, phone } from "../route";
import { toast } from "../kit/Toast";
import { Btn } from "../kit/Button";
import { PinFrame } from "../asks/PinFrame";
import { allowZoom } from "../shell/viewport";
import { DeliverableView } from "./DeliverableView";
import type { DeliverablePlacement } from "./adapterContract";
import type { DeliverableSaveCheck } from "./DeliverableSurface";
import { guardInPlace } from "./inPlaceLeave";
import { stepHold, type FileSiblings } from "./FileSteps";
import { noteCount } from "./noteSinkBridge";
import { closeDeliverableOverlay, overlayOpen, overlayShown, type OverlayOpen } from "./overlayStore";
import { giveFocusBack } from "../shell/focusBack";
import { expandFrom, shrinkTarget, takeOrigin } from "../shell/spatialTransition";
import { pullAway } from "../kit/pullAway";
import "../i18n/catalogs/en/deliverables";
import { t } from "../i18n/t";
import "./DeliverableOverlay.css";

export { openDeliverableOverlay, closeDeliverableOverlay } from "./overlayStore";
export type { OverlayRequest, OverlayNav } from "./overlayStore";

/** A count as a token: `0 notes`, `1 note`, `2 notes`. */
export const notesToken = (n: number) => t(n === 1 ? "deliverables.note.one" : "deliverables.note.many", { n: String(n) });

/** A file's own name, as its target says it (a path's last part). */
function targetName(t: OverlayOpen["target"]): string | null {
  if (t.kind === "local" || t.kind === "artifact") return t.name || null;
  if (t.kind === "node") return t.path.split(/[\\/]/).pop() || null;
  return null;
}

/** The step a gallery was moved on with: each file is an overlay of its own, and the next one's bar takes the focus as it says. */
const fileStep = stepHold();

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
      // A close step that failed keeps the file open, as every other way out of it does.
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
  onCleanup(guardInPlace({ save: () => save, check: () => check }));
  // Left all the same, the file goes with that screen: it was opened from there, its notes go there, and what it would
  // shrink onto or give the focus back to is on its way out.
  onCleanup(
    onLeave(() => {
      left = true;
      closeDeliverableOverlay(o, { landed: true });
    }),
  );
  /** The surface ran its close steps already. */
  const back = () => closeDeliverableOverlay(o);
  /** The gallery's files, for the bar's steps: this one's close steps run first, then the next opens in its place. */
  const siblings = (): FileSiblings | null =>
    nav && {
      at: nav.at,
      total: nav.of,
      counted: true,
      name: label,
      onStep: (dir, by) => {
        fileStep.put(dir, by, String(nav.at + dir));
        nav.go(nav.at + dir);
      },
      heldStep: fileStep.heldFor(String(nav.at)),
    };
  let root: HTMLDivElement | undefined;
  // What the overlay is called for a screen reader: its title, else the file's own name, else "File".
  const label = o.title || targetName(o.target) || t("deliverables.file");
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
  // Focus comes into it as it opens (keys land on it, never on the screen gone inert behind), unless the file took it
  // already; stepped to, the bar's step or the file's name takes it from there (`focusStep`).
  onSettled(() => {
    if (root && !root.contains(document.activeElement)) root.focus({ preventScroll: true });
  });
  // Focus goes back to what opened the first of them (a chip, a picture, a row) once it closes, as a dialog's does;
  // never while another file is opened in its place (a gallery's step), nor to a composer's words where that raises the
  // software keyboard (a chip pressed leaves the focus in the words, so they are its opener).
  onSettled(() => () => {
    if (overlayOpen()) return;
    fileStep.drop();
    if (left) return;
    queueMicrotask(() => giveFocusBack(o.back));
  });
  const count = createMemo(() => (sink ? noteCount(sink) : 0));
  // Its foot is for notes that go somewhere: Done goes back, never a steer bar sending from here (the opener's answer or
  // draft does). With no such place there is none, nor the file's own tray (`false`).
  const foot = sink ? (
    <div class="dlo-foot" role="group" aria-label={t("deliverables.file")}>
      <span class="dlo-tok dlo-count num" aria-live="polite" data-zero={count() === 0 ? "" : undefined}>
        {notesToken(count())}
      </span>
      <span class="dlo-gap" />
      <Btn kind="pri" class="dlo-done" onClick={() => void leave(true)}>
        {t("deliverables.overlay.done")}
      </Btn>
    </div>
  ) : (
    false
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
          siblings={siblings()}
          nameHint={o.title || targetName(o.target)}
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
