// The built-in presentation editor (`.pptx`): a filmstrip, the slide as the engine draws it (`@p10node/office-engine`'s
// SVG of the bytes `crates/office` wrote), and over the picture a canvas of its shapes: picked by a click, moved by a
// drag and resized by eight handles (Pointer Events, snapping to the slide and the other shapes), their text edited in
// place, styled and deleted from the inspector. Slides are duplicated, deleted and moved from the tool row (an icon
// each, said once: the filmstrip repeats none of them) and dragged to a new place in the filmstrip, which shows every
// slide as its own small picture; the speaker notes open in a drawer. Every edit is staged through the session as
// typed operations (`officeOps.ts`); the pictures are drawn again from the result.
//
// Slides parity (1D): above the slide stand the menus every slide editor has (File · Edit · View · Insert · Format ·
// Slide · Arrange, `@ui-sdk/solid/menubar`) and one toolbar: the slide's tools, Undo and Redo, zoom, the Select and
// Text box tools, then (a shape picked) its fill, border, font size, B/I/U, text colour, centring and Delete, right in
// the bar; Speaker notes and Present at its end. A text shape is copied, cut, pasted and duplicated (Cmd/Ctrl+C, X,
// V, D: a text box made again with what this editor knows of its look), nudged by the pixel (Shift: ten), a text box
// drawn with the Text box tool; a slide's own menu opens on its tile (right click, long press, Shift+F10); Present
// shows the deck full screen, a slide at a time, from the keys, a click or a swipe.
//
// Slides 1E: shapes inserted from the toolbar's Shape menu and Insert › Shape (rectangle, rounded rectangle, ellipse,
// line, arrow: centred, picked); any drawn shape, picture or line duplicated by the engine itself (Cmd/Ctrl+D, Edit ›
// Duplicate: its whole look kept; a placeholder's text made again as a text box); Arrange › Order and the keys
// (Cmd/Ctrl+↑ ↓, with Shift to the front or back); a slide's own background from the toolbar (nothing picked) and Slide ›
// Background; a text shape's font and its paragraphs' alignment in the toolbar and Format; its fill read back from the
// deck. On a coarse pointer or a surface 1,024px wide or less the menu bar folds into the toolbar's Menus button.
//
// Iter 3: a shape's own menu on the canvas (right click, long press, Shift+F10: Order, Duplicate, Delete); an empty
// shape's held run styles kept by its id (a reorder keeps them, a Delete or an Undo drops them, a Duplicate or a paste
// carries them), its first words written in the look its empty paragraph already says; Align text unset while the
// deck says no alignment; the slide's own tools at the end of the bar's changing part, so the tools before stand still.
//
// Iter 3B: many shapes picked at once (Shift+click, a marquee dragged on the empty slide, Cmd/Ctrl+A), framed together
// and dragged, nudged, deleted, duplicated and styled together, each as one undo step; Arrange › Align against their
// own box and Distribute (three or more); Find and replace across the deck (Cmd/Ctrl+F, Ctrl+H or Cmd+Shift+H) in a
// small bar over the slide; a new slide in one of five layouts (Slide › New slide, the filmstrip's New slide).

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack } from "solid-js";
import { Portal, type JSX } from "@solidjs/web";
import { Menu, MenuCheckboxItem, MenuContent, MenuContextTrigger, createMenuController, MenuItem, MenuItemIndicator, MenuRadioGroup, MenuRadioItem, MenuSeparator, MenuSub, MenuSubContent, MenuSubTrigger, MenuTrigger } from "@ui-sdk/solid/menu";
import { Menubar } from "@ui-sdk/solid/menubar";
import { isAppleTouch, saveFileData } from "../../files/download";
import { svgUrl } from "../../md/imageRef";
import { Ic } from "../../ui";
import type { DeliverableSurfaceNote } from "../adapterContract";
import { commitChain, idleStage } from "./idleStage";
import { IconTool, ToolGroup, ToolSep, watchScrollEnds } from "../ChromeTools";
import { useDeliverableHost } from "../hostContext";
import { inertAround } from "../../asks/PinFrame";
import { noteSelectorFor } from "../types";
import { compareTarget } from "../compareMark";
import { anchorForSlide } from "./anchors";
import MobileFind from "./MobileFind";
import { isFindKey } from "../findInFile";
import {
  BACKGROUND_SWATCHES,
  DEFAULT_LAYOUT,
  MIN_DISTRIBUTE,
  SLIDE_LAYOUTS,
  alignSelection,
  deckMatches,
  distributeSelection,
  findCounter,
  findStep,
  firstMatchFrom,
  isSlideLayout,
  layoutSlideOps,
  newSlideOff,
  marqueeBox,
  marqueeHits,
  replaceOps,
  sameBoxes,
  selectionBox,
  selectionHitBox,
  HANDLES,
  NO_GUIDES,
  SHAPE_PRESETS,
  SLIDE_FONTS,
  TEXT_ALIGNMENTS,
  Z_ORDERS,
  ZOOM_PRESETS,
  canEngineDuplicate,
  canReorder,
  clipHeld,
  emptiedLook,
  heldLook,
  pendingKeyOf,
  prunePending,
  duplicateOffset,
  holdsRunStyle,
  paragraphLook,
  reorderedIndex,
  runLook,
  seedLook,
  splitRunStyle,
  textCommitOps,
  shapeInsertBox,
  slideImageBox,
  slideBackground,
  alignOnSlide,
  ariaShortcut,
  FONT_PRESETS,
  SHAPE_CLIP_TYPE,
  canClip,
  canvasShapes,
  clipOf,
  clipOps,
  drawnBox,
  fontSizeOf,
  fontStep,
  insertBox,
  isAlignedOnSlide,
  keyGrowBounds,
  keyNudgeBounds,
  nextShapeIndex,
  openingBounds,
  pasteBounds,
  pasteKind,
  presentCounter,
  presentOrder,
  presentStep,
  sameBounds,
  shortcutWords,
  showGesture,
  textBoxAtOps,
  zoomStep,
  editBoxLook,
  pxPerPt,
  zoomWidthPx,
  zoomWord,
  deckRtl,
  deleteShapesOps,
  matchAfter,
  dropIndex,
  dropSlot,
  editorText,
  firstShown,
  freeBox,
  previewBox,
  geometryWords,
  growBounds,
  inches,
  keepSlide,
  moveBounds,
  nudgeBounds,
  resizeBounds,
  shapeKeyOf,
  shapeWord,
  sizeFloor,
  slideRtl,
  slideSize,
  slideTitles,
  snapLines,
  snapMove,
  snapResize,
  type CanvasShape,
  type DeckMatch,
  type DistributeAxis,
  type SlideLayout,
  type Handle,
  type HitBox,
  type ShapeClip,
  type ShapeLook,
  type SlideAlign,
  type SnapGuides,
  type SnapLines,
  type Zoom,
} from "./deckModel";
import { IMAGE_WORDS, readyOnceSettled, sidewaysWords, uprightJpeg } from "./docModel";
import { SESSION_WORDS } from "./refusalWords";
import { createEngineProjection, pptxDrawCopy } from "./engineProjection";
import { FoldedMenus } from "./FoldedMenus";
import type { OfficeEditorProps } from "./officeEditor";
import {
  EMU_PER_PT,
  IMAGE_MOST,
  addShapeOps,
  addTextBoxOps,
  base64Of,
  deleteShapeOps,
  deleteSlideOps,
  duplicateShapeOps,
  duplicateSlideOps,
  hexColor,
  imageFacts,
  insertSlideImageOps,
  isParagraphAlignment,
  isShapePreset,
  jpegOrientation,
  moveSlideOps,
  reorderShapeOps,
  shapeById,
  shapeStyleOps,
  shapeTransformOps,
  slideBackgroundOps,
  speakerNotesOps,
  type EmuBounds,
} from "./officeOps";
import type { OfficePatch, ParagraphAlignment, RunFormat, ShapePreset, ShapeStyle, ShapeSummary, SlideSummary, ZOrder } from "./officeTypes";
import { createSlideDrawing } from "./slideDrawing";
import { slideNotes, slideOutline } from "./sheetModel";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";
import "./css/deck.css";
import "./slides-parity.css";

type Format = "bold" | "italic" | "underline";

/** What this editor last set on a shape (the summary does not say a shape's look): what the controls show pressed. */
type Look = ShapeLook;

/** The colours offered beside None and a hex field. */
const SWATCHES: string[] = ["000000", "FFFFFF", "1F2937", "3A6DB8", "2E8B57", "C0392B", "E0A526"];
const OUTLINE_PT: number[] = [0, 1, 2, 4];
/** Whether the menus say a shortcut the Mac's way (⌘⇧Z) or the others' (Ctrl+Shift+Z). */
const MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad|iPod/.test(navigator.platform || navigator.userAgent || "");
/** Find and replace's keys as the menu says them: Cmd+Shift+H on a Mac (its Cmd+H hides the browser), Ctrl+H elsewhere. */
const REPLACE_KEYS = MAC ? "mod+shift+h" : "mod+h";
/**
 * The shape last copied or cut here, shared by every deck open in this page (a copy pastes into another deck too), and
 * how many times it has been pasted (each paste steps down and right of the last).
 */
let clipboard: ShapeClip | null = null;
let pastes = 0;
/** A slideshow hides its controls and the cursor this long after the pointer last moved. */
const SHOW_IDLE_MS = 2200;
/** A swipe this long (px) across a slideshow turns the slide. */
const SWIPE_PX = 40;
const HANDLE_LIST: Handle[] = [...HANDLES];

/** Past this, a press on a shape is a drag; past `FILM_DRAG_PX`, a press on a slide is a reorder. */
const DRAG_PX = 3;
const FILM_DRAG_PX = 6;
/** Below this width the inspector runs as a bar under the slide (the panel's `@container deck` breakpoint). */
const PANEL_MIN_PX = 900;
/** A side shorter than this (px) on a coarse pointer gives up its middle handles to the body's drag. */
const SMALL_SIDE_PX = 72;

const ARROWS: Readonly<Record<string, readonly [-1 | 0 | 1, -1 | 0 | 1]>> = {
  ArrowLeft: [-1, 0],
  ArrowRight: [1, 0],
  ArrowUp: [0, -1],
  ArrowDown: [0, 1],
};

/** A drag or a resize on the canvas, as plain values (signals only draw). */
interface Gesture {
  kind: "move" | "resize";
  handle: Handle | null;
  pointerId: number;
  el: HTMLElement;
  startX: number;
  startY: number;
  /** The slide's drawn size in px when the gesture began. */
  pxW: number;
  pxH: number;
  from: EmuBounds;
  last: EmuBounds;
  key: string;
  slideId: number;
  slideIndex: number;
  shape: ShapeSummary;
  lines: SnapLines;
  active: boolean;
  /** Iter 3B: the shapes a press on one of many picked moves together (each from where it was); `from` is their box. */
  group: { key: string; shape: ShapeSummary; from: EmuBounds }[] | null;
}

/** A shape picked, by its slide and id (by position when it has none). */
type ShapeRef = { slideId: number; shapeId: number | null; shapeIndex: number };
const refOf = (slideId: number, shape: Pick<ShapeSummary, "shape_id" | "shape_index">): ShapeRef => ({ slideId, shapeId: typeof shape.shape_id === "number" ? shape.shape_id : null, shapeIndex: shape.shape_index });
/** The shape a pick names on its slide: by id and position (two shapes may share an id), else by id alone, else by position. */
const resolveRef = (s: SlideSummary, p: ShapeRef): ShapeSummary | null => {
  if (p.slideId !== s.slide_id) return null;
  if (p.shapeId === null) return s.shapes.find((sh) => sh.shape_index === p.shapeIndex) ?? null;
  return s.shapes.find((sh) => sh.shape_id === p.shapeId && sh.shape_index === p.shapeIndex) ?? s.shapes.find((sh) => sh.shape_id === p.shapeId) ?? null;
};
/**
 * Ctrl+H off a Mac, or Cmd/Ctrl+Shift+H (a Mac's Cmd+H hides the browser): Find and replace, as Google Slides takes it.
 * A Mac's bare Ctrl+H stays the text fields' own (it deletes backward).
 */
const isReplaceKey = (e: KeyboardEvent) => (e.key === "h" || e.key === "H") && !e.altKey && ((!MAC && e.ctrlKey && !e.metaKey && !e.shiftKey) || ((e.metaKey || e.ctrlKey) && e.shiftKey));

interface FilmDrag {
  pointerId: number;
  el: HTMLElement;
  /** The slide dragged, by its id: an Undo while it is held may move or remove it. */
  slideId: number;
  startX: number;
  startY: number;
  active: boolean;
  slot: number | null;
}

const isField = (t: EventTarget | null) => {
  const el = t as HTMLElement | null;
  return !!el && (el.tagName === "TEXTAREA" || el.tagName === "INPUT" || el.tagName === "SELECT" || el.isContentEditable);
};

/** The Shape menu's icons, Order's and the slide layouts', each by its preset. */
const SHAPE_ICON: Readonly<Record<ShapePreset, string>> = { rect: "i-rect", round_rect: "i-round-rect", ellipse: "i-ellipse", line: "i-line", right_arrow: "i-right-arrow" };
const ORDER_ICON: Readonly<Record<ZOrder, string>> = { front: "i-z-front", back: "i-z-back", forward: "i-z-forward", backward: "i-z-backward" };
const LAYOUT_ICON: Readonly<Record<SlideLayout, string>> = { blank: "i-layout-blank", title: "i-layout-title", "title-body": "i-layout-title-body", "two-columns": "i-layout-two-columns", section: "i-layout-section" };

export default function PresentationEditor(props: OfficeEditorProps) {
  const projection = createEngineProjection(undefined, pptxDrawCopy());
  const deck = () => props.api.view().inspection.deck ?? null;
  const slides = createMemo<SlideSummary[]>(() => deck()?.slides ?? []);
  const size = createMemo(() => slideSize(deck()));
  const titles = createMemo(() => slideTitles(slides()));
  const editable = () => props.api.canEdit() && !props.compact;

  // The slide in view, held by its id so an edit that moves slides (duplicate, delete, reorder) keeps it in view.
  const [activeId, setActiveId] = createSignal<number | null>(null, { ownedWrite: true });
  const [fallback, setFallback] = createSignal(0, { ownedWrite: true });
  const active = createMemo(() => keepSlide(slides(), activeId(), fallback()));
  const slide = () => slides()[active()] ?? null;
  const go = (index: number) => {
    const s = untrack(slides)[index];
    if (!s) return;
    // What the text box held is staged (on the slide it was typed on) before the view moves on.
    if (editingNow) void commit();
    cancelGesture();
    setFallback(index);
    setActiveId(s.slide_id);
    setSel(null);
  };

  // The shape picked on this slide, by id (by position when it has none); its text box editor.
  const [sel, setSelOne] = createSignal<ShapeRef | null>(null, { ownedWrite: true });
  /** Iter 3B: the shapes picked with it (Shift+click, a marquee, Cmd/Ctrl+A), on its slide; none while one is picked. */
  const [others, setOthers] = createSignal<ShapeRef[]>([], { ownedWrite: true });
  /** Picks one shape, or none: any picked with it are let go. */
  const setSel = (p: ShapeRef | null) => {
    setOthers([]);
    setSelOne(p);
  };
  const [editing, setEditing] = createSignal(false, { ownedWrite: true });
  const [draft, setDraft] = createSignal("", { ownedWrite: true });
  const [notesOpen, setNotesOpen] = createSignal(false, { ownedWrite: true });
  /**
   * The look set on each shape here since the deck last changed any other way: the summary does not say a shape's run
   * formatting, fill or outline, so this is only ever what this editor just did. Any other change to the deck (Undo,
   * Redo, an edit of another kind) forgets it, so a control is never shown pressed for a look that is no longer there.
   */
  const [formats, setFormats] = createSignal<Record<string, Look>>({}, { ownedWrite: true });
  /**
   * Run styles (font, size, bold, italic, underline, text colour) set on a shape with no text yet, by its slide and id
   * (`pendingKeyOf`: a reorder keeps them): the engine has no run to write them on, so they wait here, never as an undo
   * step of their own, and go in with its first words (`textCommitOps`). Kept through other edits while the shape is
   * there and empty (`prunePending`); dropped once written, with the shape, or with the edits discarded.
   */
  const [pending, setPending] = createSignal<Record<string, Look>>({}, { ownedWrite: true });
  const dropPending = (key: string) =>
    setPending((m) => {
      if (!(key in m)) return m;
      const next = { ...m };
      delete next[key];
      return next;
    });
  /** A style being staged: the view change it makes is this editor's own and keeps `formats`. */
  let formatting = 0;
  /**
   * The text box editor as plain values (Solid 2 flushes signal writes later): what a commit, a flush and the keys read.
   * The signals only draw.
   */
  let editingNow = false;
  let draftNow = "";
  /** Speaker notes typed and not yet staged, for the slide they were typed on. */
  let notesDraft: { slideId: number; value: string } | null = null;

  const canvas = createMemo<CanvasShape[]>(() => {
    const s = slide();
    return s ? canvasShapes(s, size(), props.api.locked()) : [];
  });
  const selShape = createMemo<ShapeSummary | null>(() => {
    const p = sel();
    const s = slide();
    // By id and position (two shapes may share an id), else by id alone (a shape before it was deleted), else by position.
    return p && s ? resolveRef(s, p) : null;
  });
  const selHit = createMemo<CanvasShape | null>(() => {
    const shape = selShape();
    return shape ? (canvas().find((h) => h.shape === shape) ?? null) : null;
  });
  /**
   * Where the open text box stands: the picked shape's place, held through a stage that redraws the canvas (its hit may
   * be found again a beat later), so the box over it is never taken down under the keys (Step 4b P1-B).
   */
  const editHit = createMemo<CanvasShape | null>((prev) => selHit() ?? (editing() ? (prev ?? null) : null));
  /** Every shape picked, the first (`sel`) first: one shape, or many (Iter 3B). */
  const picked = createMemo<CanvasShape[]>(() => {
    const s = slide();
    const first = selHit();
    if (!s || !first) return [];
    const out = [first];
    const list = canvas();
    for (const r of others()) {
      const shape = resolveRef(s, r);
      const h = shape ? list.find((x) => x.shape === shape) : undefined;
      if (h && !out.includes(h)) out.push(h);
    }
    return out;
  });
  const multi = () => picked().length > 1;
  const pickedKeys = createMemo(() => new Set(picked().map((h) => h.key)));
  /** Picks these shapes of a slide together, `primary` (else the first) the one the inspector names. */
  const pickMany = (slideId: number, shapes: readonly ShapeSummary[], primary?: ShapeSummary) => {
    const first = primary ?? shapes[0];
    if (!first) return setSel(null);
    setSelOne(refOf(slideId, first));
    setOthers(shapes.filter((x) => x !== first).map((x) => refOf(slideId, x)));
  };
  const shapeKey = (s: SlideSummary, shape: ShapeSummary) => shapeKeyOf(s.slide_id, shape);
  /** A shape's look: its own fill as the deck says it, and over it what this editor last set. */
  const lookOf = (s: SlideSummary, shape: ShapeSummary): Look => {
    const key = shapeKey(s, shape);
    // Run styles held back on an empty shape show as set: they are, the moment it has words.
    return { ...seedLook(shape), ...formats()[key], ...(holdsRunStyle(shape) ? pending()[pendingKeyOf(s.slide_id, shape)] : undefined) };
  };
  /** The picked shape's look (the first of many). */
  const look = (): Look => {
    const s = slide();
    const shape = selShape();
    return s && shape ? lookOf(s, shape) : {};
  };

  type Cap = "transformable" | "styleable" | "textStyleable" | "deletable" | "editable";
  // What the selected shape takes now: the canvas's own word, editing on, nothing in flight. Many picked: what any of
  // them takes (each edit goes to those that take it); their text is opened one shape at a time.
  const can = (what: Cap) => {
    if (!editable() || props.api.busy()) return false;
    const all = picked();
    if (all.length > 1) return what !== "editable" && all.some((h) => h[what]);
    const h = selHit();
    return !!h && h[what];
  };
  /** The picked shapes that move (each with a box of its own). */
  const movers = () => picked().filter((h) => h.transformable && !!h.shape.bounds);

  // ------------------------------------------------------------------------------------------------ the chrome's own state

  const host = useDeliverableHost();
  /** The tool the slide answers a press with: pick and drag (V), or draw a text box (T). */
  const [mode, setMode] = createSignal<"select" | "text">("select", { ownedWrite: true });
  const [zoom, setZoom] = createSignal<Zoom>("fit", { ownedWrite: true });
  const [filmOpen, setFilmOpen] = createSignal(true, { ownedWrite: true });
  const [snapOn, setSnapOn] = createSignal(true, { ownedWrite: true });
  /** The Format options panel (the inspector) beside or under the slide, while a shape is picked. */
  const [panelOpen, setPanelOpen] = createSignal(true, { ownedWrite: true });
  /** Whether something is on the clipboard to paste (the clipboard itself is the page's: `clipboard`). */
  const [hasClip, setHasClip] = createSignal(clipboard !== null, { ownedWrite: true });
  /** The slide whose own menu (right click on its tile) is open, by id. */
  const [ctxSlide, setCtxSlide] = createSignal<number | null>(null, { ownedWrite: true });
  /** The tool row, kept by its ref; the effect marks which of its ends has more past it, as Docs' and Sheets' strips do. */
  const [toolRowEl, setToolRowEl] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  createEffect(
    () => toolRowEl(),
    (el) => (el ? watchScrollEnds(el) : undefined),
  );
  /** The undo and redo depths, read again whenever the deck changes. */
  const history = createMemo(() => {
    props.api.view();
    const st = props.api.session.state;
    return { undo: st.staged > 0, redo: st.redo > 0 };
  });
  /**
   * Undo and Redo in flight: `busy()` counts them only once an open box's words are staged, so a paste or a duplicate
   * staged behind one would style the box it guessed from a deck that is about to change. Both wait while this is up;
   * the open boxes' own commits never do (Undo waits for them).
   */
  let historyNow = 0;
  const [historyBusy, setHistoryBusy] = createSignal(false, { ownedWrite: true });
  const runHistory = (redo: boolean) => {
    historyNow++;
    setHistoryBusy(true);
    const done = () => {
      historyNow--;
      if (historyNow === 0) setHistoryBusy(false);
    };
    void props.api.history(redo).then(done, done);
  };
  /** Every shape's box as this revision opened: what Arrange › Reset puts back. */
  let opened: Map<string, EmuBounds> | null = null;
  createEffect(
    () => ({ rev: props.revision?.id ?? null, n: slides().length }),
    ({ n }) => {
      if (n > 0 && !opened) opened = openingBounds(untrack(slides));
    },
  );
  // Keyed on the revision's id as words: a revision read again (every `REREAD_MS`) never resets the boxes as opened (`#38144`).
  const revId = createMemo(() => props.revision?.id ?? null);
  createEffect(
    revId,
    () => {
      opened = untrack(slides).length ? openingBounds(untrack(slides)) : null;
    },
    { defer: true },
  );
  /** The picked shape's box as it opened, when it has moved or been resized since. */
  const openedBox = (): EmuBounds | null => {
    props.api.view();
    const s = slide();
    const shape = selShape();
    const b = s && shape ? (opened?.get(shapeKey(s, shape)) ?? null) : null;
    return b && !sameBounds(b, shape?.bounds) ? b : null;
  };

  // ------------------------------------------------------------------------------------------------ drawing

  // Keyed on a memo of the view (effects never compare, `engineering/solid-2-ui-hazards` §1): a session update that keeps
  // the view (a save landing by itself) never opens the deck in the engine again, nor forgets the looks armed below.
  const viewNow = createMemo(() => props.api.view());

  // The slide in view's picture and the filmstrip's (`slideDrawing.ts`): each drawn from the copy the engine has open,
  // and kept for a slide only where that copy holds it.
  const { slideUrl, drawFailed, thumbs } = createSlideDrawing({
    projection,
    view: viewNow,
    slides,
    active,
    base: () => props.api.session.baseHash ?? "",
    name: () => props.deliverable.name,
    compact: () => !!props.compact,
  });

  createEffect(
    () => ({ t: titles(), i: active() }),
    ({ t, i }) => {
      props.onOutlineChange?.(slideOutline(t, i));
    },
  );

  // Compare's stepper on the main side (R8): the changed slide brought into view.
  createEffect(
    () => {
      const target = compareTarget(props);
      return target?.kind === "slide" ? target.slide_index : null;
    },
    (i) => {
      if (i !== null && i !== untrack(active) && i < untrack(slides).length) go(i);
    },
  );

  // A note selected in the rail brings its slide into view.
  createEffect(
    () => {
      const id = props.selectedNoteId;
      const note = id ? props.notes.find((n) => n.id === id) : undefined;
      return note ? noteSelectorFor(note, props.revision?.id) : null;
    },
    (target) => {
      if (target?.kind === "slide" && target.slide_index !== untrack(active) && target.slide_index < untrack(slides).length) go(target.slide_index);
    },
  );

  // How wide the editor is drawn, and whether the filmstrip runs across: the inspector is a panel beside the slide on
  // a wide surface and a scrolling bar under it on a narrow one; a strip that runs across scrolls sideways.
  let rootEl: HTMLDivElement | undefined;
  let filmEl: HTMLOListElement | undefined;
  const [wide, setWide] = createSignal(true, { ownedWrite: true });
  const [across, setAcross] = createSignal(false, { ownedWrite: true });
  /** The slide's drawn size in px: whether a picked shape is too small for its edge handles on a finger. */
  const [slidePx, setSlidePx] = createSignal({ w: 0, h: 0 }, { ownedWrite: true });
  let sizes: ResizeObserver | undefined;
  const measureSlide = () => {
    const r = slideEl?.getBoundingClientRect();
    if (r) setSlidePx({ w: r.width, h: r.height });
  };
  const watchSlide = (el: HTMLDivElement) => {
    slideEl = el;
    sizes?.observe(el);
    queueMicrotask(measureSlide);
  };
  onSettled(() => {
    const measure = () => {
      if (!rootEl) return;
      setWide(rootEl.clientWidth >= PANEL_MIN_PX);
      setAcross(!!filmEl && getComputedStyle(filmEl).display === "flex");
      measureSlide();
    };
    measure();
    if (typeof ResizeObserver !== "function" || !rootEl) return;
    sizes = new ResizeObserver(measure);
    sizes.observe(rootEl);
    if (slideEl) sizes.observe(slideEl);
    return () => sizes?.disconnect();
  });

  // The slide in view's tile kept in the strip's view, clear of New slide pinned at its end (the strip's scroll padding):
  // a slide picked, made, moved, or the strip turned from a column to a row.
  createEffect(
    () => ({ i: active(), n: slides().length, x: across() }),
    ({ i }) => {
      requestAnimationFrame(() => {
        const tile = filmEl?.querySelectorAll<HTMLElement>(":scope > li:not(.dlv-sp-new-li)")[i];
        if (!filmEl || !tile) return;
        const f = filmEl.getBoundingClientRect();
        const t = tile.getBoundingClientRect();
        const css = getComputedStyle(filmEl);
        const endPad = parseFloat(untrack(across) ? css.scrollPaddingInlineEnd : css.scrollPaddingBlockEnd) || 0;
        const inView = untrack(across) ? t.left >= f.left && t.right <= f.right - endPad : t.top >= f.top && t.bottom <= f.bottom - endPad;
        if (!inView) tile.scrollIntoView({ block: "nearest", inline: "nearest" });
      });
    },
  );

  // ------------------------------------------------------------------------------------------------ editing

  const stage = (label: string, ops: Parameters<OfficeEditorProps["api"]["stage"]>[1]) => (ops.length ? props.api.stage(label, ops) : Promise.resolve(false));

  // `viewNow` (declared above, by the drawing) keys these: a session update that keeps the view (a save landing by
  // itself) never forgets the looks armed here nor prunes the held run styles.
  // The deck changed another way than a style set here (Undo, Redo, any other edit): forget the looks remembered.
  createEffect(
    viewNow,
    () => {
      if (formatting > 0) return;
      setFormats({});
    },
    { defer: true },
  );
  // Any change to the deck (an Undo, a Delete, words typed): held run styles go with a shape that is gone or has words,
  // so a shape inserted after (even under the same id) never picks up a look held for another.
  const deckSlides = createMemo(() => viewNow().inspection.deck?.slides ?? []);
  createEffect(
    deckSlides,
    (all) => {
      setPending((m) => prunePending(m, all));
    },
    { defer: true },
  );

  /** The deck as the session holds it now: read after a stage, before the view's signals have flushed. */
  const freshSlide = (slideId: number): SlideSummary | null => props.api.session.view.inspection.deck?.slides.find((s) => s.slide_id === slideId) ?? null;

  const pick = (shape: ShapeSummary) => {
    const s = slide();
    if (!s) return;
    if (editingNow) void commit();
    setSel({ slideId: s.slide_id, shapeId: typeof shape.shape_id === "number" ? shape.shape_id : null, shapeIndex: shape.shape_index });
  };

  /** Puts the keys back on the picked shape (after an edit redrew the canvas), when they are not somewhere else already. */
  const refocus = () =>
    requestAnimationFrame(() => {
      const a = document.activeElement;
      if (a && a !== document.body && rootEl?.contains(a) && !a.classList.contains("dlv-od-hit")) return;
      const s = slide();
      const shape = selShape();
      const el = s && shape ? stageEl?.querySelector<HTMLElement>(`.dlv-od-hit[data-shape="${CSS.escape(shapeKey(s, shape))}"]`) : null;
      (el ?? rootEl)?.focus({ preventScroll: true });
    });

  const startEdit = (shape: ShapeSummary) => {
    releaseHold();
    pick(shape);
    if (!editable() || props.api.busy()) return;
    cancelGesture();
    draftNow = editorText(shape.text);
    setDraft(draftNow);
    const s = slide();
    editOpened = s ? { ref: refOf(s.slide_id, shape), text: draftNow, staged: false, saves: [] } : null;
    editingNow = true;
    setEditing(true);
    const focusEditor = () => {
      const el = stageEl?.querySelector<HTMLTextAreaElement>(".dlv-od-edit");
      if (!el) return false;
      el.focus();
      el.select();
      return true;
    };
    queueMicrotask(() => focusEditor() || requestAnimationFrame(() => void focusEditor()));
  };

  /** The text box commit being staged: a flush or a second commit waits for it rather than racing it. */
  let commitRun: Promise<void> = Promise.resolve();
  /**
   * The open text box's shape and the words it held as it opened; `staged`: a pause saved newer ones (Escape puts these
   * back), `saves`: each such save's operations, once it landed; `held`: the run styles the first of them wrote from
   * `pending`, held again if Escape leaves the shape empty.
   */
  let editOpened: { ref: ShapeRef; text: string; staged: boolean; saves: OfficePatch[][]; held?: Look } | null = null;
  /** A shape just emptied keeps its text's look for its next words, as PowerPoint does (`emptiedLook`). */
  const holdEmptied = (slideId: number, shape: ShapeSummary, after: string) => {
    const look = emptiedLook(shape, after);
    if (look) setPending((m) => ({ ...m, [pendingKeyOf(slideId, shape)]: look }));
  };
  /**
   * Stages a shape's words as its box holds them, for its commit and for a pause alike: what was written, or null when
   * the edit was refused. A shape's first words carry the run styles it held back while empty, over the look its empty
   * paragraph already says (`heldLook`: PowerPoint's own way): the words and their look, one undo step.
   */
  const stageWords = (s: SlideSummary, shape: ShapeSummary, after: string): Promise<OfficePatch[] | null> => {
    const key = shapeKey(s, shape);
    const pkey = pendingKeyOf(s.slide_id, shape);
    const held = heldLook(shape, untrack(pending)[pkey]);
    const ops = textCommitOps(s.slide_index, s.slide_id, shapeById(shape.shape_id, shape.shape_index), shape.text, after, held);
    if (!held)
      return stage("Edit text", ops).then((ok) => {
        if (ok) holdEmptied(s.slide_id, shape, after);
        return ok ? ops : null;
      });
    // The look written here is this editor's own: the view change keeps it, and the controls stay as they were.
    formatting++;
    return stage("Edit text", ops).then((ok) => {
      queueMicrotask(() => formatting--);
      if (!ok) return null;
      setFormats((m) => ({ ...m, [key]: { ...m[key], ...runLook(held) } }));
      dropPending(pkey);
      return ops;
    });
  };
  /** A closed box's commit (text box or notes) still being staged: the draft flag stays up until it lands (`#48240` m-a). */
  const commits = commitChain(() => syncDraft());
  function commit(): Promise<void> {
    if (!editingNow) return commitRun;
    boxStage.cancel();
    const s0 = slide();
    const ref = untrack(sel);
    editingNow = false;
    editOpened = null;
    setEditing(false);
    const after = draftNow;
    if (!s0 || !ref) {
      syncDraft();
      return commitRun;
    }
    const slideId = s0.slide_id;
    // Behind any stage still being applied (the box's own auto-save): the shape's text is read from the session once it
    // has, so the words are never written twice (Step 4b P1-A).
    commitRun = commits.after<void>(commitRun, () => {
      const s = freshSlide(slideId);
      const shape = s ? resolveRef(s, ref) : null;
      if (!s || !shape || after === editorText(shape.text)) return;
      return stageWords(s, shape, after).then(() => undefined);
    });
    syncDraft();
    return commitRun;
  }

  /**
   * Escape in the text box, or its shape deleted (`restore` false): it closes and its words go, their pause-save too, and
   * the view is told it holds none. On Escape, what a pause had saved is undone, behind that save if it is still being
   * applied, so the shape is as it was, its formatting too; where another edit has landed since, the words it held are
   * written back instead, one undo step.
   */
  function dropEdit(restore = true): void {
    boxStage.cancel();
    const opened = editOpened;
    editingNow = false;
    editOpened = null;
    setEditing(false);
    if (restore && opened?.staged) {
      commitRun = commits.after<void>(commitRun, async () => {
        const back = await props.api.takeBack(opened.saves);
        const s = freshSlide(opened.ref.slideId);
        const shape = s ? resolveRef(s, opened.ref) : null;
        const { held: look } = opened;
        // Empty as it opened: the look its first words took with them waits for its next ones again.
        const holdAgain = () => void (look && shape && opened.text === "" && setPending((m) => ({ ...m, [pendingKeyOf(opened.ref.slideId, shape)]: look })));
        if (back) return holdAgain();
        // The save was refused, or the shape is gone: nothing to put back.
        if (!s || !shape || opened.text === editorText(shape.text)) return;
        const held = heldLook(shape, untrack(pending)[pendingKeyOf(s.slide_id, shape)]);
        const ops = textCommitOps(s.slide_index, s.slide_id, shapeById(shape.shape_id, shape.shape_index), shape.text, opened.text, held);
        if (await stage("Edit text", ops)) holdAgain();
      });
    }
    syncDraft();
  }

  /** Of a style, the parts a shape takes: its text's (runs, font, alignment) on a text shape, fill and outline on a drawn one. */
  const styleFor = (h: CanvasShape, style: ShapeStyle): ShapeStyle | null => {
    if (h.locked) return null;
    const out: ShapeStyle = {};
    if (h.textStyleable) for (const k of ["text", "font_family", "alignment"] as const) if (style[k] !== undefined) (out as Record<string, unknown>)[k] = style[k];
    if (h.styleable) for (const k of ["fill", "line_color", "line_width"] as const) if (style[k] !== undefined) (out as Record<string, unknown>)[k] = style[k];
    return Object.keys(out).length ? out : null;
  };
  /**
   * Stages a style on the picked shape (every picked shape that takes it, one undo step) and, once it took, remembers it
   * as each one's look.
   */
  const applyStyle = (label: string, wanted: ShapeStyle, want: Look) => {
    const s = slide();
    if (!s || !editable()) return;
    const many = multi();
    const targets: { shape: ShapeSummary; hit: CanvasShape | null }[] = many ? picked().map((h) => ({ shape: h.shape, hit: h })) : selShape() ? [{ shape: selShape()!, hit: null }] : [];
    const ops: OfficePatch[] = [];
    const remembered: Record<string, Look> = {};
    const holds: Record<string, Look> = {};
    for (const { shape, hit } of targets) {
      let style = hit ? styleFor(hit, wanted) : wanted;
      let remember = want;
      if (!style) continue;
      if (holdsRunStyle(shape)) {
        // No text yet: its run styles wait for its first words (an engine write now would change nothing, and still be an
        // undo step); fill, outline and alignment go in now.
        const { run, rest } = splitRunStyle(style);
        if (run) holds[pendingKeyOf(s.slide_id, shape)] = runLook(remember);
        if (!rest) continue;
        style = rest;
        remember = paragraphLook(remember);
      }
      ops.push(...shapeStyleOps(s.slide_index, s.slide_id, shapeById(shape.shape_id, shape.shape_index), style));
      remembered[shapeKey(s, shape)] = remember;
    }
    if (Object.keys(holds).length)
      setPending((m) => {
        const next = { ...m };
        for (const [k, v] of Object.entries(holds)) next[k] = { ...m[k], ...v };
        return next;
      });
    if (!ops.length) return;
    formatting++;
    void stage(label, ops).then((ok) => {
      // The view change this stage made has been seen by now: later changes are someone else's.
      queueMicrotask(() => formatting--);
      if (!ok) return;
      setFormats((m) => {
        const next = { ...m };
        for (const [k, v] of Object.entries(remembered)) next[k] = { ...m[k], ...v };
        return next;
      });
    });
  };
  const format = (f: Format) => {
    const on = !look()[f];
    const run: RunFormat = {};
    run[f] = on;
    const remember: Look = {};
    remember[f] = on;
    applyStyle(on ? `Format ${f}` : `Clear ${f}`, { text: run }, remember);
  };
  const pressed = (f: Format) => !!look()[f];

  /** Moves or resizes the picked shape to `next` as one undo step; nothing when it lands where it was. */
  const transformTo = (label: "Move shape" | "Resize shape", next: EmuBounds) => {
    const s = slide();
    const shape = selShape();
    if (!s || !shape?.bounds || !can("transformable")) return;
    void stage(label, shapeTransformOps(s.slide_index, s.slide_id, shapeById(shape.shape_id, shape.shape_index), shape.bounds, next)).then(refocus);
  };
  /** Iter 3B: every picked shape that moves to its box in `next` (by its key), as one undo step; nothing when none moves. */
  const transformMany = (label: string, next: ReadonlyMap<string, EmuBounds>) => {
    const s = slide();
    if (!s || !can("transformable")) return;
    const ops = movers().flatMap((h) => (next.has(h.key) ? shapeTransformOps(s.slide_index, s.slide_id, shapeById(h.shape.shape_id, h.shape.shape_index), h.shape.bounds, next.get(h.key)!) : []));
    if (ops.length) void stage(label, ops).then(refocus);
  };
  const moveAll = (f: (b: EmuBounds) => EmuBounds) => transformMany("Move shapes", new Map(movers().map((h) => [h.key, f(h.shape.bounds!)])));
  const nudge = (dx: -1 | 0 | 1, dy: -1 | 0 | 1, big = false) => {
    if (multi()) return moveAll((b) => nudgeBounds(b, dx, dy, big, size()));
    const b = selShape()?.bounds;
    if (b) transformTo("Move shape", nudgeBounds(b, dx, dy, big, size()));
  };
  const grow = (dw: -1 | 0 | 1, dh: -1 | 0 | 1, big = false) => {
    const b = selShape()?.bounds;
    if (b && !multi()) transformTo("Resize shape", growBounds(b, dw, dh, big, size()));
  };

  /**
   * Iter 3B: every picked shape that can go, as one undo step (`deleteShapesOps`): connectors first (the engine keeps a
   * shape a connector still holds), then each from the top of the stack down, so no position shifts under one to go.
   */
  const deleteMany = () => {
    const s = slide();
    const gone = picked().filter((h) => h.deletable);
    if (!s || !gone.length || !can("deletable")) return;
    if (editingNow) dropEdit(false);
    const ops = deleteShapesOps(
      s.slide_index,
      s.slide_id,
      s.shapes,
      gone.map((h) => h.shape),
    );
    void stage("Delete shapes", ops).then((ok) => {
      if (!ok) return;
      setSel(null);
      rootEl?.focus({ preventScroll: true });
    });
  };

  const deleteShape = () => {
    if (multi()) return deleteMany();
    const s = slide();
    const shape = selShape();
    if (!s || !shape || !can("deletable")) return;
    if (editingNow) dropEdit(false);
    void stage("Delete shape", deleteShapeOps(s.slide_index, s.slide_id, shapeById(shape.shape_id, shape.shape_index))).then((ok) => {
      // A refusal (an animated shape, one a connector holds) keeps it picked; the surface says why.
      if (!ok) return;
      setSel(null);
      rootEl?.focus({ preventScroll: true });
    });
  };

  /** Duplicates the slide at `at` (the one in view, unless a slide's own menu names another) and shows the copy. */
  const duplicate = (at = active()) => {
    const s = slides()[at];
    if (!s) return;
    void stage("Duplicate slide", duplicateSlideOps(s.slide_index, s.slide_id)).then((ok) => ok && go(at + 1));
  };
  const remove = (at = active()) => {
    const all = slides();
    const s = all[at];
    if (!s || all.length < 2) return;
    const shown = active();
    // The slide in view stays in view when another is deleted; deleting it shows the one before it (or after).
    const next = at === shown ? (all[at - 1] ?? all[at + 1] ?? null) : (all[shown] ?? null);
    void stage("Delete slide", deleteSlideOps(s.slide_index, s.slide_id)).then((ok) => {
      if (!ok) return;
      setFallback(Math.max(0, at === shown ? at - 1 : shown > at ? shown - 1 : shown));
      setActiveId(next?.slide_id ?? null);
      if (at === shown) setSel(null);
    });
  };
  /** Moves the slide at `from` to `to`, keeping it in view by its id. */
  const moveSlide = (from: number, to: number, label: string) => {
    const all = slides();
    const moved = all[from];
    if (!moved) return;
    void stage(
      label,
      moveSlideOps(
        all.map((s) => s.slide_id),
        from,
        to,
      ),
    ).then((ok) => {
      if (!ok) return;
      setFallback(to);
      setActiveId(moved.slide_id);
    });
  };
  /** A move's tool, as the strip lies: up and down beside the slide, left and right where it runs across. */
  const moveTool = (by: -1 | 1) =>
    across() ? (by < 0 ? { icon: "i-arrow-l", label: t("deliverables.ed.moveSlideLeft") } : { icon: "i-go", label: t("deliverables.ed.moveSlideRight") }) : by < 0 ? { icon: "i-up", label: t("deliverables.ed.moveSlideUp") } : { icon: "i-arrow-d", label: t("deliverables.ed.moveSlideDown") };
  const move = (by: -1 | 1, at = active()) => {
    // The step is named as its tool is: the same words in the history as on the button.
    moveSlide(at, at + by, moveTool(by).label);
  };
  const addText = () => {
    const s = slide();
    if (!s) return;
    const { w, h } = size();
    const beforeIds = new Set(s.shapes.map((sh) => sh.shape_id).filter((id): id is number => typeof id === "number"));
    const beforeIndex = new Set(s.shapes.map((sh) => sh.shape_index));
    const slideId = s.slide_id;
    void stage("Add text box", addTextBoxOps(s.slide_index, s.slide_id, w, h, "Text", slideRtl(s, deckRtl(slides())))).then((ok) => {
      if (!ok) return;
      // The new shape: the one with an id the slide did not have (by position when the engine gave it none).
      const shapes = freshSlide(slideId)?.shapes ?? slide()?.shapes ?? [];
      const added =
        shapes.find((sh) => sh.has_text_frame && typeof sh.shape_id === "number" && !beforeIds.has(sh.shape_id)) ??
        shapes.find((sh) => sh.has_text_frame && typeof sh.shape_id !== "number" && !beforeIndex.has(sh.shape_index));
      if (added) startEdit(added);
    });
  };

  // ------------------------------------------------------------------------------------------------ the clipboard

  /** The picked shape as a copy: a text shape only (`canClip`), with the look this editor knows of it. */
  const selClip = (): ShapeClip | null => {
    const s = slide();
    const shape = selShape();
    if (!s || !shape || !canClip(shape)) return null;
    return clipOf(shape, look(), slideRtl(s, deckRtl(slides())));
  };
  /** One shape is copied, cut and pasted (many are duplicated, aligned and styled together, never copied). */
  const canCopy = () => !!selHit() && !multi() && canClip(selShape());
  const canCut = () => canCopy() && can("deletable");
  const idle = () => !props.api.busy() && !historyBusy() && historyNow === 0;
  const canPaste = () => editable() && idle() && !!slide();
  const canPasteShape = () => hasClip() && canPaste();
  /** A picked shape's copy: by the engine (a drawn shape, a picture, a line; never a placeholder), else its text remade. */
  const dupKind = (h: CanvasShape): "engine" | "clip" | null => (h.transformable && canEngineDuplicate(h.shape) ? "engine" : canClip(h.shape) ? "clip" : null);
  /** The engine copies the picked shape itself (a drawn shape, a picture, a line; never a placeholder); many: any of them copies. */
  const canEngineDup = () => can("transformable") && (multi() ? picked().some((h) => dupKind(h) !== null) : canEngineDuplicate(selShape()));
  /** Duplicate: by the engine where it can, else (a placeholder's text) a text box made again. */
  const canDupShape = () => editable() && idle() && (canEngineDup() || canCopy());

  /** Makes `clip` again on the slide in view at `at`, as one undo step, and picks the copy. */
  const placeClip = (label: string, clip: ShapeClip, at: EmuBounds) => {
    const s = slide();
    if (!s || !editable()) return;
    if (editingNow) void commit();
    const slideId = s.slide_id;
    // The box's position is the session's deck as it is now (never a view that has not caught up with it).
    const now = freshSlide(slideId) ?? s;
    const next = nextShapeIndex(now);
    const beforeIds = new Set(now.shapes.map((sh) => sh.shape_id).filter((id): id is number => typeof id === "number"));
    // The copy's look is this editor's own doing: the view change its stage makes keeps `formats`.
    formatting++;
    void stage(label, clipOps(now.slide_index, now.slide_id, next, clip, at)).then((ok) => {
      queueMicrotask(() => formatting--);
      if (!ok) return;
      const shapes = freshSlide(slideId)?.shapes ?? [];
      const added = shapes.find((sh) => typeof sh.shape_id === "number" && !beforeIds.has(sh.shape_id)) ?? shapes.find((sh) => sh.shape_index === next);
      if (!added) return;
      setSel({ slideId, shapeId: typeof added.shape_id === "number" ? added.shape_id : null, shapeIndex: added.shape_index });
      // The copy carries the look it was given: its controls show it pressed. An empty copy's run styles were never
      // staged (`clipOps`: no run to write them on): they are held for its first words, as an empty shape's are here.
      const held = clipHeld(clip);
      const given = held ? paragraphLook(clip.look) : clip.look;
      if (Object.keys(given).length) setFormats((m) => ({ ...m, [shapeKeyOf(slideId, added)]: { ...given } }));
      if (held && holdsRunStyle(added)) setPending((m) => ({ ...m, [pendingKeyOf(slideId, added)]: { ...held } }));
      refocus();
    });
  };
  /** Keeps the picked shape as the page's copy; `system`: also put its words on the system clipboard (a menu's Copy). */
  const copyShape = (system = true) => {
    const c = selClip();
    if (!c) return false;
    clipboard = c;
    pastes = 0;
    setHasClip(true);
    if (system) void navigator.clipboard?.writeText?.(c.text).catch(() => undefined);
    return true;
  };
  const cutShape = () => {
    if (!canCut() || !copyShape()) return;
    deleteShape();
  };
  const pasteShape = () => {
    const c = clipboard;
    if (!c || !canPasteShape()) return;
    pastes += 1;
    placeClip("Paste", c, pasteBounds(c.bounds, size(), pastes));
  };
  /** Words pasted from anywhere else: a text box of them in the middle of the slide, picked. */
  const pasteText = (text: string) => {
    const s = slide();
    if (!s || !canPaste()) return;
    const { w, h } = size();
    const cx = Math.round(w / 3);
    const cy = Math.round(h / 8);
    const box = { x: Math.round((w - cx) / 2), y: Math.round((h - cy) / 2), cx, cy };
    const beforeIds = new Set(s.shapes.map((sh) => sh.shape_id).filter((id): id is number => typeof id === "number"));
    const slideId = s.slide_id;
    void stage("Paste", textBoxAtOps(s.slide_index, s.slide_id, box, editorText(text), slideRtl(s, deckRtl(slides())))).then((ok) => {
      if (!ok) return;
      const added = (freshSlide(slideId)?.shapes ?? []).find((sh) => typeof sh.shape_id === "number" && !beforeIds.has(sh.shape_id));
      if (added) setSel({ slideId, shapeId: added.shape_id ?? null, shapeIndex: added.shape_index });
      refocus();
    });
  };
  /** The page's own copy and cut: the shape kept here, its words and a marker on the system clipboard. */
  const onCopy = (e: ClipboardEvent, cut: boolean) => {
    if (isField(e.target) || !onPicked(e.target) || !canCopy() || (cut && !canCut())) return;
    if (!copyShape(false)) return;
    e.preventDefault();
    e.clipboardData?.setData("text/plain", clipboard?.text ?? "");
    e.clipboardData?.setData(SHAPE_CLIP_TYPE, clipboard?.nonce ?? "");
    if (cut) deleteShape();
  };
  /** A paste: the shape copied here while the clipboard still holds it, else a text box of the clipboard's words. */
  const onPaste = (e: ClipboardEvent) => {
    if (isField(e.target) || !canPaste()) return;
    const d = e.clipboardData;
    const text = d?.getData("text/plain") ?? "";
    const kind = pasteKind(clipboard, d?.getData(SHAPE_CLIP_TYPE) ?? "", text);
    if (!kind) return;
    e.preventDefault();
    if (kind === "shape") pasteShape();
    else pasteText(text);
  };
  /**
   * Iter 3B: every picked shape copied as one undo step (the engine's own copy where it can, a placeholder's text made
   * again as a text box), each offset as the first paste; the copies picked together.
   */
  const duplicateMany = () => {
    const s = slide();
    if (!s || !editable() || !idle()) return;
    if (editingNow) void commit();
    const slideId = s.slide_id;
    const now = freshSlide(slideId) ?? s;
    const beforeIds = new Set(now.shapes.map((sh) => sh.shape_id).filter((id): id is number => typeof id === "number"));
    const count = nextShapeIndex(now);
    let next = count;
    const rtl = slideRtl(now, deckRtl(slides()));
    const ops: OfficePatch[] = [];
    for (const h of picked()) {
      const kind = dupKind(h);
      if (kind === "engine") {
        const { dx, dy } = duplicateOffset(h.shape.bounds!, size());
        ops.push(...duplicateShapeOps(now.slide_index, slideId, shapeById(h.shape.shape_id, h.shape.shape_index), dx, dy));
      } else if (kind === "clip") {
        const c = clipOf(h.shape, lookOf(s, h.shape), rtl);
        if (!c) continue;
        ops.push(...clipOps(now.slide_index, slideId, next, c, pasteBounds(c.bounds, size(), 1)));
      } else continue;
      // Each copy goes on top of the stack: the next one's position is one more.
      next++;
    }
    if (!ops.length) return;
    void stage("Duplicate shapes", ops).then((ok) => {
      if (!ok) return;
      const fresh = freshSlide(slideId);
      const shapes = fresh?.shapes ?? [];
      const added = shapes.filter((sh) => (typeof sh.shape_id === "number" ? !beforeIds.has(sh.shape_id) : sh.shape_index >= count));
      if (added.length) pickMany(slideId, added);
      refocus();
    });
  };
  const duplicateShape = () => {
    if (!canDupShape()) return;
    if (multi()) return duplicateMany();
    const s = slide();
    const shape = selShape();
    if (!s || !shape) return;
    if (!canEngineDup()) {
      const c = selClip();
      if (c) placeClip("Duplicate shape", c, pasteBounds(c.bounds, size(), 1));
      return;
    }
    if (editingNow) void commit();
    const slideId = s.slide_id;
    const now = freshSlide(slideId) ?? s;
    const beforeIds = new Set(now.shapes.map((sh) => sh.shape_id).filter((id): id is number => typeof id === "number"));
    const count = now.shapes.length;
    const { dx, dy } = duplicateOffset(shape.bounds!, size());
    const known = formats()[shapeKey(s, shape)];
    // An empty shape's held run styles are not in its bytes: the copy holds them too.
    const held = holdsRunStyle(shape) ? untrack(pending)[pendingKeyOf(slideId, shape)] : undefined;
    // The copy is the shape's own bytes: the look this editor set on it is the copy's too.
    formatting++;
    void stage("Duplicate shape", duplicateShapeOps(now.slide_index, slideId, shapeById(shape.shape_id, shape.shape_index), dx, dy)).then((ok) => {
      queueMicrotask(() => formatting--);
      if (!ok) return;
      const shapes = freshSlide(slideId)?.shapes ?? [];
      // The copy: on top of the stack, with an id the slide did not have.
      const added = shapes.find((sh) => typeof sh.shape_id === "number" && !beforeIds.has(sh.shape_id)) ?? shapes.find((sh) => sh.shape_index === count);
      if (!added) return;
      setSel({ slideId, shapeId: typeof added.shape_id === "number" ? added.shape_id : null, shapeIndex: added.shape_index });
      if (known && Object.keys(known).length) setFormats((m) => ({ ...m, [shapeKeyOf(slideId, added)]: { ...known } }));
      if (held && holdsRunStyle(added)) setPending((m) => ({ ...m, [pendingKeyOf(slideId, added)]: { ...held } }));
      refocus();
    });
  };

  // ------------------------------------------------------------------------------------------------ Slides 1E

  /** Whether the picked shape moves `order` in its slide's stack now (not past the top or the bottom). */
  const canOrder = (order: ZOrder) => {
    const s = slide();
    const shape = selShape();
    return !!s && !!shape && !multi() && can("transformable") && idle() && canReorder(s, shape.shape_index, order);
  };
  /** Moves the picked shape in its slide's stack, as one undo step, and keeps it picked where it lands. */
  const reorder = (order: ZOrder) => {
    const s = slide();
    const shape = selShape();
    if (!s || !shape || !canOrder(order)) return;
    if (editingNow) void commit();
    const slideId = s.slide_id;
    const id = typeof shape.shape_id === "number" ? shape.shape_id : null;
    const label = Z_ORDERS.find((z) => z.id === order)?.label ?? "Order";
    // Where it lands, for a shape with no id to find it by again.
    const count = (freshSlide(slideId) ?? s).shapes.reduce((m, sh) => Math.max(m, sh.shape_index + 1), 0);
    const to = reorderedIndex(shape.shape_index, count, order);
    void stage(label, reorderShapeOps(s.slide_index, slideId, shapeById(shape.shape_id, shape.shape_index), order)).then((ok) => {
      if (!ok) return;
      const moved = id === null ? null : (freshSlide(slideId)?.shapes.find((sh) => sh.shape_id === id) ?? null);
      setSel({ slideId, shapeId: id, shapeIndex: moved ? moved.shape_index : to });
      // A shape with no id holds its run styles by its position: they follow it to where it landed.
      if (id === null && to !== shape.shape_index) {
        const from = pendingKeyOf(slideId, shape);
        setPending((m) => {
          if (!(from in m)) return m;
          const { [from]: held, ...rest } = m;
          return { ...rest, [pendingKeyOf(slideId, { shape_id: null, shape_index: to })]: held! };
        });
      }
      refocus();
    });
  };

  /** Inserts a preset shape in the middle of the slide in view, as one undo step, and picks it. */
  const insertShape = (preset: ShapePreset) => {
    const s = slide();
    if (!s || !editable() || !idle() || !isShapePreset(preset)) return;
    if (editingNow) void commit();
    cancelGesture();
    setMode("select");
    const slideId = s.slide_id;
    const now = freshSlide(slideId) ?? s;
    const beforeIds = new Set(now.shapes.map((sh) => sh.shape_id).filter((id): id is number => typeof id === "number"));
    const next = nextShapeIndex(now);
    void stage("Insert shape", addShapeOps(now.slide_index, slideId, preset, shapeInsertBox(preset, size()))).then((ok) => {
      if (!ok) return;
      const shapes = freshSlide(slideId)?.shapes ?? [];
      const added = shapes.find((sh) => typeof sh.shape_id === "number" && !beforeIds.has(sh.shape_id)) ?? shapes.find((sh) => sh.shape_index === next);
      if (!added) return;
      setSel({ slideId, shapeId: typeof added.shape_id === "number" ? added.shape_id : null, shapeIndex: added.shape_index });
      refocus();
    });
  };

  /**
   * Insert › Image (Wave 5B): where the engine takes a picture (`pptx_insert_image` in the capability map) and the slide
   * in view may be edited. The platform's own file picker; what it gives is checked first (a PNG, JPEG or GIF of at most
   * 10 MiB and 16384 px a side, as the engine takes), a phone's sideways photo turned upright, then sized as the engine
   * would (`slideImageBox`) and centred on the slide it was asked for: one undo step, picked with its handles.
   */
  const [insertingImage, setInsertingImage] = createSignal(false, { ownedWrite: true });
  const imageOff = () => !editable() || !idle() || !slide() || insertingImage() || !(props.api.view().inspection.capabilities?.operations ?? []).includes("pptx_insert_image");
  let imageInput: HTMLInputElement | undefined;
  const pickImage = () => {
    if (untrack(imageOff) || !imageInput) return;
    imageInput.value = "";
    imageInput.click();
  };
  /** Every save, edit, Undo or Redo asked so far run, and its signals written through, so what reads them is current. */
  const settledEdits = async () => {
    await props.api.session.idle();
    flush();
  };

  async function insertImage(file: File): Promise<boolean> {
    const s = untrack(slide);
    if (!s || untrack(imageOff)) return false;
    // What the text box holds is staged and a drag let go before anything is read: the picture lands on a settled slide.
    if (editingNow) await commit();
    cancelGesture();
    setMode("select");
    const targetSlideId = s.slide_id;
    setInsertingImage(true);
    try {
      if (file.size > IMAGE_MOST.bytes) {
        props.api.say(IMAGE_WORDS.tooBig);
        return false;
      }
      let bytes = new Uint8Array(await file.arrayBuffer());
      let facts = imageFacts(bytes);
      if (!facts) {
        props.api.say(IMAGE_WORDS.kind);
        return false;
      }
      // A phone's portrait photo (landscape pixels, EXIF Orientation 6) made upright first: the engine and PowerPoint
      // read only the pixels, so the bytes themselves are turned, never the box. Where it cannot be, it goes in as it
      // came, and the person is told.
      let sideways = false;
      const orientation = facts.mime === "image/jpeg" ? jpegOrientation(bytes) : 1;
      if (orientation !== 1) {
        const upright = await uprightJpeg(new Blob([bytes as Uint8Array<ArrayBuffer>], { type: "image/jpeg" }), IMAGE_MOST.bytes, { width: facts.width, height: facts.height, orientation });
        const uprightFacts = upright ? imageFacts(upright) : null;
        if (upright && uprightFacts) {
          bytes = upright;
          facts = uprightFacts;
        } else sideways = true;
      }
      // The reads took time: a save or an edit on its way meanwhile is waited out once. Then only a file that may not be
      // edited says view only (a save still going says Try again, as in Docs), and a removed slide says so.
      if (!(await readyOnceSettled(() => editable() && idle(), () => untrack(props.api.mayEdit), settledEdits))) {
        props.api.say(untrack(props.api.mayEdit) ? IMAGE_WORDS.retry : IMAGE_WORDS.viewOnly);
        return false;
      }
      const now = freshSlide(targetSlideId);
      if (!now) {
        props.api.say(IMAGE_WORDS.slideGone);
        return false;
      }
      const box = slideImageBox(facts, size());
      if (!box) {
        props.api.say(IMAGE_WORDS.retry);
        return false;
      }
      const beforeIds = new Set(now.shapes.map((sh) => sh.shape_id).filter((id): id is number => typeof id === "number"));
      const next = nextShapeIndex(now);
      // The engine names it (`Picture N`): the person's own file name is never written into a file others read.
      const ok = await stage("Insert image", insertSlideImageOps(now.slide_index, targetSlideId, base64Of(bytes), box.x, box.y, { cx: box.cx, cy: box.cy }));
      // Refused: the engine's reason is already said in the notice line.
      if (!ok) return false;
      if (sideways) props.api.say(sidewaysWords(props.api.session.state.kept, SESSION_WORDS.notKept));
      const shapes = freshSlide(targetSlideId)?.shapes ?? [];
      const added = shapes.find((sh) => typeof sh.shape_id === "number" && !beforeIds.has(sh.shape_id)) ?? shapes.find((sh) => sh.shape_index === next);
      if (added) {
        setSel({ slideId: targetSlideId, shapeId: typeof added.shape_id === "number" ? added.shape_id : null, shapeIndex: added.shape_index });
        refocus();
      }
      return true;
    } finally {
      setInsertingImage(false);
    }
  }

  /** The slide in view's own background (`RRGGBB`), or null while it follows its layout. */
  const background = () => slideBackground(slide());
  const canBackground = () => editable() && idle() && !!slide();
  /** Sets the slide in view's background (`none`: back to its layout's); nothing when it is already so. */
  const setBackground = (color: string) => {
    const s = slide();
    if (!s || !canBackground()) return;
    const c = color === "none" ? "none" : hexColor(color);
    if (!c || (c === "none" ? !background() : c === background())) return;
    void stage(c === "none" ? "Reset background" : "Background", slideBackgroundOps(s.slide_index, s.slide_id, c));
  };
  /** The system's own colour picker, for a background of any colour. */
  let bgPickEl: HTMLInputElement | undefined;
  const pickBackground = () => {
    const el = bgPickEl;
    if (!el || !canBackground()) return;
    el.value = `#${(background() ?? "FFFFFF").toLowerCase()}`;
    try {
      if (typeof el.showPicker === "function") el.showPicker();
      else el.click();
    } catch {
      el.click();
    }
  };

  const setFontFamily = (family: string) => {
    if (!SLIDE_FONTS.includes(family) || !can("textStyleable")) return;
    applyStyle("Font", { font_family: family }, { font_family: family });
  };
  const setAlignment = (a: ParagraphAlignment) => {
    if (!isParagraphAlignment(a) || !can("textStyleable")) return;
    applyStyle("Align text", { alignment: a }, { alignment: a });
  };

  // ------------------------------------------------------------------------------------------------ Arrange and format

  /** One shape aligns on its slide; two or more (Iter 3B) against the box round them, as one undo step. */
  const alignShape = (how: SlideAlign) => {
    if (multi()) {
      const list = movers();
      if (list.length < 2) return;
      const to = alignSelection(
        list.map((h) => h.shape.bounds!),
        how,
      );
      return transformMany("Align shapes", new Map(list.map((h, i) => [h.key, to[i]!])));
    }
    const b = selShape()?.bounds;
    if (b) transformTo("Move shape", alignOnSlide(b, how, size()));
  };
  const alignable = (how: SlideAlign) => {
    if (multi()) {
      const boxes = movers().map((h) => h.shape.bounds!);
      return can("transformable") && boxes.length >= 2 && !sameBoxes(boxes, alignSelection(boxes, how));
    }
    const b = selShape()?.bounds;
    return can("transformable") && !!b && !isAlignedOnSlide(b, how, size());
  };
  /** Arrange › Distribute: three or more picked shapes spaced evenly between the outer two, as one undo step. */
  const distribute = (axis: DistributeAxis) => {
    const list = movers();
    if (list.length < MIN_DISTRIBUTE) return;
    const to = distributeSelection(
      list.map((h) => h.shape.bounds!),
      axis,
    );
    transformMany("Distribute shapes", new Map(list.map((h, i) => [h.key, to[i]!])));
  };
  const distributable = (axis: DistributeAxis) => {
    const boxes = movers().map((h) => h.shape.bounds!);
    return can("transformable") && boxes.length >= MIN_DISTRIBUTE && !sameBoxes(boxes, distributeSelection(boxes, axis));
  };
  const resetShape = () => {
    const b = openedBox();
    if (!b || multi()) return;
    const sh = selShape();
    transformTo(sh?.bounds && b.cx === sh.bounds.cx && b.cy === sh.bounds.cy ? "Move shape" : "Resize shape", b);
  };
  const setFont = (pt: number) => applyStyle("Font size", { text: { size_pt: pt } }, { size_pt: pt });
  /** The size this editor knows the picked shape has (set here); undefined while the deck's summary does not say it. */
  const knownSize = () => look().size_pt;
  const canStepFont = () => can("textStyleable") && typeof knownSize() === "number";
  const stepFont = (by: -1 | 1) => {
    const pt = fontStep(knownSize(), by);
    if (pt !== null && can("textStyleable")) setFont(pt);
  };
  const keyMove = (dx: -1 | 0 | 1, dy: -1 | 0 | 1, big: boolean) => {
    if (multi()) return moveAll((b) => keyNudgeBounds(b, dx, dy, big));
    const b = selShape()?.bounds;
    if (b) transformTo("Move shape", keyNudgeBounds(b, dx, dy, big));
  };
  const keyGrow = (dw: -1 | 0 | 1, dh: -1 | 0 | 1, big: boolean) => {
    const b = selShape()?.bounds;
    if (b && !multi()) transformTo("Resize shape", keyGrowBounds(b, dw, dh, big));
  };

  /** The Text box tool's box, drawn on the slide: added, picked and opened for typing; the tool goes back to Select. */
  const insertTextAt = (box: EmuBounds) => {
    const s = slide();
    if (!s || !editable() || props.api.busy()) return;
    const beforeIds = new Set(s.shapes.map((sh) => sh.shape_id).filter((id): id is number => typeof id === "number"));
    const next = nextShapeIndex(s);
    const slideId = s.slide_id;
    setMode("select");
    void stage("Add text box", textBoxAtOps(s.slide_index, s.slide_id, insertBox(box, size()), "Text", slideRtl(s, deckRtl(slides())))).then((ok) => {
      if (!ok) return;
      const shapes = freshSlide(slideId)?.shapes ?? [];
      const added = shapes.find((sh) => sh.has_text_frame && typeof sh.shape_id === "number" && !beforeIds.has(sh.shape_id)) ?? shapes.find((sh) => sh.shape_index === next);
      if (added) startEdit(added);
    });
  };

  // ------------------------------------------------------------------------------------------------ Iter 3B: new slide

  /** Why New slide is off when the reason is its own (a deck the engine adds no slide to): said beside it in the menus. */
  const newOff = () => newSlideOff(props.api.mayEdit(), props.api.view().inspection.capabilities?.operations);
  const canNewSlide = () => editable() && idle() && newOff() === null;
  /**
   * A new slide after the one in view (the first when the deck has none), in a layout, as one undo step
   * (`layoutSlideOps`: an empty slide, the layout's text boxes added); the new slide comes into view, its first box picked.
   */
  const newSlide = (layout: SlideLayout = DEFAULT_LAYOUT) => {
    if (!canNewSlide() || !isSlideLayout(layout)) return;
    if (editingNow) void commit();
    cancelGesture();
    const all = props.api.session.view.inspection.deck?.slides ?? untrack(slides);
    const at = Math.min(active(), all.length - 1);
    const position = at + 1;
    void stage("New slide", layoutSlideOps(position, layout, size(), slideRtl(all[at], deckRtl(all)))).then((ok) => {
      if (!ok) return;
      const made = props.api.session.view.inspection.deck?.slides[position];
      if (!made) return;
      setFallback(position);
      setActiveId(made.slide_id);
      const first = made.shapes[0];
      setSel(first ? refOf(made.slide_id, first) : null);
      refocus();
    });
  };

  // ------------------------------------------------------------------------------------------------ Iter 3B: find and replace

  const [findOpen, setFindOpen] = createSignal(false, { ownedWrite: true });
  const [replaceOpen, setReplaceOpen] = createSignal(false, { ownedWrite: true });
  /** How many times this Find was asked for with Replace (`MobileFind`'s `unfoldReplace`); 0 for Find alone. */
  const [replaceAsked, setReplaceAsked] = createSignal(0, { ownedWrite: true });
  const [findQuery, setFindQuery] = createSignal("", { ownedWrite: true });
  const [replaceText, setReplaceText] = createSignal("", { ownedWrite: true });
  const [matchCase, setMatchCase] = createSignal(false, { ownedWrite: true });
  const [findAt, setFindAt] = createSignal(0, { ownedWrite: true });
  let findEl: HTMLDivElement | undefined;
  /** A phone's Replace row (`MobileFind`), drawn in the surface's bottom bar: Find's other part there. */
  let findFootEl: HTMLDivElement | undefined;
  let findInput: HTMLInputElement | undefined;
  let replaceInput: HTMLInputElement | undefined;
  /** Every match in the deck as the view has it. */
  const matches = createMemo<DeckMatch[]>(() => (findOpen() && findQuery() ? deckMatches(slides(), findQuery(), matchCase()) : []));
  /** The current match's place among them (kept in range as the deck changes under it). */
  const findIndex = () => Math.min(findAt(), Math.max(0, matches().length - 1));
  /** The matches as the session holds the deck now: read after a stage, before the view's signals have flushed. */
  const freshMatches = () => deckMatches(props.api.session.view.inspection.deck?.slides ?? [], untrack(findQuery), untrack(matchCase));

  /** Brings a match into view: its slide shown and its shape picked (framed), the keys left in the find bar. */
  const showMatch = (list: readonly DeckMatch[], i: number) => {
    const m = list[i];
    setFindAt(Math.max(0, i));
    if (!m) return;
    const index = untrack(slides).findIndex((x) => x.slide_id === m.slideId);
    if (index >= 0 && index !== untrack(active)) go(index);
    releaseHold();
    setSel({ slideId: m.slideId, shapeId: typeof m.shape.shape_id === "number" ? m.shape.shape_id : null, shapeIndex: m.shape.shape_index });
  };
  const openFind = (replace = false) => {
    if (!ownsFind()) return;
    if (editingNow) void commit();
    // Opened afresh for Find alone, a short bar's Replace is folded, whatever the last one asked.
    if (replace && props.api.mayEdit()) setReplaceAsked((n) => n + 1);
    else if (!untrack(findOpen)) setReplaceAsked(0);
    setFindOpen(true);
    if (replace && editable()) setReplaceOpen(true);
    const focusFind = () => {
      const el = replace && editable() && untrack(findQuery) ? replaceInput : findInput;
      if (!el?.isConnected) return false;
      el.focus();
      el.select();
      return true;
    };
    queueMicrotask(() => focusFind() || requestAnimationFrame(() => void focusFind()));
  };
  const closeFind = () => {
    const a = document.activeElement;
    // A phone's Find gives the keys back even when a tap left them nowhere (a tap that focused no button).
    const inBar = !!findEl?.contains(a) || !!findFootEl?.contains(a) || (untrack(mobileFind) && (!a || a === document.body));
    setFindOpen(false);
    if (inBar) (stageEl?.querySelector<HTMLElement>(".dlv-od-hit.is-selected") ?? rootEl)?.focus({ preventScroll: true });
  };
  /** The bar is drawn here: never on a card or Compare's side, whose Find is the surface's. */
  const ownsFind = () => !props.compact && props.placement !== "compare";
  /** A phone held upright: Find takes the surface's top bar, and its Replace row the bottom one (`MobileFind`). */
  const mobileFind = () => ownsFind() && !!host?.findBarMount?.();
  // Find in file (the surface's More and Cmd/Ctrl+F) opens the deck's own bar, never the surface's field beside it.
  createEffect(ownsFind, (on) => (on ? host?.registerFind?.({ open: () => openFind(false), close: closeFind, isOpen: findOpen }) : undefined));
  /** A search typed (or its case changed): its first match on the slide in view or after it, brought into view. */
  const search = (query: string, cased: boolean) => {
    const list = query ? deckMatches(untrack(slides), query, cased) : [];
    if (list.length) showMatch(list, firstMatchFrom(list, untrack(active)));
    else setFindAt(0);
  };
  const stepFind = (by: -1 | 1) => {
    const list = untrack(matches);
    if (list.length) showMatch(list, findStep(findIndex(), list.length, by));
  };
  const canReplace = () => editable() && idle() && matches().length > 0;
  /**
   * Replace: the current match, one undo step; the next match after the words just written is brought into view (round
   * to the first past the last), never the replacement itself when it holds the search's words.
   */
  const replaceOne = () => {
    const list = untrack(matches);
    const i = findIndex();
    const m = list[i];
    if (!m || !canReplace()) return;
    const ops = replaceOps([m], untrack(replaceText));
    // Replaced by the same words: nothing to stage, on to the next.
    if (!ops.length) return stepFind(1);
    void stage("Replace", ops).then((ok) => {
      if (!ok) return;
      const fresh = freshMatches();
      // The words as written (a typed line break is the paragraph's own soft one: one character).
      if (fresh.length) showMatch(fresh, matchAfter(fresh, m, untrack(replaceText).replace(/\r\n?|\n/g, "\u000b")));
      else setFindAt(0);
    });
  };
  /** Replace all: every match in the deck, one undo step. */
  const replaceAll = () => {
    const list = untrack(matches);
    if (!list.length || !canReplace()) return;
    const ops = replaceOps(list, untrack(replaceText));
    if (!ops.length) return;
    void stage("Replace all", ops).then((ok) => ok && setFindAt(0));
  };

  // ------------------------------------------------------------------------------------------------ File

  /** The file as it stands here, edits included. */
  const fileDownload = async () => {
    await commit();
    await commitNotes();
    const bytes = props.api.session.view.bytes as Uint8Array<ArrayBuffer>;
    void saveFileData({ data: new Blob([bytes], { type: props.deliverable.media_type }), name: props.deliverable.name, mime: props.deliverable.media_type });
  };

  const notesText = () => slide()?.notes ?? "";
  /**
   * The notes as typed, while they are being typed (Step 4b P1-B): the box shows these, never the slide's notes read
   * back from a stage landing meanwhile, so its words and caret are never written over under the keys.
   */
  const [notesTyped, setNotesTyped] = createSignal<{ slideId: number; value: string } | null>(null, { ownedWrite: true });
  const notesShown = () => {
    const t = notesTyped();
    const s = slide();
    return t && s && t.slideId === s.slide_id ? t.value : notesText();
  };
  /** Stages notes typed for a slide (found again by its id: an edit may have moved it). */
  const commitNotes = (): Promise<unknown> => {
    const d = notesDraft;
    notesDraft = null;
    notesStage.cancel();
    if (!d || !editable()) {
      syncDraft();
      setNotesTyped(null);
      return Promise.resolve();
    }
    // Behind any stage still being applied (Step 4b P1-A), from the session's own notes.
    commitRun = commits
      .after<void>(commitRun, () => {
        const s = freshSlide(d.slideId);
        // Staged already by the pause (`notesStage`): nothing more to write.
        if (!s || (s.notes ?? "") === d.value) return;
        return stage("Edit speaker notes", speakerNotesOps(s.slide_index, s.notes ?? "", d.value)).then(() => undefined);
      })
      .finally(() => {
        // The box shows the slide's own notes again only once they hold the words (never the older text meanwhile).
        if (!notesDraft) setNotesTyped(null);
      });
    syncDraft();
    return commitRun;
  };

  /**
   * Instant auto-save for a box still open (`idleStage`): the text box's words are staged a pause after the last key,
   * the box left open with its caret (the shape's text then holds them, so its own commit stages only what came after).
   * The first words of a shape holding back a look go in with it (`stageWords`), as its commit writes them.
   */
  const boxStage = idleStage({
    busy: () => untrack(props.api.busy),
    stage: () => {
      if (!editingNow) return null;
      const s0 = untrack(slide);
      const ref = untrack(sel);
      if (!s0 || !ref) return null;
      const slideId = s0.slide_id;
      const after = draftNow;
      const run = commitRun
        .catch(() => undefined)
        .then(() => {
          const s = freshSlide(slideId);
          const shape = s ? resolveRef(s, ref) : null;
          if (!editingNow || !s || !shape || after === editorText(shape.text)) return;
          const box = editOpened;
          if (box) {
            box.staged = true;
            if (!box.saves.length) box.held = untrack(pending)[pendingKeyOf(s.slide_id, shape)];
          }
          return stageWords(s, shape, after).then((ops) => {
            if (ops) box?.saves.push(ops);
            syncDraft();
          });
        });
      commitRun = run;
      return run;
    },
  });
  /** Tells the view whether an open box holds words not yet staged (leaving the page asks first meanwhile). */
  function syncDraft(): void {
    const shape = untrack(selShape);
    const box = editingNow && !!shape && draftNow !== editorText(shape.text);
    const d = notesDraft;
    const s = d ? untrack(slides).find((x) => x.slide_id === d.slideId) : null;
    // A box already closed whose commit is still being staged is a draft too, until it lands (`#48240` m-a).
    props.api.draft?.(commits.active() || box || (!!d && !!s && (s.notes ?? "") !== d.value));
  }
  /** The same for speaker notes being typed: staged a pause after the last key, the box left open. */
  const notesStage = idleStage({
    busy: () => untrack(props.api.busy),
    stage: () => {
      const d = notesDraft;
      if (!d || !untrack(editable)) return null;
      const run = commitRun
        .catch(() => undefined)
        .then(() => {
          const s = freshSlide(d.slideId);
          // The words as typed by now (the pause may have been followed by more keys).
          const value = notesDraft?.slideId === d.slideId ? notesDraft.value : d.value;
          if (!s || (s.notes ?? "") === value) return;
          return stage("Edit speaker notes", speakerNotesOps(s.slide_index, s.notes ?? "", value)).then(() => syncDraft());
        });
      commitRun = run;
      return run;
    },
  });

  // The page hidden: the text box's and the notes' words staged now, both left open (Step 4b P2-B).
  onCleanup(props.api.onStageOpen?.(() => Promise.all([boxStage.now(), notesStage.now()])) ?? (() => undefined));

  // Save, Cmd/Ctrl+S and closing commit the text box being typed in and unstaged notes first, and wait for them.
  onCleanup(
    props.api.onFlush(async () => {
      await commit();
      await commitNotes();
    }),
  );

  // ------------------------------------------------------------------------------------------------ the canvas

  let stageEl: HTMLDivElement | undefined;
  let slideEl: HTMLDivElement | undefined;
  /** The gesture under way: the drag or resize itself is plain values; `preview` only draws it. */
  let gesture: Gesture | null = null;
  const [preview, setPreview] = createSignal<{ key: string; bounds: EmuBounds; guides: SnapGuides; resizing: boolean; group?: ReadonlyMap<string, EmuBounds> } | null>(null, { ownedWrite: true });
  /** The canvas's shape menu: whether it is open, and closing it from a shape's (or a handle's) press. */
  const shapeMenu = createMenuController<string>();
  /** A press on the shape that was already picked: its click edits the text rather than picking it again. */
  let downWasPicked = false;
  /** Iter 3B: a press on one of many picked (its click, with no drag, picks it alone); a Shift press (its click does nothing more). */
  let groupPress = false;
  let shiftPress = false;
  /** The click that ends a drag is not a pick. */
  let swallowClick = false;
  /**
   * A first pick holds the inspector back until the press ends (its click, or the drop of a drag): mounting it moves
   * and resizes the slide, and a press whose slide moves under it lands its click on the slide, or drags off the cursor.
   * Picking another shape with the inspector already open keeps it where it is.
   */
  const [holdPanel, setHoldPanel] = createSignal(false, { ownedWrite: true });
  /** The hold as a plain value, for the handlers (Solid 2 flushes the signal later). */
  let holding = false;
  let holdTimer: ReturnType<typeof setTimeout> | undefined;
  const releaseHold = () => {
    clearTimeout(holdTimer);
    holding = false;
    setHoldPanel(false);
  };
  const holdFor = (ms: number) => {
    clearTimeout(holdTimer);
    holdTimer = setTimeout(releaseHold, ms);
  };
  /**
   * A shape press in flight; and until when a click on the slide itself is the end of one (never a deselect): armed only
   * when the slide could move under the press (a first pick's held inspector) or a drag happened.
   */
  let pressing = false;
  let pickGuardUntil = 0;
  /** A press let go off the slide (or anywhere the slide never hears) still ends: heard once on the window. */
  const onWindowRelease = () => {
    unwatchRelease();
    if (!pressing) return;
    endPress();
    if (holding && !gesture) releaseHold();
  };
  const watchRelease = () => {
    window.addEventListener("pointerup", onWindowRelease);
    window.addEventListener("pointercancel", onWindowRelease);
  };
  function unwatchRelease() {
    window.removeEventListener("pointerup", onWindowRelease);
    window.removeEventListener("pointercancel", onWindowRelease);
  }
  onCleanup(() => {
    clearTimeout(holdTimer);
    unwatchRelease();
  });

  const boxOf = (h: CanvasShape): HitBox => {
    const p = preview();
    const moved = p?.group?.get(h.key);
    if (moved) return previewBox(moved, size());
    return p && p.key === h.key ? previewBox(p.bounds, size()) : h.box;
  };
  const at = (b: HitBox) => ({ left: `${b.left}%`, top: `${b.top}%`, width: `${b.width}%`, height: `${b.height}%` });

  function cancelGesture() {
    const g = gesture;
    gesture = null;
    if (g) {
      try {
        if (g.el.hasPointerCapture(g.pointerId)) g.el.releasePointerCapture(g.pointerId);
      } catch {
        // The element left the page: its capture went with it.
      }
    }
    setPreview(null);
  }

  /**
   * A press that ended (dropped, cancelled, or a click): the slide-click guard it armed runs out shortly. The click
   * flags it set stay for its click (a finger's comes a task or more later); the next press sets them afresh, and a
   * click from the keys never reads them.
   */
  const endPress = () => {
    if (!pressing) return;
    pressing = false;
    unwatchRelease();
    if (pickGuardUntil === Number.POSITIVE_INFINITY) pickGuardUntil = performance.now() + 400;
  };

  const begin = (e: PointerEvent, h: CanvasShape, handle: Handle | null, many?: readonly CanvasShape[] | null) => {
    // A gesture whose release never came (a context menu, another window) ends here, not under the next press.
    cancelGesture();
    const s = slide();
    const rect = slideEl?.getBoundingClientRect();
    // Many picked: the ones that move go together, dragged (and snapped) by the box round them.
    const members = handle ? [] : (many ?? []).filter((x) => x.transformable && !!x.shape.bounds).map((x) => ({ key: x.key, shape: x.shape, from: { ...x.shape.bounds! } }));
    const group = members.length > 1 ? members : null;
    const b = group ? selectionBox(group.map((m) => m.from)) : h.shape.bounds;
    if (!s || !b || !rect || !(rect.width > 0) || !(rect.height > 0)) return;
    const el = e.currentTarget as HTMLElement;
    gesture = {
      kind: handle ? "resize" : "move",
      handle,
      pointerId: e.pointerId,
      el,
      startX: e.clientX,
      startY: e.clientY,
      pxW: rect.width,
      pxH: rect.height,
      from: { ...b },
      last: { ...b },
      key: h.key,
      slideId: s.slide_id,
      slideIndex: s.slide_index,
      shape: h.shape,
      lines: snapLines(s, size(), group ? new Set(group.map((m) => m.key)) : h.key),
      active: false,
      group,
    };
    try {
      el.setPointerCapture(e.pointerId);
    } catch {
      // A synthetic pointer: the moves still reach the slide.
    }
  };

  const onShapeDown = (e: PointerEvent, h: CanvasShape) => {
    swallowClick = false;
    if (e.button !== 0 || props.compact) return;
    // A press while a shape's menu is open closes it and does nothing more, as a mouse's outside press does: a finger's
    // press keeps the menu open (ui-sdk waits for its click), and a hold then takes the open menu over without opening
    // it again, so no `onOpenChange` would end a drag armed here. Held on, the press opens the menu afresh.
    if (shapeMenu.isOpen()) {
      shapeMenu.close();
      swallowClick = true;
      downWasPicked = false;
      return;
    }
    groupPress = false;
    shiftPress = false;
    // A new press stops a hold's countdown; a held inspector stays held until this press's click.
    clearTimeout(holdTimer);
    let many: readonly CanvasShape[] | null = null;
    if (e.shiftKey) {
      // Shift: the shape in or out of the picked ones (Iter 3B); in, the press drags them all.
      shiftPress = true;
      downWasPicked = false;
      if (!selHit()) {
        holding = true;
        setHoldPanel(true);
      }
      if (editingNow) void commit();
      many = toggleShape(h);
      if (!many.some((x) => x.key === h.key)) {
        rootEl?.focus({ preventScroll: true });
        return;
      }
    } else if (multi() && pickedKeys().has(h.key)) {
      // One of many picked: the press drags them all; its click with no drag picks it alone.
      groupPress = true;
      downWasPicked = false;
      many = picked();
    } else {
      downWasPicked = selHit()?.key === h.key;
      if (!downWasPicked) {
        // The frame shows at once; the inspector waits for the press to end when it is not open yet.
        if (!selHit()) {
          holding = true;
          setHoldPanel(true);
        }
        pick(h.shape);
      }
    }
    pressing = true;
    // Only a press whose slide may move under it (the inspector held back) guards the slide's own click.
    pickGuardUntil = holding ? Number.POSITIVE_INFINITY : 0;
    watchRelease();
    // Safari does not focus a pressed button: the keys (arrows, Delete, Enter) follow the shape picked.
    (e.currentTarget as HTMLElement).focus({ preventScroll: true });
    if (editingNow || !h.transformable || !editable() || props.api.busy()) return;
    begin(e, h, null, many);
  };

  /**
   * Shift with a press: a shape picked with the others, or let go from them (the first picked after it then names the
   * inspector). Returns the shapes picked now, as plain values (Solid 2 draws the signals later).
   */
  const toggleShape = (h: CanvasShape): CanvasShape[] => {
    const s = slide();
    if (!s) return [];
    const now = picked();
    const had = now.some((x) => x.key === h.key);
    const next = had ? now.filter((x) => x.key !== h.key) : [...now, h];
    if (!next.length) {
      setSel(null);
      return [];
    }
    const primary = had ? (now[0]!.key === h.key ? next[0]! : now[0]!) : now.length ? now[0]! : h;
    pickMany(
      s.slide_id,
      next.map((x) => x.shape),
      primary.shape,
    );
    return next;
  };

  const onHandleDown = (e: PointerEvent, handle: Handle) => {
    e.stopPropagation();
    swallowClick = false;
    // A finger's press on a handle while the shape's menu is open closes it and does nothing more, as one on a shape
    // does (`onShapeDown`): a mouse's press has closed it already, before this hears it.
    if (e.button === 0 && shapeMenu.isOpen()) {
      e.preventDefault();
      shapeMenu.close();
      return;
    }
    const h = selHit();
    if (e.button !== 0 || !h || multi() || !can("transformable")) return;
    e.preventDefault();
    pressing = true;
    watchRelease();
    begin(e, h, handle);
  };

  const onPointerMove = (e: PointerEvent) => {
    const g = gesture;
    if (!g || e.pointerId !== g.pointerId) return;
    // A mouse with no button held: its release was lost (a context menu, a switch of window). The drag ends here.
    if (e.pointerType === "mouse" && e.buttons === 0) {
      cancelGesture();
      endPress();
      releaseHold();
      return;
    }
    const dxPx = e.clientX - g.startX;
    const dyPx = e.clientY - g.startY;
    if (!g.active) {
      if (Math.hypot(dxPx, dyPx) < DRAG_PX) return;
      g.active = true;
    }
    e.preventDefault();
    const sz = size();
    // The slide as drawn now: the movement in EMUs follows the slide even if it was laid out again since the press.
    const rect = slideEl?.getBoundingClientRect();
    const pxW = rect && rect.width > 0 ? rect.width : g.pxW;
    const pxH = rect && rect.height > 0 ? rect.height : g.pxH;
    const dx = (dxPx / pxW) * sz.w;
    const dy = (dyPx / pxH) * sz.h;
    // Alt holds the snapping off (and View › Snap guides, unticked, keeps it off).
    const free = e.altKey || !snapOn();
    if (g.group) {
      // Many shapes: their box moved and snapped, each one by the same step.
      const box = free ? { bounds: moveBounds(g.from, dx, dy), guides: NO_GUIDES } : snapMove(moveBounds(g.from, dx, dy), g.lines, sz);
      g.last = box.bounds;
      const ddx = box.bounds.x - g.from.x;
      const ddy = box.bounds.y - g.from.y;
      const moved = new Map(g.group.map((m) => [m.key, moveBounds(m.from, ddx, ddy)]));
      setPreview({ key: g.key, bounds: moved.get(g.key) ?? moveBounds(g.shape.bounds ?? g.from, ddx, ddy), guides: box.guides, resizing: false, group: moved });
      return;
    }
    const snapped =
      g.kind === "move"
        ? e.altKey
          ? { bounds: moveBounds(g.from, dx, dy), guides: NO_GUIDES }
          : free
            ? { bounds: moveBounds(g.from, dx, dy), guides: NO_GUIDES }
            : snapMove(moveBounds(g.from, dx, dy), g.lines, sz)
        : free
          ? { bounds: resizeBounds(g.from, g.handle!, dx, dy), guides: NO_GUIDES }
          : snapResize(resizeBounds(g.from, g.handle!, dx, dy), g.handle!, g.lines, sz, sizeFloor(g.from));
    g.last = snapped.bounds;
    setPreview({ key: g.key, bounds: snapped.bounds, guides: snapped.guides, resizing: g.kind === "resize" });
  };

  const onPointerUp = (e: PointerEvent) => {
    const g = gesture;
    if (!g || e.pointerId !== g.pointerId) {
      // A press on a shape that takes no drag (locked, read-only): its click lets the inspector in, or this does.
      if (pressing && holding) holdFor(400);
      endPress();
      return;
    }
    gesture = null;
    try {
      if (g.el.hasPointerCapture(g.pointerId)) g.el.releasePointerCapture(g.pointerId);
    } catch {
      // Gone with its element.
    }
    endPress();
    if (!g.active) {
      // A press, not a drag: its click picks (and lets the inspector in); a click that never comes lets it in anyway.
      setPreview(null);
      if (holding) holdFor(400);
      return;
    }
    // A drag: the slide's own click right after it is the drop's, never a deselect.
    pickGuardUntil = performance.now() + 400;
    // Only a move ends in a click on the shape itself; a handle's click lands on the handle.
    downWasPicked = false;
    swallowClick = g.kind === "move";
    releaseHold();
    if (g.group) {
      // Many shapes: each moved by the same step, as one undo step.
      const ddx = g.last.x - g.from.x;
      const ddy = g.last.y - g.from.y;
      const moves = g.group.flatMap((m) => shapeTransformOps(g.slideIndex, g.slideId, shapeById(m.shape.shape_id, m.shape.shape_index), m.from, moveBounds(m.from, ddx, ddy)));
      if (!moves.length) {
        setPreview(null);
        return;
      }
      void stage("Move shapes", moves).then(() => {
        if (!gesture) setPreview(null);
        refocus();
      });
      return;
    }
    const ops = shapeTransformOps(g.slideIndex, g.slideId, shapeById(g.shape.shape_id, g.shape.shape_index), g.from, g.last);
    if (!ops.length) {
      setPreview(null);
      return;
    }
    // The preview holds the box where it was dropped until the slide is drawn again; a refusal puts it back.
    void stage(g.kind === "move" ? "Move shape" : "Resize shape", ops).then(() => {
      if (!gesture) setPreview(null);
      refocus();
    });
  };

  const onPointerCancel = (e: PointerEvent) => {
    if (gesture && e.pointerId === gesture.pointerId) cancelGesture();
    endPress();
    releaseHold();
  };

  /** The capture went (the element left, the system took the pointer): the gesture ends with nothing staged. */
  const onLostCapture = (e: PointerEvent) => {
    if (gesture && e.pointerId === gesture.pointerId) {
      cancelGesture();
      endPress();
      releaseHold();
    }
  };

  const onShapeClick = (e: MouseEvent, h: CanvasShape) => {
    e.stopPropagation();
    // A click from a pointer (a mouse, a finger) carries its press's flags; one from the keys (Space) only picks.
    const fromPointer = e.detail > 0;
    if (fromPointer && swallowClick) {
      swallowClick = false;
      groupPress = false;
      shiftPress = false;
      releaseHold();
      return;
    }
    // Iter 3B: a Shift press has picked (or let go) already; a press on one of many, with no drag, picks it alone.
    if (fromPointer && shiftPress) {
      shiftPress = false;
      releaseHold();
      return;
    }
    if (fromPointer && groupPress) {
      groupPress = false;
      pick(h.shape);
      releaseHold();
      return;
    }
    const again = fromPointer && downWasPicked;
    if (fromPointer) downWasPicked = false;
    // A second press on a picked text shape (a tap on a phone, a click with a mouse) opens its text.
    if (again && h.editable && editable()) {
      startEdit(h.shape);
      return;
    }
    pick(h.shape);
    // A first pick of a text shape keeps the inspector back a moment more, so the second click of a double click lands
    // on the slide where it was; anything else lets it in now.
    if (holding && fromPointer && h.editable && editable()) holdFor(320);
    else releaseHold();
  };

  /**
   * A shape's own menu opening (a right click, a long press, Shift+F10): the shape it opened on is picked, its inspector
   * let in at once, so the menu's Order, Duplicate and Delete act on it (and the toolbar shows it) as the menu says. On
   * one of many picked, the many stay picked: the menu acts on them all.
   */
  const pickForMenu = (key: string) => {
    if (props.compact || !editable()) return;
    const h = untrack(canvas).find((x) => x.key === key);
    if (!h) return;
    const many = untrack(picked);
    if (many.length > 1 && many.some((x) => x.key === key)) return releaseHold();
    if (untrack(selHit)?.key !== h.key) pick(h.shape);
    releaseHold();
  };

  // ------------------------------------------------------------------------------------------------ the marquee

  /**
   * Iter 3B: a mouse's drag on the empty slide draws a box; the shapes it touches are picked (Shift: added). A finger or
   * a pen on the empty slide scrolls the page or the stage (iPadOS pans for an Apple Pencil there too).
   */
  let marquee: { pointerId: number; el: HTMLElement; from: { x: number; y: number }; to: { x: number; y: number }; startX: number; startY: number; extend: boolean; active: boolean } | null = null;
  const [marqueeAt, setMarqueeAt] = createSignal<HitBox | null>(null, { ownedWrite: true });
  /** Where a pointer is on the slide, in % of it (unclipped: `marqueeBox` keeps the box on it). */
  const pctAt = (e: PointerEvent) => {
    const r = slideEl?.getBoundingClientRect();
    if (!r || !(r.width > 0) || !(r.height > 0)) return null;
    return { x: ((e.clientX - r.left) / r.width) * 100, y: ((e.clientY - r.top) / r.height) * 100 };
  };
  const endMarquee = () => {
    const m = marquee;
    marquee = null;
    if (m) {
      try {
        if (m.el.hasPointerCapture(m.pointerId)) m.el.releasePointerCapture(m.pointerId);
      } catch {
        // Gone with its element.
      }
    }
    setMarqueeAt(null);
    return m;
  };
  const onMarqueeDown = (e: PointerEvent) => {
    if (e.button !== 0 || e.pointerType !== "mouse" || props.compact || mode() !== "select") return;
    const at = pctAt(e);
    if (!at) return;
    endMarquee();
    const el = e.currentTarget as HTMLElement;
    marquee = { pointerId: e.pointerId, el, from: at, to: at, startX: e.clientX, startY: e.clientY, extend: e.shiftKey, active: false };
    try {
      el.setPointerCapture(e.pointerId);
    } catch {
      // A synthetic pointer: the moves still reach the slide.
    }
  };
  const onMarqueeMove = (e: PointerEvent) => {
    const m = marquee;
    if (!m || e.pointerId !== m.pointerId) return;
    if (e.pointerType === "mouse" && e.buttons === 0) return void endMarquee();
    if (!m.active) {
      if (Math.hypot(e.clientX - m.startX, e.clientY - m.startY) < DRAG_PX) return;
      m.active = true;
      if (editingNow) void commit();
    }
    e.preventDefault();
    m.to = pctAt(e) ?? m.to;
    setMarqueeAt(marqueeBox(m.from, m.to));
  };
  const onMarqueeUp = (e: PointerEvent) => {
    const m = marquee;
    // A marquee Escape dropped: its release's click comes shortly, and is no deselect.
    if (!m && pickGuardUntil === Number.POSITIVE_INFINITY) pickGuardUntil = performance.now() + 400;
    if (!m || e.pointerId !== m.pointerId) return;
    endMarquee();
    // A press with no drag is the slide's click (a deselect).
    if (!m.active) return;
    const s = slide();
    if (!s) return;
    const box = marqueeBox(m.from, pctAt(e) ?? m.to);
    const list = canvas();
    const keys = new Set(marqueeHits(box, list));
    // The click that ends the drag is not a deselect.
    pickGuardUntil = performance.now() + 400;
    const base = m.extend ? picked() : [];
    const all = [...base, ...list.filter((h) => keys.has(h.key) && !base.includes(h))];
    if (!all.length) return setSel(null);
    releaseHold();
    pickMany(
      s.slide_id,
      all.map((h) => h.shape),
      all[0]!.shape,
    );
    rootEl?.focus({ preventScroll: true });
  };

  /** Cmd/Ctrl+A and Edit › Select all: every shape on the slide in view. */
  const selectAll = () => {
    const s = slide();
    const list = canvas();
    if (!s || !list.length) return;
    if (editingNow) void commit();
    cancelGesture();
    releaseHold();
    pickMany(
      s.slide_id,
      list.map((h) => h.shape),
    );
  };

  /** A click on the slide itself: the end of a shape press whose slide moved under it is no deselect. */
  const onSlideClick = () => {
    if (performance.now() < pickGuardUntil) {
      pickGuardUntil = 0;
      return;
    }
    if (editingNow) void commit();
    setSel(null);
    const anchor = anchorForSlide(active());
    if (anchor) props.onSelectAnchor(anchor);
  };

  // ------------------------------------------------------------------------------------------------ the filmstrip

  let film: FilmDrag | null = null;
  const [dropAt, setDropAt] = createSignal<number | null>(null, { ownedWrite: true });
  const [filmFrom, setFilmFrom] = createSignal<number | null>(null, { ownedWrite: true });
  let swallowFilmClick = false;

  const tileMids = () => {
    const tiles = filmEl ? [...filmEl.querySelectorAll<HTMLElement>(":scope > li:not(.dlv-sp-new-li)")] : [];
    const across_ = untrack(across);
    return tiles.map((t) => {
      const r = t.getBoundingClientRect();
      return across_ ? r.left + r.width / 2 : r.top + r.height / 2;
    });
  };

  const endFilm = () => {
    const f = film;
    film = null;
    if (f) {
      try {
        if (f.el.hasPointerCapture(f.pointerId)) f.el.releasePointerCapture(f.pointerId);
      } catch {
        // Gone with its element.
      }
    }
    setDropAt(null);
    setFilmFrom(null);
    return f;
  };

  /** Where the dragged slide is now (-1: gone). */
  const filmIndex = (f: FilmDrag) => slides().findIndex((s) => s.slide_id === f.slideId);

  const onFilmDown = (e: PointerEvent, index: number) => {
    swallowFilmClick = false;
    // A drag whose release never came ends here, not under this one.
    endFilm();
    const s = slides()[index];
    if (e.button !== 0 || !s || !editable() || props.api.busy() || slides().length < 2) return;
    const el = e.currentTarget as HTMLElement;
    film = { pointerId: e.pointerId, el, slideId: s.slide_id, startX: e.clientX, startY: e.clientY, active: false, slot: null };
    try {
      el.setPointerCapture(e.pointerId);
    } catch {
      // A synthetic pointer: the moves still reach the strip.
    }
  };

  const onFilmMove = (e: PointerEvent) => {
    const f = film;
    if (!f || e.pointerId !== f.pointerId) return;
    const from = filmIndex(f);
    // No button held (its release was lost), or the slide went (an Undo): the drag ends with nothing staged.
    if (from < 0 || (e.pointerType === "mouse" && e.buttons === 0)) {
      endFilm();
      return;
    }
    if (!f.active) {
      if (Math.hypot(e.clientX - f.startX, e.clientY - f.startY) < FILM_DRAG_PX) return;
      f.active = true;
    }
    setFilmFrom(from);
    e.preventDefault();
    const pos = untrack(across) ? e.clientX : e.clientY;
    const slot = dropSlot(tileMids(), pos);
    f.slot = slot;
    // The line shows only where the slide would move.
    setDropAt(dropIndex(slot, from, slides().length) === from ? null : slot);
    // Near either end of the strip, it scrolls on.
    if (filmEl) {
      const r = filmEl.getBoundingClientRect();
      const edge = 32;
      if (untrack(across)) filmEl.scrollLeft += e.clientX < r.left + edge ? -12 : e.clientX > r.right - edge ? 12 : 0;
      else filmEl.scrollTop += e.clientY < r.top + edge ? -12 : e.clientY > r.bottom - edge ? 12 : 0;
    }
  };

  const onFilmUp = (e: PointerEvent) => {
    if (!film || e.pointerId !== film.pointerId) return;
    const f = endFilm();
    if (!f?.active) return;
    swallowFilmClick = true;
    const from = filmIndex(f);
    if (f.slot === null || from < 0) return;
    const to = dropIndex(f.slot, from, slides().length);
    // The dragged slide comes into view where it lands, as a slide moved by the tool row's Move up/down does.
    if (to !== from) moveSlide(from, to, "Move slide");
  };

  const onFilmCancel = (e: PointerEvent) => {
    if (film && e.pointerId === film.pointerId) endFilm();
  };
  const onFilmLostCapture = (e: PointerEvent) => {
    if (film && e.pointerId === film.pointerId) endFilm();
  };

  // ------------------------------------------------------------------------------------------------ keys

  /** A context menu takes the pointer's release away: any gesture ends, nothing staged. */
  const onContextMenu = () => {
    if (!gesture && !film && !pressing && !holding) return;
    cancelGesture();
    endFilm();
    endPress();
    releaseHold();
  };

  /**
   * A shape's own menu opened: a right click and Shift+F10 send `contextmenu` (`onContextMenu` above), a finger's hold
   * on iOS and iPadOS sends none. The press under it ends here, its drag never armed past the menu, and its release is
   * no click (a second tap on a picked text shape would open its text). A hold while the menu is already open is closed
   * first by `onShapeDown` (ui-sdk would take the open menu over, with no `onOpenChange`); held on, it opens the menu
   * afresh and comes here like any other.
   */
  const onShapeMenuOpen = () => {
    if (pressing) {
      swallowClick = true;
      downWasPicked = false;
    }
    onContextMenu();
  };

  /** Whether a key is for the picked shape: pressed on its own box (any of many picked), or on the editor with nothing else focused. */
  const onPicked = (t: EventTarget | null) => {
    const el = t as HTMLElement | null;
    const h = selHit();
    return !!h && !!el && (el === rootEl || (el.classList.contains("dlv-od-hit") && pickedKeys().has(el.dataset.shape ?? "")));
  };
  const inFilm = (t: EventTarget | null) => !!filmEl && filmEl.contains(t as Node | null);
  const FORMAT_KEYS: Readonly<Record<string, Format>> = { b: "bold", i: "italic", u: "underline" };

  const onKey = (e: KeyboardEvent) => {
    // A show is on: its own keys (`onShowKey`) are the only ones; none reach the editor behind it through the Portal.
    if (untrack(show)) return;
    // An input method's key (Safari's 229 included) is never the deck's, from a field or the canvas: before anything is prevented.
    if (e.isComposing || e.keyCode === 229) return;
    // Iter 3B: Find (Cmd/Ctrl+F) and Find and replace are the deck's own, across its slides (never the surface's find of
    // the drawn words, nor the browser's History), from any field of the deck too, as Google Slides takes them: a shape's
    // words being typed are committed first (`openFind`), the speaker notes as their field lets go of the keys.
    // Compare's side finds with the surface's field (over both sides) and replaces nothing: both keys are left to go on.
    if (props.placement === "compare" && (isFindKey(e) || isReplaceKey(e))) return;
    if (!props.compact && (isFindKey(e) || isReplaceKey(e))) {
      e.preventDefault();
      e.stopPropagation();
      if (isField(e.target) && !findEl?.contains(e.target as Node)) void commitNotes();
      openFind(isReplaceKey(e));
      return;
    }
    if (isField(e.target)) return;
    // No key in the menu bar or in an open menu (portaled, it still reaches here) is the canvas's: Escape there closes
    // the menu, letters find its items. (Escape on a menu's own button never lets the pick go either: see below.)
    if ((e.target as HTMLElement | null)?.closest?.('[role="menubar"],[role="menu"]')) return;
    if (e.key === "Escape" && marquee) {
      // A marquee being drawn is dropped, nothing picked; the click its release makes is no deselect.
      e.preventDefault();
      e.stopPropagation();
      endMarquee();
      pickGuardUntil = Number.POSITIVE_INFINITY;
      // The release may land anywhere once the capture is let go: whatever hears it, the guard runs out shortly after,
      // so a later click on the slide is never swallowed.
      window.addEventListener(
        "pointerup",
        () => {
          if (pickGuardUntil === Number.POSITIVE_INFINITY) pickGuardUntil = performance.now() + 400;
        },
        { once: true, capture: true },
      );
      return;
    }
    if (e.key === "Escape") {
      // A press in flight or a held inspector is let go whatever else Escape does.
      if (pressing || holding) {
        endPress();
        releaseHold();
      }
      // A text box being drawn is dropped, and the Text box tool put down; a drag or a resize under way is dropped,
      // nothing staged; else the pick is let go.
      if (draw || mode() === "text") {
        e.preventDefault();
        e.stopPropagation();
        endDraw();
        setMode("select");
      } else if (gesture || film) {
        e.preventDefault();
        e.stopPropagation();
        cancelGesture();
        endFilm();
        swallowClick = true;
        swallowFilmClick = true;
      } else if (sel() && onPicked(e.target)) {
        // Only on the picked shape itself (or the editor with nothing else focused): Escape on a toolbar's menu button
        // (its menu just closed) or on any other control never lets the pick go.
        e.preventDefault();
        e.stopPropagation();
        setSel(null);
        rootEl?.focus({ preventScroll: true });
      }
      return;
    }
    if (e.metaKey || e.ctrlKey) {
      if (e.altKey) return;
      const k = e.key.toLowerCase();
      // Present (from here; with Shift, from the first slide) and Copy take no edits.
      if (k === "enter") {
        e.preventDefault();
        present(e.shiftKey);
        return;
      }
      // Copy, cut and paste are the page's own clipboard events (`onCopy`, `onPaste`), so words copied anywhere else still
      // paste. iPad and iPhone (a hardware keyboard) never send them for a picked shape (no selection, nothing editable):
      // there, ⌘C, ⌘X and ⌘V are taken from the keys, the page's own copy (its words on the system clipboard too).
      if (isAppleTouch() && !e.shiftKey && (k === "c" || k === "x" || k === "v")) {
        if (k === "c" && onPicked(e.target) && canCopy()) {
          e.preventDefault();
          copyShape();
          return;
        }
        if (k === "x" && onPicked(e.target) && canCut()) {
          e.preventDefault();
          cutShape();
          return;
        }
        if (k === "v" && canPasteShape()) {
          e.preventDefault();
          pasteShape();
          return;
        }
      }
      // Cmd/Ctrl+A: every shape on the slide in view (never in the filmstrip, whose tiles are slides).
      if (k === "a" && !e.shiftKey && !inFilm(e.target) && slide()) {
        e.preventDefault();
        selectAll();
        return;
      }
      if (!editable()) return;
      if (k === "z" || k === "y") {
        e.preventDefault();
        runHistory(k === "y" || e.shiftKey);
        return;
      }
      // A shape picked: Cmd/Ctrl+D, B, I and U are the editor's whatever the shape (never the browser's bookmark).
      const picked = onPicked(e.target);
      // Cmd/Ctrl+↑ and ↓ move the picked shape one step in its slide's stack; with Shift, to the front or the back.
      if ((e.key === "ArrowUp" || e.key === "ArrowDown") && picked) {
        e.preventDefault();
        const order: ZOrder = e.key === "ArrowUp" ? (e.shiftKey ? "front" : "forward") : e.shiftKey ? "back" : "backward";
        if (canOrder(order)) reorder(order);
        return;
      }
      if (k === "d" && !e.shiftKey) {
        // A shape picked: the shape; a slide's tile focused: the slide.
        if (picked) {
          e.preventDefault();
          if (canDupShape()) duplicateShape();
        } else if (inFilm(e.target) && !props.api.busy()) {
          e.preventDefault();
          duplicate();
        }
        return;
      }
      const f = FORMAT_KEYS[k];
      if (f && !e.shiftKey && picked) {
        e.preventDefault();
        if (can("textStyleable")) format(f);
        return;
      }
      // Cmd/Ctrl+Shift+. and Cmd/Ctrl+Shift+, step the font size, as in Google Slides: only from a size this editor knows.
      if (e.shiftKey && (e.code === "Period" || e.code === "Comma") && picked) {
        e.preventDefault();
        if (canStepFont()) stepFont(e.code === "Period" ? 1 : -1);
      }
      return;
    }
    // The tools: V picks, T draws a text box (never while a shape's text is typed: that is a field).
    if (!e.altKey && !e.shiftKey && editable() && (e.key === "t" || e.key === "T" || e.key === "v" || e.key === "V") && !(e.target as HTMLElement | null)?.closest?.("[aria-haspopup]")) {
      e.preventDefault();
      setMode(e.key.toLowerCase() === "t" ? "text" : "select");
      return;
    }
    // The shape keys act only on the picked shape itself (or the editor with nothing else focused): never on another
    // shape, a note marker, the slide's own button or the tool row.
    const t = e.target as HTMLElement | null;
    // The shape the keys are on: the one focused of many picked (each key then acts on them all), else the first.
    const h = picked().find((x) => x.key === t?.dataset?.shape) ?? selHit();
    if (!h || !t || !(t === rootEl || (t.classList.contains("dlv-od-hit") && t.dataset.shape === h.key))) return;
    if (e.key === "Enter") {
      if (can("editable")) {
        e.preventDefault();
        startEdit(selShape()!);
      }
      return;
    }
    if (e.key === "Delete" || e.key === "Backspace") {
      if (can("deletable")) {
        e.preventDefault();
        deleteShape();
      }
      return;
    }
    const arrow = ARROWS[e.key];
    if (arrow && can("transformable")) {
      e.preventDefault();
      // A pixel a press (Shift: ten); Alt resizes by the same step, from the top-left.
      if (e.altKey) keyGrow(arrow[0], arrow[1], e.shiftKey);
      else keyMove(arrow[0], arrow[1], e.shiftKey);
    }
  };

  // ------------------------------------------------------------------------------------------------ the Text box tool

  /** A text box being drawn: the press and the pointer now, in EMUs on the slide. */
  let draw: { pointerId: number; el: HTMLElement; from: { x: number; y: number }; to: { x: number; y: number } } | null = null;
  const [drawBox, setDrawBox] = createSignal<EmuBounds | null>(null, { ownedWrite: true });
  const emuAt = (e: PointerEvent) => {
    const r = slideEl?.getBoundingClientRect();
    const sz = size();
    if (!r || !(r.width > 0) || !(r.height > 0)) return null;
    return { x: ((e.clientX - r.left) / r.width) * sz.w, y: ((e.clientY - r.top) / r.height) * sz.h };
  };
  function endDraw() {
    const d = draw;
    draw = null;
    if (d) {
      try {
        if (d.el.hasPointerCapture(d.pointerId)) d.el.releasePointerCapture(d.pointerId);
      } catch {
        // Gone with its element.
      }
    }
    setDrawBox(null);
  }
  const onDrawDown = (e: PointerEvent) => {
    if (e.button !== 0 || !editable() || props.api.busy()) return;
    const at = emuAt(e);
    if (!at) return;
    e.preventDefault();
    e.stopPropagation();
    if (editingNow) void commit();
    setSel(null);
    const el = e.currentTarget as HTMLElement;
    draw = { pointerId: e.pointerId, el, from: at, to: at };
    try {
      el.setPointerCapture(e.pointerId);
    } catch {
      // A synthetic pointer: the moves still reach the layer.
    }
  };
  const onDrawMove = (e: PointerEvent) => {
    const d = draw;
    if (!d || e.pointerId !== d.pointerId) return;
    const at = emuAt(e);
    if (!at) return;
    d.to = at;
    setDrawBox(drawnBox(d.from, d.to, size()));
  };
  const onDrawUp = (e: PointerEvent) => {
    const d = draw;
    if (!d || e.pointerId !== d.pointerId) return;
    const at = emuAt(e) ?? d.to;
    endDraw();
    insertTextAt(drawnBox(d.from, at, size()));
  };

  // ------------------------------------------------------------------------------------------------ Present

  /** The slideshow: the slides it shows (deck indexes) and where it is among them (`order.length`: the end card). */
  const [show, setShow] = createSignal<{ order: number[]; at: number } | null>(null, { ownedWrite: true });
  const [showUrl, setShowUrl] = createSignal<string | null>(null, { ownedWrite: true });
  const [showIdle, setShowIdle] = createSignal(false, { ownedWrite: true });
  /** The show's host: always in the page (hidden) so the press that starts a show can ask for full screen on it at once. */
  let showEl: HTMLDivElement | undefined;
  /** The show itself, a modal dialog only while a show is on (a hidden `aria-modal` would hold every Escape below it). */
  let dialogEl: HTMLDivElement | undefined;
  /** Puts the page back as it was before the show made everything around it inert. */
  let unInert: (() => void) | null = null;
  /** A tap's first job while the controls are hidden is to show them (never to turn the slide too). */
  let tapWakes = false;
  let showTurn = 0;
  let idleTimer: ReturnType<typeof setTimeout> | undefined;
  let swipeFrom: { id: number; x: number; y: number } | null = null;
  /**
   * Whether this show has been full screen: only then does leaving full screen end it. The browser says it left full
   * screen a moment after it is asked to: a show started again in that moment never ends on the last one's exit.
   */
  let showFull = false;
  /**
   * Whether this show asked for full screen itself: a grant the browser gives late, for a show already ended, never
   * goes to a show started after it that did not ask (where full screen is refused, it fills the window instead).
   */
  let showAsked = false;
  /** The pictures the show has drawn, by deck index, for the engine version they were drawn at. */
  const showCache = new Map<number, string>();
  let showCacheAt = -1;
  const wake = () => {
    setShowIdle(false);
    clearTimeout(idleTimer);
    idleTimer = setTimeout(() => setShowIdle(true), SHOW_IDLE_MS);
  };

  /** Starts the show from the slide in view (or the first), full screen where the browser allows it. */
  const present = (fromStart = false) => {
    const all = untrack(slides);
    if (!all.length || props.compact || untrack(show)) return;
    if (editingNow) void commit();
    cancelGesture();
    endDraw();
    // From beginning: the first slide not hidden, as Google Slides and PowerPoint start.
    const start = fromStart ? firstShown(all) : untrack(active);
    const order = presentOrder(all, start);
    showFull = false;
    setShow({ order, at: Math.max(0, order.indexOf(start)) });
    wake();
    // Asked for inside the press that started it: a browser grants full screen only to a gesture of the person's.
    const el = showEl;
    showAsked = !!el && typeof el.requestFullscreen === "function" && !document.fullscreenElement;
    if (el && showAsked) void el.requestFullscreen({ navigationUI: "hide" }).catch(() => undefined);
    // The page behind the show takes no keys and no Tab while it is on: everything round the show goes inert.
    unInert?.();
    unInert = el ? inertAround(el) : null;
    // Focus follows once the show is drawn (a hidden element takes none).
    requestAnimationFrame(() => (dialogEl ?? showEl)?.focus({ preventScroll: true }));
  };
  /**
   * Focus back on Present after a show: at once, again when full screen has let go (focus does not stick while the show
   * is still the full-screen element), and a frame later for a browser with no full screen. Only while focus is
   * nowhere else: a person who has moved on keeps their place.
   */
  const focusBack = () => {
    const a = document.activeElement;
    if (a && a !== document.body && !showEl?.contains(a)) return;
    (presentBtn ?? rootEl)?.focus({ preventScroll: true });
  };
  const exitShow = () => {
    if (!untrack(show)) return;
    showFull = false;
    showAsked = false;
    setShow(null);
    setShowUrl(null);
    clearTimeout(idleTimer);
    unInert?.();
    unInert = null;
    focusBack();
    if (document.fullscreenElement && document.fullscreenElement === showEl) void document.exitFullscreen().then(focusBack, focusBack);
    requestAnimationFrame(focusBack);
  };
  const showGo = (by: -1 | 1) => {
    const sh = untrack(show);
    if (!sh) return;
    const next = presentStep(sh.at, sh.order.length, by);
    if (next === null) return exitShow();
    if (next !== sh.at) setShow({ ...sh, at: next });
  };
  const showTo = (at: number) => {
    const sh = untrack(show);
    if (sh) setShow({ ...sh, at: Math.max(0, Math.min(sh.order.length - 1, at)) });
  };
  let presentBtn: HTMLButtonElement | undefined;

  // The slide on show, drawn by the same engine call as the editor's, the next one drawn ahead.
  createEffect(
    () => ({ sh: show(), v: projection.version(), c: projection.client() }),
    ({ sh, v, c }) => {
      if (!sh || !c) return;
      if (v !== showCacheAt) {
        showCache.clear();
        showCacheAt = v;
      }
      const index = sh.order[sh.at];
      if (index === undefined) {
        setShowUrl(null);
        return;
      }
      const t = ++showTurn;
      const draw1 = (i: number) => {
        const hit = showCache.get(i);
        if (hit) return Promise.resolve(hit);
        return c.call("pptx.svg", i).then((svg) => {
          const url = svgUrl(new TextEncoder().encode(svg));
          showCache.set(i, url);
          return url;
        });
      };
      void draw1(index).then(
        (url) => {
          if (t !== showTurn) return;
          setShowUrl(url);
          const ahead = sh.order[sh.at + 1];
          if (ahead !== undefined) void draw1(ahead).catch(() => undefined);
        },
        () => t === showTurn && setShowUrl(null),
      );
    },
  );

  // Keys while the show is on: the page's own shortcuts (Save, Find) never act under it.
  const onShowKey = (e: KeyboardEvent) => {
    if (!untrack(show)) return;
    if (e.isComposing || e.keyCode === 229) return;
    wake();
    const k = e.key;
    // Enter and Space press the show's own buttons (Previous, Next, Exit) when one has focus; Tab moves between them.
    const onButton = (e.target as HTMLElement | null)?.closest?.(".dlv-sp-show-btn");
    if ((onButton && (k === "Enter" || k === " ")) || k === "Tab") return;
    let done = true;
    if (k === "Escape") exitShow();
    else if (k === "ArrowRight" || k === "ArrowDown" || k === "PageDown" || k === " " || k === "Enter" || k === "n" || k === "N") showGo(1);
    else if (k === "ArrowLeft" || k === "ArrowUp" || k === "PageUp" || k === "Backspace" || k === "p" || k === "P") showGo(-1);
    else if (k === "Home") showTo(0);
    else if (k === "End") showTo(Number.MAX_SAFE_INTEGER);
    else done = e.metaKey || e.ctrlKey;
    if (done) {
      e.preventDefault();
      e.stopImmediatePropagation();
    }
  };
  // Leaving full screen (the browser's own Escape) ends the show.
  const onFullscreen = () => {
    if (showEl && document.fullscreenElement === showEl) {
      // Granted after the show already ended (Exit pressed before full screen came), or to a show that never asked for it
      // (the last show's late grant): leave it again at once.
      if (!untrack(show) || !showAsked) void document.exitFullscreen().catch(() => undefined);
      else showFull = true;
      return;
    }
    if (showFull && untrack(show) && !document.fullscreenElement) exitShow();
    else if (!untrack(show)) focusBack();
  };
  if (typeof window !== "undefined") {
    window.addEventListener("keydown", onShowKey, true);
    document.addEventListener("fullscreenchange", onFullscreen);
    onCleanup(() => {
      window.removeEventListener("keydown", onShowKey, true);
      document.removeEventListener("fullscreenchange", onFullscreen);
      clearTimeout(idleTimer);
      unInert?.();
      if (document.fullscreenElement && document.fullscreenElement === showEl) void document.exitFullscreen().catch(() => undefined);
    });
  }
  const onShowDown = (e: PointerEvent) => {
    // A finger on hidden controls: this tap shows them and does nothing else.
    tapWakes = e.pointerType !== "mouse" && untrack(showIdle);
    wake();
    swipeFrom = e.isPrimary ? { id: e.pointerId, x: e.clientX, y: e.clientY } : null;
  };
  const onShowUp = (e: PointerEvent) => {
    const f = swipeFrom;
    swipeFrom = null;
    if (!f || f.id !== e.pointerId || (e.target as HTMLElement | null)?.closest(".dlv-sp-show-bar")) return;
    if (e.pointerType === "mouse" && e.button !== 0) return;
    // A sideways swipe turns the slide the way it goes (right to left: on); a tap or a click goes on; an up or down
    // swipe does nothing.
    const by = showGesture(e.clientX - f.x, e.clientY - f.y, SWIPE_PX);
    if (by === 1 && tapWakes && Math.abs(e.clientX - f.x) < SWIPE_PX) return;
    if (by !== 0) showGo(by);
  };

  // ------------------------------------------------------------------------------------------------ the menus

  /** What a menu item does, by its value: one place for the menu bar, the toolbar's menus and a slide's own menu. */
  const run = (value: string) => {
    const [what, arg] = value.split(":") as [string, string | undefined];
    switch (what) {
      case "download":
        return void fileDownload();
      case "undo":
        return runHistory(false);
      case "redo":
        return runHistory(true);
      case "cut":
        return cutShape();
      case "copy":
        return void copyShape();
      case "paste":
        return pasteShape();
      case "dup-shape":
        return duplicateShape();
      case "del-shape":
        return deleteShape();
      case "deselect":
        return setSel(null);
      case "present":
        return present(arg === "start");
      case "zoom":
        return setZoom(zoomOf(arg));
      case "text-box":
        return addText();
      case "format":
        return format(arg as Format);
      case "font":
        return stepFont(arg === "up" ? 1 : -1);
      case "size": {
        const pt = Number(arg);
        return pt > 0 && can("textStyleable") ? setFont(pt) : undefined;
      }
      case "text-color":
        return applyStyle("Text color", { text: { color: arg! } }, { color: arg! });
      case "fill":
        return applyStyle("Fill", { fill: arg! }, { fill: arg! });
      case "line":
        return applyStyle("Outline", { line_color: arg! }, { line_color: arg! });
      case "weight": {
        const emu = Number(arg) * EMU_PER_PT;
        return applyStyle("Outline width", { line_width: emu }, { line_width: emu });
      }
      case "align":
        return alignShape(arg as SlideAlign);
      case "reset":
        return resetShape();
      case "slide-dup": {
        const at = slideAt(arg);
        return at < 0 ? undefined : duplicate(at);
      }
      case "slide-del": {
        const at = slideAt(arg);
        return at < 0 ? undefined : remove(at);
      }
      case "slide-up": {
        const at = slideAt(arg);
        return at > 0 ? move(-1, at) : undefined;
      }
      case "slide-down": {
        const at = slideAt(arg);
        return at >= 0 && at < slides().length - 1 ? move(1, at) : undefined;
      }
      case "shape":
        return isShapePreset(arg) ? insertShape(arg) : undefined;
      case "image":
        return pickImage();
      case "order":
        return Z_ORDERS.some((z) => z.id === arg) ? reorder(arg as ZOrder) : undefined;
      case "bg":
        return arg ? setBackground(arg) : undefined;
      case "bg-custom":
        return pickBackground();
      case "family":
        return arg ? setFontFamily(arg) : undefined;
      case "talign":
        return isParagraphAlignment(arg) ? setAlignment(arg) : undefined;
      case "select-all":
        return selectAll();
      case "find":
        return openFind(arg === "replace");
      case "distribute":
        return arg === "horizontal" || arg === "vertical" ? distribute(arg) : undefined;
      case "layout":
        return isSlideLayout(arg) ? newSlide(arg) : undefined;
      case "slide-prev":
        return active() > 0 ? go(active() - 1) : undefined;
      case "slide-next":
        return active() < slides().length - 1 ? go(active() + 1) : undefined;
    }
  };
  /**
   * A slide named by a menu (`slide-dup:ctx`: the one whose own menu is open), else the one in view; -1 when the slide
   * whose menu is open is gone (an Undo while it was open): its actions then do nothing, never act on another slide.
   */
  const slideAt = (arg: string | undefined) => {
    if (arg !== "ctx") return active();
    const id = ctxSlide();
    return id === null ? -1 : slides().findIndex((s) => s.slide_id === id);
  };
  const zoomOf = (arg: string | undefined): Zoom => {
    const n = Number(arg);
    return (ZOOM_PRESETS as readonly number[]).includes(n) ? (n as Zoom) : "fit";
  };
  /** The fitted slide's zoom now, in % (what zooming in from Fit starts from). */
  const fitPct = () => {
    const w = slidePx().w;
    const at100 = zoomWidthPx(100, size()) ?? 0;
    return w > 0 && at100 > 0 ? (w / at100) * 100 : 100;
  };

  // ------------------------------------------------------------------------------------------------ the view

  const markers = (list: readonly DeliverableSurfaceNote[]) => (
    <For each={list}>
      {(n) => (
        <button
          type="button"
          class={["dlv-marker", { "is-selected": props.selectedNoteId === n.id, "is-draft": n.batch_state === "draft" }]}
          aria-label={t("deliverables.note.numbered", { n: String(n.number) })}
          onClick={(e) => {
            e.stopPropagation();
            props.onNoteSelect(n.id);
          }}
        >
          {n.number}
        </button>
      )}
    </For>
  );

  /** A slide as its thumbnail says it: `Slide 3, Results, hidden`. */
  const slideSaid = (i: number, hidden: boolean): string => {
    const n = String(i + 1);
    const title = titles()[i];
    if (title) return t(hidden ? "deliverables.ed.slideTitledHidden" : "deliverables.ed.slideTitled", { n: String(n), title });
    return hidden ? t("deliverables.ed.slideHidden", { n: String(n) }) : t("deliverables.diff.slide", { n: String(n) });
  };
  const slideLabel = (i: number) => titles()[i] || t("deliverables.diff.slide", { n: String(i + 1) });
  const ratio = () => `${size().w} / ${size().h}`;
  const shapeName = (shape: ShapeSummary) => shape.name || shapeWord(shape);

  const picture = () => (
    <Show when={!drawFailed()} fallback={<span class="dlv-od-fail" role="alert">{t("deliverables.ed.thisSlideCantBeDrawn")}</span>}>
      <Show when={slideUrl()} fallback={<span class="dlv-od-wait" role="status" aria-label={t("deliverables.ed.drawingTheSlide")} />}>
        {(u) => <img src={u()} alt={slideLabel(active())} draggable="false" />}
      </Show>
    </Show>
  );

  /**
   * A colour row: None, the swatches, and a hex field. `current` (the colour this editor last set) is read where it is
   * shown, so a change of it never draws the row again: a swatch keeps the keys, a hex half typed stays.
   */
  const colorRow = (label: string, current: () => string | undefined, choose: (c: string) => void, allowNone: boolean) => {
    const [bad, setBad] = createSignal(false, { ownedWrite: true });
    return (
      <div class="dlv-od-colors" role="group" aria-label={label}>
        <div class="dlv-od-swatches">
        <Show when={allowNone}>
          <button type="button" class="dlv-od-swatch is-none" aria-label={t("deliverables.ed.noneOf", { what: label })} title={t("deliverables.pr.none")} aria-pressed={current() === "none" ? "true" : "false"} disabled={props.api.busy()} onClick={() => choose("none")} />
        </Show>
        <For each={SWATCHES}>
          {(c) => (
            <button
              type="button"
              class="dlv-od-swatch"
              style={{ "--dlv-od-sw": `#${c}` }}
              aria-label={`${label} #${c}`}
              title={`#${c}`}
              aria-pressed={current() === c ? "true" : "false"}
              disabled={props.api.busy()}
              onClick={() => choose(c)}
            />
          )}
        </For>
        </div>
        <input
          class="dlv-input dlv-od-hex"
          type="text"
          inputmode="text"
          autocorrect="off"
          spellcheck="false"
          autocomplete="off"
          maxlength={7}
          placeholder="RRGGBB"
          aria-label={t("deliverables.ed.hexOf", { what: label })}
          aria-invalid={bad() ? "true" : undefined}
          disabled={props.api.busy()}
          onChange={(e) => {
            const v = e.currentTarget.value.trim();
            if (!v) return setBad(false);
            const c = hexColor(v);
            setBad(!c);
            if (c) choose(c);
          }}
          onKeyDown={(e) => {
            if (e.isComposing || e.keyCode === 229) return;
            if (e.key === "Enter") e.currentTarget.blur();
          }}
        />
      </div>
    );
  };

  /** The inspector's body: a panel beside the slide (wide) or a bar under it (narrow); the same controls in both. */
  const inspector = (h: () => CanvasShape) => {
    const bounds = () => {
      const p = preview();
      return p && p.key === h().key ? p.bounds : h().shape.bounds;
    };
    /** Many picked (Iter 3B): what any of them takes, the shapes counted in the heading, one shape's own rows left out. */
    const many = () => picked().length > 1;
    const cap = (what: Exclude<Cap, "editable">) => (many() ? picked().some((x) => x[what] && !x.locked) : h()[what]);
    return (
      <>
        <div class="dlv-od-ins-head">
          <h3 class="dlv-od-panel-h" dir="auto">
            {many() ? t("deliverables.ed.shapes", { n: String(picked().length) }) : shapeName(h().shape)}
          </h3>
          <Show when={h().locked && !many()}>
            <span class="dlv-od-chip">{t("deliverables.ed.previewOnly")}</span>
          </Show>
        </div>
        {/* One line for a screen reader and a copy (`geometryWords`), drawn as its three parts in columns. */}
        <Show when={!many() && bounds()}>
          {(b) => (
            <p class="dlv-od-geo">
              <For each={geometryWords(b()).split(" · ")}>
                {(part, i) => (
                  <>
                    <Show when={i() > 0}>
                      <span class="dlv-od-geo-sep"> · </span>
                    </Show>
                    <span>{part}</span>
                  </>
                )}
              </For>
            </p>
          )}
        </Show>
        <Show when={wide() && !many() && h().shape.text}>
          <p class="dlv-od-panel-text" dir="auto">
            {h().shape.text}
          </p>
        </Show>
        <Show when={editable() && (many() ? picked().some((x) => !x.locked) : !h().locked)}>
          <Show when={(!many() && h().editable) || cap("textStyleable")}>
            <section class="dlv-od-group" aria-label={t("deliverables.ed.text")}>
              <span class="dlv-od-label">{t("deliverables.ed.text")}</span>
              {/* Bold, italic, underline and the size are in the toolbar above the slide; here, the text itself and a
                  colour of any hex. */}
              <Show when={!many() && h().editable}>
                <div class="dlv-od-row">
                  <IconTool icon="i-edit" label={t("deliverables.ed.editText")} disabled={props.api.busy()} onClick={() => startEdit(h().shape)} />
                </div>
              </Show>
              <Show when={cap("textStyleable")}>{colorRow(t("deliverables.ed.textColor"), () => look().color, (c) => applyStyle("Text color", { text: { color: c } }, { color: c }), false)}</Show>
            </section>
          </Show>
          <Show when={cap("styleable")}>
            <section class="dlv-od-group" aria-label={t("deliverables.ed.fill")}>
              <span class="dlv-od-label">{t("deliverables.ed.fill")}</span>
              {colorRow(t("deliverables.ed.fill"), () => look().fill, (c) => applyStyle("Fill", { fill: c }, { fill: c }), true)}
            </section>
            <section class="dlv-od-group" aria-label={t("deliverables.ed.outline")}>
              <span class="dlv-od-label">{t("deliverables.ed.outline")}</span>
              {colorRow(t("deliverables.ed.outline"), () => look().line_color, (c) => applyStyle("Outline", { line_color: c }, { line_color: c }), true)}
            </section>
          </Show>
          <Show when={cap("transformable")}>
            <section class="dlv-od-group dlv-od-arrange" aria-label={t("deliverables.ed.arrange")}>
              <span class="dlv-od-label">{t("deliverables.ed.arrange")}</span>
              {/* Three framed rails of one width, each under its own small name beside the slide (the bar leaves the
                  names out): where it sits, how large it is, and what it stands in front of. */}
              <div class="dlv-od-sub">
                <span class="dlv-od-sublabel" aria-hidden="true">
                  {t("deliverables.media.position")}
                </span>
                <div class="dlv-od-seg" dir="ltr" role="group" aria-label={t("deliverables.media.position")}>
                  <IconTool icon="i-arrow-l" label={t("deliverables.ed.moveShapeLeft")} class="dlv-od-step" disabled={props.api.busy()} onClick={() => nudge(-1, 0)} />
                  <IconTool icon="i-go" label={t("deliverables.ed.moveShapeRight")} class="dlv-od-step" disabled={props.api.busy()} onClick={() => nudge(1, 0)} />
                  <IconTool icon="i-up" label={t("deliverables.ed.moveShapeUp")} class="dlv-od-step" disabled={props.api.busy()} onClick={() => nudge(0, -1)} />
                  <IconTool icon="i-arrow-d" label={t("deliverables.ed.moveShapeDown")} class="dlv-od-step" disabled={props.api.busy()} onClick={() => nudge(0, 1)} />
                </div>
              </div>
              {/* Width and height: a letter and the length now name each pair, and each step's name still starts with
                  the letter (W− narrower). The length is isolated left to right, so a right-to-left page never turns
                  7.0" into "7.0. One shape's own: many are moved together, never resized or reordered. */}
              <Show when={!many()}>
                <div class="dlv-od-sub">
                  <span class="dlv-od-sublabel" aria-hidden="true">
                    {t("deliverables.build.size")}
                  </span>
                  <div class="dlv-od-dim-list" role="group" aria-label={t("deliverables.build.size")}>
                    <div class="dlv-od-dim">
                      <span class="dlv-od-dim-k" aria-hidden="true">
                        {t("deliverables.ed.width")}
                      </span>
                      <Show when={bounds()}>
                        {(b) => (
                          <span class="dlv-od-dim-v" aria-hidden="true">
                            <bdi dir="ltr">{inches(b().cx)}</bdi>
                          </span>
                        )}
                      </Show>
                      <IconTool icon="i-minus" label={t("deliverables.ed.narrower")} class="dlv-od-step" disabled={props.api.busy()} onClick={() => grow(-1, 0)} />
                      <IconTool icon="i-plus" label={t("deliverables.ed.wider")} class="dlv-od-step" disabled={props.api.busy()} onClick={() => grow(1, 0)} />
                    </div>
                    <div class="dlv-od-dim">
                      <span class="dlv-od-dim-k" aria-hidden="true">
                        {t("deliverables.ed.height")}
                      </span>
                      <Show when={bounds()}>
                        {(b) => (
                          <span class="dlv-od-dim-v" aria-hidden="true">
                            <bdi dir="ltr">{inches(b().cy)}</bdi>
                          </span>
                        )}
                      </Show>
                      <IconTool icon="i-minus" label={t("deliverables.ed.shorter")} class="dlv-od-step" disabled={props.api.busy()} onClick={() => grow(0, -1)} />
                      <IconTool icon="i-plus" label={t("deliverables.ed.taller")} class="dlv-od-step" disabled={props.api.busy()} onClick={() => grow(0, 1)} />
                    </div>
                  </div>
                </div>
                <div class="dlv-od-sub">
                  <span class="dlv-od-sublabel" aria-hidden="true">
                    {t("deliverables.ed.order")}
                  </span>
                  <div class="dlv-od-seg" role="group" aria-label={t("deliverables.ed.order")}>
                    <For each={Z_ORDERS}>
                      {(z) => (
                        <button type="button" class="dlv-tool is-icon dlv-od-step" aria-label={z.label} title={z.label} aria-keyshortcuts={ariaShortcut(z.keys)} disabled={!canOrder(z.id)} onClick={() => reorder(z.id)}>
                          <Ic i={ORDER_ICON[z.id]} />
                        </button>
                      )}
                    </For>
                  </div>
                </div>
              </Show>
            </section>
          </Show>
          <Show when={cap("deletable")}>
            <section class="dlv-od-group dlv-od-group-end" aria-label={t("deliverables.ed.shapeActions")}>
              <button type="button" class="dlv-tool dlv-od-del" aria-label={many() ? t("deliverables.ed.deleteMany") : t("deliverables.ed.deleteShape")} title={many() ? t("deliverables.ed.deleteMany") : t("deliverables.ed.deleteShape")} disabled={props.api.busy()} onClick={deleteShape}>
                <Ic i="i-trash" />
                <span class="dlv-od-del-word">{many() ? t("deliverables.ed.deleteMany") : t("deliverables.ed.deleteShape")}</span>
              </button>
            </section>
          </Show>
        </Show>
      </>
    );
  };

  /** The tick's room on a row that has none, so a menu with ticks keeps its words in one column. */
  const noTick = () => <span class="dlv-sp-ind" aria-hidden="true" />;
  /** A menu item with its shortcut said at its end (`mod+shift+z`: ⌘⇧Z on a Mac, Ctrl+Shift+Z elsewhere). `ticks`: its menu has ticks. */
  const mi = (value: string, words: string, keys?: string, disabled?: () => boolean, ticks?: boolean) => (
    <MenuItem class="mi dlv-sp-mi" value={value} disabled={disabled?.()} aria-keyshortcuts={keys ? ariaShortcut(keys) : undefined}>
      <Show when={ticks}>{noTick()}</Show>
      <span class="dlv-sp-mi-w">{words}</span>
      <Show when={keys}>
        <span class="dlv-sp-kbd" aria-hidden="true">
          {shortcutWords(keys!, MAC)}
        </span>
      </Show>
    </MenuItem>
  );
  /** A radio item with its check: the choice in force is shown by the mark, never by words in the item. */
  const radio = (value: string, words: string) => (
    <MenuRadioItem class="mi dlv-sp-mi" value={value} label={words} closeOnSelect>
      <MenuItemIndicator class="dlv-sp-ind" keepMounted>
        <Ic i="i-check" />
      </MenuItemIndicator>
      <span class="dlv-sp-mi-w">{words}</span>
    </MenuRadioItem>
  );
  /** Zoom's choices: Fit and the presets, the one in force checked. */
  const zoomRadios = () => (
    <MenuRadioGroup value={String(zoom())} onValueChange={(v: string) => setZoom(zoomOf(v))}>
      {radio("fit", t("deliverables.ed.fit"))}
      <For each={ZOOM_PRESETS as readonly number[]}>{(z) => radio(String(z), `${z}%`)}</For>
    </MenuRadioGroup>
  );
  /** Border weights, the one this editor set checked. */
  const weightRadios = () => (
    <MenuRadioGroup value={typeof look().line_width === "number" ? String(look().line_width! / EMU_PER_PT) : ""} onValueChange={(v: string) => run(`weight:${v}`)}>
      <For each={OUTLINE_PT}>{(pt) => radio(String(pt), t("deliverables.ed.points", { n: String(pt) }))}</For>
    </MenuRadioGroup>
  );
  /** The swatches a colour menu offers, `none` first where a colour can be taken away. */
  const swatchItems = (prefix: string, label: string, allowNone: boolean, current: () => string | undefined) => (
    <div class="dlv-sp-swatches" role="none">
      <Show when={allowNone}>
        <MenuItem class="dlv-sp-swatch is-none" value={`${prefix}:none`} aria-label={t("deliverables.ed.noneOf", { what: label })} title={t("deliverables.pr.none")} data-on={current() === "none" ? "true" : undefined} />
      </Show>
      <For each={SWATCHES}>
        {(c) => <MenuItem class="dlv-sp-swatch" value={`${prefix}:${c}`} style={{ "--dlv-od-sw": `#${c}` }} aria-label={`${label} #${c}`} title={`#${c}`} data-on={current() === c ? "true" : undefined} />}
      </For>
    </div>
  );
  /** A toolbar colour menu: its glyph over a bar in the colour this editor last set. */
  const colorTool = (prefix: string, label: string, glyph: () => JSX.Element, allowNone: boolean, current: () => string | undefined) => (
    <Menu onAction={run}>
      <MenuTrigger class="dlv-tool is-icon dlv-sp-color" aria-label={label} title={label} disabled={props.api.busy()}>
        {glyph()}
        <span class="dlv-sp-color-bar" style={{ "--dlv-sp-c": current() && current() !== "none" ? `#${current()}` : "transparent" }} data-none={!current() || current() === "none" ? "true" : undefined} aria-hidden="true" />
      </MenuTrigger>
      <MenuContent class="pop upop dlv-menu dlv-sp-menu dlv-sp-colormenu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={label}>
        {swatchItems(prefix, label, allowNone, current)}
      </MenuContent>
    </Menu>
  );
  /** The alignment in force on the picked shape (read back, or set here), or null while it is unknown. */
  const alignNow = () => TEXT_ALIGNMENTS.find((a) => a.id === look().alignment) ?? null;
  /** Insert › Shape and the toolbar's Shape menu: each preset by its glyph and name. */
  const shapeItems = () => (
    <For each={SHAPE_PRESETS}>
      {(p) => (
        <MenuItem class="mi dlv-sp-mi" value={`shape:${p.id}`} disabled={!editable() || !slide() || !idle()}>
          <Ic i={SHAPE_ICON[p.id]} class="ic dlv-sp-shape-g" />
          <span class="dlv-sp-mi-w">{p.label}</span>
        </MenuItem>
      )}
    </For>
  );
  /** Arrange › Order and the toolbar's Order menu, each with its keys. */
  const orderItems = () => <For each={Z_ORDERS}>{(z) => mi(`order:${z.id}`, z.label, z.keys, () => !canOrder(z.id))}</For>;
  /** The fonts offered, the one this editor set checked, each name in its own face where this browser has it. */
  const fontRadios = () => (
    <MenuRadioGroup value={look().font_family ?? ""} onValueChange={(v: string) => run(`family:${v}`)}>
      <For each={SLIDE_FONTS}>
        {(f) => (
          <MenuRadioItem class="mi dlv-sp-mi" value={f} label={f} closeOnSelect>
            <MenuItemIndicator class="dlv-sp-ind" keepMounted>
              <Ic i="i-check" />
            </MenuItemIndicator>
            <span class="dlv-sp-mi-w" style={{ "font-family": `"${f}", var(--u-sans)` }}>
              {f}
            </span>
          </MenuRadioItem>
        )}
      </For>
    </MenuRadioGroup>
  );
  /** Align text's choices, each by its glyph and name, the one in force checked (none while it is unknown). */
  const alignRadios = () => (
    <MenuRadioGroup value={look().alignment ?? ""} onValueChange={(v: string) => run(`talign:${v}`)}>
      <For each={TEXT_ALIGNMENTS}>
        {(a) => (
          <MenuRadioItem class="mi dlv-sp-mi dlv-sp-mi-g" value={a.id} label={a.label} closeOnSelect>
            <MenuItemIndicator class="dlv-sp-ind" keepMounted>
              <Ic i="i-check" />
            </MenuItemIndicator>
            <Ic i={a.icon} />
            <span class="dlv-sp-mi-w">{a.label}</span>
          </MenuRadioItem>
        )}
      </For>
    </MenuRadioGroup>
  );
  /** A slide's background: the palette's swatches (the slide's own checked), any colour, and back to its layout's. */
  const backgroundItems = () => (
    <>
      <div class="dlv-sp-swatches dlv-sp-bg-swatches" role="none">
        <For each={BACKGROUND_SWATCHES}>
          {(c) => <MenuItem class="dlv-sp-swatch" value={`bg:${c}`} style={{ "--dlv-od-sw": `#${c}` }} aria-label={t("deliverables.ed.backgroundOf", { color: c })} title={`#${c}`} data-on={background() === c ? "true" : undefined} disabled={!canBackground()} />}
        </For>
      </div>
      <MenuSeparator class="dlv-sp-sep" />
      {mi("bg-custom", t("deliverables.ed.customColor"), undefined, () => !canBackground())}
      {mi("bg:none", t("deliverables.ed.reset"), undefined, () => !canBackground() || !background())}
    </>
  );
  // The menus' items, one function a menu: the menu bar's and the folded Menus button's are the same items.
  // Every edit saves itself: File has no Save or Discard (a conflict's own notice keeps Discard edits).
  const fileItems = () => (
    <>
      {mi("download", t("deliverables.download"))}
    </>
  );
  const editItems = () => (
    <>
      {mi("undo", t("deliverables.undo"), "mod+z", () => !editable() || !history().undo || !idle())}
      {mi("redo", t("deliverables.redo"), "mod+shift+z", () => !editable() || !history().redo || !idle())}
      <MenuSeparator class="dlv-sp-sep" />
      {mi("cut", t("deliverables.ed.cut"), "mod+x", () => !canCut())}
      {mi("copy", t("deliverables.copy"), "mod+c", () => !canCopy())}
      {mi("paste", t("deliverables.ed.paste"), "mod+v", () => !canPasteShape())}
      {mi("dup-shape", t("deliverables.ed.duplicate"), "mod+d", () => !canDupShape())}
      {mi("del-shape", t("deliverables.ed.delete"), "delete", () => !can("deletable"))}
      <MenuSeparator class="dlv-sp-sep" />
      {mi("select-all", t("deliverables.ed.selectAll"), "mod+a", () => !canvas().length)}
      {mi("deselect", t("deliverables.ed.selectNone"), "esc", () => !sel())}
      <MenuSeparator class="dlv-sp-sep" />
      {mi("find:replace", t("deliverables.ed.findAndReplace"), REPLACE_KEYS, () => !slides().length)}
    </>
  );
  const viewItems = () => (
    <>
      {mi("present", t("deliverables.ed.present"), "mod+enter", () => !slides().length)}
      {mi("present:start", t("deliverables.ed.presentFromBeginning"), "mod+shift+enter", () => !slides().length)}
      <MenuSeparator class="dlv-sp-sep" />
      <MenuSub>
        <MenuSubTrigger class="mi dlv-sp-mi">
          <span class="dlv-sp-mi-w">{t("deliverables.zoom.zoom")}</span>
          <span class="dlv-sp-kbd" aria-hidden="true">
            {zoomWord(zoom())}
          </span>
          <Ic i="i-chev" class="ic s dlv-sp-go" />
        </MenuSubTrigger>
        <MenuSubContent class="pop upop dlv-menu dlv-sp-menu" collisionPadding={8} aria-label={t("deliverables.zoom.zoom")}>
          {zoomRadios()}
        </MenuSubContent>
      </MenuSub>
      <MenuSeparator class="dlv-sp-sep" />
      <MenuCheckboxItem class="mi dlv-sp-mi" closeOnSelect value="film" checked={filmOpen()} onCheckedChange={(on: boolean) => setFilmOpen(on)}>
        {t("deliverables.ed.filmstrip")}
      </MenuCheckboxItem>
      <MenuCheckboxItem class="mi dlv-sp-mi" closeOnSelect value="notes" checked={notesOpen()} onCheckedChange={(on: boolean) => setNotesOpen(on)}>
        {t("deliverables.ed.speakerNotes")}
      </MenuCheckboxItem>
      <MenuCheckboxItem class="mi dlv-sp-mi" closeOnSelect value="snap" checked={snapOn()} onCheckedChange={(on: boolean) => setSnapOn(on)}>
        {t("deliverables.ed.snapGuides")}
      </MenuCheckboxItem>
      <MenuCheckboxItem class="mi dlv-sp-mi" closeOnSelect value="panel" checked={panelOpen()} onCheckedChange={(on: boolean) => setPanelOpen(on)}>
        {t("deliverables.ed.formatOptions")}
      </MenuCheckboxItem>
    </>
  );
  const insertItems = () => (
    <>
      {mi("text-box", t("deliverables.ed.textBox"), undefined, () => !editable() || !slide() || props.api.busy())}
      <MenuSub>
        <MenuSubTrigger class="mi dlv-sp-mi" disabled={!editable() || !slide() || !idle()}>
          {t("deliverables.ed.shape")}
          <Ic i="i-chev" class="ic s dlv-sp-go" />
        </MenuSubTrigger>
        <MenuSubContent class="pop upop dlv-menu dlv-sp-menu" collisionPadding={8} aria-label={t("deliverables.ed.shape")}>
          {shapeItems()}
        </MenuSubContent>
      </MenuSub>
      {mi("image", t("deliverables.ed.imageEllipsis"), undefined, () => imageOff())}
    </>
  );
  const formatItems = () => (
    <>
      <For each={["bold", "italic", "underline"] as Format[]}>
        {(f) => (
          <MenuCheckboxItem class="mi dlv-sp-mi" value={`format:${f}`} label={f[0]!.toUpperCase() + f.slice(1)} closeOnSelect checked={pressed(f)} disabled={!can("textStyleable")} onCheckedChange={() => format(f)} aria-keyshortcuts={ariaShortcut(`mod+${f[0]}`)}>
            <MenuItemIndicator class="dlv-sp-ind" keepMounted>
              <Ic i="i-check" />
            </MenuItemIndicator>
            <span class="dlv-sp-mi-w">{f[0]!.toUpperCase() + f.slice(1)}</span>
            <span class="dlv-sp-kbd" aria-hidden="true">
              {shortcutWords(`mod+${f[0]}`, MAC)}
            </span>
          </MenuCheckboxItem>
        )}
      </For>
      <MenuSeparator class="dlv-sp-sep" />
      <MenuSub>
        <MenuSubTrigger class="mi dlv-sp-mi" disabled={!can("textStyleable")}>
          {noTick()}
          <span class="dlv-sp-mi-w">{t("deliverables.ed.font")}</span>
          <span class="dlv-sp-kbd" aria-hidden="true">
            {look().font_family ?? ""}
          </span>
          <Ic i="i-chev" class="ic s dlv-sp-go" />
        </MenuSubTrigger>
        <MenuSubContent class="pop upop dlv-menu dlv-sp-menu" collisionPadding={8} aria-label={t("deliverables.ed.font")}>
          {fontRadios()}
        </MenuSubContent>
      </MenuSub>
      <MenuSub>
        <MenuSubTrigger class="mi dlv-sp-mi" disabled={!can("textStyleable")}>
          {noTick()}
          {t("deliverables.ed.alignText")}
          <Ic i="i-chev" class="ic s dlv-sp-go" />
        </MenuSubTrigger>
        <MenuSubContent class="pop upop dlv-menu dlv-sp-menu" collisionPadding={8} aria-label={t("deliverables.ed.alignText")}>
          {alignRadios()}
        </MenuSubContent>
      </MenuSub>
      <MenuSeparator class="dlv-sp-sep" />
      {mi("font:up", t("deliverables.ed.increaseFontSize"), "mod+shift+.", () => !canStepFont(), true)}
      {mi("font:down", t("deliverables.ed.decreaseFontSize"), "mod+shift+,", () => !canStepFont(), true)}
      <MenuSeparator class="dlv-sp-sep" />
      <MenuSub>
        <MenuSubTrigger class="mi dlv-sp-mi" disabled={!can("textStyleable")}>
          {noTick()}
          {t("deliverables.ed.textColor")}
          <Ic i="i-chev" class="ic s dlv-sp-go" />
        </MenuSubTrigger>
        <MenuSubContent class="pop upop dlv-menu dlv-sp-menu dlv-sp-colormenu" collisionPadding={8} aria-label={t("deliverables.ed.textColor")}>
          {swatchItems("text-color", t("deliverables.ed.textColor"), false, () => look().color)}
        </MenuSubContent>
      </MenuSub>
      <MenuSub>
        <MenuSubTrigger class="mi dlv-sp-mi" disabled={!can("styleable")}>
          {noTick()}
          {t("deliverables.ed.fillColor")}
          <Ic i="i-chev" class="ic s dlv-sp-go" />
        </MenuSubTrigger>
        <MenuSubContent class="pop upop dlv-menu dlv-sp-menu dlv-sp-colormenu" collisionPadding={8} aria-label={t("deliverables.ed.fillColor")}>
          {swatchItems("fill", t("deliverables.ed.fill"), true, () => look().fill)}
        </MenuSubContent>
      </MenuSub>
      <MenuSub>
        <MenuSubTrigger class="mi dlv-sp-mi" disabled={!can("styleable")}>
          {noTick()}
          {t("deliverables.ed.borderColor")}
          <Ic i="i-chev" class="ic s dlv-sp-go" />
        </MenuSubTrigger>
        <MenuSubContent class="pop upop dlv-menu dlv-sp-menu dlv-sp-colormenu" collisionPadding={8} aria-label={t("deliverables.ed.borderColor")}>
          {swatchItems("line", t("deliverables.ed.border"), true, () => look().line_color)}
        </MenuSubContent>
      </MenuSub>
      <MenuSub>
        <MenuSubTrigger class="mi dlv-sp-mi" disabled={!can("styleable")}>
          {noTick()}
          {t("deliverables.ed.borderWeight")}
          <Ic i="i-chev" class="ic s dlv-sp-go" />
        </MenuSubTrigger>
        <MenuSubContent class="pop upop dlv-menu dlv-sp-menu" collisionPadding={8} aria-label={t("deliverables.ed.borderWeight")}>
          {weightRadios()}
        </MenuSubContent>
      </MenuSub>
    </>
  );
  /** The five layouts a new slide takes, each by a small picture of its boxes and its name. */
  const layoutItems = () => (
    <For each={SLIDE_LAYOUTS}>
      {(l) => (
        <MenuItem class="mi dlv-sp-mi" value={`layout:${l.id}`} disabled={!canNewSlide()}>
          <Ic i={LAYOUT_ICON[l.id]} class="ic dlv-sp-shape-g" />
          <span class="dlv-sp-mi-w">{l.label}</span>
        </MenuItem>
      )}
    </For>
  );
  const slideItems = () => {
    // Its own id at each place the menu is drawn (the menu bar's, the folded Menus'), so a reason is never named twice.
    const offId = `${drillMark}-new-off-${++offSeq}`;
    return (
      <>
        <MenuSub>
          <MenuSubTrigger class="mi dlv-sp-mi" disabled={!canNewSlide()} aria-describedby={newOff() ? offId : undefined}>
            <span class="dlv-sp-mi-w">{t("deliverables.ed.newSlide")}</span>
            <Show when={newOff()}>
              {(why) => (
                <span class="dlv-sp-off" id={offId}>
                  {why()}
                </span>
              )}
            </Show>
            <Ic i="i-chev" class="ic s dlv-sp-go" />
          </MenuSubTrigger>
          <MenuSubContent class="pop upop dlv-menu dlv-sp-menu" collisionPadding={8} aria-label={t("deliverables.ed.newSlide")}>
            {layoutItems()}
          </MenuSubContent>
        </MenuSub>
        <MenuSeparator class="dlv-sp-sep" />
        {mi("slide-dup", t("deliverables.ed.duplicateSlide"), undefined, () => !editable() || !slide() || props.api.busy())}
        {mi("slide-del", t("deliverables.ed.deleteSlide"), undefined, () => !editable() || slides().length < 2 || props.api.busy())}
        <MenuSeparator class="dlv-sp-sep" />
        {mi("slide-up", moveTool(-1).label, undefined, () => !editable() || active() === 0 || props.api.busy())}
        {mi("slide-down", moveTool(1).label, undefined, () => !editable() || active() >= slides().length - 1 || props.api.busy())}
        <MenuSeparator class="dlv-sp-sep" />
        <MenuSub>
          <MenuSubTrigger class="mi dlv-sp-mi" disabled={!canBackground()}>
            {t("deliverables.ed.background")}
            <Ic i="i-chev" class="ic s dlv-sp-go" />
          </MenuSubTrigger>
          <MenuSubContent class="pop upop dlv-menu dlv-sp-menu dlv-sp-colormenu" collisionPadding={8} aria-label={t("deliverables.ed.background")}>
            {backgroundItems()}
          </MenuSubContent>
        </MenuSub>
        <MenuSeparator class="dlv-sp-sep" />
        {mi("slide-prev", t("deliverables.ed.previousSlide"), undefined, () => active() === 0)}
        {mi("slide-next", t("deliverables.ed.nextSlide"), undefined, () => active() >= slides().length - 1)}
      </>
    );
  };
  const arrangeItems = () => (
    <>
      {mi("dup-shape", t("deliverables.ed.duplicate"), "mod+d", () => !canDupShape())}
      <MenuSeparator class="dlv-sp-sep" />
      {mi("align:center", t("deliverables.ed.centerHorizontally"), undefined, () => !alignable("center"))}
      {mi("align:middle", t("deliverables.ed.centerVertically"), undefined, () => !alignable("middle"))}
      <MenuSeparator class="dlv-sp-sep" />
      {/* One shape aligns on its slide; two or more against the box round them (the menu says which). */}
      <Show
        when={multi()}
        fallback={
          <MenuSub>
            <MenuSubTrigger class="mi dlv-sp-mi" disabled={!can("transformable")}>
              {t("deliverables.ed.alignOnSlide")}
              <Ic i="i-chev" class="ic s dlv-sp-go" />
            </MenuSubTrigger>
            <MenuSubContent class="pop upop dlv-menu dlv-sp-menu" collisionPadding={8} aria-label={t("deliverables.ed.alignOnSlide")}>
              {mi("align:left", t("deliverables.ed.left"), undefined, () => !alignable("left"))}
              {mi("align:center", t("deliverables.ed.center"), undefined, () => !alignable("center"))}
              {mi("align:right", t("deliverables.ed.right"), undefined, () => !alignable("right"))}
              <MenuSeparator class="dlv-sp-sep" />
              {mi("align:top", t("deliverables.ed.top"), undefined, () => !alignable("top"))}
              {mi("align:middle", t("deliverables.ed.middle"), undefined, () => !alignable("middle"))}
              {mi("align:bottom", t("deliverables.ed.bottom"), undefined, () => !alignable("bottom"))}
            </MenuSubContent>
          </MenuSub>
        }
      >
        {alignSub()}
      </Show>
      {distributeSub()}
      <MenuSeparator class="dlv-sp-sep" />
      <MenuSub>
        <MenuSubTrigger class="mi dlv-sp-mi" disabled={!can("transformable")}>
          {t("deliverables.ed.order")}
          <Ic i="i-chev" class="ic s dlv-sp-go" />
        </MenuSubTrigger>
        <MenuSubContent class="pop upop dlv-menu dlv-sp-menu" collisionPadding={8} aria-label={t("deliverables.ed.order")}>
          {orderItems()}
        </MenuSubContent>
      </MenuSub>
      <MenuSeparator class="dlv-sp-sep" />
      {mi("reset", t("deliverables.ed.resetSizeAndPosition"), undefined, () => !can("transformable") || !openedBox())}
    </>
  );
  /** Align with many picked (Iter 3B): each edge or centre against the box round them; the arrange menu's and the canvas's. */
  const alignSub = () => (
    <MenuSub>
      <MenuSubTrigger class="mi dlv-sp-mi" disabled={movers().length < 2 || !can("transformable")}>
        {t("deliverables.ed.align")}
        <Ic i="i-chev" class="ic s dlv-sp-go" />
      </MenuSubTrigger>
      <MenuSubContent class="pop upop dlv-menu dlv-sp-menu" collisionPadding={8} aria-label={t("deliverables.ed.align")}>
        {mi("align:left", t("deliverables.ed.left"), undefined, () => !alignable("left"))}
        {mi("align:center", t("deliverables.ed.center"), undefined, () => !alignable("center"))}
        {mi("align:right", t("deliverables.ed.right"), undefined, () => !alignable("right"))}
        <MenuSeparator class="dlv-sp-sep" />
        {mi("align:top", t("deliverables.ed.top"), undefined, () => !alignable("top"))}
        {mi("align:middle", t("deliverables.ed.middle"), undefined, () => !alignable("middle"))}
        {mi("align:bottom", t("deliverables.ed.bottom"), undefined, () => !alignable("bottom"))}
      </MenuSubContent>
    </MenuSub>
  );
  /** Distribute: three picked or more, spaced evenly between the outer two. */
  const distributeSub = () => (
    <MenuSub>
      <MenuSubTrigger class="mi dlv-sp-mi" disabled={movers().length < MIN_DISTRIBUTE || !can("transformable")}>
        {t("deliverables.ed.distribute")}
        <Ic i="i-chev" class="ic s dlv-sp-go" />
      </MenuSubTrigger>
      <MenuSubContent class="pop upop dlv-menu dlv-sp-menu" collisionPadding={8} aria-label={t("deliverables.ed.distribute")}>
        {mi("distribute:horizontal", t("deliverables.ed.horizontally"), undefined, () => !distributable("horizontal"))}
        {mi("distribute:vertical", t("deliverables.ed.vertically"), undefined, () => !distributable("vertical"))}
      </MenuSubContent>
    </MenuSub>
  );
  /** The menu bar's menus in their familiar order: what the folded Menus button drills into. */
  const slideMenus = (): readonly { id: string; label: string; items: () => JSX.Element }[] => [
    { id: "file", label: t("deliverables.file"), items: fileItems },
    { id: "edit", label: t("deliverables.edit"), items: editItems },
    { id: "view", label: t("deliverables.viewWord"), items: viewItems },
    { id: "insert", label: t("deliverables.ed.insert"), items: insertItems },
    { id: "format", label: t("deliverables.ed.format"), items: formatItems },
    { id: "slide", label: t("deliverables.ed.slide"), items: slideItems },
    { id: "arrange", label: t("deliverables.ed.arrange"), items: arrangeItems },
  ];

  /** A mark of this editor's own (another deck may be open on the page): the ids it makes for its menus' lines. */
  const drillMark = `d${Math.random().toString(36).slice(2, 10)}`;
  let offSeq = 0;
  /** On a coarse pointer or a narrow surface the menu bar is one button (`FoldedMenus`): its menus drill in place. */
  const menusButton = () => (
    <FoldedMenus
      menus={slideMenus()}
      label={t("deliverables.ed.menus")}
      triggerClass="dlv-tool is-icon dlv-sp-menus"
      glyph={<Ic i="i-menu" />}
      contentClass="pop upop dlv-menu dlv-sp-menu dlv-sp-drill"
      rowClass="mi dlv-sp-mi dlv-sp-sub"
      row={(m) => (
        <>
          <span class="dlv-sp-mi-w">{m.label}</span>
          <Ic i="i-chev" class="ic s dlv-sp-go" />
        </>
      )}
      backClass="mi dlv-sp-mi dlv-sp-back"
      back={(m) => (
        <>
          <Ic i="i-back" />
          <span class="dlv-sp-mi-w">{m.label}</span>
        </>
      )}
      body={(m) => (
        <>
          <MenuSeparator class="dlv-sp-sep" />
          {m.items()}
        </>
      )}
      onAction={run}
    />
  );

  /** The picked shape, when the toolbar's shape controls are for it (editing on, not view-only; of many, any not). */
  const toolShape = () => {
    const h = selHit();
    return h && editable() && picked().some((x) => !x.locked) ? h : null;
  };
  /** What the toolbar's shape controls are for: the picked shape's own word, or (many picked) any of theirs. */
  const toolCaps = createMemo(() => {
    const all = picked().filter((x) => !x.locked);
    return { styleable: all.some((x) => x.styleable), textStyleable: all.some((x) => x.textStyleable), transformable: all.some((x) => x.transformable), deletable: all.some((x) => x.deletable) };
  });

  /**
   * Find and replace (Iter 3B): one small bar over the slide's top corner. Find, its count (`3 / 12`), Previous and
   * Next, Match case and Close; Replace with, Replace and Replace all under it once opened (editing on).
   */
  const findBar = () => (
    <div class="dlv-sp-find" role="search" aria-label={t("deliverables.ed.findAndReplace")} ref={(el) => (findEl = el)}>
      <div class="dlv-sp-find-row">
        <Show when={editable()}>
          <IconTool icon="i-chev" label={t("deliverables.find.showReplace")} class="dlv-sp-find-more" expanded={replaceOpen()} onClick={() => setReplaceOpen(!replaceOpen())} />
        </Show>
        <input
          ref={(el) => (findInput = el)}
          class="dlv-input dlv-sp-find-input"
          type="text"
          aria-label={t("deliverables.bar.find")}
          placeholder={t("deliverables.bar.find")}
          enterkeyhint="search"
          autocomplete="off"
          autocorrect="off"
          spellcheck="false"
          value={findQuery()}
          onInput={(e) => {
            const q = e.currentTarget.value;
            setFindQuery(q);
            search(q, untrack(matchCase));
          }}
          onKeyDown={(e) => {
            if (e.isComposing || e.keyCode === 229) return;
            if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              closeFind();
            } else if (e.key === "Enter") {
              e.preventDefault();
              stepFind(e.shiftKey ? -1 : 1);
            }
          }}
        />
        <span class="dlv-readout dlv-sp-find-n" role="status" aria-live="polite">
          {findCounter(findIndex(), matches().length, findQuery())}
        </span>
        <IconTool icon="i-upc" label={t("deliverables.bar.previousMatch")} keys="Shift+Enter" disabled={matches().length < 1} onClick={() => stepFind(-1)} />
        <IconTool icon="i-down" label={t("deliverables.bar.nextMatch")} keys="Enter" disabled={matches().length < 1} onClick={() => stepFind(1)} />
        <button
          type="button"
          class="dlv-tool is-icon dlv-sp-case"
          aria-label={t("deliverables.ed.matchCase")}
          title={t("deliverables.ed.matchCase")}
          aria-pressed={matchCase() ? "true" : "false"}
          onClick={() => {
            const on = !matchCase();
            setMatchCase(on);
            search(untrack(findQuery), on);
          }}
        >
          <span aria-hidden="true">Aa</span>
        </button>
        <IconTool icon="i-x" label={t("deliverables.bar.closeFind")} keys="Escape" onClick={closeFind} />
      </div>
      <Show when={replaceOpen() && editable()}>
        <div class="dlv-sp-find-row">
          <input
            ref={(el) => (replaceInput = el)}
            class="dlv-input dlv-sp-find-input"
            type="text"
            aria-label={t("deliverables.find.replaceWith")}
            placeholder={t("deliverables.find.replaceWith")}
            autocomplete="off"
            autocorrect="off"
            spellcheck="false"
            value={replaceText()}
            onInput={(e) => setReplaceText(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.isComposing || e.keyCode === 229) return;
              if (e.key === "Escape") {
                e.preventDefault();
                e.stopPropagation();
                closeFind();
              } else if (e.key === "Enter") {
                e.preventDefault();
                replaceOne();
              }
            }}
          />
          <button type="button" class="dlv-tool dlv-sp-find-btn" disabled={!canReplace()} onClick={replaceOne}>
            {t("deliverables.find.replace")}
          </button>
          <button type="button" class="dlv-tool dlv-sp-find-btn" disabled={!canReplace()} onClick={replaceAll}>
            {t("deliverables.find.replaceAll")}
          </button>
        </div>
      </Show>
    </div>
  );

  return (
    <div class="dlv-deck dlv-office-deck" data-kind="pptx" data-compact={props.compact ? "true" : undefined} tabindex={-1} ref={(el) => (rootEl = el)} onKeyDown={onKey} onContextMenu={onContextMenu} onCopy={(e) => onCopy(e, false)} onCut={(e) => onCopy(e, true)} onPaste={onPaste}>
      <Show when={!props.compact}>
        {/* The menus and the tools on one band of the panel (deck.css): the tools fade at their ends, the band never does. */}
        <div class="dlv-sp-chrome">
        {/* The menus every slide editor has, in their familiar order: one tab stop, arrows between them. */}
        <Menubar class="dlv-sp-menubar" aria-label={t("deliverables.ed.menuBar")} data-scroll-x>
          <Menu onAction={run}>
            <MenuTrigger class="dlv-sp-menu-t">{t("deliverables.file")}</MenuTrigger>
            <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.file")}>
              {fileItems()}
            </MenuContent>
          </Menu>
          <Menu onAction={run}>
            <MenuTrigger class="dlv-sp-menu-t">{t("deliverables.edit")}</MenuTrigger>
            <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.edit")}>
              {editItems()}
            </MenuContent>
          </Menu>
          <Menu onAction={run}>
            <MenuTrigger class="dlv-sp-menu-t">{t("deliverables.viewWord")}</MenuTrigger>
            <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.viewWord")}>
              {viewItems()}
            </MenuContent>
          </Menu>
          <Menu onAction={run}>
            <MenuTrigger class="dlv-sp-menu-t">{t("deliverables.ed.insert")}</MenuTrigger>
            <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.ed.insert")}>
              {insertItems()}
            </MenuContent>
          </Menu>
          <Menu onAction={run}>
            <MenuTrigger class="dlv-sp-menu-t">{t("deliverables.ed.format")}</MenuTrigger>
            <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.ed.format")}>
              {formatItems()}
            </MenuContent>
          </Menu>
          <Menu onAction={run}>
            <MenuTrigger class="dlv-sp-menu-t">{t("deliverables.ed.slide")}</MenuTrigger>
            <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.ed.slide")}>
              {slideItems()}
            </MenuContent>
          </Menu>
          <Menu onAction={run}>
            <MenuTrigger class="dlv-sp-menu-t">{t("deliverables.ed.arrange")}</MenuTrigger>
            <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.ed.arrange")}>
              {arrangeItems()}
            </MenuContent>
          </Menu>
        </Menubar>

        <div class="dlv-office-tools dlv-sp-toolbar" role="toolbar" aria-label={t("deliverables.ed.slideTools")} data-scroll-x ref={(el) => setToolRowEl(el)}>
          {menusButton()}
          <Menu onAction={run}>
            <MenuTrigger class="dlv-tool dlv-sp-zoom" aria-label={t("deliverables.ed.zoomIs", { zoom: zoomWord(zoom()) })} title={t("deliverables.zoom.zoom")}>
              <span class="dlv-sp-zoom-w">{zoomWord(zoom())}</span>
              <Ic i="i-down" />
            </MenuTrigger>
            <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.zoom.zoom")}>
              {zoomRadios()}
              <MenuSeparator class="dlv-sp-sep" />
              {mi(`zoom:${zoomStep(zoom(), 1, fitPct())}`, t("deliverables.zoom.in"), undefined, () => zoom() === 150)}
              {mi(`zoom:${zoomStep(zoom(), -1, fitPct())}`, t("deliverables.zoom.out"), undefined, () => zoom() === 50)}
            </MenuContent>
          </Menu>
          <Show when={editable()}>
            <ToolSep />
            <ToolGroup label={t("deliverables.bar.tools")}>
              <IconTool icon="i-pick" label={t("deliverables.ed.select")} keys="V" pressed={mode() === "select"} onClick={() => setMode("select")} />
              <IconTool icon="i-textbox" label={t("deliverables.ed.textBox")} keys="T" pressed={mode() === "text"} disabled={props.api.busy() || !slide()} onClick={() => setMode(mode() === "text" ? "select" : "text")} />
              <Menu onAction={run}>
                <MenuTrigger class="dlv-tool is-icon dlv-sp-shape" aria-label={t("deliverables.ed.shape")} title={t("deliverables.ed.shape")} disabled={props.api.busy() || !slide()}>
                  <Ic i="i-shapes" class="ic dlv-sp-shape-g" />
                </MenuTrigger>
                <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.ed.shape")}>
                  {shapeItems()}
                </MenuContent>
              </Menu>
              <IconTool icon="i-image" label={t("deliverables.ed.insertImage")} class="dlv-sp-imagetool" disabled={imageOff()} onClick={pickImage} />
            </ToolGroup>
          </Show>
          {/* Nothing picked: the slide's own background, as Google Slides' bar offers it. */}
          <Show when={editable() && !toolShape() && slide()}>
            <ToolSep />
            <Menu onAction={run}>
              <MenuTrigger class="dlv-tool dlv-sp-bg" aria-label={t("deliverables.ed.background")} title={t("deliverables.ed.background")} disabled={!canBackground()}>
                <span class="dlv-sp-bg-chip" style={{ "--dlv-sp-c": background() ? `#${background()}` : "transparent" }} data-own={background() ? "true" : undefined} aria-hidden="true" />
                <span class="dlv-sp-bg-w">{t("deliverables.ed.background")}</span>
              </MenuTrigger>
              <MenuContent class="pop upop dlv-menu dlv-sp-menu dlv-sp-colormenu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.ed.background")}>
                {backgroundItems()}
              </MenuContent>
            </Menu>
          </Show>
          {/* A shape picked: its look right in the bar, as in Google Slides (the Format options panel keeps the rest). */}
          <Show when={toolShape()}>
            {(_h) => (
              <>
                <Show when={toolCaps().styleable}>
                  <ToolSep />
                  <ToolGroup label={t("deliverables.ed.shape")}>
                    {colorTool("fill", t("deliverables.ed.fillColor"), () => <Ic i="i-fill" />, true, () => look().fill)}
                    {colorTool("line", t("deliverables.ed.borderColor"), () => <Ic i="i-round-rect" />, true, () => look().line_color)}
                    <Menu onAction={run}>
                      <MenuTrigger class="dlv-tool dlv-sp-weight" aria-label={t("deliverables.ed.borderWeight")} title={t("deliverables.ed.borderWeight")} disabled={props.api.busy()}>
                        <span class="dlv-sp-weight-lines" aria-hidden="true">
                          <i />
                          <i />
                          <i />
                        </span>
                      </MenuTrigger>
                      <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.ed.borderWeight")}>
                        {weightRadios()}
                      </MenuContent>
                    </Menu>
                  </ToolGroup>
                </Show>
                <Show when={toolCaps().textStyleable}>
                  <ToolSep />
                  {/* The font: the one this editor set, else the menu's name; the deck's summary says no shape's font. */}
                  <Menu onAction={run}>
                    <MenuTrigger class="dlv-tool dlv-sp-family" aria-label={look().font_family ? t("deliverables.ed.fontIs", { name: look().font_family! }) : t("deliverables.ed.font")} title={t("deliverables.ed.font")} disabled={props.api.busy()} data-unset={look().font_family ? undefined : "true"}>
                      <span class="dlv-sp-family-w">{look().font_family ?? t("deliverables.ed.font")}</span>
                      <Ic i="i-down" />
                    </MenuTrigger>
                    <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.ed.font")}>
                      {fontRadios()}
                    </MenuContent>
                  </Menu>
                  {/* The size this editor knows (it set it) or an empty box: the deck's summary does not say a shape's size, so
                      − and + step only from a known one; a typed size or one of the menu's sizes always applies. */}
                  <div class="dlv-sp-font" role="group" aria-label={t("deliverables.ed.fontSize")}>
                    <IconTool icon="i-minus" label={t("deliverables.ed.decreaseFontSize")} class="dlv-sp-font-step" keys={ariaShortcut("mod+shift+,")} disabled={!canStepFont() || (knownSize() ?? 0) <= 1} onClick={() => stepFont(-1)} />
                    <input
                      class="dlv-input dlv-sp-font-input"
                      type="text"
                      inputmode="numeric"
                      autocomplete="off"
                      autocorrect="off"
                      spellcheck="false"
                      maxlength={3}
                      aria-label={t("deliverables.ed.fontSize")}
                      placeholder="—"
                      disabled={props.api.busy()}
                      value={knownSize() ? String(knownSize()) : ""}
                      onChange={(e) => {
                        const pt = fontSizeOf(e.currentTarget.value);
                        if (pt) setFont(pt);
                        else e.currentTarget.value = knownSize() ? String(knownSize()) : "";
                      }}
                      onKeyDown={(e) => {
                        if (e.isComposing || e.keyCode === 229) return;
                        if (e.key === "Enter") e.currentTarget.blur();
                      }}
                    />
                    <Menu onAction={run}>
                      <MenuTrigger class="dlv-tool is-icon dlv-sp-font-menu" aria-label={t("deliverables.ed.fontSizes")} title={t("deliverables.ed.fontSizes")} disabled={props.api.busy()}>
                        <Ic i="i-down" />
                      </MenuTrigger>
                      <MenuContent class="pop upop dlv-menu dlv-sp-menu dlv-sp-sizes" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.ed.fontSizes")}>
                        <MenuRadioGroup value={knownSize() ? String(knownSize()) : ""} onValueChange={(v: string) => run(`size:${v}`)}>
                          <For each={FONT_PRESETS}>
                            {(pt) => (
                              <MenuRadioItem class="mi dlv-sp-mi" value={String(pt)} label={`${pt}`} closeOnSelect>
                                <MenuItemIndicator class="dlv-sp-ind" keepMounted>
                                  <Ic i="i-check" />
                                </MenuItemIndicator>
                                <span class="dlv-sp-mi-w">{t("deliverables.ed.points", { n: String(pt) })}</span>
                              </MenuRadioItem>
                            )}
                          </For>
                        </MenuRadioGroup>
                      </MenuContent>
                    </Menu>
                    <IconTool icon="i-plus" label={t("deliverables.ed.increaseFontSize")} class="dlv-sp-font-step" keys={ariaShortcut("mod+shift+.")} disabled={!canStepFont() || (knownSize() ?? 0) >= 400} onClick={() => stepFont(1)} />
                  </div>
                  <ToolSep />
                  <ToolGroup label={t("deliverables.ed.text")}>
                    <For each={["bold", "italic", "underline"] as Format[]}>
                      {(f) => <IconTool icon={`i-${f}`} label={f[0]!.toUpperCase() + f.slice(1)} class="dlv-od-fmt" keys={ariaShortcut(`mod+${f[0]}`)} pressed={pressed(f)} disabled={props.api.busy()} onClick={() => format(f)} />}
                    </For>
                    {colorTool("text-color", t("deliverables.ed.textColor"), () => <Ic i="i-ink" />, false, () => look().color)}
                  </ToolGroup>
                  <ToolSep />
                  {/* One button for the four alignments: the glyph of the one in force; while the deck says none (mixed, or the
                      layout's), the button's own name and an unset glyph, never a guess at Left. */}
                  <Menu onAction={run}>
                    <MenuTrigger class="dlv-tool dlv-sp-talign" aria-label={alignNow() ? t("deliverables.ed.alignIs", { how: alignNow()!.tool }) : t("deliverables.ed.alignText")} title={t("deliverables.ed.alignText")} disabled={props.api.busy()} data-unset={alignNow() ? undefined : "true"}>
                      <Show when={alignNow()} fallback={<Ic i="i-align-unset" class="ic dlv-sp-talign-unset" />}>
                        {(a) => <Ic i={a().icon} />}
                      </Show>
                      <Ic i="i-down" />
                    </MenuTrigger>
                    <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.ed.alignText")}>
                      {alignRadios()}
                    </MenuContent>
                  </Menu>
                </Show>
                <Show when={toolCaps().transformable}>
                  <ToolSep />
                  <ToolGroup label={t("deliverables.ed.arrange")}>
                    <button type="button" class="dlv-tool is-icon" aria-label={t("deliverables.ed.centerHorizontally")} title={t("deliverables.ed.centerHorizontally")} disabled={!alignable("center")} onClick={() => alignShape("center")}>
                      <Ic i="i-center-h" />
                    </button>
                    <button type="button" class="dlv-tool is-icon" aria-label={t("deliverables.ed.centerVertically")} title={t("deliverables.ed.centerVertically")} disabled={!alignable("middle")} onClick={() => alignShape("middle")}>
                      <Ic i="i-center-v" />
                    </button>
                    <Menu onAction={run}>
                      <MenuTrigger class="dlv-tool is-icon dlv-sp-order" aria-label={t("deliverables.ed.order")} title={t("deliverables.ed.order")} disabled={!Z_ORDERS.some((z) => canOrder(z.id))}>
                        <Ic i="i-layers" />
                      </MenuTrigger>
                      <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="bottom" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.ed.order")}>
                        {orderItems()}
                      </MenuContent>
                    </Menu>
                  </ToolGroup>
                </Show>
                <Show when={toolCaps().deletable}>
                  <ToolSep />
                  <IconTool icon="i-trash" label={multi() ? t("deliverables.ed.deleteMany") : t("deliverables.ed.deleteShape")} keys="Delete Backspace" disabled={props.api.busy()} onClick={deleteShape} />
                </Show>
              </>
            )}
          </Show>
          {/* The slide's own tools, said once, here, while nothing is picked: a picked shape's tools take their place (Slide
              and the filmstrip's own menu keep these). At the end of the bar's changing part, so Zoom and the tools before
              it stand still as a shape is picked and let go. */}
          <Show when={editable() && !toolShape()}>
            <ToolSep />
            <ToolGroup label={t("deliverables.ed.slide")}>
              <IconTool icon="i-copy" label={t("deliverables.ed.duplicateSlide")} disabled={props.api.busy() || !slide()} onClick={() => duplicate()} />
              <IconTool icon="i-trash" label={t("deliverables.ed.deleteSlide")} disabled={props.api.busy() || slides().length < 2} onClick={() => remove()} />
              <IconTool icon={moveTool(-1).icon} label={moveTool(-1).label} disabled={props.api.busy() || active() === 0} onClick={() => move(-1)} />
              <IconTool icon={moveTool(1).icon} label={moveTool(1).label} disabled={props.api.busy() || active() >= slides().length - 1} onClick={() => move(1)} />
            </ToolGroup>
          </Show>
          <IconTool icon="i-spknotes" label={t("deliverables.ed.speakerNotes")} class="dlv-od-notes-toggle" pressed={notesOpen()} onClick={() => setNotesOpen(!notesOpen())} />
          <button type="button" class="dlv-tool dlv-sp-present-btn" aria-keyshortcuts={ariaShortcut("mod+enter")} title={t("deliverables.ed.presentKeys", { keys: shortcutWords("mod+enter", MAC) })} disabled={!slides().length} ref={(el) => (presentBtn = el)} onClick={() => present()}>
            <Ic i="i-play" />
            <span>{t("deliverables.ed.present")}</span>
          </button>
        </div>
        </div>
        {/* Background › Custom color: the system's own picker, out of sight (a menu item opens it). */}
        <input class="dlv-sp-bg-pick" type="color" tabindex={-1} aria-hidden="true" ref={(el) => (bgPickEl = el)} onChange={(e) => setBackground(e.currentTarget.value)} />
        {/* Insert › Image's file picker: the platform's own, opened by Image… and the bar's Insert image. */}
        <input
          class="dlv-sp-imagefile"
          type="file"
          accept="image/png,image/jpeg,image/gif"
          tabindex={-1}
          aria-hidden="true"
          style="display:none"
          ref={(el: HTMLInputElement) => (imageInput = el)}
          onChange={(e) => {
            const file = e.currentTarget.files?.[0];
            e.currentTarget.value = "";
            // A file moved or gone unreadable since it was picked: said, never an unhandled rejection.
            if (file) insertImage(file).catch(() => props.api.say(IMAGE_WORDS.unreadable));
          }}
        />
      </Show>

      <div class="dlv-od-body" data-film={filmOpen() ? undefined : "off"}>
        <Show when={!props.compact}>
          {/* A slide's own menu: right click (a long press, Shift+F10) on its tile. One menu for the strip, told which slide. */}
          <Menu onAction={run} onPayloadChange={(p: unknown) => setCtxSlide(typeof p === "number" ? p : null)}>
          <MenuContent class="pop upop dlv-menu dlv-sp-menu" collisionPadding={8} aria-label={t("deliverables.ed.slide")}>
            {mi("slide-dup:ctx", t("deliverables.ed.duplicateSlide"), undefined, () => !editable() || props.api.busy())}
            {mi("slide-up:ctx", moveTool(-1).label, undefined, () => !editable() || props.api.busy() || slideAt("ctx") === 0)}
            {mi("slide-down:ctx", moveTool(1).label, undefined, () => !editable() || props.api.busy() || slideAt("ctx") >= slides().length - 1)}
            <MenuSeparator class="dlv-sp-sep" />
            {mi("slide-del:ctx", t("deliverables.ed.deleteSlide"), undefined, () => !editable() || props.api.busy() || slides().length < 2)}
          </MenuContent>
          <ol
            class="dlv-filmstrip dlv-od-film"
            aria-label={t("deliverables.ed.slides")}
            data-scroll-x={across() ? "" : undefined}
            data-dragging={filmFrom() !== null ? "true" : undefined}
            ref={(el) => (filmEl = el)}
            onPointerMove={onFilmMove}
            onPointerUp={onFilmUp}
            onPointerCancel={onFilmCancel}
            onLostPointerCapture={onFilmLostCapture}
          >
            <For each={slides()}>
              {(s, i) => (
                <li
                  data-drop={dropAt() === i() ? "before" : dropAt() === slides().length && i() === slides().length - 1 ? "after" : undefined}
                  data-from={filmFrom() === i() ? "true" : undefined}
                  data-active={i() === active() ? "true" : undefined}
                >
                  <MenuContextTrigger class="dlv-sp-ctx" payload={s.slide_id} disabled={!editable()}>
                  <button
                    type="button"
                    class="dlv-film"
                    aria-current={i() === active() ? "true" : undefined}
                    aria-label={slideSaid(i(), !!s.hidden)}
                    title={titles()[i()] || undefined}
                    data-hidden={s.hidden ? "true" : undefined}
                    data-movable={editable() && slides().length > 1 ? "true" : undefined}
                    // The slide in view is dragged to its new place (deck.css: it takes no scroll): never the phone's
                    // swipe back from the screen's edge, where the first of a phone's row stands (shell/swipeBack.ts).
                    data-no-swipe-back={i() === active() && editable() && slides().length > 1 ? "" : undefined}
                    onPointerDown={(e) => onFilmDown(e, i())}
                    onClick={() => {
                      if (swallowFilmClick) {
                        swallowFilmClick = false;
                        return;
                      }
                      go(i());
                    }}
                  >
                    <span class="dlv-film-n" aria-hidden="true">
                      {i() + 1}
                    </span>
                    {/* The slide's own picture over its words: the words show until it is drawn, and where it is too heavy to keep
                        small. The picture never takes the pointer (deck.css): pressed, it would start the browser's own image
                        drag and end the tile's, and a slide is dragged to a new place by its tile. */}
                    <span class="dlv-film-thumb" style={{ "aspect-ratio": ratio() }} aria-hidden="true">
                      <span class="dlv-film-t" dir="auto">
                        {slideLabel(i())}
                      </span>
                      <Show when={thumbs()[s.slide_id]}>{(u) => <img src={u()} alt="" draggable="false" decoding="async" />}</Show>
                    </span>
                  </button>
                  </MenuContextTrigger>
                </li>
              )}
            </For>
            {/* Iter 3B: New slide at the strip's foot (it stays in view as the strip scrolls): + makes Title and body,
                the chevron offers every layout, as Google Slides' New slide does. */}
            {/* Never drawn where it can never work (a file the engine adds no slide to): Slide › New slide says why. */}
            <Show when={editable() && !newOff()}>
              <li class="dlv-sp-new-li">
                <div class="dlv-sp-new" role="group" aria-label={t("deliverables.ed.newSlide")}>
                  <button type="button" class="dlv-tool dlv-sp-new-add" aria-label={t("deliverables.ed.newSlide")} title={t("deliverables.ed.newSlide")} disabled={!canNewSlide()} onClick={() => newSlide()}>
                    <Ic i="i-plus" />
                    <span class="dlv-sp-new-w" aria-hidden="true">
                      {t("deliverables.ed.newSlide")}
                    </span>
                  </button>
                  <Menu onAction={run}>
                    <MenuTrigger class="dlv-tool is-icon dlv-sp-new-menu" aria-label={t("deliverables.ed.slideLayouts")} title={t("deliverables.ed.slideLayouts")} disabled={!canNewSlide()}>
                      <Ic i="i-down" />
                    </MenuTrigger>
                    <MenuContent class="pop upop dlv-menu dlv-sp-menu" side="top" align="start" sideOffset={4} collisionPadding={8} aria-label={t("deliverables.ed.newSlide")}>
                      {layoutItems()}
                    </MenuContent>
                  </Menu>
                </div>
              </li>
            </Show>
          </ol>
          </Menu>
        </Show>

        <div class="dlv-od-main" data-inspector={wide() ? "panel" : "bar"}>
          <Show when={findOpen() && ownsFind() && !mobileFind()}>{findBar()}</Show>
          <Show when={findOpen() && mobileFind() && host?.findBarMount?.()}>
            {(mount) => (
              <MobileFind
                barMount={mount()}
                footMount={host?.findFootMount?.() ?? null}
                findClass="dlv-sp-find"
                inputClass="dlv-sp-find-input"
                countClass="dlv-sp-find-n"
                label={t("deliverables.ed.findAndReplace")}
                barRef={(el) => (findEl = el)}
                footRef={(el) => (findFootEl = el)}
                inputRef={(el) => (findInput = el)}
                query={findQuery()}
                onQuery={(q) => {
                  setFindQuery(q);
                  search(q, untrack(matchCase));
                }}
                onFindKey={(e) => {
                  if (e.isComposing || e.keyCode === 229 || e.key !== "Enter") return;
                  e.preventDefault();
                  stepFind(e.shiftKey ? -1 : 1);
                }}
                onKey={(e) => {
                  // Escape in either part puts Find away (an input method's own Escape cancels its word, never Find).
                  // An Escape the options menu took (it closes only the menu) is never Find's.
                  if (e.key !== "Escape" || e.defaultPrevented || e.isComposing || e.keyCode === 229) return;
                  e.preventDefault();
                  e.stopPropagation();
                  closeFind();
                }}
                count={findCounter(findIndex(), matches().length, findQuery())}
                canStep={matches().length > 0}
                unfoldReplace={replaceAsked()}
                onPrev={() => stepFind(-1)}
                onNext={() => stepFind(1)}
                onClose={closeFind}
                checks={[
                  {
                    id: "case",
                    label: t("deliverables.ed.matchCase"),
                    checked: matchCase(),
                    set: (on) => {
                      setMatchCase(on);
                      search(untrack(findQuery), on);
                    },
                  },
                ]}
                optionsSet={matchCase()}
                replace={
                  // While the deck may be edited (a save under way holds the buttons, never takes the row from the keys).
                  props.api.mayEdit() && !props.compact
                    ? {
                        value: replaceText(),
                        onInput: (v) => setReplaceText(v),
                        onEnter: (e) => {
                          e.preventDefault();
                          // Enter held down is one Replace, never one per repeat.
                          if (!e.repeat) replaceOne();
                        },
                        onOne: replaceOne,
                        onAll: replaceAll,
                        oneOff: !canReplace(),
                        allOff: !canReplace(),
                        ref: (el) => (replaceInput = el),
                        inputClass: "dlv-sp-find-input",
                      }
                    : undefined
                }
              />
            )}
          </Show>
          <div class="dlv-stage dlv-od-stage" data-zoom={zoom() === "fit" ? undefined : String(zoom())} style={{ "--dlv-sp-w": zoom() === "fit" ? undefined : `${zoomWidthPx(zoom(), size())}px` }} ref={(el) => (stageEl = el)}>
            <Show when={slides().length > 0} fallback={<p class="dlv-state" role="status">{t("deliverables.ed.noSlides")}</p>}>
              <div
                class="dlv-paper dlv-od-slide"
                data-paper={props.dimPaper ? "dim" : "white"}
                data-tool={mode() === "text" && editable() ? "text" : undefined}
                style={{ "aspect-ratio": ratio(), "--dlv-od-ratio": String(size().w / size().h) }}
                ref={watchSlide}
                onPointerMove={onPointerMove}
                onPointerUp={onPointerUp}
                onPointerCancel={onPointerCancel}
                onLostPointerCapture={onLostCapture}
              >
                <button
                  type="button"
                  class="dlv-od-pick"
                  aria-label={t("deliverables.diff.slide", { n: String(active() + 1) })}
                  onClick={onSlideClick}
                  onPointerDown={onMarqueeDown}
                  onPointerMove={onMarqueeMove}
                  onPointerUp={onMarqueeUp}
                  onPointerCancel={() => void endMarquee()}
                  onLostPointerCapture={() => marquee && void endMarquee()}
                >
                  {picture()}
                </button>
                <Show when={!props.compact}>
                  {/* A shape's own menu: a right click (a long press, Shift+F10) on it picks it, then Order, Duplicate and
                      Delete, as Google Slides' and PowerPoint's canvas menus offer. One menu for the canvas, told which shape. */}
                  <Menu controller={shapeMenu} onAction={run} onPayloadChange={(p: unknown) => typeof p === "string" && pickForMenu(p)} onOpenChange={(o: boolean) => o && onShapeMenuOpen()}>
                  <MenuContent class="pop upop dlv-menu dlv-sp-menu dlv-sp-shape-ctx" collisionPadding={8} aria-label={t("deliverables.ed.shape")}>
                    <MenuSub>
                      <MenuSubTrigger class="mi dlv-sp-mi" disabled={!can("transformable") || !Z_ORDERS.some((z) => canOrder(z.id))}>
                        {t("deliverables.ed.order")}
                        <Ic i="i-chev" class="ic s dlv-sp-go" />
                      </MenuSubTrigger>
                      <MenuSubContent class="pop upop dlv-menu dlv-sp-menu" collisionPadding={8} aria-label={t("deliverables.ed.order")}>
                        {orderItems()}
                      </MenuSubContent>
                    </MenuSub>
                    <Show when={multi()}>
                      {alignSub()}
                      {distributeSub()}
                    </Show>
                    {mi("dup-shape", t("deliverables.ed.duplicate"), "mod+d", () => !canDupShape())}
                    <MenuSeparator class="dlv-sp-sep" />
                    {mi("del-shape", t("deliverables.ed.delete"), "delete", () => !can("deletable"))}
                  </MenuContent>
                  <For each={canvas()} keyed={(h) => h.key}>
                    {(h) => (
                      <MenuContextTrigger class="dlv-sp-ctx" payload={h().key} disabled={!editable()}>
                      <button
                        type="button"
                        class={[
                          "dlv-od-hit",
                          {
                            "is-selected": selShape() === h().shape,
                            "is-picked": pickedKeys().has(h().key),
                            "is-locked": h().locked || !editable(),
                            "is-text": h().editable,
                            "is-movable": h().transformable && editable(),
                          },
                        ]}
                        data-shape={h().key}
                        data-kind={h().shape.kind}
                        // A picked shape is dragged across the slide, by its body or a handle: that move is never the
                        // phone's swipe back.
                        data-no-swipe-back={pickedKeys().has(h().key) && h().transformable && editable() ? "" : undefined}
                        style={at(boxOf(h()))}
                        aria-label={shapeName(h().shape)}
                        aria-pressed={pickedKeys().has(h().key) ? "true" : "false"}
                        onPointerDown={(e) => onShapeDown(e, h())}
                        onClick={(e) => onShapeClick(e, h())}
                        onDblClick={(e) => {
                          e.stopPropagation();
                          if (h().editable && editable()) startEdit(h().shape);
                        }}
                        onContextMenu={() => pickForMenu(h().key)}
                      />
                      </MenuContextTrigger>
                    )}
                  </For>
                  </Menu>
                  {/* Many picked (Iter 3B): each one's own frame (no handles: many are moved, never resized, together) and a
                      dashed frame round them all. */}
                  <Show when={!editing() && multi()}>
                    <For each={picked()}>{(m) => <div class={["dlv-od-sel", "is-member", { "is-dragging": !!preview()?.group, "is-locked": m.locked || !editable() }]} style={at(boxOf(m))} aria-hidden="true" />}</For>
                    <Show when={selectionHitBox(picked().map(boxOf))}>{(b) => <div class="dlv-sp-group" role="presentation" style={at(b())} />}</Show>
                  </Show>
                  <Show when={marqueeAt()}>{(b) => <div class="dlv-sp-marquee" role="presentation" style={at(b())} />}</Show>
                  <Show when={!editing() && !multi() && selHit()}>
                    {(h) => (
                      <div
                        class={["dlv-od-sel", { "is-dragging": preview()?.key === h().key, "is-locked": h().locked || !editable() }]}
                        style={at(boxOf(h()))}
                        // A shape too short (or narrow) for its edge handles' finger reach keeps its body to drag by: on a
                        // coarse pointer those handles step aside (the corners still resize it).
                        data-short={(boxOf(h()).height / 100) * slidePx().h < SMALL_SIDE_PX ? "true" : undefined}
                        data-narrow={(boxOf(h()).width / 100) * slidePx().w < SMALL_SIDE_PX ? "true" : undefined}
                        data-no-swipe-back=""
                        aria-hidden="true"
                      >
                        <Show when={(!preview() || preview()!.resizing) && (can("transformable") || (preview()?.key === h().key && preview()!.resizing))}>
                          <For each={HANDLE_LIST}>{(handle) => <span class="dlv-od-handle" data-h={handle} onPointerDown={(e) => onHandleDown(e, handle)} />}</For>
                        </Show>
                      </div>
                    )}
                  </Show>
                  <Show when={preview()?.guides.x != null}>
                    <span class="dlv-od-guide is-v" aria-hidden="true" style={{ left: `${(preview()!.guides.x! / size().w) * 100}%` }} />
                  </Show>
                  <Show when={preview()?.guides.y != null}>
                    <span class="dlv-od-guide is-h" aria-hidden="true" style={{ top: `${(preview()!.guides.y! / size().h) * 100}%` }} />
                  </Show>
                  <Show when={editing() && editHit()}>
                    {(h) => (
                      <textarea
                        class="dlv-od-edit"
                        dir="auto"
                        rows={1}
                        aria-label={t("deliverables.ed.text")}
                        style={{ left: `${h().box.left}%`, top: `${h().box.top}%`, width: `${h().box.width}%`, "min-height": `${h().box.height}%`, ...editBoxLook(look(), pxPerPt(slidePx().w, size())) }}
                        value={draft()}
                        onInput={(e) => {
                          draftNow = e.currentTarget.value;
                          setDraft(draftNow);
                          syncDraft();
                          boxStage.poke();
                        }}
                        onCompositionStart={() => boxStage.composing(true)}
                        onCompositionEnd={() => boxStage.composing(false)}
                        onBlur={() => void commit()}
                        onKeyDown={(e) => {
                          if (e.isComposing || e.keyCode === 229) return;
                          if (e.key === "Escape") {
                            e.preventDefault();
                            e.stopPropagation();
                            dropEdit();
                            refocus();
                          } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
                            e.preventDefault();
                            void commit();
                            refocus();
                          }
                        }}
                      />
                    )}
                  </Show>
                  {/* The Text box tool: a press and a drag on the slide draw the box (a press alone: one of the usual size). */}
                  <Show when={mode() === "text" && editable()}>
                    <div class="dlv-sp-draw" data-no-swipe-back="" aria-hidden="true" onPointerDown={onDrawDown} onPointerMove={onDrawMove} onPointerUp={onDrawUp} onPointerCancel={endDraw} onLostPointerCapture={() => draw && endDraw()}>
                      <Show when={drawBox()}>{(b) => <span class="dlv-sp-draft" style={at(freeBox(b(), size()))} />}</Show>
                    </div>
                  </Show>
                </Show>
              </div>
              <div class="dlv-slide-markers">{markers(slideNotes(props.notes, active(), props.revision?.id))}</div>
            </Show>
          </div>

          <Show when={!props.compact && !holdPanel() && selHit()}>
            {(h) => (
              <Show when={panelOpen()}>
                <aside class={["dlv-od-panel", wide() ? "is-panel" : "is-bar"]} aria-label={t("deliverables.ed.formatOptions")} data-scroll-x={wide() ? undefined : ""}>
                  {inspector(h)}
                </aside>
              </Show>
            )}
          </Show>
        </div>
      </div>

      <Show when={!props.compact && notesOpen()}>
        <section class="dlv-od-notes" aria-label={t("deliverables.ed.speakerNotes")}>
          <Show
            when={editable()}
            fallback={
              <p class="dlv-od-notes-text" dir="auto">
                {notesText() || t("deliverables.ed.noSpeakerNotes")}
              </p>
            }
          >
            <textarea
              class="dlv-input dlv-od-notes-input"
              dir="auto"
              aria-label={t("deliverables.ed.speakerNotes")}
              placeholder={t("deliverables.ed.addSpeakerNotes")}
              value={notesShown()}
              onInput={(e) => {
                const s = slide();
                if (s) notesDraft = { slideId: s.slide_id, value: e.currentTarget.value };
                if (notesDraft) setNotesTyped({ ...notesDraft });
                syncDraft();
                notesStage.poke();
              }}
              onCompositionStart={() => notesStage.composing(true)}
              onCompositionEnd={() => notesStage.composing(false)}
              onBlur={() => void commitNotes()}
            />
          </Show>
        </section>
      </Show>

      {/* Present: the deck full screen, a slide at a time. Its host is always in the page (hidden, and no dialog), so the
          press that starts it can ask for full screen on it at once; in the page's body, so it covers the page where full
          screen is refused. The modal dialog is drawn only while a show is on: a hidden `aria-modal` would hold the
          Escape of every overlay and panel below it (PinFrame, ThreadLayout). */}
      <Show when={!props.compact && typeof document !== "undefined"}>
        <Portal mount={document.body}>
          <div
            class="dlv-sp-show"
            data-open={show() ? "true" : undefined}
            data-idle={showIdle() ? "true" : undefined}
            ref={(el) => (showEl = el)}
            onPointerMove={wake}
            onPointerDown={onShowDown}
            onPointerUp={onShowUp}
          >
            <Show when={show()}>
              {(sh) => (
                <div class="dlv-sp-show-dlg" role="dialog" aria-modal="true" aria-label={t("deliverables.ed.slideshow")} tabindex={-1} ref={(el) => (dialogEl = el)}>
                  <Show
                    when={sh().at < sh().order.length}
                    fallback={
                      <p class="dlv-sp-show-end" role="status">
                        {t("deliverables.ed.endOfSlideshow")}
                      </p>
                    }
                  >
                    <Show when={showUrl()} fallback={<span class="dlv-sp-show-wait" role="status" aria-label={t("deliverables.ed.drawingTheSlide")} />}>
                      {(u) => <img class="dlv-sp-show-slide" src={u()} alt={slideLabel(sh().order[sh().at] ?? 0)} draggable="false" style={{ "--dlv-sp-ratio": String(size().w / size().h) }} />}
                    </Show>
                  </Show>
                  <div class="dlv-sp-show-bar" role="toolbar" aria-label={t("deliverables.ed.slideshow")}>
                    <button type="button" class="dlv-sp-show-btn" aria-label={t("deliverables.ed.previousSlide")} title={t("deliverables.ed.previousSlide")} disabled={sh().at === 0} onClick={() => showGo(-1)}>
                      <Ic i="i-arrow-l" />
                    </button>
                    <span class="dlv-sp-show-n" aria-live="polite">
                      {presentCounter(sh().at, sh().order.length)}
                    </span>
                    <button type="button" class="dlv-sp-show-btn" aria-label={t("deliverables.ed.nextSlide")} title={t("deliverables.ed.nextSlide")} onClick={() => showGo(1)}>
                      <Ic i="i-go" />
                    </button>
                    <button type="button" class="dlv-sp-show-btn" aria-label={t("deliverables.ed.exitSlideshow")} title={t("deliverables.ed.exitEsc")} onClick={exitShow}>
                      <Ic i="i-x" />
                    </button>
                  </div>
                </div>
              )}
            </Show>
          </div>
        </Portal>
      </Show>
    </div>
  );
}
