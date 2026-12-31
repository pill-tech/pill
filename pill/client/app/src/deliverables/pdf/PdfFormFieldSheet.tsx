// A form field filled at a finger's foot (Iter 3A, `itm_01MA668Y1KC3N0SWT8YXF839F3`). A PDF's field is often 10 to 14
// points tall: drawn on a phone that is a box a few pixels high, too small to press or to read.
// So under a finger, a text or choice field that short opens this sheet instead (`fillsInSheet`): docked
// at the PDF's foot over the keys, its name, the same field 44px tall, the form's Prev and Next (reading order,
// `formSteps`) and Done. The field on the page stays its document's own box, and marked while it is being filled.
//
// The sheet is opened inside the tap on the field (`PdfPageOverlay`'s `openSheet`: drawn with `flush`, focused in the
// same gesture) so iOS raises the keyboard. Prev, Next and Done never take the focus from the field (their press is
// held back), so the keyboard stays up while the form is walked. What was typed is staged once it is left (Prev, Next,
// Done, a tap elsewhere, a pull down, Save); Escape puts the sheet away and keeps the field as it was. A value the engine
// refuses is kept too: the field opens again with it, and the sheet says why it wasn't saved, with Revert beside it to
// put the field's own value back.

import { For, Show, createEffect, createMemo, flush, onCleanup, onSettled, untrack } from "solid-js";
import { PDF_EDIT_WORDS, type PdfEditController } from "./pdfEditController";
import { Ic } from "../../ui";
import { fieldLabel, fieldValues, formSteps } from "./pdfEditModel";
import { holdToMaxLen } from "./pdfMaxLen";
import { pullToClose } from "./pdfSheet";
import type { PdfFormField } from "./pdfTypes";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

export const PDF_FORM_SHEET_WORDS = {
  get sheet() { return t("deliverables.pdf.fillField"); },
  get prev() { return t("deliverables.pdf.previousField"); },
  get next() { return t("deliverables.pdf.nextField"); },
  get done() { return t("deliverables.overlay.done"); },
  get refused() { return t("deliverables.pdf.notSavedStop"); },
} as const;

/** Room kept between the field being filled and the sheet's top (or the view's edge), in CSS pixels. */
const FIELD_ROOM = 16;

/** The sheet's field, found by the tap that opens it. */
export const FSHEET_INPUT = "[data-fsheet-input]";

/**
 * Where the sheet's top rests, in the window: from its layout box (`offsetTop`, its `offsetHeight` up from the foot it is
 * docked to), which no transform moves, never where its rise or a pull down has carried it for now. So a field revealed
 * while the sheet still rises (200ms, from 24px lower) never ends up a few pixels under it once it has risen.
 */
export function restingTop(sheet: HTMLElement): number {
  const host = sheet.offsetParent as HTMLElement | null;
  if (!host) return sheet.getBoundingClientRect().top;
  return host.getBoundingClientRect().top + host.clientTop + sheet.offsetTop;
}

export function PdfFormFieldSheet(props: { ctl: PdfEditController }) {
  const c = props.ctl;
  const steps = createMemo(() => formSteps(c.inspection()?.form_fields ?? []));
  const field = createMemo<PdfFormField | undefined>(() => {
    const s = c.formSheet();
    return s ? c.inspection()?.form_fields.find((f) => f.name === s.name) : undefined;
  });
  const index = createMemo(() => {
    const s = c.formSheet();
    return s ? steps().findIndex((x) => x.name === s.name && x.page === s.page) : -1;
  });
  const values = createMemo(() => fieldValues(c.inspection()?.form_fields ?? [], c.ops()));
  /** The field and page being filled: its input is made once for them, and stays as typed until it is left (another
   * step staged meanwhile, a checkbox's, never writes the field's old value back over the words being typed). */
  const shown = createMemo(() => {
    const s = c.formSheet();
    return s && field() ? `${s.name}\u0000${s.page}` : null;
  });
  const valueOf = (f: PdfFormField) => {
    const v = values().get(f.name);
    return Array.isArray(v) ? (v[0] ?? "") : String(v ?? "");
  };

  let sheet: HTMLDivElement | undefined;
  /**
   * The field shown now: its own commit and discard, bound to the field it was made for. Leaving it any way (Prev, Next,
   * Done, a tap on another field, another tool, pages rearranged, the sheet pulled away, Save) stages what was typed into
   * that field, never into the field shown next; Escape discards it.
   */
  let current: { commit: () => unknown; discard: () => void } | null = null;
  const commit = () => current?.commit();
  const focusField = () => {
    flush();
    sheet?.querySelector<HTMLElement>(FSHEET_INPUT)?.focus({ preventScroll: true });
  };
  /** Away, the field on the page taking the keys back (a button: no keyboard rises for it). */
  const close = (keep: boolean) => {
    const s = untrack(c.formSheet);
    const surface = sheet?.closest(".dla-pdf") ?? document;
    if (keep) commit();
    else current?.discard();
    c.setFormSheet(null);
    if (!s) return;
    flush();
    surface.querySelector<HTMLElement>(`.pdfe-overlay [data-field="${CSS.escape(s.name)}"]`)?.focus({ preventScroll: true });
  };
  const step = (by: 1 | -1) => {
    const next = untrack(steps)[untrack(index) + by];
    if (!next) return;
    commit();
    if (next.page !== untrack(c.page)) c.go(next.page);
    c.setFormSheet(next);
    focusField();
  };

  /**
   * The field being filled, clear of the sheet: the view scrolled (alone, never the frames around it) so the field
   * stands above the sheet's top and inside the view's sides, with room to spare (a page zoomed past the view's width
   * scrolls across to a field off to one side). Tried again for a few frames while a page stepped to is drawn.
   */
  const reveal = (tries = 30) => {
    const s = untrack(c.formSheet);
    const surface = sheet?.closest(".dla-pdf");
    if (!s || !sheet || !surface) return;
    const el = surface.querySelector<HTMLElement>(`.pdfe-overlay [data-field="${CSS.escape(s.name)}"]`);
    const view = el?.closest<HTMLElement>(".dla-pdf-view");
    if (!el || !view) return void (tries > 0 && requestAnimationFrame(() => reveal(tries - 1)));
    const v = view.getBoundingClientRect();
    const r = el.getBoundingClientRect();
    const floor = Math.min(v.top + view.clientTop + view.clientHeight, restingTop(sheet)) - FIELD_ROOM;
    const roof = v.top + FIELD_ROOM;
    if (r.bottom > floor) view.scrollTop += Math.min(r.bottom - floor, r.top - roof);
    else if (r.top < roof) view.scrollTop -= roof - r.top;
    const left = v.left + view.clientLeft + FIELD_ROOM;
    const right = v.left + view.clientLeft + view.clientWidth - FIELD_ROOM;
    if (r.right > right) view.scrollLeft += Math.min(r.right - right, r.left - left);
    else if (r.left < left) view.scrollLeft -= left - r.left;
  };
  // Each field shown, and each change of the room around it (the sheet's own height, the keys rising and the view
  // shrinking for them): the field is put back in sight.
  createEffect(shown, (k) => void (k && requestAnimationFrame(() => reveal())));
  onSettled(() => {
    const el = sheet;
    const surface = el?.closest<HTMLElement>(".dla-pdf");
    if (!el || !surface) return;
    const view = surface.querySelector<HTMLElement>(".dla-pdf-view");
    const measure = () => {
      surface.style.setProperty("--pdfe-fsheet-h", `${Math.ceil(el.getBoundingClientRect().height)}px`);
      reveal();
    };
    measure();
    const ro = typeof ResizeObserver === "function" ? new ResizeObserver(measure) : null;
    ro?.observe(el);
    if (view) ro?.observe(view);
    const vv = typeof visualViewport === "undefined" ? null : visualViewport;
    vv?.addEventListener("resize", measure);
    // Risen: the field is put back in sight once more, against where the sheet now rests.
    const risen = (e: AnimationEvent) => void (e.target === el && reveal());
    el.addEventListener("animationend", risen);
    return () => {
      ro?.disconnect();
      vv?.removeEventListener("resize", measure);
      el.removeEventListener("animationend", risen);
      surface.style.removeProperty("--pdfe-fsheet-h");
    };
  });

  // Save, Cmd/Ctrl+S, a close or a send: what is typed here is in it.
  onSettled(() => c.onFlush(() => commit()));
  // Pulled down by its grab bar or its head, as every sheet of Pill's: what was typed is kept.
  onSettled(() => (sheet ? pullToClose(sheet, ".pdfe-fsheet-head", () => close(true)) : undefined));

  /** A press on the sheet's own buttons never takes the focus from the field: the keyboard stays up. */
  const hold = (e: MouseEvent) => e.preventDefault();

  return (
    <div
      class="pdfe-fsheet"
      role="dialog"
      aria-label={PDF_FORM_SHEET_WORDS.sheet}
      ref={(el) => (sheet = el)}
      onKeyDown={(e) => {
        if (e.isComposing || e.keyCode === 229) return;
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          close(false);
        }
      }}
    >
      <span class="pdfe-grab" aria-hidden="true" />
      <Show when={shown()} keyed>
        {(_shown) => {
          const f = untrack(field)!;
          const refusal = () => c.refusals().get(f.name);
          // The newest value: one on its way to the engine, else what it refused last, to put right, else its own.
          const start = untrack(() => {
            const r = c.filling(f.name) ?? refusal()?.value;
            return r === undefined ? valueOf(f) : String(r);
          });
          const id = `pdfe-fsheet-${f.name.replace(/[^\w-]/g, "_")}`;
          const choices = f.choices?.length ? f.choices : (f.options ?? []).map((o) => ({ export: o, display: o }));
          // This field's own draft: staged into this field, whenever and however it is left.
          let input: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement | undefined;
          let dirty = false;
          /** What was typed is on its way to the engine: unsaved until it took it. */
          let sending: Promise<unknown> | null = null;
          const mine = {
            commit: (): Promise<unknown> | undefined => {
              if (!dirty || !input) return sending ?? undefined;
              dirty = false;
              const el = input;
              const value = el.value;
              if (!c.unstaged(f.name, value)) {
                // Typed back to the value on its way: still this box's own until the engine answers.
                if (sending && c.filling(f.name) !== undefined) return sending;
                return void c.setDraft(el, null);
              }
              const run: Promise<void> = c.fillField(f.name, value).then((r) => {
                if (sending !== run) return;
                sending = null;
                if (dirty) return;
                // Not taken and kept nowhere: still this box's own, the sheet gone or not. One refused is in `refusals`.
                if (r === "held" && c.hasDraft(el)) dirty = true;
                else c.setDraft(el, null);
              });
              return (sending = run);
            },
            discard: () => {
              dirty = false;
              if (input) c.setDraft(input, null);
            },
          };
          const typed = () => {
            dirty = true;
            const el = input;
            if (!el) return;
            const drop = () => {
              mine.discard();
              el.value = untrack(() => valueOf(f));
            };
            c.setDraft(el, { stage: mine.commit, drop, op: () => ({ op: "set_field", name: f.name, value: el.value }), field: f.name });
          };
          // The field's own value back in place of what was refused and typed over it (Revert, Undo, Discard).
          createEffect(
            c.reverted,
            (r) => {
              if (!input || !r?.names.includes(f.name)) return;
              dirty = false;
              input.value = untrack(() => valueOf(f));
            },
            { defer: true },
          );
          /** Revert, the keys staying with the field. */
          const revert = () => void (c.revertField(f.name) && focusField());
          current = mine;
          onCleanup(() => {
            void mine.commit();
            if (current === mine) current = null;
          });
          const invalid = () => (refusal() ? "true" : undefined);
          const saidBy = () => (refusal() ? `${id}-why` : undefined);
          const ref = (el: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement) => {
            input = el;
            if (!(el instanceof HTMLSelectElement)) holdToMaxLen(el, f);
          };
          return (
            <>
              <header class="pdfe-fsheet-head">
                <label class="pdfe-fsheet-name" for={id}>
                  {fieldLabel(f.name)}
                </label>
                <Show when={steps().length > 1 && index() >= 0}>
                  <span class="pdfe-fsheet-count" aria-hidden="true">
                    {`${index() + 1} / ${steps().length}`}
                  </span>
                </Show>
                <div class="pdfe-seg pdfe-fsheet-steps" role="group" aria-label={t("deliverables.pdf.fields")}>
                  <button type="button" class="pdfe-chip" aria-label={PDF_FORM_SHEET_WORDS.prev} title={PDF_FORM_SHEET_WORDS.prev} disabled={index() <= 0} onMouseDown={hold} onClick={() => step(-1)}>
                    <Ic i="i-upc" class="pdfe-ic" />
                  </button>
                  <button type="button" class="pdfe-chip" aria-label={PDF_FORM_SHEET_WORDS.next} title={PDF_FORM_SHEET_WORDS.next} disabled={index() < 0 || index() >= steps().length - 1} onMouseDown={hold} onClick={() => step(1)}>
                    <Ic i="i-down" class="pdfe-ic" />
                  </button>
                </div>
              </header>
              <div class="pdfe-fsheet-row">
                {f.type === "combo" || f.type === "list" ? (
                  <span class="dlv-pick pdfe-fsheet-pick">
                    <select
                      id={id}
                      class="pdfe-fsheet-input"
                      data-fsheet-input=""
                      aria-invalid={invalid()}
                      aria-describedby={saidBy()}
                      value={start}
                      ref={ref}
                      onChange={() => {
                        typed();
                        void mine.commit();
                      }}
                    >
                      <option value="" />
                      <For each={choices}>{(o) => <option value={o.export}>{o.display}</option>}</For>
                    </select>
                    <Ic i="i-down" />
                  </span>
                ) : f.multiline ? (
                  <textarea id={id} class="pdfe-fsheet-input" data-fsheet-input="" aria-invalid={invalid()} aria-describedby={saidBy()} rows={3} value={start} ref={ref} onInput={typed} onBlur={() => void mine.commit()} />
                ) : (
                  <input
                    id={id}
                    class="pdfe-fsheet-input"
                    data-fsheet-input=""
                    aria-invalid={invalid()}
                    aria-describedby={saidBy()}
                    type="text"
                    enterkeyhint={index() >= 0 && index() < steps().length - 1 ? "next" : "done"}
                    value={start}
                    ref={ref}
                    onInput={typed}
                    onBlur={() => void mine.commit()}
                    onKeyDown={(e) => {
                      if (e.key !== "Enter" || e.isComposing || e.keyCode === 229) return;
                      e.preventDefault();
                      if (index() >= 0 && index() < steps().length - 1) step(1);
                      else close(true);
                    }}
                  />
                )}
                <button type="button" class="dlv-btn is-primary pdfe-fsheet-done" onMouseDown={hold} onClick={() => close(true)}>
                  {PDF_FORM_SHEET_WORDS.done}
                </button>
              </div>
              <Show when={refusal()}>
                {(r) => (
                  <div class="pdfe-fsheet-refused">
                    <p class="pdfe-fsheet-why" id={`${id}-why`} role="status">
                      <strong class="pdfe-what">{PDF_FORM_SHEET_WORDS.refused}</strong> {r().why}
                    </p>
                    <button type="button" class="dlv-btn pdfe-do" data-revert="" aria-label={PDF_EDIT_WORDS.revertField(fieldLabel(f.name))} onMouseDown={hold} onClick={revert}>
                      {PDF_EDIT_WORDS.revert}
                    </button>
                  </div>
                )}
              </Show>
            </>
          );
        }}
      </Show>
    </div>
  );
}
