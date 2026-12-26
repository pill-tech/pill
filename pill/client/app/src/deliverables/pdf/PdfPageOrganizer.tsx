// Pages, while editing: every page of the PDF as the staged edits leave it, small, with what can be done to it: drag it
// (or the pages chosen with it) to another place, turn it a quarter left or right, repeat it, add a blank page after it,
// or take it out (a PDF keeps one page at least). Pages chosen with their boxes (or Shift- and Cmd/Ctrl-click) are kept
// alone (Extract) or deleted together. Each is one step for Undo. Thumbnails are drawn by pdf.js from the edited bytes,
// a page at a time and only as they scroll into view (`pdfThumbs.ts`).
//
// A drag is Pointer Events (never HTML5 drag and drop): a mouse or a pen drags a page from anywhere on it once it has
// moved past a few pixels; a finger drags it from its grip, so a swipe anywhere else still scrolls the list.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { PDFDocumentProxy } from "pdfjs-dist";
import { Ic } from "../../ui";
import type { PdfEditController } from "./pdfEditController";
import { blockMovedOrder, deletedOrder, deletedPagesOrder, duplicatedOrder, keptOrder } from "./pdfEditModel";
import { pullToClose } from "./pdfSheet";
import { thumbDrawer } from "./pdfThumbs";

const THUMB_W = 112;
/** How far a press moves on screen before it is a drag (a finger's wobble is wider). */
const SLOP = { touch: 6, mouse: 4 } as const;

export const PDF_ORGANIZER_WORDS = {
  keep: "Extract",
  keepTip: "Keep selected pages only",
  delete: "Delete",
  deleteTip: "Delete selected pages",
  clear: "Clear selection",
  chosen: (n: number) => `${n} selected`,
} as const;

type Drag = { from: number; pages: number[]; x: number; y: number; id: number; touch: boolean; moving: boolean };

export function PdfPageOrganizer(props: { ctl: PdfEditController; doc: Accessor<PDFDocumentProxy | null> }) {
  const c = props.ctl;
  const count = () => props.doc()?.numPages ?? 0;
  const pages = createMemo(() => Array.from({ length: count() }, (_, i) => i));
  let list: HTMLOListElement | undefined;
  const thumbs = thumbDrawer(props.doc, THUMB_W, () => list ?? null);
  onCleanup(() => thumbs.dispose());
  // A new document (every staged edit draws one): the thumbnails in view are drawn again from it.
  createEffect(props.doc, () => thumbs.redraw());

  // ------------------------------------------------------------------------------------------------ chosen pages
  const [chosen, setChosen] = createSignal<ReadonlySet<number>>(new Set(), { ownedWrite: true });
  /** The page a Shift-click runs from. */
  let anchor: number | null = null;
  // Pages added or taken away: the indices chosen no longer name the same pages.
  const pageCount = createMemo(count);
  createEffect(pageCount, () => {
    anchor = null;
    if (untrack(chosen).size > 0) setChosen(new Set<number>());
  });
  // Functional writes: two presses in one frame (writes are batched until it settles) each build on the other.
  const toggle = (i: number) => {
    anchor = i;
    setChosen((prev) => {
      const next = new Set(prev);
      if (next.has(i)) next.delete(i);
      else next.add(i);
      return next;
    });
  };
  const extend = (i: number) => {
    const from = anchor ?? i;
    setChosen((prev) => {
      const next = new Set(prev);
      for (let p = Math.min(from, i); p <= Math.max(from, i); p++) next.add(p);
      return next;
    });
  };
  const clearChosen = () => {
    anchor = null;
    setChosen(new Set<number>());
  };
  const stageOrder = async (order: number[] | null, label: string) => {
    if (!order) return false;
    const ok = await c.stage({ op: "set_pages", order }, label);
    if (ok) clearChosen();
    return ok;
  };
  const keepOrder = createMemo(() => keptOrder(count(), chosen()));
  const dropOrder = createMemo(() => deletedPagesOrder(count(), chosen()));

  // ------------------------------------------------------------------------------------------------ drag to reorder
  const [drag, setDrag] = createSignal<Drag | null>(null, { ownedWrite: true });
  /** The gap the dragged pages would land in (0..count). */
  const [gap, setGap] = createSignal<number | null>(null, { ownedWrite: true });
  /** A drag that just ended: the click that follows it goes nowhere. */
  let dragged = false;
  let scroller: number | null = null;
  const stopScroll = () => {
    if (scroller !== null) cancelAnimationFrame(scroller);
    scroller = null;
  };
  onCleanup(stopScroll);

  /** The gap under a point: before the card it is over, or after it past its middle (across a row on a sheet, which runs
   *  from the right in a right-to-left app). */
  const gapAt = (x: number, y: number): number | null => {
    const cards = list ? [...list.querySelectorAll<HTMLElement>(":scope > .pdfe-thumb")] : [];
    if (cards.length === 0) return null;
    const rects = cards.map((el) => el.getBoundingClientRect());
    const across = rects.length > 1 && Math.abs(rects[0]!.top - rects[1]!.top) < 4;
    let best = 0;
    let bestD = Infinity;
    rects.forEach((r, i) => {
      const d = across ? Math.abs(x - (r.left + r.right) / 2) : Math.abs(y - (r.top + r.bottom) / 2);
      if (d < bestD) (bestD = d), (best = i);
    });
    const r = rects[best]!;
    const rtl = across && !!list && getComputedStyle(list).direction === "rtl";
    const mid = (r.left + r.right) / 2;
    const after = across ? (rtl ? x < mid : x > mid) : y > (r.top + r.bottom) / 2;
    return Number(cards[best]!.dataset.page) + (after ? 1 : 0);
  };
  /** Near the list's edge mid-drag, the list scrolls on its own, towards that edge (`scrollLeft` counts to the right in
   *  either direction). */
  const edgeScroll = (x: number, y: number) => {
    stopScroll();
    if (!list) return;
    const r = list.getBoundingClientRect();
    const across = list.scrollWidth > list.clientWidth + 1 && list.scrollHeight <= list.clientHeight + 1;
    const pos = across ? x : y;
    const lo = across ? r.left : r.top;
    const hi = across ? r.right : r.bottom;
    const by = pos < lo + 32 ? -8 : pos > hi - 32 ? 8 : 0;
    if (!by) return;
    const step = () => {
      if (!list || !untrack(drag)) return stopScroll();
      if (across) list.scrollLeft += by;
      else list.scrollTop += by;
      const g = gapAt(x, y);
      if (g !== null) setGap(g);
      scroller = requestAnimationFrame(step);
    };
    scroller = requestAnimationFrame(step);
  };

  const onDown = (e: PointerEvent, i: number) => {
    if (e.button !== 0 || !e.isPrimary || !c.canEdit() || count() < 2) return;
    const target = e.target as Element | null;
    const touch = e.pointerType === "touch";
    // A finger drags from the grip; the page's tools and its box keep their own presses.
    if (touch && !target?.closest?.(".pdfe-thumb-grip")) return;
    if (target?.closest?.(".pdfe-thumb-tools, .pdfe-thumb-check")) return;
    const set = untrack(chosen);
    const moving = set.has(i) ? [...set].sort((a, b) => a - b) : [i];
    setDrag({ from: i, pages: moving, x: e.clientX, y: e.clientY, id: e.pointerId, touch, moving: false });
    // Its release is heard wherever it lets go (off the list too), so no press is left held to turn a later hover
    // into a drag.
    document.addEventListener("pointerup", onRelease, true);
    document.addEventListener("pointercancel", onRelease, true);
    // A finger on the grip never scrolls the list (its `touch-action` says so too).
    if (touch) e.preventDefault();
  };
  const onMove = (e: PointerEvent) => {
    const d = drag();
    if (!d || e.pointerId !== d.id) return;
    // No button held any more (a release the page never heard): the press is over, nothing moves.
    if (e.pointerType !== "touch" && e.buttons === 0) return endDrag(false);
    if (!d.moving) {
      if (Math.hypot(e.clientX - d.x, e.clientY - d.y) < (d.touch ? SLOP.touch : SLOP.mouse)) return;
      setDrag({ ...d, moving: true });
      // Held from here, so the drag follows the pointer past the list's edge. A press that never moves is never held:
      // its click still lands on the page it pressed.
      list?.setPointerCapture?.(e.pointerId);
    }
    e.preventDefault();
    setGap(gapAt(e.clientX, e.clientY));
    edgeScroll(e.clientX, e.clientY);
  };
  const unlisten = () => {
    document.removeEventListener("pointerup", onRelease, true);
    document.removeEventListener("pointercancel", onRelease, true);
  };
  /** The held press let go anywhere: a drag that moved drops where its line stands; a press that never moved is over. */
  function onRelease(e: PointerEvent) {
    const d = untrack(drag);
    if (d && e.pointerId !== d.id) return;
    endDrag(e.type === "pointerup");
  }
  onCleanup(unlisten);
  const endDrag = (drop: boolean) => {
    unlisten();
    const d = untrack(drag);
    const g = untrack(gap);
    stopScroll();
    setDrag(null);
    setGap(null);
    if (!d?.moving) return;
    dragged = true;
    setTimeout(() => (dragged = false), 0);
    if (!drop || g === null) return;
    const order = blockMovedOrder(count(), d.pages, g);
    void stageOrder(order, d.pages.length > 1 ? "Move pages" : "Move page");
  };
  /** Escape mid-drag drops it: nothing moves. */
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    if (untrack(drag)) {
      e.preventDefault();
      e.stopPropagation();
      endDrag(false);
    } else if (untrack(chosen).size > 0 && !(e.target as Element | null)?.closest?.("input, textarea, select")) {
      e.preventDefault();
      e.stopPropagation();
      clearChosen();
    }
  };
  /** Where the insertion line stands: before a card, or after the last. */
  const dropBefore = (i: number) => {
    const d = drag();
    const g = gap();
    if (!d?.moving || g === null || blockMovedOrder(count(), d.pages, g) === null) return false;
    return g === i;
  };
  const dropAfter = (i: number) => {
    const d = drag();
    const g = gap();
    if (!d?.moving || g === null || blockMovedOrder(count(), d.pages, g) === null) return false;
    return g === count() && i === count() - 1;
  };

  const press = (e: MouseEvent, i: number) => {
    if (dragged) return;
    if (e.shiftKey) return extend(i);
    if (e.metaKey || e.ctrlKey) return toggle(i);
    c.go(i);
  };

  // On a narrow surface Pages is a bottom sheet: pulled down from its grab bar or head, it closes.
  let sheet: HTMLElement | undefined;
  onSettled(() => (sheet ? pullToClose(sheet, ".pdfe-organizer-head", () => c.setOrganizer(false)) : undefined));

  return (
    <aside class="pdfe-organizer" aria-label="Pages" ref={(el) => (sheet = el)} onKeyDown={onKey}>
      <span class="pdfe-grab" aria-hidden="true" />
      <header class="pdfe-organizer-head">
        <h2>Pages</h2>
        <span class="pdfe-count">{count()}</span>
        <button type="button" class="pdfe-tool" aria-label="Close pages" title="Close pages" onClick={() => c.setOrganizer(false)}>
          <Ic i="i-x" class="pdfe-ic" />
        </button>
      </header>
      <Show when={chosen().size > 0}>
        <div class="pdfe-pick-bar" role="toolbar" aria-label="Selected pages">
          <span class="pdfe-count" aria-live="polite">
            {/* Its words keep their own order in a right-to-left app; the span keeps the bar's start. */}
            <bdi>{PDF_ORGANIZER_WORDS.chosen(chosen().size)}</bdi>
          </span>
          <button type="button" class="pdfe-tool pdfe-pick-act" aria-label={PDF_ORGANIZER_WORDS.keepTip} title={PDF_ORGANIZER_WORDS.keepTip} disabled={!c.canEdit() || !keepOrder()} onClick={() => void stageOrder(keepOrder(), "Extract pages")}>
            <Ic i="i-extract" class="pdfe-ic" />
            <span class="pdfe-tool-word">{PDF_ORGANIZER_WORDS.keep}</span>
          </button>
          <button type="button" class="pdfe-tool pdfe-pick-act" aria-label={PDF_ORGANIZER_WORDS.deleteTip} title={PDF_ORGANIZER_WORDS.deleteTip} disabled={!c.canEdit() || !dropOrder()} onClick={() => void stageOrder(dropOrder(), "Delete pages")}>
            <Ic i="i-trash" class="pdfe-ic" />
            <span class="pdfe-tool-word">{PDF_ORGANIZER_WORDS.delete}</span>
          </button>
          <button type="button" class="pdfe-tool" aria-label={PDF_ORGANIZER_WORDS.clear} title={PDF_ORGANIZER_WORDS.clear} onClick={clearChosen}>
            <Ic i="i-x" class="pdfe-ic" />
          </button>
        </div>
      </Show>
      <ol
        class="pdfe-thumbs"
        data-dragging={drag()?.moving ? "" : undefined}
        ref={(el) => (list = el)}
        onPointerMove={onMove}
        onPointerUp={() => endDrag(true)}
        onPointerCancel={() => endDrag(false)}
      >
        <For each={pages()}>
          {(i) => (
            <li
              class="pdfe-thumb"
              data-page={i}
              data-current={c.page() === i ? "" : undefined}
              data-chosen={chosen().has(i) ? "" : undefined}
              data-lifted={drag()?.moving && drag()!.pages.includes(i) ? "" : undefined}
              data-drop={dropBefore(i) ? "before" : dropAfter(i) ? "after" : undefined}
              onPointerDown={(e) => onDown(e, i)}
            >
              <div class="pdfe-thumb-card">
                <button type="button" class="pdfe-thumb-page" aria-label={`Go to page ${i + 1}`} aria-current={c.page() === i ? "page" : undefined} onClick={(e) => press(e, i)}>
                  <canvas ref={(el) => thumbs.watch(el.closest(".pdfe-thumb") ?? el, i, el)} aria-hidden="true" />
                  <span class="pdfe-thumb-n">{i + 1}</span>
                </button>
                <label class="pdfe-thumb-check" title={`Select page ${i + 1}`}>
                  <input type="checkbox" aria-label={`Select page ${i + 1}`} checked={chosen().has(i)} onClick={(e) => (e.shiftKey ? (e.preventDefault(), extend(i)) : toggle(i))} />
                </label>
                <Show when={count() > 1}>
                  <span class="pdfe-thumb-grip" title="Drag to move" aria-hidden="true">
                    <Ic i="i-grip" class="pdfe-ic" />
                  </span>
                </Show>
              </div>
              <div class="pdfe-thumb-tools" role="group" aria-label={`Page ${i + 1}`}>
                <button type="button" class="pdfe-mini" aria-label={`Turn page ${i + 1} left`} title="Turn left" disabled={!c.canEdit()} onClick={() => void c.stage({ op: "rotate", pages: [i], degrees: -90 })}>
                  <Ic i="i-rotl" class="pdfe-ic" />
                </button>
                <button type="button" class="pdfe-mini" aria-label={`Turn page ${i + 1} right`} title="Turn right" disabled={!c.canEdit()} onClick={() => void c.stage({ op: "rotate", pages: [i], degrees: 90 })}>
                  <Ic i="i-rotr" class="pdfe-ic" />
                </button>
                <button type="button" class="pdfe-mini" aria-label={`Repeat page ${i + 1}`} title="Duplicate" disabled={!c.canEdit()} onClick={() => void stageOrder(duplicatedOrder(count(), i), "Repeat page")}>
                  <Ic i="i-copy" class="pdfe-ic" />
                </button>
                <button type="button" class="pdfe-mini" aria-label={`Add a blank page after page ${i + 1}`} title="Blank page after" disabled={!c.canEdit()} onClick={() => void c.stage({ op: "insert_blank", at: i + 1, count: 1 })}>
                  <Ic i="i-plus" class="pdfe-ic" />
                </button>
                <Show when={count() > 1}>
                  <button type="button" class="pdfe-mini pdfe-move" aria-label={`Move page ${i + 1} earlier`} title="Move earlier" disabled={i === 0 || !c.canEdit()} onClick={() => void stageOrder(blockMovedOrder(count(), [i], i - 1), "Move page")}>
                    <Ic i="i-up" class="pdfe-ic" />
                  </button>
                  <button type="button" class="pdfe-mini pdfe-move" aria-label={`Move page ${i + 1} later`} title="Move later" disabled={i === count() - 1 || !c.canEdit()} onClick={() => void stageOrder(blockMovedOrder(count(), [i], i + 2), "Move page")}>
                    <Ic i="i-arrow-d" class="pdfe-ic" />
                  </button>
                  <button type="button" class="pdfe-mini" aria-label={`Delete page ${i + 1}`} title="Delete page" disabled={!c.canEdit()} onClick={() => void stageOrder(deletedOrder(count(), i), "Delete page")}>
                    <Ic i="i-trash" class="pdfe-ic" />
                  </button>
                </Show>
              </div>
            </li>
          )}
        </For>
      </ol>
    </aside>
  );
}
