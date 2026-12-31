// The PDF editor's controls: Edit in the surface's bar, Undo and Redo where the surface keeps a file's tools (as
// Office's are; every edit saves itself, so there is no Save), the tool bar over the page while editing (one button per
// group, the chosen group's tools and ink in the row under it, Apply redactions in Redact's), and the editor's one line
// (a conflict, held edits, a save that failed with its Retry, a refused form value with its Revert).

import { For, Show, createEffect, createMemo, flush, onSettled, untrack } from "solid-js";
import { Portal, type JSX } from "@solidjs/web";
import { ChromeTools, IconTool, StripHome, ToolGroup, watchScrollEnds } from "../ChromeTools";
import { useDeliverableHost } from "../hostContext";
import { Ic } from "../../ui";
import { PDF_EDIT_WORDS, refusedField, type PdfEditController, type PdfNotice } from "./pdfEditController";
import { INK_NIBS, PDF_COLORS, STAMP_WORDS, STROKE_WIDTHS, TOOL_GROUPS, TOOL_WORDS, cssOf, fieldLabel, hexOfRgb, nibOf, rgbOfHex, toolTip } from "./pdfEditModel";
import { TEXT_SIZES, canMove, hasWords, objectWord, steppedSize, stylesFor } from "./pdfObjects";
import type { PdfLiveOp } from "./pdfTypes";
import "../../i18n/catalogs/en/deliverables";
import { t, t as tr } from "../../i18n/t";
import { bracketed } from "../../i18n/join";

// The view's zoom menu and Thumbnails rail ride the same bar while editing; the view itself reads them from here.
export { PdfRailToggle, PdfThumbRail, PdfZoomMenu, type ZoomPick } from "./PdfViewTools";
// The form's foot sheet rides with the chrome the PDF view takes from here (the adapter reaches `../pdf/` through this
// module and the controller alone).
export { PdfFormFieldSheet } from "./PdfFormFieldSheet";

const same = (a: readonly number[], b: readonly number[]) => a.every((v, i) => Math.abs(v - (b[i] ?? -1)) < 1e-6);

/** What can be done with the chosen mark, in one line. */
function selectionHint(o: PdfLiveOp): string {
  const parts = [canMove(o) ? t("deliverables.hintLine.move") : t("deliverables.hintLine.onWords"), ...(hasWords(o) ? [t("deliverables.hintLine.edit")] : []), t("deliverables.hintLine.nudge"), t("deliverables.hintLine.delete")];
  return parts.join(" · ");
}

/**
 * A row of tools that scrolls sideways when the bar is narrow (a phone): it says which ends continue past the edge
 * (`data-more`, `data-scrolled`) so the stylesheet fades them and nothing sits off screen unannounced. The marks are
 * the surface's strips' own (ChromeTools.tsx `watchScrollEnds`): either direction of writing, and its size, its tools
 * and a tool changing width in place all move the end.
 */
function ScrollRow(props: { class: string; role?: "group"; "aria-label"?: string; title?: string; ref?: (el: HTMLDivElement) => void; children: JSX.Element }) {
  let el: HTMLDivElement | undefined;
  onSettled(() => (el ? watchScrollEnds(el) : undefined));
  return (
    <div class={props.class} role={props.role} aria-label={props["aria-label"]} title={props.title} ref={(e) => { el = e; props.ref?.(e); }}>
      {props.children}
    </div>
  );
}

/** A tool button of the bar: its glyph, its name for assistive tech and the tests, its tip with its key. */
function BarTool(props: { label: string; tip?: string; icon: string; pressed?: boolean; disabled?: boolean; menu?: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      class="pdfe-tool"
      aria-label={props.label}
      title={props.tip ?? props.label}
      aria-pressed={props.pressed === undefined ? undefined : props.pressed ? "true" : "false"}
      data-menu={props.menu ? "" : undefined}
      disabled={props.disabled}
      onClick={() => props.onClick()}
    >
      <Ic i={props.icon} class="pdfe-ic" />
      <span class="pdfe-tool-word">{props.label}</span>
    </button>
  );
}

/**
 * The editor's one line that can be put away. A refused form value says its field first, then why (beside it, or under it
 * where there is no room), with Revert; anything else is its own words. Its buttons keep the line's end at every width.
 */
function NoticeLine(props: { ctl: PdfEditController; notice: PdfNotice }) {
  const c = props.ctl;
  const field = () => refusedField(props.notice);
  /** The notice a pointer's press began on: what is said may change under it before it is let go. */
  let began: PdfNotice | null = null;
  const press = () => void (began = untrack(() => props.notice));
  const pressed = (e: MouseEvent) => (e.detail === 0 ? untrack(() => props.notice) : (began ?? untrack(() => props.notice)));
  /** From the keyboard, the line gone with its button: the keys go to the field it named, where the page shows it. */
  const after = (e: MouseEvent, name: string | null) => {
    const button = e.currentTarget as HTMLElement;
    const surface = button.closest(".dla-pdf") ?? document;
    if (e.detail !== 0 || name === null) return;
    flush();
    const el = button.isConnected ? null : surface.querySelector<HTMLElement>(`.pdfe-overlay [data-field="${CSS.escape(name)}"]`);
    (el?.querySelector<HTMLElement>("input") ?? el)?.focus({ preventScroll: true });
  };
  const dismiss = (e: MouseEvent) => {
    const at = pressed(e);
    c.dismissNotice(at);
    after(e, refusedField(at));
  };
  const revert = (e: MouseEvent) => {
    // A double press reverts the field it was for, never the next one named under it.
    if (e.detail > 1) return;
    const name = refusedField(pressed(e));
    if (name !== null && c.revertField(name)) after(e, name);
  };
  return (
    <div class="dlv-notice pdfe-notice pdfe-said" onPointerDown={press}>
      <p class="pdfe-said-t" role="status">
        <Show when={field() !== null} fallback={<span>{c.notice()}</span>}>
          <strong class="pdfe-what">{PDF_EDIT_WORDS.fieldRefused(fieldLabel(field() ?? ""))}</strong> <span>{c.refusals().get(field() ?? "")?.why}</span>
        </Show>
      </p>
      <Show when={field()}>
        {(name) => (
          // The press leaves the keys where they are: what is being typed isn't saved on the way to being reverted.
          <button type="button" class="dlv-btn pdfe-do" data-revert="" aria-label={PDF_EDIT_WORDS.revertField(fieldLabel(name()))} onMouseDown={(e) => e.preventDefault()} onClick={revert}>
            {PDF_EDIT_WORDS.revert}
          </button>
        )}
      </Show>
      <button type="button" class="dlv-icon-btn pdfe-do" aria-label={PDF_EDIT_WORDS.dismiss} title={PDF_EDIT_WORDS.dismiss} onClick={dismiss}>
        <Ic i="i-x" class="pdfe-ic" />
      </button>
    </div>
  );
}

const ALIGNS = [
  { v: 0, get label() { return t("deliverables.sheet.alignLeft"); }, icon: "i-al-l" },
  { v: 1, get label() { return t("deliverables.pdf.alignCenter"); }, icon: "i-al-c" },
  { v: 2, get label() { return t("deliverables.sheet.alignRight"); }, icon: "i-al-r" },
] as const;

/**
 * Edit, Undo and Redo: each one of the surface's icon tools, as Office's are (ChromeTools.tsx: named by its word, its
 * tip and its label). Every edit saves itself a moment after it is made, so no Save stands beside them.
 *
 * Edit is a two-way tool: pressed while the editor is on, and pressed again to leave it, its name the same either way.
 * The file keeps it in the bar at any width (ChromeTools' `kept`; a phone: at the end of its bottom bar), so a PDF that
 * is only read draws no row for one pencil, and the tool is still under the pointer when it is pressed again. Undo and
 * Redo stand where a file's tools do (the bar, the row under a narrow one, a phone's bottom bar) while there is an edit
 * to walk, live while a save lands in the background.
 */
export function PdfChromeTools(props: { ctl: PdfEditController }) {
  const c = props.ctl;
  const host = useDeliverableHost();
  const edit = () => <IconTool icon="i-edit" label={PDF_EDIT_WORDS.edit} class="pdfe-toggle" pressed={c.active()} disabled={c.phase() === "opening" || c.applying()} busy={c.phase() === "opening"} onClick={() => void (c.active() ? c.leave() : c.enter())} />;
  return (
    <Show when={c.offered()}>
      {/* A phone (Iter 1.5 P2-4): Edit stands in the top bar beside Notes and More, read or edited, so a PDF that is only
          read draws no bottom bar for one pencil; editing, the editor's own bars dock at the foot (`PdfEditToolbar`),
          Undo and Redo leading them. */}
      <Show
        when={host?.navMount?.() ?? null}
        keyed
        fallback={
          <ChromeTools label={t("deliverables.edit")} kept={edit()}>
            {/* Under a narrow bar, while the editor is on, they lead its own bar instead (`PdfEditToolbar`): no row of the
                surface's stacks over it. */}
            <Show when={(c.active() || c.dirty()) && !(c.active() && host?.toolsInRow?.())}>
              <PdfHistoryTools ctl={c} />
            </Show>
          </ChromeTools>
        }
      >
        {(el) => (
          <Portal mount={el}>
            {edit()}
            {/* Edits waiting with the editor off (put back from the journal): their Undo and Redo in reach, beside Edit. */}
            <Show when={!c.active() && c.dirty()}>
              <PdfHistoryTools ctl={c} />
            </Show>
          </Portal>
        )}
      </Show>
    </Show>
  );
}

/**
 * Undo and Redo, one group, wherever they stand (the surface's tools, or the editor's own bar): live while a save lands
 * in the background (an undo past it is saved by itself in turn).
 */
function PdfHistoryTools(props: { ctl: PdfEditController }) {
  const c = props.ctl;
  return (
    <ToolGroup label={t("deliverables.edit.history")}>
      <IconTool icon="i-undo" label={PDF_EDIT_WORDS.undo} keys="Meta+Z Control+Z" disabled={!c.canEdit() || (c.state()?.staged ?? 0) === 0 || c.busy()} onClick={() => void c.undo()} />
      <IconTool icon="i-redo" label={PDF_EDIT_WORDS.redo} keys="Meta+Shift+Z Control+Y" disabled={!c.canEdit() || (c.state()?.redo ?? 0) === 0 || c.busy()} onClick={() => void c.redo()} />
    </ToolGroup>
  );
}

/**
 * The tool bar over the page while editing, laid out as Acrobat's: the pointer and markup tools as one row of glyphs
 * (each with its tip and key), Delete, then the page tools (Pages, turn, a blank page). Under it, the
 * row of the tool or the chosen mark: a group's tools, a text box's size, alignment and colour, a stroke's width and
 * colour, a stamp's words. Changing any of them while a mark is chosen restyles that mark at once.
 */
export function PdfEditToolbar(props: { ctl: PdfEditController; view?: () => JSX.Element }) {
  const c = props.ctl;
  const host = useDeliverableHost();
  const group = () => TOOL_GROUPS.find((g) => g.id === c.group())!;
  const sel = () => c.selectedObject();
  /** What the row under the bar is for: the chosen mark's kind, else the tool's. */
  const subject = () => {
    const o = sel();
    if (o) return o.op.op === "text_box" ? "text" : o.op.op === "signature" ? "sign" : o.op.op;
    return c.tool();
  };
  const wants = () => {
    const k = subject();
    return {
      color: !!sel() ? stylesFor(sel()!.op).color : ["highlight", "underline", "strike", "ink", "rect", "arrow", "text", "note", "stamp"].includes(k),
      text: k === "text",
      width: ["ink", "rect", "arrow"].includes(k),
      nib: k === "ink",
      redact: k === "redact",
    };
  };
  /** Redactions staged and not yet applied: Apply redactions stays in reach whatever tool is chosen. */
  const staged = () => c.state()?.redactions ?? 0;
  const showSub = () => !!sel() || (c.tool() !== "select" && c.tool() !== "form") || staged() > 0;
  const st = () => c.style();
  /** A phone's surface: its tools fill the bottom bar (`host.keptFirst`), and the editor's bars go there too. */
  const phone = () => !!host?.keptFirst?.();
  let toolsRow: HTMLDivElement | undefined;
  /** Where the row stood (`scrollLeft`) as the chosen tool was last shown. */
  let shownAt = 0;
  /**
   * In the surface's one bar (a phone on its side) the chosen tool's row opens beside the tools and takes up to half
   * their line: the tool just chosen is brought back into view, clear of the fades, never its settings beside a tool
   * that slid out of sight. Anywhere else the two rows are stacked, and choosing a tool moves nothing.
   */
  const reveal = () => {
    const row = toolsRow?.closest(".dlv-bar-slot") ? toolsRow : null;
    const tool = row?.querySelector<HTMLElement>('[data-cluster="tools"] [aria-pressed="true"]');
    if (!row || !tool) return;
    const r = row.getBoundingClientRect(), t = tool.getBoundingClientRect();
    const clear = Math.max(0, Math.min(40, (r.width - t.width) / 2));
    if (t.right + clear > r.right) row.scrollLeft += t.right + clear - r.right;
    else if (t.left - clear < r.left) row.scrollLeft -= r.left + clear - t.left;
    shownAt = row.scrollLeft;
  };
  // The tool itself, not its group (Highlight to Underline shows the group's button too), and not whether a row is open
  // beside it: a mark chosen or let go opens and closes one with no tool chosen (`line`, below, sees to that). A memo, as
  // an effect alone runs again whenever what it reads does, its word the same or not.
  createEffect(
    createMemo(() => (c.active() ? c.tool() : "")),
    (on) => {
      if (!on) return;
      const frame = requestAnimationFrame(reveal);
      return () => cancelAnimationFrame(frame);
    },
  );
  /**
   * And as the tools' line changes width under a tool already chosen. The surface itself another width (the phone turned
   * on its side, the window resized) or the row drawn anew, always. The line alone (its settings growing, a chosen
   * mark's opening or closing beside it, styles arriving, a save widening the revision), only while the strip stands
   * where the tool was last shown: pulled along since, it is a person's, and what is under their finger stays there.
   */
  let lineWidth = -1, surfaceWidth = -1;
  /** Moved since the tool was last shown, by more than a wider line's shorter run takes back by itself. */
  const pulled = (row: HTMLElement) => Math.abs(Math.abs(row.scrollLeft) - Math.min(Math.abs(shownAt), row.scrollWidth - row.clientWidth)) > 1;
  const line = typeof ResizeObserver === "function"
    ? new ResizeObserver(([e]) => {
        const width = e!.contentRect.width, row = toolsRow;
        if (!row || width === lineWidth) return;
        lineWidth = width;
        const surface = row.closest(".dlv")?.clientWidth ?? 0, resized = surface !== surfaceWidth;
        surfaceWidth = surface;
        if (resized || !pulled(row)) reveal();
      })
    : null;
  onSettled(() => () => line?.disconnect());
  /** The row is drawn anew as the bar moves between the phone's foot and the surface's bar: the one there now is watched. */
  const watchLine = (el: HTMLDivElement) => {
    toolsRow = el;
    lineWidth = surfaceWidth = -1;
    line?.disconnect();
    line?.observe(el);
  };
  /** The gestures of the tool or the chosen mark, said in the sub-bar's tip. */
  const hint = () => (sel() ? selectionHint(sel()!.op) : ["mark", "sign", "redact"].includes(c.group()) ? TOOL_WORDS[c.tool()].hint : undefined);
  return (
    <>
      <Show when={c.active()}>
        {/* A phone: the editor's bars dock at the foot, over the keys and the Steer bar (Iter 1.5 P2-4). */}
        <StripHome foot={phone()}>
        {/* Its drags (a row pulled along) are the editor's, never the phone's swipe back, at the foot too (shell/swipeBack.ts). */}
        <div class="pdfe-bar" role="toolbar" aria-label={t("deliverables.pdf.pdfEditingTools")} data-busy={c.busy() ? "" : undefined} data-no-swipe-back="">
          <ScrollRow class="pdfe-groups" ref={watchLine}>
            {/* Under a narrow bar, and at a phone's foot, Undo and Redo lead this bar: never a row of the surface's stacked
                over it. */}
            <Show when={host?.toolsInRow?.() || phone()}>
              <div class="pdfe-cluster pdfe-history">
                <PdfHistoryTools ctl={c} />
              </div>
              <span class="pdfe-sep" aria-hidden="true" />
            </Show>
            <div class="pdfe-cluster" data-cluster="tools" role="group" aria-label={t("deliverables.bar.tools")}>
              <For each={TOOL_GROUPS}>
                {(g) => {
                  const t = () => (c.group() === g.id ? c.tool() : c.groupTool(g.id));
                  return (
                    <BarTool
                      label={g.label}
                      tip={g.tools.length > 1 ? tr("deliverables.list.is", { name: g.label, value: toolTip(t()) }) : toolTip(g.tools[0]!)}
                      icon={g.tools.length > 1 ? TOOL_WORDS[t()].icon : g.icon}
                      pressed={c.group() === g.id}
                      menu={g.tools.length > 1}
                      disabled={!c.canEdit()}
                      onClick={() => c.setTool(c.group() === g.id ? c.tool() : c.groupTool(g.id))}
                    />
                  );
                }}
              </For>
            </div>
            <span class="pdfe-sep pdfe-sep-apart" aria-hidden="true" />
            <div class="pdfe-cluster pdfe-cluster-end" role="group" aria-label={t("deliverables.page.one")}>
              <BarTool label={t("deliverables.pdf.deleteSelected")} tip={t("deliverables.pdf.deleteSelectedKey")} icon="i-trash" disabled={!c.canEdit() || !(c.selectedObject() || c.selectedMark())} onClick={() => c.deleteSelected()} />
              <span class="pdfe-sep" aria-hidden="true" />
              <BarTool label={PDF_EDIT_WORDS.pages} icon="i-pages" pressed={c.organizer()} disabled={!c.canEdit()} onClick={() => c.setOrganizer(!c.organizer())} />
              <BarTool label={t("deliverables.pdf.turnPageLeft")} icon="i-rotl" disabled={!c.canEdit()} onClick={() => c.turnPage(-90)} />
              <BarTool label={t("deliverables.pdf.turnPageRight")} icon="i-rotr" disabled={!c.canEdit()} onClick={() => c.turnPage(90)} />
              <BarTool label={t("deliverables.pdf.addABlankPage")} tip={t("deliverables.pdf.addABlankPageAfterThis")} icon="i-page-add" disabled={!c.canEdit()} onClick={() => void c.addBlankPage()} />
            </div>
            {/* The page and the zoom ride this bar while editing (the view's own row steps aside): two bars at most over
                the page, this one and the chosen tool's. */}
            <Show when={props.view}>
              {(view) => (
                <>
                  <span class="pdfe-sep" aria-hidden="true" />
                  <div class="pdfe-cluster pdfe-view" role="group" aria-label={t("deliverables.viewWord")}>
                    {view()()}
                  </div>
                </>
              )}
            </Show>
          </ScrollRow>
          <Show when={showSub()}>
            {/* What the tool or the chosen mark does under a pointer is its tip, never a line of words in the bar. */}
            <ScrollRow class="pdfe-sub" role="group" aria-label={sel() ? t("deliverables.pdf.styleOf", { what: objectWord(sel()!.op) }) : group().label} title={hint()}>
              <Show when={!sel() && group().tools.length > 1}>
                <div class="pdfe-seg">
                  <For each={group().tools}>
                    {(t) => (
                      <button type="button" class="pdfe-chip" aria-pressed={c.tool() === t ? "true" : "false"} aria-label={TOOL_WORDS[t].label} title={toolTip(t)} onClick={() => c.setTool(t)}>
                        <Ic i={TOOL_WORDS[t].icon} class="pdfe-ic" />
                        <span class="pdfe-tool-word">{TOOL_WORDS[t].label}</span>
                      </button>
                    )}
                  </For>
                </div>
              </Show>
              <Show when={wants().text}>
                <div class="pdfe-seg pdfe-size" role="group" aria-label={t("deliverables.ed.fontSize")}>
                  <button type="button" class="pdfe-chip" aria-label={t("deliverables.pdf.smallerText")} title={t("deliverables.pdf.smallerText")} disabled={st().size <= 6} onClick={() => c.setStyle({ size: steppedSize(st().size, false) })}>
                    <Ic i="i-minus" class="pdfe-ic" />
                  </button>
                  <label class="pdfe-size-pick">
                    <span class="pdfe-vh">{t("deliverables.ed.fontSize")}</span>
                    <select value={String(st().size)} onChange={(e) => c.setStyle({ size: Number((e.currentTarget as HTMLSelectElement).value) })}>
                      <Show when={!TEXT_SIZES.includes(st().size)}>
                        <option value={String(st().size)}>{st().size}</option>
                      </Show>
                      <For each={TEXT_SIZES}>{(n) => <option value={String(n)}>{n}</option>}</For>
                    </select>
                    <span class="pdfe-unit" aria-hidden="true">
                      {t("deliverables.pdf.pt")}
                    </span>
                  </label>
                  <button type="button" class="pdfe-chip" aria-label={t("deliverables.pdf.largerText")} title={t("deliverables.pdf.largerText")} disabled={st().size >= 96} onClick={() => c.setStyle({ size: steppedSize(st().size, true) })}>
                    <Ic i="i-plus" class="pdfe-ic" />
                  </button>
                </div>
                <div class="pdfe-seg" role="radiogroup" aria-label={t("deliverables.ed.alignment")}>
                  <For each={ALIGNS}>
                    {(a) => (
                      <button type="button" role="radio" class="pdfe-chip" aria-checked={st().align === a.v ? "true" : "false"} aria-label={a.label} title={a.label} onClick={() => c.setStyle({ align: a.v })}>
                        <Ic i={a.icon} class="pdfe-ic" />
                      </button>
                    )}
                  </For>
                </div>
              </Show>
              <Show when={wants().width}>
                <div class="pdfe-seg" role="radiogroup" aria-label={t("deliverables.pdf.stroke")}>
                  <For each={STROKE_WIDTHS}>
                    {(w) => (
                      <button type="button" role="radio" class="pdfe-chip pdfe-stroke" aria-checked={Math.abs(st().width - w) < 0.01 ? "true" : "false"} aria-label={t("deliverables.pdf.strokeOf", { n: String(w) })} title={t("deliverables.pdf.strokeOf", { n: String(w) })} onClick={() => c.setStyle({ width: w })}>
                        <svg class="pdfe-ic" viewBox="0 0 20 20" aria-hidden="true">
                          <path d="M3 10h14" style={{ "stroke-width": w + 0.5 }} />
                        </svg>
                      </button>
                    )}
                  </For>
                </div>
              </Show>
              <Show when={wants().nib}>
                {/* Acrobat's pen and highlighter pen: the same ink, opaque or at 40% (the page reads through a marker). */}
                <div class="pdfe-seg" role="radiogroup" aria-label={t("deliverables.pdf.nib")}>
                  <For each={INK_NIBS}>
                    {(n) => (
                      <button type="button" role="radio" class="pdfe-chip" aria-checked={nibOf(st().opacity) === n.id ? "true" : "false"} aria-label={n.label} title={`${n.label} · ${Math.round(n.opacity * 100)}%`} onClick={() => c.setStyle({ opacity: n.opacity })}>
                        <Ic i={n.icon} class="pdfe-ic" />
                        <span class="pdfe-tool-word">{n.label}</span>
                      </button>
                    )}
                  </For>
                </div>
              </Show>
              <Show when={wants().redact}>
                {/* Acrobat's redaction preview: the staged areas as applying leaves them, solid black, then back to outlines.
                    Staged areas are never saved by themselves: Apply redactions removes what's under them, asked first. */}
                <div class="pdfe-seg">
                  <button
                    type="button"
                    class="pdfe-chip"
                    aria-pressed={c.redactPreview() ? "true" : "false"}
                    aria-label={PDF_EDIT_WORDS.redactPreview}
                    title={PDF_EDIT_WORDS.redactPreview}
                    disabled={(c.state()?.redactions ?? 0) === 0}
                    onClick={() => c.setRedactPreview(!c.redactPreview())}
                  >
                    <Ic i="i-eye" class="pdfe-ic" />
                    <span class="pdfe-tool-word">{PDF_EDIT_WORDS.redactPreview}</span>
                  </button>
                </div>
              </Show>
              {/* Staged areas are never saved by themselves: Apply redactions, with their count, stays in the sub-bar under
                  every tool (and a phone's foot) until they are applied or removed, its words never folded away. */}
              <Show when={staged() > 0}>
                <div class="pdfe-seg pdfe-apply-seg">
                  <button
                    type="button"
                    class="pdfe-chip pdfe-apply-redactions"
                    aria-label={bracketed(PDF_EDIT_WORDS.applyRedactions, String(staged()))}
                    title={bracketed(PDF_EDIT_WORDS.applyRedactions, String(staged()))}
                    disabled={!c.canEdit() || c.busy()}
                    onClick={() => void c.applyRedactions()}
                  >
                    <Ic i="i-redact" class="pdfe-ic" />
                    <span class="pdfe-tool-word">{bracketed(PDF_EDIT_WORDS.applyRedactions, String(staged()))}</span>
                  </button>
                </div>
              </Show>
              <Show when={wants().color}>
                <div class="pdfe-swatches" role="radiogroup" aria-label={t("deliverables.sheet.colour")}>
                  <For each={PDF_COLORS}>
                    {(k) => (
                      <button
                        type="button"
                        role="radio"
                        class="pdfe-swatch"
                        aria-checked={same(c.color(), k.rgb) ? "true" : "false"}
                        aria-label={k.label}
                        title={k.label}
                        style={{ "--pdfe-swatch": cssOf(k.rgb) }}
                        onClick={() => c.setColor(k.rgb)}
                      />
                    )}
                  </For>
                  <label class="pdfe-swatch pdfe-swatch-custom" title={t("deliverables.pdf.customColour")} data-checked={PDF_COLORS.some((k) => same(c.color(), k.rgb)) ? undefined : ""} style={{ "--pdfe-swatch": cssOf(c.color()) }}>
                    <input type="color" class="pdfe-color" aria-label={t("deliverables.pdf.customColour")} value={hexOfRgb(c.color())} onInput={(e) => {
                      const rgb = rgbOfHex((e.currentTarget as HTMLInputElement).value);
                      if (rgb) c.setColor(rgb);
                    }} />
                  </label>
                </div>
              </Show>
              <Show when={!sel() && c.group() === "stamp"}>
                <div class="pdfe-seg">
                  <For each={STAMP_WORDS}>
                    {(w) => (
                      <button type="button" class="pdfe-chip" aria-pressed={c.stampWord() === w ? "true" : "false"} onClick={() => c.setStampWord(w)}>
                        {w}
                      </button>
                    )}
                  </For>
                </div>
              </Show>
              <Show when={!sel() && c.group() === "sign"}>
                <button type="button" class="pdfe-chip" onClick={() => c.setPadOpen(true)}>
                  {c.signature() ? t("deliverables.pdf.changeSignature") : t("deliverables.pdf.makeASignature")}
                </button>
              </Show>
            </ScrollRow>
          </Show>
        </div>
        </StripHome>
      </Show>

      <Show when={c.conflict()}>
        <p class="dlv-notice pdfe-notice dlv-save-notice" role="alert">
          <span>{c.notice()}</span>
          <span class="dlv-notice-actions">
            <button type="button" class="dlv-retry" onClick={() => void c.downloadMine()}>
              {PDF_EDIT_WORDS.keepCopy}
            </button>
            <button type="button" class="dlv-retry" onClick={() => void c.discard()}>
              {PDF_EDIT_WORDS.discard}
            </button>
          </span>
        </p>
      </Show>
      <Show when={!c.conflict() && c.state()?.held}>
        <p class="dlv-notice pdfe-notice" role="status">
          <span>{t("deliverables.pdf.held")}</span>
          <span class="dlv-notice-actions">
            <button type="button" class="dlv-link" onClick={() => void c.retryHeld()}>
              {PDF_EDIT_WORDS.tryAgain}
            </button>
            <button type="button" class="dlv-link" onClick={() => void c.discard()}>
              {PDF_EDIT_WORDS.discard}
            </button>
          </span>
        </p>
      </Show>
      <Show when={!c.conflict() && c.saveError()}>
        <p class="dlv-notice pdfe-notice dlv-save-notice" role="alert">
          <span>{c.saveError()}</span>
          <span class="dlv-notice-actions">
            {/* Retry only: a failed save is never dismissed into a dead end (the bar's Save failed has no action of its own). */}
            <button type="button" class="dlv-retry" onClick={() => void c.retry()}>
              {PDF_EDIT_WORDS.retry}
            </button>
          </span>
        </p>
      </Show>
      <Show when={!c.conflict() && c.shownNotice()}>{(n) => <NoticeLine ctl={c} notice={n()} />}</Show>
      <Show when={c.phase() === "opening"}>
        <p class="pdfe-opening" role="status">
          {PDF_EDIT_WORDS.opening}
        </p>
      </Show>
    </>
  );
}
