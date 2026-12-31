// What editing draws over the page shown, in page space (points, y down) under a box that is the page's, so it lines
// up with pdf.js's drawing at any zoom:
//
//   - the marks placed while editing, drawn here as live objects (`pdfObjects.ts`) until Save bakes them in: in Select
//     each one is chosen with a click or a tap, dragged to move it, resized from its handles (an arrow from its ends),
//     double-clicked to type its words again; the bar restyles it, keys nudge, duplicate and delete it;
//   - the file's own marks to choose, move, delete, and (a note) type again;
//   - the stroke, box or arrow being drawn, staged redaction boxes (red until Save removes what is under them), the
//     form's fields to fill, and a text box or a note being typed.
//
// Text tools leave the page's words to the text layer: chosen words are marked when the pen or mouse lets go (a finger
// confirms with the bar's button).

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { nameDir } from "../../hive/provenance";
import type { PdfWords } from "../adapters/pdfWords";
import type { PdfEditController, PdfFieldValue, PdfTyping } from "./pdfEditController";
import { Ic } from "../../ui";
import { PDF_COLORS, addInkPoint, boxStyle, cssOf, fieldLabel, fieldValues, fillable, fillsInSheet, inkPath, marksAfter, movable, pointRects, rectBetween, redactionPreview, selectionRects, shifted, toPoint, tooSmall } from "./pdfEditModel";
import { FSHEET_INPUT } from "./PdfFormFieldSheet";
import { holdToMaxLen } from "./pdfMaxLen";
import { NOTE_SIZE, PDF_OBJECT_WORDS, TEXT_LEADING, TEXT_PAD, boxOf, canMove, handlesOf, hasWords, objectWord, resized, shownHandles, stampMetrics, translated, typedWords, unsupportedChar, type PdfHandle, type PdfObject } from "./pdfObjects";
import type { PdfFieldWidget, PdfFormField, PdfLiveOp, PdfOp, PdfStagedOp, Point, Rect, Rgb } from "./pdfTypes";
import "../../i18n/catalogs/en/deliverables";
import { activeLocale } from "../../i18n/store";
import { t, t as tr } from "../../i18n/t";

type Draft =
  | { kind: "ink"; points: Point[] }
  | { kind: "box"; from: Point; to: Point }
  | { kind: "move"; id: string; from: Point; to: Point; rect: Rect; at: Screen; moving: boolean }
  | { kind: "grab"; oid: string; handle: PdfHandle | "move"; from: Point; to: Point; op: PdfLiveOp; at: Screen; moving: boolean };

/** Where a press began on screen (CSS pixels) and with what: slop and double taps are measured on screen. */
type Screen = { x: number; y: number; touch: boolean };

export const PDF_OVERLAY_WORDS = {
  hiddenRedactions: (n: number) => t(n === 1 ? "deliverables.pdf.hiddenOne" : "deliverables.pdf.hiddenMany", { n: String(n) }),
  get edit() { return t("deliverables.ed.editText"); },
  get editNote() { return t("deliverables.edit"); },
  get duplicate() { return t("deliverables.ed.duplicate"); },
  get delete() { return t("deliverables.ed.delete"); },
  get markup() { return t("deliverables.pdf.markSelectedText"); },
  get highlight() { return t("deliverables.pdf.tool.highlight"); },
  get underline() { return t("deliverables.ed.underline"); },
  get strike() { return t("deliverables.pdf.tool.strike"); },
  get copy() { return t("deliverables.copy"); },
  get notSaved() { return t("deliverables.pdf.notSavedSaid"); },
} as const;

/** What a mark the file has is, read aloud; a kind with no word here is said as the PDF names it. */
const MARK_KINDS = {
  Highlight: "deliverables.pdf.tool.highlight",
  Underline: "deliverables.ed.underline",
  StrikeOut: "deliverables.pdf.tool.strike",
  Text: "deliverables.pdf.tool.note",
  FreeText: "deliverables.ed.text",
  Ink: "deliverables.pdf.tool.ink",
  Square: "deliverables.pdf.tool.box",
  Line: "deliverables.ed.line",
  Stamp: "deliverables.pdf.tool.stamp",
} as const;
const markKind = (subtype: string): string => (activeLocale() !== "en" && Object.hasOwn(MARK_KINDS, subtype) ? t(MARK_KINDS[subtype as keyof typeof MARK_KINDS]) : subtype);

/** The floating bar's inks: Acrobat's first four (a highlighter's yellow, then green, blue and red). */
const MARKUP_INKS = ["yellow", "green", "blue", "red"] as const;

const STAMP_WIDTH = 150;
const SIGN_WIDTH = 170;
/** Two presses on one object this close together are a double click (a double tap on a finger's screen). */
const DOUBLE_MS = 420;
/** How far a press moves on screen before it is a drag, and how near a second tap lands to be a double tap. */
const SLOP = { touch: 8, mouse: 3 } as const;
const DOUBLE_REACH = { touch: 14, mouse: 6 } as const;
/** A finger's screen right now (a tablet's keyboard and trackpad change it). */
const coarseNow = () => typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;

const pct = (v: number, of: number) => `${(v / (of || 1)) * 100}%`;
const grown = (r: Rect, by: number): Rect => [r[0] - by, r[1] - by, r[2] + by, r[3] + by];

/** Where a handle stands on a box (or an arrow's end). */
function handlePoint(h: PdfHandle, box: Rect, op: PdfLiveOp): Point {
  if (op.op === "arrow") return h === "from" ? op.from : op.to;
  const x = h.includes("w") ? box[0] : h.includes("e") ? box[2] : (box[0] + box[2]) / 2;
  const y = h.includes("n") ? box[1] : h.includes("s") ? box[3] : (box[1] + box[3]) / 2;
  return [x, y];
}

/** One live object, drawn in page space as the engine will draw it on Save. */
function ObjectShape(props: { op: PdfLiveOp }): JSX.Element {
  const o = props.op;
  const color = "color" in o && o.color ? cssOf(o.color) : undefined;
  switch (o.op) {
    case "highlight":
      return (
        <g class="pdfe-o-highlight">
          <For each={o.rects}>{(r) => <rect x={r[0]} y={r[1]} width={r[2] - r[0]} height={r[3] - r[1]} style={{ fill: color, opacity: o.opacity ?? 0.45 }} />}</For>
        </g>
      );
    case "underline":
    case "strike":
      return (
        <g style={{ stroke: color }} class="pdfe-o-line">
          <For each={o.rects}>
            {(r) => {
              const h = r[3] - r[1];
              const y = o.op === "underline" ? r[3] - h * 0.08 : (r[1] + r[3]) / 2;
              return <line x1={r[0]} x2={r[2]} y1={y} y2={y} style={{ "stroke-width": Math.max(1, h * 0.07) }} />;
            }}
          </For>
        </g>
      );
    case "note":
      return (
        <g class="pdfe-o-note" transform={`translate(${o.at[0]} ${o.at[1]})`}>
          <path d={`M1 1h${NOTE_SIZE - 2}v${NOTE_SIZE - 7}h-7l-5 5v-5H1z`} style={{ fill: color }} />
          <path d="M5 6h10M5 10h7" class="pdfe-o-note-lines" />
        </g>
      );
    case "ink":
      return (
        <g class="pdfe-o-ink" style={{ stroke: color, "stroke-width": o.width ?? 2, opacity: o.opacity ?? 1 }}>
          <For each={o.strokes}>{(s) => <path class="pdfe-ink-path" d={inkPath(s)} fill="none" stroke-linecap="round" stroke-linejoin="round" />}</For>
        </g>
      );
    case "rect":
      return <rect class="pdfe-o-rect" x={o.rect[0]} y={o.rect[1]} width={o.rect[2] - o.rect[0]} height={o.rect[3] - o.rect[1]} style={{ stroke: color, "stroke-width": o.width ?? 2, fill: o.fill ? cssOf(o.fill) : "none" }} />;
    case "arrow": {
      const w = o.width ?? 2;
      const a = Math.atan2(o.to[1] - o.from[1], o.to[0] - o.from[0]);
      // The engine's head (`/LE [/None /OpenArrow]`): two strokes at ±30°, about 8pt long at the usual width.
      const len = Math.max(8, w * 4);
      const p = (t: number): string => `${o.to[0] - len * Math.cos(a + t)},${o.to[1] - len * Math.sin(a + t)}`;
      return (
        <g class="pdfe-o-arrow" style={{ stroke: color, "stroke-width": w }}>
          <line x1={o.from[0]} y1={o.from[1]} x2={o.to[0]} y2={o.to[1]} />
          <polyline points={`${p(Math.PI / 6)} ${o.to[0]},${o.to[1]} ${p(-Math.PI / 6)}`} />
        </g>
      );
    }
    case "stamp": {
      const m = stampMetrics(o.text, o.width);
      const b = boxOf(o);
      const lines = o.text.split("\n").filter((l) => l.trim());
      return (
        <g class="pdfe-o-stamp" style={{ stroke: color, fill: color }} transform={o.angle ? `rotate(${-o.angle} ${o.center[0]} ${o.center[1]})` : undefined}>
          <rect x={b[0] + m.font * 0.1} y={b[1] + m.font * 0.1} width={b[2] - b[0] - m.font * 0.2} height={b[3] - b[1] - m.font * 0.2} rx={m.font * 0.18} style={{ fill: "none", "stroke-width": Math.max(1, m.font * 0.1) }} />
          <For each={lines}>
            {(l, i) => (
              <text x={o.center[0]} y={b[1] + m.font * (0.4 + 1 + i() * 1.2) - m.font * 0.12} style={{ "font-size": `${m.font}px`, stroke: "none" }} text-anchor="middle">
                {l.trim().toUpperCase()}
              </text>
            )}
          </For>
        </g>
      );
    }
    case "signature": {
      const r = o.rect;
      if (o.ink.kind === "image") return <image href={`data:image/png;base64,${o.ink.png_base64}`} x={r[0]} y={r[1]} width={r[2] - r[0]} height={r[3] - r[1]} preserveAspectRatio="xMidYMid meet" />;
      const pts = o.ink.strokes.flat();
      const bx = pts.length ? [Math.min(...pts.map((p) => p[0])), Math.min(...pts.map((p) => p[1])), Math.max(...pts.map((p) => p[0])), Math.max(...pts.map((p) => p[1]))] : [0, 0, 1, 1];
      const k = Math.min((r[2] - r[0]) / Math.max(1, bx[2]! - bx[0]!), (r[3] - r[1]) / Math.max(1, bx[3]! - bx[1]!));
      const ox = r[0] + ((r[2] - r[0]) - (bx[2]! - bx[0]!) * k) / 2 - bx[0]! * k;
      const oy = r[1] + ((r[3] - r[1]) - (bx[3]! - bx[1]!) * k) / 2 - bx[1]! * k;
      return (
        <g class="pdfe-o-ink" style={{ stroke: color ?? cssOf([0.08, 0.13, 0.32]), "stroke-width": (o.ink.width ?? 2.5) * k }}>
          <For each={o.ink.strokes}>{(s) => <path class="pdfe-ink-path" d={inkPath(s.map((p): Point => [ox + p[0] * k, oy + p[1] * k]))} fill="none" stroke-linecap="round" stroke-linejoin="round" />}</For>
        </g>
      );
    }
    case "redact":
      return (
        <For each={o.areas.flatMap((a) => a.rects)}>{(r) => <rect class="pdfe-redact" x={r[0]} y={r[1]} width={r[2] - r[0]} height={r[3] - r[1]} />}</For>
      );
    default:
      return <g />;
  }
}

export function PdfPageOverlay(props: { ctl: PdfEditController; words: PdfWords; pageSize: { width: number; height: number } }) {
  const c = props.ctl;
  const words = props.words;
  let root: HTMLDivElement | undefined;
  const [draft, setDraft] = createSignal<Draft | null>(null, { ownedWrite: true });
  const [chosenWords, setChosenWords] = createSignal(false, { ownedWrite: true });
  const page = () => c.page();
  const size = () => props.pageSize;
  const tool = () => c.tool();
  const typing = () => {
    const t = c.typing();
    return t && t.page === page() ? t : null;
  };
  const drawing = () => ["ink", "rect", "arrow", "text", "note", "stamp", "sign", "redact"].includes(tool());
  const textTool = () => tool() === "highlight" || tool() === "underline" || tool() === "strike";
  const choosing = () => tool() === "select" && c.canEdit();

  createEffect(size, (s) => c.setPageSize(s));

  /** The file's own marks on this page, as the staged ops leave them; none once pages are rearranged (until Save). */
  const marks = createMemo(() => {
    const i = c.inspection();
    if (!i || c.pagesChanged()) return [];
    return marksAfter(i.annotations, c.ops()).filter((a) => a.page === page() && a.editable);
  });
  const fields = createMemo(() => {
    const i = c.inspection();
    if (!i || c.pagesChanged()) return [];
    return i.form_fields.filter((f) => fillable(f) && f.widgets.some((w) => w.page === page()));
  });
  const values = createMemo(() => fieldValues(c.inspection()?.form_fields ?? [], c.ops()));
  /** Live objects on this page, oldest first. */
  const objects = createMemo(() => c.objects().filter((o) => o.page === page()));
  /** Redaction boxes the engine follows through page changes (live ones are drawn with the objects). */
  const redactions = createMemo(() => {
    const live = new Set(c.objects().map((o) => o.oid));
    return redactionPreview(
      c.ops().filter((o) => !(o.op === "redact" && o.oid && live.has(o.oid))),
      page(),
    );
  });

  /** The object being dragged or resized, as it stands under the pointer. */
  const grabbed = createMemo(() => {
    const d = draft();
    if (d?.kind !== "grab") return null;
    const delta: Point = [d.to[0] - d.from[0], d.to[1] - d.from[1]];
    return { oid: d.oid, op: d.handle === "move" ? translated(d.op, delta, size()) : resized(d.op, d.handle, delta, size()) };
  });
  const opOf = (o: PdfObject): PdfLiveOp => {
    const g = grabbed();
    return g && g.oid === o.oid ? g.op : o.op;
  };
  const chosen = createMemo(() => {
    const o = c.selectedObject();
    return o && o.page === page() ? o : undefined;
  });

  /** The file's own mark chosen on this page (none while pages are rearranged). */
  const chosenMark = createMemo(() => c.selectedMark());
  /** A note's words, as the staged edits leave them (its tip). */
  const wordsOf = (a: { id: string; contents?: string | null }) => c.noteWords().get(a.id) ?? a.contents ?? "";
  /** Each floating bar's height on screen (whether it fits over its words), and half its width (how near the page's
   * edge its middle may stand, so it never runs past the page). */
  const [markPopH, setMarkPopH] = createSignal(40, { ownedWrite: true });
  const [pickPopH, setPickPopH] = createSignal(40, { ownedWrite: true });
  const measurePop = (el: HTMLElement, setH: (h: number) => void) => {
    const measure = () => {
      el.style.setProperty("--pdfe-half", `${Math.ceil(el.offsetWidth / 2) + 4}px`);
      setH(el.offsetHeight);
    };
    queueMicrotask(measure);
    if (typeof ResizeObserver !== "function") return;
    // Watched while it is drawn: a ref can't register a cleanup (Solid 2), so the observer lets go once the bar is gone.
    const ro = new ResizeObserver(() => (el.isConnected ? measure() : ro.disconnect()));
    ro.observe(el);
  };

  const pointOf = (e: { clientX: number; clientY: number }): Point => {
    const r = root!.getBoundingClientRect();
    const s = r.width > 0 ? r.width / (size().width || 1) : c.scale();
    return toPoint(e.clientX - r.left, e.clientY - r.top, s);
  };

  // ------------------------------------------------------------------------------------------------ pointer

  let lastPress: { id: string; at: number; s: Screen } | null = null;
  /** A second press on the same object, soon and near on screen (a finger's reach is wider): its words open. */
  const doublePress = (id: string, s: Screen) => {
    const now = Date.now();
    const reach = s.touch ? DOUBLE_REACH.touch : DOUBLE_REACH.mouse;
    const twice = !!lastPress && lastPress.id === id && now - lastPress.at < DOUBLE_MS && Math.hypot(s.x - lastPress.s.x, s.y - lastPress.s.y) < reach;
    lastPress = twice ? null : { id, at: now, s };
    return twice;
  };
  /** Keys stay with the editor after a press: the chosen mark takes focus, else the page view does. */
  const keepFocus = (el: HTMLElement | null) => {
    const to = el ?? (root?.closest(".dla-pdf-view") as HTMLElement | null);
    if (to && document.activeElement !== to) to.focus({ preventScroll: true });
  };
  let held: number | null = null;

  const onDown = (e: PointerEvent) => {
    if (!root || !c.canEdit() || e.button !== 0 || !e.isPrimary || typing()) return;
    const p = pointOf(e);
    const at: Screen = { x: e.clientX, y: e.clientY, touch: e.pointerType === "touch" || e.pointerType === "pen" };
    const target = e.target as Element | null;
    if (tool() === "select") {
      const handle = (target?.closest?.("[data-handle]") as HTMLElement | null)?.dataset.handle as PdfHandle | undefined;
      const sel = untrack(chosen);
      if (handle && sel) {
        setDraft({ kind: "grab", oid: sel.oid, handle, from: p, to: p, op: sel.op, at, moving: false });
      } else {
        const hitObj = target?.closest?.("[data-obj]") as HTMLElement | null;
        const o = hitObj ? untrack(objects).find((x) => x.oid === hitObj.dataset.obj) : undefined;
        if (o) {
          const was = untrack(c.selected) === o.oid;
          c.setSelected(o.oid);
          keepFocus(hitObj);
          if (doublePress(o.oid, at) && hasWords(o.op)) {
            e.preventDefault();
            c.editWords(o.oid);
            return;
          }
          // A finger chooses a mark first and drags only the chosen one: a swipe from any other mark scrolls the page.
          if (!canMove(o.op) || (at.touch && !was)) return;
          setDraft({ kind: "grab", oid: o.oid, handle: "move", from: p, to: p, op: o.op, at, moving: false });
        } else {
          const hit = target?.closest?.("[data-mark]") as HTMLElement | null;
          const id = hit?.dataset.mark ?? null;
          c.setSelected(id);
          keepFocus(hit);
          const a = id ? marks().find((m) => m.id === id) : undefined;
          if (!a) return;
          if (doublePress(a.id, at) && c.editWords(a.id)) return void e.preventDefault();
          if (!movable(a)) return;
          setDraft({ kind: "move", id: a.id, from: p, to: p, rect: a.rect, at, moving: false });
        }
      }
    } else if (tool() === "ink") (setDraft({ kind: "ink", points: [p] }), keepFocus(null));
    else if (drawing()) (setDraft({ kind: "box", from: p, to: p }), keepFocus(null));
    else return;
    root.setPointerCapture?.(e.pointerId);
    held = e.pointerId;
    e.preventDefault();
  };
  const onMove = (e: PointerEvent) => {
    const d = draft();
    if (!d) return;
    const p = pointOf(e);
    if (d.kind === "ink") return void setDraft({ ...d, points: addInkPoint(d.points, p) });
    if (d.kind === "grab" || d.kind === "move") {
      // A press is a drag only once it has moved past the slop on screen (a tap's wobble moves nothing).
      if (!d.moving && Math.hypot(e.clientX - d.at.x, e.clientY - d.at.y) < (d.at.touch ? SLOP.touch : SLOP.mouse)) return;
      return void setDraft({ ...d, to: p, moving: true });
    }
    setDraft({ ...d, to: p });
  };
  /** Escape mid-drag, or a pinch begun: the drag, stroke or box is dropped and nothing is staged. */
  const cancelDraft = () => {
    // A mouse still choosing words: they go, and the tool stays.
    if (words.gliding()) return (words.clear(), true);
    if (!untrack(draft)) return false;
    setDraft(null);
    if (held !== null && root?.hasPointerCapture?.(held)) root.releasePointerCapture(held);
    held = null;
    return true;
  };
  onSettled(() => c.onCancelDraft(cancelDraft));
  const onCancel = () => setDraft(null);
  const onUp = () => {
    const d = draft();
    const g = untrack(grabbed);
    setDraft(null);
    if (!d) return;
    const pg = page();
    const color = c.color();
    const width = c.style().width;
    held = null;
    if (d.kind === "grab") {
      if (!g || !d.moving || Math.hypot(d.to[0] - d.from[0], d.to[1] - d.from[1]) < 0.05) return;
      const word = objectWord(d.op);
      void c.changeObject(d.oid, g.op, d.handle === "move" ? `Move ${word}` : `Resize ${word}`);
      return;
    }
    if (d.kind === "move") {
      const delta: Point = [d.to[0] - d.from[0], d.to[1] - d.from[1]];
      if (!d.moving || Math.hypot(delta[0], delta[1]) < 0.05) return;
      void c.stage({ op: "move_annot", page: pg, id: d.id, rect: shifted(d.rect, delta, size()), oid: `mark:${d.id}` } as PdfLiveOp, "Move mark");
      return;
    }
    if (d.kind === "ink") {
      if (d.points.length < 2) return;
      // A marker's nib says its opacity; a pen's full ink is left unsaid (the engine's own default).
      const opacity = c.style().opacity;
      void c.place({ op: "ink", page: pg, strokes: [d.points], color, width, ...(opacity < 1 ? { opacity } : {}) });
      return;
    }
    const r = rectBetween(d.from, d.to, size());
    const small = tooSmall(r);
    switch (tool()) {
      case "rect":
        if (!small) void c.place({ op: "rect", page: pg, rect: r, color, width });
        return;
      case "arrow":
        if (Math.hypot(d.to[0] - d.from[0], d.to[1] - d.from[1]) >= 6) void c.place({ op: "arrow", page: pg, from: d.from, to: d.to, color, width });
        return;
      case "redact":
        if (!small) void c.place({ op: "redact", areas: [{ page: pg, rects: [r] }] });
        return;
      case "stamp": {
        const center: Point = small ? d.from : [(r[0] + r[2]) / 2, (r[1] + r[3]) / 2];
        void c.place({ op: "stamp", page: pg, center, width: small ? STAMP_WIDTH : Math.max(60, r[2] - r[0]), text: c.stampWord().toUpperCase(), color });
        return;
      }
      case "sign": {
        const s = c.signature();
        if (!s) return void c.setPadOpen(true);
        const w = small ? SIGN_WIDTH : r[2] - r[0];
        const h = w / (s.aspect || 3);
        const at: Point = small ? [d.from[0] - w / 2, d.from[1] - h / 2] : [r[0], r[1]];
        const rect = rectBetween(at, [at[0] + w, at[1] + h], size());
        void c.place({ op: "signature", page: pg, rect, ink: s.ink, color });
        return;
      }
      case "text": {
        const lineH = c.style().size * TEXT_LEADING + TEXT_PAD * 2;
        c.setTyping({ kind: "text", page: pg, rect: small ? rectBetween(d.from, [d.from[0] + 200, d.from[1] + lineH], size()) : r, at: d.from, text: "" });
        return;
      }
      case "note":
        c.setTyping({ kind: "note", page: pg, rect: rectBetween(d.from, [d.from[0] + 200, d.from[1] + 64], size()), at: d.from, text: "" });
        return;
    }
  };

  // ------------------------------------------------------------------------------------------------ marking words

  /**
   * Words chosen in Select (Acrobat's and Preview's way): a small bar over them marks them (highlight, underline,
   * strike, in one of four inks) or copies them, and Select stays the tool. With a markup tool chosen, words are
   * marked as the pointer lets go instead (`markWords`), and this bar never shows: nothing is marked twice.
   */
  const [picked, setPicked] = createSignal<{ rects: Rect[]; text: string } | null>(null, { ownedWrite: true });
  /** The bar's ink: chosen in the bar, else each mark's own (yellow highlights, blue underlines, red strikes). */
  const [pickInk, setPickInk] = createSignal<Rgb | null>(null, { ownedWrite: true });
  /** A press on the page under way: the bar waits for it to let go (a drag still choosing words). */
  let pressing = false;
  const readPicked = () => {
    if (untrack(tool) !== "select" || !untrack(c.canEdit) || untrack(typing) || pressing) return void setPicked(null);
    const rects = chosenRects();
    const text = rects.length ? (words.read()?.text ?? getSelection()?.toString() ?? "").trim() : "";
    setPicked(rects.length && text ? { rects, text } : null);
  };
  const letWordsGo = () => {
    words.clear();
    getSelection()?.removeAllRanges();
  };
  const dropPicked = () => {
    letWordsGo();
    setPicked(null);
  };
  const markPicked = (op: "highlight" | "underline" | "strike") => {
    const p = untrack(picked);
    if (!p || !untrack(c.canEdit)) return;
    const ink = untrack(pickInk) ?? c.inkOf(op);
    void c.place({ op, page: page(), rects: p.rects, color: ink, ...(op === "highlight" ? { opacity: 0.45 } : {}) });
    dropPicked();
  };
  const copyPicked = async () => {
    const p = untrack(picked);
    if (!p) return;
    try {
      await navigator.clipboard.writeText(p.text);
    } catch {
      // A browser that keeps the clipboard from a page: the words are still chosen, so its own copy takes them.
      if (typeof document !== "undefined" && document.execCommand?.("copy") === false) return;
    }
    dropPicked();
  };
  const pickedBox = createMemo(() => {
    const p = picked();
    if (!p) return null;
    return p.rects.reduce<Rect>((b, r) => [Math.min(b[0], r[0]), Math.min(b[1], r[1]), Math.max(b[2], r[2]), Math.max(b[3], r[3])], [Infinity, Infinity, -Infinity, -Infinity]);
  });
  // Another tool, another page or typing: the bar goes (the words stay chosen).
  createEffect(
    () => [tool(), page(), !!typing()] as const,
    () => void setPicked(null),
  );

  /** Words chosen on this page, in page space: a mouse's (`words`), else the browser's own on its text layer; none when
   * the choice is elsewhere. */
  const chosenRects = (): Rect[] => {
    const pick = words.read();
    if (pick) return pointRects(pick.rects, size());
    const sel = typeof getSelection === "function" ? getSelection() : null;
    const box = root?.parentElement;
    const text = box?.querySelector(".textLayer");
    if (!sel || sel.isCollapsed || sel.rangeCount === 0 || !box || !text || !text.contains(sel.anchorNode)) return [];
    const b = box.getBoundingClientRect();
    const s = b.width > 0 ? b.width / (size().width || 1) : c.scale();
    return selectionRects([...sel.getRangeAt(0).getClientRects()], b, s);
  };
  const markWords = () => {
    const rects = chosenRects();
    if (rects.length === 0 || !textTool()) return;
    const t = tool() as "highlight" | "underline" | "strike";
    void c.place({ op: t, page: page(), rects, color: c.color(), ...(t === "highlight" ? { opacity: 0.45 } : {}) });
    letWordsGo();
    setChosenWords(false);
  };
  onSettled(() => {
    const box = root?.parentElement;
    if (!box) return;
    let settle: ReturnType<typeof setTimeout> | undefined;
    const down = (e: PointerEvent) => {
      if (!e.isPrimary) return;
      // In Select the page's words take presses (to choose them): a press on them, off every mark, lets the chosen
      // mark go, as a press on the bare page did.
      const own = e.target instanceof Node && !!root?.contains(e.target);
      if (!own && untrack(tool) === "select") c.setSelected(null);
      if (own) return;
      pressing = true;
      setPicked(null);
      // The press ends wherever it lets go (the view's gutter, its scrollbar, past the page): heard on the document
      // while it is held, so a choice of words that ends off the page is still read.
      document.addEventListener("pointerup", release, true);
      document.addEventListener("pointercancel", release, true);
    };
    const letGo = () => {
      document.removeEventListener("pointerup", release, true);
      document.removeEventListener("pointercancel", release, true);
    };
    const release = (e: PointerEvent) => {
      if (!e.isPrimary) return;
      letGo();
      const was = pressing;
      pressing = false;
      if (!was || e.type === "pointercancel") return;
      // A mouse's words are read as textglide ends its drag (`words.onDone`, below), just after this.
      if (words.gliding()) return;
      if (untrack(tool) === "select") return void setTimeout(readPicked, 0);
      if (!untrack(textTool) || !untrack(c.canEdit)) return;
      // A finger's choice is still being adjusted when it lifts: it is marked from the bar's button instead.
      if (e.pointerType === "touch") return;
      setTimeout(markWords, 0);
    };
    const changed = () => {
      setChosenWords(untrack(textTool) && chosenRects().length > 0);
      if (untrack(tool) !== "select") return;
      // Words chosen by keys or a finger's handles: read once the choice holds still.
      clearTimeout(settle);
      settle = setTimeout(readPicked, 120);
    };
    // Each drag of a mouse's is read or marked once, when the press has let go.
    const offDone = words.onDone(() => setTimeout(() => (untrack(tool) === "select" ? readPicked() : untrack(c.canEdit) && markWords()), 0));
    const offChange = words.onChange((pick) => void (!pick && setPicked(null)));
    box.addEventListener("pointerdown", down);
    document.addEventListener("selectionchange", changed);
    return () => {
      offDone();
      offChange();
      clearTimeout(settle);
      letGo();
      box.removeEventListener("pointerdown", down);
      document.removeEventListener("selectionchange", changed);
    };
  });

  // ------------------------------------------------------------------------------------------------ typing

  /** The words in an open box as they are staged. */
  const boxWords = (el: HTMLTextAreaElement) => typedWords(el.value).replace(/\s+$/, "");
  /**
   * Puts typed words down: a new text box or note placed, a placed one's words changed (emptied: deleted). Settles once
   * the engine took them. False: it can't yet, and the box stays open.
   */
  const commitTyping = (el: HTMLTextAreaElement, t: PdfTyping): false | Promise<unknown> | undefined => {
    const words = boxWords(el);
    // Nothing can be staged now (a conflict to settle, redactions being applied): the words are never let go for it, and
    // nothing is said over it.
    if (words !== t.text && !untrack(c.canEdit)) return false;
    // Words the engine can't set in a text box: said at once, and the box stays open with what was typed.
    const ch = t.kind === "text" ? unsupportedChar(words) : null;
    if (ch) {
      c.setNotice(PDF_OBJECT_WORDS.unsupported(ch));
      return false;
    }
    const step = typedStep(el, t);
    // Another box opened since is not this one's to put down.
    if (untrack(c.typing) === t) c.setTyping(null);
    return step?.run();
  };
  /** What putting a box's words down stages, and how; null when they change nothing. */
  const typedStep = (el: HTMLTextAreaElement, t: PdfTyping): { op: PdfStagedOp; run: () => Promise<unknown> } | null => {
    const words = boxWords(el);
    const tall = Math.ceil(el.scrollHeight / (c.scale() || 1));
    const empty = !words.trim();
    const staged = (op: PdfStagedOp, label: string) => ({ op, run: () => c.stage(op, label) });
    const changed = (oid: string, next: PdfLiveOp, label: string) => ({ op: { ...next, oid } as PdfLiveOp, run: () => c.changeObject(oid, next, label) });
    const placed = (op: PdfOp) => ({ op, run: () => c.place(op) });
    if (t.markId) return words === t.text ? null : staged({ op: "edit_note", page: t.page, id: t.markId, contents: words, oid: `note:${t.markId}` } as PdfLiveOp, "Edit note");
    const o = t.oid ? untrack(c.objects).find((x) => x.oid === t.oid) : undefined;
    if (t.kind === "note") {
      if (o?.op.op !== "note") return empty ? null : placed({ op: "note", page: t.page, at: t.at, contents: words, color: c.color() });
      if (empty) return staged({ op: "drop", oid: o.oid }, "Delete note");
      return words === o.op.contents ? null : changed(o.oid, { ...o.op, contents: words }, "Edit note");
    }
    // A text box grows to hold every line typed (the engine clips what runs past its box).
    const rect: Rect = [t.rect[0], t.rect[1], t.rect[2], Math.min(size().height, Math.max(t.rect[3], t.rect[1] + tall))];
    if (o?.op.op !== "text_box") {
      if (empty) return null;
      const s = c.style();
      return placed({ op: "text_box", page: t.page, rect, text: words, size: s.size, color: s.color, align: s.align });
    }
    if (empty) return staged({ op: "drop", oid: o.oid }, "Delete text box");
    return words === o.op.text && rect[3] === o.op.rect[3] ? null : changed(o.oid, { ...o.op, text: words, rect }, "Edit text");
  };
  const fitHeight = (el: HTMLTextAreaElement) => {
    el.style.height = "auto";
    el.style.height = `${el.scrollHeight}px`;
  };
  /** How typed words are set: a placed text box's own size, alignment and colour, else what the bar has. */
  const typingLook = (t: PdfTyping) => {
    const o = t.oid ? c.objects().find((x) => x.oid === t.oid)?.op : undefined;
    const s = c.style();
    const tb = o?.op === "text_box" ? o : undefined;
    const size = tb ? (tb.size ?? 12) : t.kind === "note" ? 12 : s.size;
    const align = tb ? (tb.align ?? 0) : t.kind === "note" ? 0 : s.align;
    const color = tb?.color ?? (t.kind === "note" ? [0.1, 0.1, 0.12] : s.color);
    const k = c.scale();
    const { height: _height, ...at } = boxStyle(t.rect, props.pageSize);
    return {
      ...at,
      "min-height": `${(t.rect[3] - t.rect[1]) * k}px`,
      "font-size": `${size * k}px`,
      "line-height": String(TEXT_LEADING),
      padding: `${TEXT_PAD * k}px`,
      "text-align": (["left", "center", "right"] as const)[align] ?? "left",
      color: cssOf(color as [number, number, number]),
    };
  };

  // ------------------------------------------------------------------------------------------------ form

  const setField = (f: PdfFormField, value: PdfFieldValue) => void c.fillField(f.name, value);
  /** What a field shows: a value it refused, until it takes one, else its own. */
  const valueOf = (f: PdfFormField): PdfFieldValue | undefined => {
    const r = c.refusals().get(f.name);
    return r ? r.value : values().get(f.name);
  };

  /**
   * A tap in a box's unseen reach (`.pdfe-check::after`, 44px round a small checkbox or radio) goes to the box nearest
   * it: two boxes a line apart reach over each other, and the later one would otherwise take a tap meant for the first.
   * A press on a box itself is always its own.
   */
  const toNearest = (e: MouseEvent) => {
    const own = e.currentTarget as HTMLElement;
    if (e.target !== own || !root || (e.clientX === 0 && e.clientY === 0 && e.detail === 0)) return;
    const away = (el: Element) => {
      const r = el.getBoundingClientRect();
      return Math.hypot(Math.max(r.left - e.clientX, 0, e.clientX - r.right), Math.max(r.top - e.clientY, 0, e.clientY - r.bottom));
    };
    let best = own;
    let near = away(own);
    for (const el of root.querySelectorAll<HTMLElement>(".pdfe-check")) {
      const d = away(el);
      if (d < near) [best, near] = [el, d];
    }
    if (best === own) return;
    e.preventDefault();
    best.querySelector("input")?.click();
  };

  /** A finger's screen (or a phone's surface): small fields are filled in the foot's sheet. */
  const [coarse, setCoarse] = createSignal(coarseNow(), { ownedWrite: true });
  onSettled(() => {
    if (typeof matchMedia !== "function") return;
    const mq = matchMedia("(pointer: coarse)");
    const read = () => setCoarse(mq.matches || !!root?.closest('[data-placement="mobile"]'));
    read();
    mq.addEventListener?.("change", read);
    return () => mq.removeEventListener?.("change", read);
  });
  /**
   * The sheet for a field, opened inside the tap: drawn at once (`flush`) and its field focused in the same gesture, so
   * iOS raises the keyboard (a focus after the tap would not) and never zooms the page.
   */
  const openSheet = (f: PdfFormField, w: PdfFieldWidget) => {
    c.setFormSheet({ name: f.name, page: w.page, rect: w.rect });
    flush();
    (root?.closest(".dla-pdf") ?? document).querySelector<HTMLElement>(FSHEET_INPUT)?.focus({ preventScroll: true });
  };

  const live = () => {
    const d = draft();
    if (!d || d.kind === "grab") return null;
    if (d.kind === "ink") return { ink: d.points };
    if (d.kind === "move") return { move: shifted(d.rect, [d.to[0] - d.from[0], d.to[1] - d.from[1]], size()) };
    return { box: rectBetween(d.from, d.to, size()), from: d.from, to: d.to };
  };
  onCleanup(() => setDraft(null));

  // The editor's keys on the PDF surface alone (capture: before the view's own arrow keys), never the whole window.
  onSettled(() => {
    const surface = (root?.closest(".dla-pdf") ?? root?.parentElement) as HTMLElement | null;
    if (!surface) return;
    const onKey = (e: KeyboardEvent) => {
      // Escape with words chosen in Select: the words and their bar go first.
      if (e.key === "Escape" && untrack(picked) && !e.defaultPrevented) {
        e.preventDefault();
        dropPicked();
        return;
      }
      c.onSurfaceKey(e, cancelDraft);
    };
    surface.addEventListener("keydown", onKey, true);
    return () => surface.removeEventListener("keydown", onKey, true);
  });
  // The chosen mark keeps the keys: chosen anew (placed, duplicated) or done being typed, it takes focus unless focus
  // is somewhere else on purpose (outside the surface, or in a field).
  createEffect(
    () => [c.selected(), c.typing()] as const,
    ([id, t]) => {
      if (!id || t || typeof document === "undefined") return;
      // After the frame draws it (a mark just placed or duplicated has no element until then).
      setTimeout(() => {
        const el = root?.querySelector<HTMLElement>(`[data-obj="${CSS.escape(id)}"]`);
        const now = document.activeElement as HTMLElement | null;
        const surface = root?.closest(".dla-pdf");
        const free = !now || now === document.body || (!!surface?.contains(now) && !now.matches("input, textarea, select, [contenteditable]"));
        if (el && free && now !== el) el.focus({ preventScroll: true });
      }, 0);
    },
  );

  /** The text box or note open on this page, if one is, and how it is put down. */
  let openBox: { el: HTMLElement; putDown: () => unknown } | null = null;
  // A box the surface's move left open with no focus (WebKit) never hears the `blur` a press elsewhere gives a focused
  // one: the press itself puts it down.
  onSettled(() => {
    const press = (e: PointerEvent) => {
      const left = (el: HTMLElement) => el !== document.activeElement && !el.contains(e.target as Node | null);
      if (openBox && left(openBox.el)) void openBox.putDown();
      // Not on the way to Revert: a value being submitted can't be reverted.
      if (!(e.target as Element | null)?.closest?.("[data-revert]")) void c.stageDrafts((el) => left(el));
    };
    document.addEventListener("pointerdown", press, true);
    return () => document.removeEventListener("pointerdown", press, true);
  });

  // Before Save, Cmd/Ctrl+S, a close or a send: a field or a text box still being typed in is committed (its blur
  // stages it), so what's typed is in the save. One without the focus is staged by its draft (`stageDrafts`).
  onSettled(() =>
    c.onFlush(() => {
      const el = typeof document === "undefined" ? null : document.activeElement;
      if (root && el instanceof HTMLElement && root.contains(el) && el.matches("textarea, input[type='text']")) el.blur();
    }),
  );

  const W = () => size().width;
  const H = () => size().height;

  return (
    <div
      class="pdfe-overlay"
      data-tool={tool()}
      data-drawing={drawing() ? "" : undefined}
      data-redact-preview={c.redactPreview() ? "" : undefined}
      data-grabbing={draft()?.kind === "grab" || draft()?.kind === "move" ? "" : undefined}
      ref={(el) => (root = el)}
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={onUp}
      onPointerCancel={onCancel}
    >
      {/* The marks placed while editing, as the engine will draw them on Save. */}
      <svg class="pdfe-objs" viewBox={`0 0 ${W()} ${H()}`} preserveAspectRatio="none" aria-hidden="true">
        <For each={objects()} keyed={(o) => o.oid}>
          {(o) => (
            <Show when={o().op.op !== "text_box" && o().op.op !== "redact"}>
              <g data-oid={o().oid} data-kind={o().op.op}>
                <Show when={opOf(o())} keyed>
                  {(op) => <ObjectShape op={op} />}
                </Show>
              </g>
            </Show>
          )}
        </For>
      </svg>
      {/* Text boxes, as HTML so their words wrap as the engine wraps them (Helvetica, its leading and padding). */}
      <For each={objects().filter((o) => o.op.op === "text_box")} keyed={(o) => o.oid}>
        {(o) => {
          const op = () => opOf(o()) as Extract<PdfLiveOp, { op: "text_box" }>;
          return (
            <Show when={c.typing()?.oid !== o().oid}>
              <div
                class="pdfe-o-text"
                data-oid={o().oid}
                aria-hidden="true"
                style={{
                  ...boxStyle(op().rect, size()),
                  "font-size": `${(op().size ?? 12) * c.scale()}px`,
                  padding: `${TEXT_PAD * c.scale()}px`,
                  "line-height": String(TEXT_LEADING),
                  "text-align": (["left", "center", "right"] as const)[op().align ?? 0] ?? "left",
                  color: cssOf(op().color ?? [0, 0, 0]),
                }}
              >
                {op().text}
              </div>
            </Show>
          );
        }}
      </For>

      <svg class="pdfe-live" viewBox={`0 0 ${W()} ${H()}`} preserveAspectRatio="none" aria-hidden="true">
        <For each={redactions().rects}>{(r) => <rect class="pdfe-redact" x={r[0]} y={r[1]} width={r[2] - r[0]} height={r[3] - r[1]} />}</For>
        {/* Live redaction boxes: drawn with the staged ones (red until Save), and moved and resized as objects. */}
        <For each={objects().filter((o) => o.op.op === "redact")} keyed={(o) => o.oid}>
          {(o) => (
            <g data-oid={o().oid} data-kind="redact">
              <Show when={opOf(o())} keyed>
                {(op) => <ObjectShape op={op} />}
              </Show>
            </g>
          )}
        </For>
        <Show when={live()}>
          {(l) => (
            <>
              <Show when={l().ink}>{(pts) => <path class="pdfe-ink" d={inkPath(pts())} stroke-linecap="round" stroke-linejoin="round" style={{ stroke: cssOf(c.color()), "stroke-width": `${c.style().width * c.scale()}px`, opacity: c.style().opacity }} />}</Show>
              <Show when={l().box && tool() !== "arrow" && tool() !== "ink"}>
                <rect class={tool() === "redact" ? "pdfe-redact" : "pdfe-box"} data-draft="" x={l().box![0]} y={l().box![1]} width={l().box![2] - l().box![0]} height={l().box![3] - l().box![1]} style={tool() === "rect" ? { stroke: cssOf(c.color()) } : undefined} />
              </Show>
              <Show when={l().from && tool() === "arrow"}>
                <line class="pdfe-ink" x1={l().from![0]} y1={l().from![1]} x2={l().to![0]} y2={l().to![1]} style={{ stroke: cssOf(c.color()), "stroke-width": `${c.style().width * c.scale()}px` }} />
              </Show>
              <Show when={l().move}>{(r) => <rect class="pdfe-box" x={r()[0]} y={r()[1]} width={r()[2] - r()[0]} height={r()[3] - r()[1]} />}</Show>
            </>
          )}
        </Show>
      </svg>

      {/* In Select: each placed mark is a target to choose, drag, double-click and key. */}
      <Show when={choosing()}>
        {/* Keyed by name: a mark keeps its element (and keyboard focus) through a nudge or a restyle. */}
        <For each={objects()} keyed={(o) => o.oid}>
          {(o) => {
            const op = () => o().op;
            const box = () => grown(boxOf(opOf(o())), op().op === "ink" || op().op === "arrow" ? 4 : 0);
            const word = () => objectWord(op());
            const label = () => {
              const x = op();
              return x.op === "note" ? t("deliverables.pdf.noteSays", { text: x.contents }) : x.op === "text_box" ? t("deliverables.pdf.textBoxSays", { text: x.text }) : word()[0]!.toUpperCase() + word().slice(1);
            };
            return (
              <div
                class="pdfe-obj"
                data-obj={o().oid}
                data-kind={op().op}
                data-movable={canMove(op()) ? "" : undefined}
                data-selected={c.selected() === o().oid ? "" : undefined}
                style={boxStyle(box(), size())}
                role="button"
                tabindex="0"
                aria-label={label()}
                aria-pressed={c.selected() === o().oid ? "true" : "false"}
                title={(() => {
                  const x = op();
                  return x.op === "note" ? x.contents : undefined;
                })()}
              />
            );
          }}
        </For>
        <For each={marks()}>
          {(a) => (
            <div class="pdfe-mark" data-mark={a.id} data-selected={c.selected() === a.id ? "" : undefined} style={boxStyle(a.rect, size())} role="button" tabindex="0" aria-label={t("deliverables.pdf.markOf", { kind: markKind(a.subtype) })} aria-pressed={c.selected() === a.id ? "true" : "false"} title={wordsOf(a) || undefined} onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), c.setSelected(a.id))} />
          )}
        </For>
        {/* The file's own mark chosen: its quick actions over it (Edit for a note's or a text box's words, Delete). */}
        <Show when={chosenMark()}>
          {(a) => {
            const below = () => a().rect[1] * c.scale() < markPopH() + 16;
            return (
              <Show when={!draft()}>
                <div
                  class="pdfe-pop"
                  data-below={below() ? "" : undefined}
                  role="toolbar"
                  aria-label={t("deliverables.pdf.markActions", { kind: markKind(a().subtype) })}
                  ref={(el) => measurePop(el, setMarkPopH)}
                  style={{ left: `clamp(var(--pdfe-half,40px), ${pct((a().rect[0] + a().rect[2]) / 2, W())}, calc(100% - var(--pdfe-half,40px)))`, top: pct(below() ? a().rect[3] : a().rect[1], H()) }}
                  onPointerDown={(e) => e.stopPropagation()}
                >
                  <Show when={a().editable && (a().subtype === "Text" || a().subtype === "FreeText")}>
                    <button type="button" class="pdfe-act" aria-label={PDF_OVERLAY_WORDS.editNote} title={t("deliverables.pdf.withEnter", { word: PDF_OVERLAY_WORDS.editNote })} onClick={() => c.editWords(a().id)}>
                      <Ic i="i-edit" class="pdfe-ic" />
                    </button>
                  </Show>
                  <button type="button" class="pdfe-act" data-danger="" aria-label={PDF_OVERLAY_WORDS.delete} title={t("deliverables.pdf.withDel", { word: PDF_OVERLAY_WORDS.delete })} onClick={() => c.deleteSelected()}>
                    <Ic i="i-trash" class="pdfe-ic" />
                  </button>
                </div>
              </Show>
            );
          }}
        </Show>

        {/* The chosen object: its frame, its handles, and its actions over it. */}
        <Show when={chosen()}>
          {(o) => {
            const op = () => opOf(o());
            const box = () => boxOf(op());
            const atTop = () => box()[1] * c.scale() < 52;
            return (
              <>
                <div class="pdfe-sel" data-kind={op().op} style={boxStyle(op().op === "arrow" ? grown(box(), 2) : box(), size())} aria-hidden="true" />
                <For each={shownHandles(handlesOf(op()), box(), c.scale(), coarseNow())}>
                  {(h) => {
                    const at = () => handlePoint(h, box(), op());
                    return <span class="pdfe-handle" data-handle={h} style={{ left: pct(at()[0], W()), top: pct(at()[1], H()) }} aria-hidden="true" />;
                  }}
                </For>
                <Show when={!draft()}>
                  <div
                    class="pdfe-sel-actions"
                    data-below={atTop() ? "" : undefined}
                    role="toolbar"
                    aria-label={t("deliverables.pdf.actionsOf", { what: objectWord(op()) })}
                    // Kept inside the page however near its edge the mark is (a margin note's actions never clip).
                    style={{
                      "--n": String((hasWords(op()) ? 1 : 0) + (canMove(op()) ? 1 : 0) + 1),
                      left: `clamp(var(--pdfe-half), ${pct((box()[0] + box()[2]) / 2, W())}, calc(100% - var(--pdfe-half)))`,
                      top: pct(atTop() ? box()[3] : box()[1], H()),
                    }}
                    onPointerDown={(e) => e.stopPropagation()}
                  >
                    <Show when={hasWords(op())}>
                      <button type="button" class="pdfe-act" aria-label={PDF_OVERLAY_WORDS.edit} title={t("deliverables.pdf.withEnter", { word: PDF_OVERLAY_WORDS.edit })} onClick={() => c.editWords(o().oid)}>
                        <Ic i="i-text" class="pdfe-ic" />
                      </button>
                    </Show>
                    <Show when={canMove(op())}>
                      <button type="button" class="pdfe-act" aria-label={PDF_OVERLAY_WORDS.duplicate} title={`${PDF_OVERLAY_WORDS.duplicate} (⌘D)`} onClick={() => void c.duplicateSelected()}>
                        <Ic i="i-copy" class="pdfe-ic" />
                      </button>
                    </Show>
                    <button type="button" class="pdfe-act" data-danger="" aria-label={PDF_OVERLAY_WORDS.delete} title={t("deliverables.pdf.withDel", { word: PDF_OVERLAY_WORDS.delete })} onClick={() => c.deleteSelected()}>
                      <Ic i="i-trash" class="pdfe-ic" />
                    </button>
                  </div>
                </Show>
              </>
            );
          }}
        </Show>
      </Show>

      <Show when={tool() === "form"}>
        <For each={fields()}>
          {(f) => (
            <For each={f.widgets.filter((w) => w.page === page())}>
              {(w) => {
                const label = fieldLabel(f.name);
                const at = () => boxStyle(w.rect, size());
                const style = () => ({ ...at(), "font-size": `${Math.max(9, Math.min(16, (w.rect[3] - w.rect[1]) * 0.6)) * c.scale()}px` });
                const editing = () => {
                  const s = c.formSheet();
                  return !!s && s.name === f.name && s.page === w.page;
                };
                /** Why what the field shows wasn't saved, if it wasn't. */
                const why = () => c.refusals().get(f.name)?.why;
                const refused = () => (why() ? "" : undefined);
                const invalid = () => (why() ? "true" : undefined);
                // A checkbox or a radio keeps the document's own box; its label around it is the target, reaching 44px
                // under a finger (`.pdfe-check::after`), so a 10pt box is easy to tap.
                if (f.type === "checkbox")
                  return (
                    <label class="pdfe-check" data-field={f.name} style={at()} onPointerDown={(e) => e.stopPropagation()} onClick={toNearest}>
                      <input class="pdfe-field" type="checkbox" aria-label={label} data-refused={refused()} aria-invalid={invalid()} title={why()} checked={valueOf(f) === true} onChange={(e) => setField(f, (e.currentTarget as HTMLInputElement).checked)} />
                    </label>
                  );
                if (f.type === "radio")
                  return (
                    <label class="pdfe-check" data-field={f.name} style={at()} onPointerDown={(e) => e.stopPropagation()} onClick={toNearest}>
                      <input class="pdfe-field" type="radio" name={`pdfe-${f.name}`} aria-label={`${label} ${w.on_state ?? ""}`} data-refused={refused()} aria-invalid={invalid()} title={why()} checked={valueOf(f) === w.on_state} onChange={() => w.on_state && setField(f, w.on_state)} />
                    </label>
                  );
                const choices = () => (f.choices?.length ? f.choices : (f.options ?? []).map((o) => ({ export: o, display: o })));
                const text = () => {
                  const x = valueOf(f);
                  return Array.isArray(x) ? (x[0] ?? "") : String(x ?? "");
                };
                // Under a finger, a field too short to press and to read is filled
                // in the foot's sheet: the field here shows its value and opens the sheet, never a box its words spill out of.
                const inSheet = () => fillsInSheet((w.rect[3] - w.rect[1]) * c.scale(), coarse());
                /** What the field shows: a choice's own words, else its text. */
                const shownText = () => (f.type === "combo" || f.type === "list" ? (choices().find((o) => o.export === text())?.display ?? text()) : text());
                /** Something shown here: the field covers the page's own drawing of its value (another one, after a refusal). */
                const filled = () => (shownText() ? "" : undefined);
                // A text field typed in place owns its words while it has the keys, or holds ones not yet answered (the
                // surface's move takes the focus with no `blur` in WebKit): another step landing meanwhile (a checkbox's)
                // never writes its old value back over them. Undo, Redo and the sheet show otherwise.
                let typed: HTMLInputElement | HTMLTextAreaElement | undefined;
                const ownWords = (el: HTMLInputElement | HTMLTextAreaElement) => {
                  typed = el;
                  el.value = untrack(text);
                  holdToMaxLen(el, f);
                };
                type Box = HTMLInputElement | HTMLTextAreaElement;
                /**
                 * The value on its way to the engine: the same one submitted again meanwhile waits for that answer, unless a
                 * Revert took it back (nothing is on its way for the field then): that answer says nothing.
                 */
                let sending: { value: string; done: Promise<void> } | null = null;
                const draftOf = (el: Box) => ({ stage: () => stageText(el), drop: () => void (el.value = untrack(text)), op: () => ({ op: "set_field" as const, name: f.name, value: el.value }), field: f.name });
                const typedIn = (el: Box) => c.setDraft(el, sending || c.unstaged(f.name, el.value) ? draftOf(el) : null);
                /** Submits what the field holds: its draft until the engine answers, and after only when nothing kept it. */
                const stageText = (el: Box): Promise<void> | undefined => {
                  const value = el.value;
                  if (sending?.value === value && c.filling(f.name) !== undefined) return sending.done;
                  // Nothing typed in it, only passed through: it may show an older value than the field's (typed in the
                  // field's other box on the page, answered or refused since), which is no entry. It shows the field's now.
                  // What it refused is tried again (Enter, or the field left), unless a newer value is on its way or
                  // still waits in the field's other box.
                  if (!c.hasDraft(el)) {
                    const now = untrack(text);
                    if (value !== now) el.value = now;
                    if (value !== now || !untrack(c.refusals).has(f.name) || c.filling(f.name) !== undefined || c.fieldHasDraft(f.name)) return;
                  }
                  if (!sending && !c.unstaged(f.name, value)) return void c.setDraft(el, null);
                  c.setDraft(el, draftOf(el));
                  const mine: { value: string; done: Promise<void> } = {
                    value,
                    done: c.fillField(f.name, value).then((r) => {
                      // A later value of this box is on its way: its own answer settles the draft.
                      if (sending !== mine) return;
                      sending = null;
                      if (el.value === value && r !== "held") c.setDraft(el, null);
                    }),
                  };
                  sending = mine;
                  return mine.done;
                };
                const words = createMemo(text);
                createEffect(words, (v) => {
                  if (typed && typed.isConnected && document.activeElement !== typed && !c.hasDraft(typed) && typed.value !== v) typed.value = v;
                });
                // The field goes from the page (another tool or page, or too small now for words typed in place): what
                // was typed is staged as it goes, `blur` or none.
                const going = () => {
                  if (typed && c.hasDraft(typed)) void stageText(typed);
                };
                createEffect(inSheet, (small) => void (small && going()));
                onCleanup(going);
                // Revert, Undo of a refused field, Discard: the field's own value, even over the words being typed.
                createEffect(c.reverted, (r) => {
                  if (typed && r?.names.includes(f.name)) typed.value = untrack(text);
                });
                // A value runs as its own words do, Arabic right to left (the page round it is left to right). The tapped
                // field's and the list's words change in place, where Chrome keeps `dir="auto"`'s first reading: said here.
                return (
                  <Show
                    when={inSheet()}
                    fallback={
                      f.type === "combo" || f.type === "list" ? (
                        <select class="pdfe-field" dir={nameDir(shownText())} data-field={f.name} data-refused={refused()} aria-invalid={invalid()} title={why()} data-filled={filled()} aria-label={label} style={style()} value={text()} onChange={(e) => setField(f, (e.currentTarget as HTMLSelectElement).value)} onPointerDown={(e) => e.stopPropagation()}>
                          <option value="" />
                          <For each={choices()}>{(o) => <option value={o.export}>{o.display}</option>}</For>
                        </select>
                      ) : f.multiline ? (
                        <textarea class="pdfe-field" dir="auto" data-field={f.name} data-refused={refused()} aria-invalid={invalid()} title={why()} data-filled={filled()} aria-label={label} style={style()} ref={ownWords} onInput={(e) => typedIn(e.currentTarget)} onBlur={(e) => void stageText(e.currentTarget)} onPointerDown={(e) => e.stopPropagation()} />
                      ) : (
                        <input class="pdfe-field" dir="auto" data-field={f.name} type="text" data-refused={refused()} aria-invalid={invalid()} title={why()} data-filled={filled()} aria-label={label} style={style()} ref={ownWords} onInput={(e) => typedIn(e.currentTarget)} onBlur={(e) => void stageText(e.currentTarget)} onKeyDown={(e) => e.key === "Enter" && !e.isComposing && e.keyCode !== 229 && e.currentTarget.blur()} onPointerDown={(e) => e.stopPropagation()} />
                      )
                    }
                  >
                    <button
                      type="button"
                      class="pdfe-field pdfe-field-tap"
                      dir={nameDir(shownText())}
                      data-field={f.name}
                      data-editing={editing() ? "" : undefined}
                      data-refused={refused()}
                      data-filled={filled()}
                      title={why()}
                      aria-label={`${shownText() ? t("deliverables.list.is", { name: label, value: shownText() }) : label}${why() ? PDF_OVERLAY_WORDS.notSaved : ""}`}
                      aria-haspopup="dialog"
                      aria-expanded={editing() ? "true" : "false"}
                      style={style()}
                      onPointerDown={(e) => e.stopPropagation()}
                      onClick={() => openSheet(f, w)}
                    >
                      {shownText()}
                    </button>
                  </Show>
                );
              }}
            </For>
          )}
        </For>
      </Show>

      <Show when={typing()} keyed>
        {(t) => {
          // Put down once: Escape, Cmd/Ctrl+Enter or a blur, whichever comes first (a removal's blur never twice).
          let done: Promise<unknown> | true | null = null;
          let box: HTMLTextAreaElement | undefined;
          const finish = (el: HTMLTextAreaElement, keep: boolean): unknown => {
            if (done) return done;
            done = true;
            if (!keep) {
              c.setDraft(el, null);
              c.setTyping(null);
              return;
            }
            const staged = commitTyping(el, t);
            if (staged === false) {
              // It stays open with what was typed, the keys back in it when its words are what is wrong.
              done = null;
              if (untrack(c.canEdit)) queueMicrotask(() => el.isConnected && el.focus());
              return;
            }
            if (!staged) return void c.setDraft(el, null);
            // Unsaved until the engine took them, so a close in between still waits for them.
            return (done = staged.finally(() => c.setDraft(el, null)));
          };
          const typedIn = (el: HTMLTextAreaElement) => c.setDraft(el, boxWords(el) !== t.text ? { stage: () => finish(el, true), drop: () => void (done = true), op: () => typedStep(el, t)?.op } : null);
          // Another page, tool or box: its words are staged as it goes, `blur` or none; ones that can't be are let go.
          onCleanup(() => {
            const el = box;
            if (openBox?.el === el) openBox = null;
            if (!el || done || !c.hasDraft(el)) return;
            void finish(el, true);
            if (!done) c.setDraft(el, null);
          });
          return (
          <textarea
            class="pdfe-typing"
            data-kind={t.kind}
            // A note runs as its words do (the page round it is left to right); a text box as Save draws it, from the left.
            dir={t.kind === "note" ? "auto" : undefined}
            aria-label={t.kind === "note" ? tr("deliverables.pdf.tool.note") : tr("deliverables.ed.textBox")}
            placeholder={t.kind === "note" ? tr("deliverables.pdf.tool.note") : tr("deliverables.ed.text")}
            style={typingLook(t)}
            rows={1}
            ref={(el) => {
              box = el;
              // Written once, never as an attribute: one is set again with the box's look, over the words being typed, as
              // the page is drawn at another scale (the surface moved, the window resized).
              el.value = t.text;
              openBox = { el, putDown: () => finish(el, true) };
              queueMicrotask(() => {
                el.focus();
                el.setSelectionRange(el.value.length, el.value.length);
                fitHeight(el);
              });
            }}
            onInput={(e) => {
              fitHeight(e.currentTarget);
              typedIn(e.currentTarget);
            }}
            onPointerDown={(e) => e.stopPropagation()}
            onBlur={(e) => finish(e.currentTarget, true)}
            onKeyDown={(e) => {
              // A key that ends an input method's composition (Escape cancels a conversion) is the method's.
              if (e.isComposing || e.keyCode === 229) return;
              if (e.key === "Escape") {
                e.preventDefault();
                e.stopPropagation();
                finish(e.currentTarget, false);
              } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
                e.preventDefault();
                finish(e.currentTarget, true);
              }
            }}
          />
          );
        }}
      </Show>

      <Show when={redactions().hidden}>
        {(n) => (
          <p class="pdfe-hidden-redactions" role="status">
            {PDF_OVERLAY_WORDS.hiddenRedactions(n())}
          </p>
        )}
      </Show>

      {/* Words chosen in Select: mark them or copy them, without leaving Select. */}
      <Show when={picked() && pickedBox()}>
        {(b) => {
          const below = () => b()[1] * c.scale() < pickPopH() + 20;
          const ink = (op: "highlight" | "underline" | "strike") => cssOf(pickInk() ?? c.inkOf(op));
          return (
            <div
              class="pdfe-pop pdfe-markup"
              data-below={below() ? "" : undefined}
              role="toolbar"
              aria-label={PDF_OVERLAY_WORDS.markup}
              ref={(el) => measurePop(el, setPickPopH)}
              style={{ left: `clamp(var(--pdfe-half,120px), ${pct((b()[0] + b()[2]) / 2, W())}, calc(100% - var(--pdfe-half,120px)))`, top: pct(below() ? b()[3] : b()[1], H()) }}
              // A press here keeps the words chosen (a button's press would otherwise end the selection).
              onPointerDown={(e) => (e.stopPropagation(), e.preventDefault())}
              onMouseDown={(e) => e.preventDefault()}
            >
              <button type="button" class="pdfe-act" aria-label={PDF_OVERLAY_WORDS.highlight} title={PDF_OVERLAY_WORDS.highlight} style={{ "--pdfe-ink": ink("highlight") }} onClick={() => markPicked("highlight")}>
                <Ic i="i-highlight" class="pdfe-ic" />
              </button>
              <button type="button" class="pdfe-act" aria-label={PDF_OVERLAY_WORDS.underline} title={PDF_OVERLAY_WORDS.underline} style={{ "--pdfe-ink": ink("underline") }} onClick={() => markPicked("underline")}>
                <Ic i="i-underline" class="pdfe-ic" />
              </button>
              <button type="button" class="pdfe-act" aria-label={PDF_OVERLAY_WORDS.strike} title={PDF_OVERLAY_WORDS.strike} style={{ "--pdfe-ink": ink("strike") }} onClick={() => markPicked("strike")}>
                <Ic i="i-strike" class="pdfe-ic" />
              </button>
              <button type="button" class="pdfe-act" aria-label={PDF_OVERLAY_WORDS.copy} title={PDF_OVERLAY_WORDS.copy} onClick={() => void copyPicked()}>
                <Ic i="i-copy" class="pdfe-ic" />
              </button>
              <span class="pdfe-pop-sep" aria-hidden="true" />
              <div class="pdfe-pop-inks" role="radiogroup" aria-label={t("deliverables.sheet.colour")}>
                <For each={MARKUP_INKS}>
                  {(id) => {
                    const k = PDF_COLORS.find((x) => x.id === id)!;
                    const on = () => !!pickInk() && pickInk()!.every((v, i) => Math.abs(v - k.rgb[i]!) < 1e-6);
                    return (
                      <button
                        type="button"
                        role="radio"
                        class="pdfe-pop-ink"
                        aria-checked={on() ? "true" : "false"}
                        aria-label={k.label}
                        title={k.label}
                        style={{ "--pdfe-swatch": cssOf(k.rgb) }}
                        onClick={() => setPickInk(on() ? null : k.rgb)}
                      />
                    );
                  }}
                </For>
              </div>
            </div>
          );
        }}
      </Show>

      <Show when={textTool() && chosenWords()}>
        <button type="button" class="pdfe-mark-words" onPointerDown={(e) => e.stopPropagation()} onClick={markWords}>
          {tool() === "highlight" ? t("deliverables.pdf.tool.highlight") : tool() === "underline" ? t("deliverables.ed.underline") : t("deliverables.pdf.tool.strike")}
        </button>
      </Show>
    </div>
  );
}
