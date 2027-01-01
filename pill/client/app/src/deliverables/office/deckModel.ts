// The presentation editor's view logic, apart from the view: where each shape sits over the slide's picture (in % of
// the slide, from its EMU bounds), which shapes take text edits (text shapes the capability map does not lock), what
// each shape on the canvas takes (moving, resizing, styling, deleting), the geometry of a drag or a resize by one of
// eight handles, the snap guides, the filmstrip's titles and where a dragged slide drops. Tested with no page.

import { fontStackCss } from "./docModel";
import { EMU_PER_INCH, EMU_PER_PT, hexColor, imageFitEmu, isRtlText, shapeById, shapeColor, shapeStyleOps, shapeTextOps, textDiff, type EmuBounds, type TextEdit } from "./officeOps";
import type { FieldSpan, OfficePatch, ParagraphAlignment, RunFormat, ShapePreset, ShapeSelector, ShapeStyle, ShapeSummary, SlideSummary, ZOrder } from "./officeTypes";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

/** A slide's size when the deck does not say (16:9, in EMUs). */
export const DEFAULT_SLIDE_W = 12_192_000;
export const DEFAULT_SLIDE_H = 6_858_000;

export interface SlideSize {
  w: number;
  h: number;
}

export function slideSize(deck: { slide_width?: number | null; slide_height?: number | null } | null | undefined): SlideSize {
  const w = deck?.slide_width;
  const h = deck?.slide_height;
  return { w: typeof w === "number" && w > 0 ? w : DEFAULT_SLIDE_W, h: typeof h === "number" && h > 0 ? h : DEFAULT_SLIDE_H };
}

/** A box in % of the slide, clipped to it. */
export interface HitBox {
  left: number;
  top: number;
  width: number;
  height: number;
}

const clamp = (v: number) => Math.max(0, Math.min(100, v));

/** Where a shape sits over the slide's picture, in %; null when it has no bounds or none of it is on the slide. */
export function hitBox(bounds: ShapeSummary["bounds"], size: SlideSize): HitBox | null {
  if (!bounds || !(bounds.cx > 0) || !(bounds.cy > 0)) return null;
  const x0 = clamp((bounds.x / size.w) * 100);
  const y0 = clamp((bounds.y / size.h) * 100);
  const x1 = clamp(((bounds.x + bounds.cx) / size.w) * 100);
  const y1 = clamp(((bounds.y + bounds.cy) / size.h) * 100);
  if (x1 - x0 <= 0 || y1 - y0 <= 0) return null;
  const r = (v: number) => Math.round(v * 1000) / 1000;
  return { left: r(x0), top: r(y0), width: r(x1 - x0), height: r(y1 - y0) };
}

/** The targets the capability map would name a shape by (`slide:0/shape:4`, or by index when it has no id). */
export function shapeTargets(slideIndex: number, shape: Pick<ShapeSummary, "shape_id" | "shape_index">): string[] {
  const out = [`slide:${slideIndex}/shape:index:${shape.shape_index}`];
  if (typeof shape.shape_id === "number") out.unshift(`slide:${slideIndex}/shape:${shape.shape_id}`);
  return out;
}

export function isLockedShape(locked: ReadonlySet<string>, slideIndex: number, shape: Pick<ShapeSummary, "shape_id" | "shape_index">): boolean {
  // A slide-wide entry (`slide:0`: animations, media) keeps its shapes' text editable: only a shape's own entry locks it.
  return shapeTargets(slideIndex, shape).some((t) => locked.has(t));
}

/** A shape whose text the editor offers: a plain shape with a text frame, the map not locking it. */
export function isEditableShape(locked: ReadonlySet<string>, slideIndex: number, shape: ShapeSummary): boolean {
  return shape.kind === "shape" && shape.has_text_frame && !isLockedShape(locked, slideIndex, shape);
}

/** The shapes drawn as hit boxes: text shapes with bounds on the slide, with whether each takes edits. */
export function textShapes(slide: SlideSummary, size: SlideSize, locked: ReadonlySet<string>): { shape: ShapeSummary; box: HitBox; editable: boolean }[] {
  const out: { shape: ShapeSummary; box: HitBox; editable: boolean }[] = [];
  for (const shape of slide.shapes) {
    if (shape.kind !== "shape" || !shape.has_text_frame) continue;
    const box = hitBox(shape.bounds, size);
    if (!box) continue;
    out.push({ shape, box, editable: isEditableShape(locked, slide.slide_index, shape) });
  }
  return out;
}

/** The filmstrip's words for each slide: its title, else its first text, else nothing ("Slide n" is the view's). */
export function slideTitles(slides: readonly SlideSummary[]): string[] {
  return slides.map((s) => {
    const title = (s.title ?? "").trim();
    if (title) return firstLine(title);
    const text = s.shapes.find((sh) => sh.text.trim())?.text ?? "";
    return firstLine(text);
  });
}

function firstLine(text: string): string {
  const line = text.trim().split(/\r?\n/)[0] ?? "";
  return line.length > 80 ? `${line.slice(0, 79)}…` : line;
}

/**
 * The slide to show after the deck changed: the one with the same id when it is still there, else the one at
 * `fallback` (clamped), else the first.
 */
export function keepSlide(slides: readonly SlideSummary[], slideId: number | null, fallback: number): number {
  if (slides.length === 0) return 0;
  if (slideId !== null) {
    const at = slides.findIndex((s) => s.slide_id === slideId);
    if (at >= 0) return at;
  }
  return Math.max(0, Math.min(slides.length - 1, fallback));
}

/**
 * The slides whose small pictures the filmstrip draws, in the order it draws them: the one in view first, then outward
 * from it on both sides, `most` of them at most. A long deck draws the pictures round where the person is, never all
 * of them; the slides beyond keep their words.
 */
export function thumbOrder(count: number, active: number, most: number): number[] {
  if (count <= 0 || most <= 0) return [];
  const at = Math.max(0, Math.min(count - 1, Math.trunc(active) || 0));
  const out = [at];
  for (let d = 1; out.length < Math.min(count, most) && (at - d >= 0 || at + d < count); d++) {
    if (at + d < count) out.push(at + d);
    if (out.length < most && at - d >= 0) out.push(at - d);
  }
  return out.slice(0, most);
}

/**
 * What each slide's filmstrip picture is drawn from in one copy of the deck: its own part's hash (`targets.slides`) and
 * its place in the deck, under the file the edits stand on (`base`: a theme or a layout another revision changed is in
 * no slide's part). An edit to one slide changes that slide's key alone, so the strip draws that one again and no
 * other. The place is in the key because a slide-number field draws from it: a slide that moves is drawn again, so
 * its number is right. A slide the copy has no hash for has no key here: the caller keys it by the engine's version,
 * drawn again on every change.
 */
export function thumbKeys(
  slides: readonly { slide_id: number; slide_index: number; hash: string }[] | null | undefined,
  base: string,
): ReadonlyMap<number, string> {
  const out = new Map<number, string>();
  for (const s of slides ?? []) if (s.hash) out.set(s.slide_id, `${base}:${s.slide_index}:${s.hash}`);
  return out;
}

/** A shape's text as the inline editor shows it: its paragraphs, one per line. */
export function editorText(text: string): string {
  return text.replace(/\r\n?/g, "\n");
}

/** How many of these text shapes open with a right-to-left letter, and how many with a left-to-right one. */
function directions(shapes: readonly Pick<ShapeSummary, "has_text_frame" | "text">[]): { rtl: number; ltr: number } {
  let rtl = 0;
  let ltr = 0;
  for (const sh of shapes) {
    if (!sh.has_text_frame || !/\p{L}/u.test(sh.text)) continue;
    if (isRtlText(sh.text)) rtl++;
    else ltr++;
  }
  return { rtl, ltr };
}

/** Whether the deck mostly reads right to left: more of its text shapes, on every slide, open with a right-to-left letter. */
export function deckRtl(slides: readonly Pick<SlideSummary, "shapes">[]): boolean {
  const d = directions(slides.flatMap((s) => s.shapes));
  return d.rtl > d.ltr;
}

/**
 * Whether a slide's text reads right to left: more of its text shapes open with a right-to-left letter than a
 * left-to-right one; a slide with no text takes the deck's direction (`deckRtl`), as an empty paragraph takes the
 * document's. A text box added to it takes that direction (`pptx_add_text_box`'s `rtl`).
 */
export function slideRtl(slide: Pick<SlideSummary, "shapes"> | null | undefined, deckIsRtl = false): boolean {
  const d = directions(slide?.shapes ?? []);
  if (d.rtl + d.ltr === 0) return deckIsRtl;
  return d.rtl > d.ltr;
}

// ------------------------------------------------------------------------------------------------- the canvas

/** The smallest a resize makes a shape (0.25 in): a box never inverts or collapses under a handle. */
export const MIN_SHAPE_EMU = 228_600;

export type Handle = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";
export const HANDLES: readonly Handle[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];

/** The shape kinds the engine moves, resizes, styles and deletes (`sp`, `pic`, `cxnSp`); groups, charts and tables never. */
const DRAWN_KINDS: ReadonlySet<ShapeSummary["kind"]> = new Set(["shape", "picture", "connector"]);

/** A shape on the canvas: where it sits, and what this editor offers on it (before `canEdit`, which the view adds). */
export interface CanvasShape {
  shape: ShapeSummary;
  /** Stable across edits on its slide: the slide's id and the shape's id (its position when it has none). */
  key: string;
  box: HitBox;
  /** The capability map names it as kept but not editable here. */
  locked: boolean;
  /** Its text takes edits (`isEditableShape`). */
  editable: boolean;
  transformable: boolean;
  styleable: boolean;
  /** Its text takes run formats (bold, colour, size). */
  textStyleable: boolean;
  deletable: boolean;
}

/** A shape's key on its slide: its id with its position (two shapes may share an id), or its position alone. */
export const shapeKeyOf = (slideId: number, shape: Pick<ShapeSummary, "shape_id" | "shape_index">) =>
  `${slideId}:${typeof shape.shape_id === "number" ? `${shape.shape_id}:${shape.shape_index}` : `i${shape.shape_index}`}`;

/** How thick (in % of the slide) a straight line's box is drawn on the canvas, so a finger or a cursor finds it. */
export const LINE_HIT_PERCENT = 1.5;

/**
 * Where a shape sits on the canvas, in %: as `hitBox`, but a straight line or connector (no width, or no height) gets a
 * box `LINE_HIT_PERCENT` thick, centred on it and kept on the slide. Null when it has no bounds, no size either way, or
 * none of it is on the slide.
 */
export function canvasHitBox(bounds: ShapeSummary["bounds"], size: SlideSize): HitBox | null {
  if (!bounds || !(bounds.cx >= 0) || !(bounds.cy >= 0) || (bounds.cx === 0 && bounds.cy === 0)) return null;
  if (bounds.cx > 0 && bounds.cy > 0) return hitBox(bounds, size);
  const r = (v: number) => Math.round(v * 1000) / 1000;
  const span = (pos: number, len: number, total: number): [number, number] | null => {
    if (len > 0) {
      const a = clamp((pos / total) * 100);
      const b = clamp(((pos + len) / total) * 100);
      return b - a > 0 ? [a, b] : null;
    }
    const mid = (pos / total) * 100;
    if (mid < 0 || mid > 100) return null;
    let a = mid - LINE_HIT_PERCENT / 2;
    let b = mid + LINE_HIT_PERCENT / 2;
    if (a < 0) [a, b] = [0, LINE_HIT_PERCENT];
    if (b > 100) [a, b] = [100 - LINE_HIT_PERCENT, 100];
    return [a, b];
  };
  const x = span(bounds.x, bounds.cx, size.w);
  const y = span(bounds.y, bounds.cy, size.h);
  if (!x || !y) return null;
  return { left: r(x[0]), top: r(y[0]), width: r(x[1] - x[0]), height: r(y[1] - y[0]) };
}

/** The shapes on the canvas: every shape with bounds on the slide, view-only ones included, with what each takes. */
export function canvasShapes(slide: SlideSummary, size: SlideSize, locked: ReadonlySet<string>): CanvasShape[] {
  const out: CanvasShape[] = [];
  for (const shape of slide.shapes) {
    const box = canvasHitBox(shape.bounds, size);
    if (!box) continue;
    const isLocked = isLockedShape(locked, slide.slide_index, shape);
    const drawn = DRAWN_KINDS.has(shape.kind) && !isLocked;
    out.push({
      shape,
      key: shapeKeyOf(slide.slide_id, shape),
      box,
      locked: isLocked || !DRAWN_KINDS.has(shape.kind),
      editable: isEditableShape(locked, slide.slide_index, shape),
      transformable: drawn,
      styleable: drawn,
      textStyleable: drawn && shape.kind === "shape" && shape.has_text_frame,
      deletable: drawn,
    });
  }
  return out;
}

/** A box in % of the slide, not clipped: a shape dragged past the edge is drawn where it goes. */
export function freeBox(b: EmuBounds, size: SlideSize): HitBox {
  const r = (v: number) => Math.round(v * 1000) / 1000;
  return { left: r((b.x / size.w) * 100), top: r((b.y / size.h) * 100), width: r((b.cx / size.w) * 100), height: r((b.cy / size.h) * 100) };
}

/** A box being dragged, in % (unclipped, as `freeBox`): a straight line keeps its hit thickness (`LINE_HIT_PERCENT`). */
export function previewBox(b: EmuBounds, size: SlideSize): HitBox {
  const box = freeBox(b, size);
  const r = (v: number) => Math.round(v * 1000) / 1000;
  if (b.cx === 0) {
    box.left = r(box.left - LINE_HIT_PERCENT / 2);
    box.width = LINE_HIT_PERCENT;
  }
  if (b.cy === 0) {
    box.top = r(box.top - LINE_HIT_PERCENT / 2);
    box.height = LINE_HIT_PERCENT;
  }
  return box;
}

export function moveBounds(b: EmuBounds, dx: number, dy: number): EmuBounds {
  return { x: b.x + dx, y: b.y + dy, cx: b.cx, cy: b.cy };
}

/** The floor of each side under a resize: `MIN_SHAPE_EMU`, or the shape's own when it is already smaller (a line). */
export function sizeFloor(b: EmuBounds, min = MIN_SHAPE_EMU): { w: number; h: number } {
  return { w: Math.max(0, Math.min(min, b.cx)), h: Math.max(0, Math.min(min, b.cy)) };
}

/** Dragging one of the eight handles by (dx, dy) EMUs: the opposite edges stay, no side below its floor. */
export function resizeBounds(b: EmuBounds, handle: Handle, dx: number, dy: number, min = MIN_SHAPE_EMU): EmuBounds {
  const f = sizeFloor(b, min);
  let { x, y, cx, cy } = b;
  if (handle.includes("w")) {
    const right = b.x + b.cx;
    x = Math.min(b.x + dx, right - f.w);
    cx = right - x;
  } else if (handle.includes("e")) cx = Math.max(f.w, b.cx + dx);
  if (handle.includes("n")) {
    const bottom = b.y + b.cy;
    y = Math.min(b.y + dy, bottom - f.h);
    cy = bottom - y;
  } else if (handle.includes("s")) cy = Math.max(f.h, b.cy + dy);
  return { x, y, cx, cy };
}

/** How near (of the slide's size) an edge or a centre comes to a guide before it snaps to it. */
export const SNAP_FRACTION = 0.01;

/** The lines a shape snaps to, in EMUs: the slide's centre and margins (5%, 95%), and every other shape's edges and centre. */
export interface SnapLines {
  xs: number[];
  ys: number[];
}

/** The guide lines shown, in EMUs: the line an edge or a centre snapped to on each axis, else null. */
export interface SnapGuides {
  x: number | null;
  y: number | null;
}

export const NO_GUIDES: SnapGuides = { x: null, y: null };

/** `except`: the shape dragged (its key), or every shape of a group dragged together: none of them is its own guide. */
export function snapLines(slide: Pick<SlideSummary, "slide_id" | "shapes">, size: SlideSize, except: string | null | ReadonlySet<string>): SnapLines {
  const xs = [size.w * 0.05, size.w / 2, size.w * 0.95];
  const ys = [size.h * 0.05, size.h / 2, size.h * 0.95];
  const skip = (key: string) => (typeof except === "string" || except === null ? key === except : except.has(key));
  for (const sh of slide.shapes) {
    const b = sh.bounds;
    if (!b || !(b.cx >= 0) || !(b.cy >= 0) || skip(shapeKeyOf(slide.slide_id, sh))) continue;
    xs.push(b.x, b.x + b.cx / 2, b.x + b.cx);
    ys.push(b.y, b.y + b.cy / 2, b.y + b.cy);
  }
  return { xs, ys };
}

/** The nearest line to any of `edges` within `tol`: how far to shift, and the line. */
function nearest(edges: readonly number[], lines: readonly number[], tol: number): { delta: number; line: number } | null {
  let best: { delta: number; line: number } | null = null;
  for (const e of edges)
    for (const l of lines) {
      const d = l - e;
      if (Math.abs(d) <= tol && (!best || Math.abs(d) < Math.abs(best.delta))) best = { delta: d, line: l };
    }
  return best;
}

/** A moved box snapped: its left, centre or right edge (top, middle or bottom) onto the nearest line within reach. */
export function snapMove(b: EmuBounds, lines: SnapLines, size: SlideSize): { bounds: EmuBounds; guides: SnapGuides } {
  const sx = nearest([b.x, b.x + b.cx / 2, b.x + b.cx], lines.xs, size.w * SNAP_FRACTION);
  const sy = nearest([b.y, b.y + b.cy / 2, b.y + b.cy], lines.ys, size.h * SNAP_FRACTION);
  return { bounds: { x: b.x + (sx?.delta ?? 0), y: b.y + (sy?.delta ?? 0), cx: b.cx, cy: b.cy }, guides: { x: sx?.line ?? null, y: sy?.line ?? null } };
}

/** A resized box snapped: only the edges the handle moves, and never below the floor. */
export function snapResize(b: EmuBounds, handle: Handle, lines: SnapLines, size: SlideSize, floor: { w: number; h: number } = { w: MIN_SHAPE_EMU, h: MIN_SHAPE_EMU }): { bounds: EmuBounds; guides: SnapGuides } {
  let { x, y, cx, cy } = b;
  let gx: number | null = null;
  let gy: number | null = null;
  const tx = size.w * SNAP_FRACTION;
  const ty = size.h * SNAP_FRACTION;
  if (handle.includes("w")) {
    const s = nearest([b.x], lines.xs, tx);
    if (s && b.x + b.cx - s.line >= floor.w) {
      x = s.line;
      cx = b.x + b.cx - s.line;
      gx = s.line;
    }
  } else if (handle.includes("e")) {
    const s = nearest([b.x + b.cx], lines.xs, tx);
    if (s && s.line - b.x >= floor.w) {
      cx = s.line - b.x;
      gx = s.line;
    }
  }
  if (handle.includes("n")) {
    const s = nearest([b.y], lines.ys, ty);
    if (s && b.y + b.cy - s.line >= floor.h) {
      y = s.line;
      cy = b.y + b.cy - s.line;
      gy = s.line;
    }
  } else if (handle.includes("s")) {
    const s = nearest([b.y + b.cy], lines.ys, ty);
    if (s && s.line - b.y >= floor.h) {
      cy = s.line - b.y;
      gy = s.line;
    }
  }
  return { bounds: { x, y, cx, cy }, guides: { x: gx, y: gy } };
}

/** One keyboard step: 1% of the slide, 5% with Shift. */
export const stepOf = (size: SlideSize, big: boolean) => ({ x: size.w * (big ? 0.05 : 0.01), y: size.h * (big ? 0.05 : 0.01) });

/** An arrow key (or a Position button): the box moved one step. */
export function nudgeBounds(b: EmuBounds, dx: -1 | 0 | 1, dy: -1 | 0 | 1, big: boolean, size: SlideSize): EmuBounds {
  const st = stepOf(size, big);
  return moveBounds(b, dx * st.x, dy * st.y);
}

/** Alt with an arrow key (or a Size button): the box one step wider or narrower, taller or shorter, from its top-left. */
export function growBounds(b: EmuBounds, dw: -1 | 0 | 1, dh: -1 | 0 | 1, big: boolean, size: SlideSize, min = MIN_SHAPE_EMU): EmuBounds {
  const st = stepOf(size, big);
  return resizeBounds(b, "se", dw * st.x, dh * st.y, min);
}

/** Inches, to a tenth. */
export function inches(emu: number): string {
  const v = Math.round((emu / EMU_PER_INCH) * 10) / 10;
  return `${(Object.is(v, -0) ? 0 : v).toFixed(1)}"`;
}

/** A shape's place and size as the inspector reads it: `X 1.2" · Y 0.8" · 6.5" × 1.4"`. */
export function geometryWords(b: EmuBounds): string {
  return `X ${inches(b.x)} · Y ${inches(b.y)} · ${inches(b.cx)} × ${inches(b.cy)}`;
}

/** What a shape is called when it has no name of its own. */
export function shapeWord(shape: Pick<ShapeSummary, "kind" | "has_text_frame">): string {
  switch (shape.kind) {
    case "shape":
      return shape.has_text_frame ? t("deliverables.ed.text") : t("deliverables.ed.shape");
    case "picture":
      return t("deliverables.image.picture");
    case "connector":
      return t("deliverables.ed.line");
    case "group":
      return t("deliverables.ed.group");
    case "graphic_frame":
      return t("deliverables.ed.chartOrTable");
    default:
      return t("deliverables.ed.object");
  }
}

// ------------------------------------------------------------------------------------------------- the filmstrip

/**
 * Where an insertion line falls among the filmstrip's tiles: before tile `n` (0 to their count), from the tiles'
 * centres along the strip and the pointer there. Centres that run down (a right-to-left strip) are read backwards.
 */
export function dropSlot(mids: readonly number[], at: number): number {
  const down = mids.length > 1 && mids[mids.length - 1]! < mids[0]!;
  const i = mids.findIndex((m) => (down ? at > m : at < m));
  return i < 0 ? mids.length : i;
}

/** The index a slide dragged from `from` lands at, for an insertion line before tile `slot`. */
export function dropIndex(slot: number, from: number, count: number): number {
  const to = slot > from ? slot - 1 : slot;
  return Math.max(0, Math.min(count - 1, to));
}

// ------------------------------------------------------------------------------------------------- Slides parity (1D)
// The menu bar, the top formatting toolbar, the clipboard, Arrange, zoom and Present: what each does to a shape or a
// deck, apart from the view.

/** EMUs in one CSS pixel at 96 px to the inch: what an arrow key moves a shape by (Shift: ten of them). */
export const EMU_PER_PX = EMU_PER_INCH / 96;

/** An arrow key on a picked shape: 1px (10px with Shift), in EMUs. Alt resizes by the same step from the top-left. */
export function keyNudgeBounds(b: EmuBounds, dx: -1 | 0 | 1, dy: -1 | 0 | 1, big: boolean): EmuBounds {
  const st = EMU_PER_PX * (big ? 10 : 1);
  return moveBounds(b, dx * st, dy * st);
}
export function keyGrowBounds(b: EmuBounds, dw: -1 | 0 | 1, dh: -1 | 0 | 1, big: boolean, min = MIN_SHAPE_EMU): EmuBounds {
  const st = EMU_PER_PX * (big ? 10 : 1);
  return resizeBounds(b, "se", dw * st, dh * st, min);
}

/** Where Arrange puts a shape on its slide: one edge (or its centre) against the slide's. */
export type SlideAlign = "left" | "center" | "right" | "top" | "middle" | "bottom";
export function alignOnSlide(b: EmuBounds, how: SlideAlign, size: SlideSize): EmuBounds {
  switch (how) {
    case "left":
      return { ...b, x: 0 };
    case "center":
      return { ...b, x: Math.round((size.w - b.cx) / 2) };
    case "right":
      return { ...b, x: size.w - b.cx };
    case "top":
      return { ...b, y: 0 };
    case "middle":
      return { ...b, y: Math.round((size.h - b.cy) / 2) };
    case "bottom":
      return { ...b, y: size.h - b.cy };
  }
}

/** Whether a box already sits as `how` puts it (its menu item has nothing to do). */
export function isAlignedOnSlide(b: EmuBounds, how: SlideAlign, size: SlideSize): boolean {
  const a = alignOnSlide(b, how, size);
  return Math.abs(a.x - b.x) < 1 && Math.abs(a.y - b.y) < 1;
}

/** Bounds the same box, both ways, to the EMU. */
export const sameBounds = (a: EmuBounds | null | undefined, b: EmuBounds | null | undefined) =>
  !!a && !!b && Math.round(a.x) === Math.round(b.x) && Math.round(a.y) === Math.round(b.y) && Math.round(a.cx) === Math.round(b.cx) && Math.round(a.cy) === Math.round(b.cy);

/** Every shape's box as the deck opened, by its key: what Arrange › Reset puts back. */
export function openingBounds(slides: readonly SlideSummary[]): Map<string, EmuBounds> {
  const out = new Map<string, EmuBounds>();
  for (const s of slides) for (const sh of s.shapes) if (sh.bounds) out.set(shapeKeyOf(s.slide_id, sh), { ...sh.bounds });
  return out;
}

// --------------------------------------------------------------------------------------- the look and its controls

/**
 * What the controls show pressed on a shape: its own look as the deck's summary reads it back (`seedLook`), and over it
 * what this editor last set.
 */
export interface ShapeLook {
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  color?: string;
  size_pt?: number;
  fill?: string;
  line_color?: string;
  line_width?: number;
  font_family?: string;
  alignment?: ParagraphAlignment;
}

/** DrawingML's paragraph alignments (`<a:pPr algn>`), as the editor names them; any other (`dist`, `thaiDist`) is none. */
const DRAWN_ALIGN: Readonly<Record<string, ParagraphAlignment>> = { l: "left", ctr: "center", r: "right", just: "justify" };

/** The smallest a shape's words are typed in, in CSS pixels: a slide drawn on a phone sets a 14pt line at 5px. */
export const EDIT_LEAST_PX = 9;

/** How many CSS pixels a point is on a slide drawn `widthPx` wide: 0 before it is measured. */
export function pxPerPt(widthPx: number, size: SlideSize): number {
  return widthPx > 0 && size.w > 0 ? widthPx / (size.w / EMU_PER_PT) : 0;
}

/**
 * The inline text box's own look, so the words being typed stand as the slide draws them: the size at the slide's scale
 * (`scale` CSS pixels a point), the weight, slant, face and side the shape's look says, and PowerPoint's own text insets
 * (0.1in, 0.05in). Only what is known: a size the deck leaves to its theme keeps the sheet's own (deck.css).
 */
export function editBoxLook(look: ShapeLook, scale: number): Record<string, string> {
  const out: Record<string, string> = {};
  if (look.size_pt && look.size_pt > 0 && scale > 0) {
    out["font-size"] = `${Math.round(Math.max(EDIT_LEAST_PX, look.size_pt * scale) * 100) / 100}px`;
    out["line-height"] = "1.2";
    out["--dlv-od-pad"] = `${Math.round(3.6 * scale * 100) / 100}px ${Math.round(7.2 * scale * 100) / 100}px`;
  }
  if (look.bold) out["font-weight"] = "700";
  if (look.italic) out["font-style"] = "italic";
  if (look.underline) out["text-decoration"] = "underline";
  if (look.alignment) out["text-align"] = look.alignment;
  const face = fontStackCss(look.font_family);
  if (face) out["font-family"] = face;
  return out;
}

type ReadBack = Pick<ShapeSummary, "fill" | "line_color" | "line_width_emu" | "alignment" | "font_family" | "font_size_pt" | "font_color" | "bold" | "italic" | "underline">;

/**
 * What the deck's summary reads back of a shape's look: its own fill and outline (`RRGGBB` upper case, or `none`), its
 * text's alignment, font, size, colour, bold, italic and underline where every run says the same one. What it leaves out
 * (mixed, or the layout's or theme's) stays unknown here too: the controls never claim it.
 */
export function seedLook(shape: Partial<ReadBack> | null | undefined): ShapeLook {
  const out: ShapeLook = {};
  if (!shape) return out;
  const fill = typeof shape.fill === "string" ? shapeColor(shape.fill) : null;
  if (fill) out.fill = fill;
  const line = typeof shape.line_color === "string" ? shapeColor(shape.line_color) : null;
  if (line) out.line_color = line;
  if (typeof shape.line_width_emu === "number" && Number.isFinite(shape.line_width_emu) && shape.line_width_emu >= 0) out.line_width = Math.round(shape.line_width_emu);
  const align = typeof shape.alignment === "string" && Object.hasOwn(DRAWN_ALIGN, shape.alignment) ? DRAWN_ALIGN[shape.alignment] : undefined;
  if (align) out.alignment = align;
  if (typeof shape.font_family === "string" && shape.font_family.trim()) out.font_family = shape.font_family.trim();
  if (typeof shape.font_size_pt === "number" && shape.font_size_pt > 0 && Number.isFinite(shape.font_size_pt)) out.size_pt = Math.round(shape.font_size_pt * 100) / 100;
  const color = typeof shape.font_color === "string" ? hexColor(shape.font_color) : null;
  if (color) out.color = color;
  for (const k of ["bold", "italic", "underline"] as const) if (typeof shape[k] === "boolean") out[k] = shape[k] as boolean;
  return out;
}

/** A slide's own background as its summary says it (`RRGGBB`, upper case), or null while it follows its layout. */
export function slideBackground(slide: Pick<SlideSummary, "background"> | null | undefined): string | null {
  return typeof slide?.background === "string" ? hexColor(slide.background) : null;
}

export const MIN_FONT_PT = 1;
export const MAX_FONT_PT = 400;
/** The absolute sizes the font size menu offers (a shape's own size is not in the deck's summary: these never guess it). */
export const FONT_PRESETS: readonly number[] = [10, 12, 14, 18, 24, 32, 44, 56, 72];

/**
 * The font stepper: one point down or up from the size this editor knows the shape has, kept within the engine's
 * range; null while the size is not known (the summary does not say it), so a step never writes a guessed size over a
 * 44pt title.
 */
export function fontStep(pt: number | undefined, by: -1 | 1): number | null {
  if (typeof pt !== "number" || !(pt > 0)) return null;
  return Math.max(MIN_FONT_PT, Math.min(MAX_FONT_PT, Math.round(pt) + by));
}

/** A typed font size: a whole number of points in range, else null. */
export function fontSizeOf(text: string): number | null {
  const v = Number(text.trim().replace(/\s*pt$/i, ""));
  if (!Number.isFinite(v)) return null;
  const pt = Math.round(v);
  return pt >= MIN_FONT_PT && pt <= MAX_FONT_PT ? pt : null;
}

/** A shape's look as a style the engine takes; null when there is nothing in it. */
export function lookStyle(look: ShapeLook): ShapeStyle | null {
  const out: ShapeStyle = {};
  if (look.fill) out.fill = look.fill;
  if (look.line_color) out.line_color = look.line_color;
  if (typeof look.line_width === "number") out.line_width = look.line_width;
  const text: RunFormat = {};
  for (const k of ["bold", "italic", "underline"] as const) if (typeof look[k] === "boolean") text[k] = look[k];
  if (look.color) text.color = look.color;
  if (typeof look.size_pt === "number") text.size_pt = look.size_pt;
  if (Object.keys(text).length) out.text = text;
  if (look.font_family) out.font_family = look.font_family;
  if (look.alignment) out.alignment = look.alignment;
  return Object.keys(out).length ? out : null;
}

// ------------------------------------------------------------------------------------------------- the clipboard

/**
 * A shape copied (Cmd/Ctrl+C, Cut) or duplicated: what a text box made again from it takes. Only a text shape is
 * copied: the engine adds text boxes (`pptx_add_text_box`), not pictures or lines.
 */
export interface ShapeClip {
  text: string;
  bounds: EmuBounds;
  look: ShapeLook;
  rtl: boolean;
  name: string | null;
  /** This copy's own mark on the system clipboard: a paste takes the shape only while the clipboard still holds it. */
  nonce: string;
}

/** A fresh mark for a copy (random; never read for anything but equality). */
export function clipNonce(): string {
  const c = (globalThis as { crypto?: { randomUUID?: () => string } }).crypto;
  return c?.randomUUID?.() ?? `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
}

/** Whether a shape can be copied, cut or duplicated: a text shape with a box of its own. */
export function canClip(shape: Pick<ShapeSummary, "kind" | "has_text_frame" | "bounds"> | null | undefined): boolean {
  const b = shape?.bounds;
  return !!shape && shape.kind === "shape" && shape.has_text_frame && !!b && b.cx > 0 && b.cy > 0;
}

export function clipOf(shape: ShapeSummary, look: ShapeLook, rtl: boolean, nonce: string = clipNonce()): ShapeClip | null {
  if (!canClip(shape)) return null;
  return { text: editorText(shape.text), bounds: { ...shape.bounds! }, look: { ...look }, rtl, name: shape.name ?? null, nonce };
}

/** How far each paste or duplicate steps from the last (Google Slides' small diagonal offset): 2% of the slide. */
export const PASTE_STEP = 0.02;

/**
 * Where the `n`th copy lands: `n` steps down and right of the source, kept on the slide (a copy that would run off
 * the right or the bottom edge goes back to the source's own line on that axis).
 */
export function pasteBounds(b: EmuBounds, size: SlideSize, n: number): EmuBounds {
  const step = Math.max(0, Math.trunc(n));
  let x = Math.round(b.x + size.w * PASTE_STEP * step);
  let y = Math.round(b.y + size.h * PASTE_STEP * step);
  if (x + b.cx > size.w) x = b.x;
  if (y + b.cy > size.h) y = b.y;
  return { x, y, cx: b.cx, cy: b.cy };
}

/** The position the engine gives a shape added to this slide: after its last one. */
export function nextShapeIndex(slide: Pick<SlideSummary, "shapes">): number {
  return slide.shapes.reduce((m, s) => Math.max(m, s.shape_index), -1) + 1;
}

/**
 * A copy made on a slide, as one undo step: a text box with the copy's text where it goes, then the look this editor
 * knows of it (by its position: the box just added is the slide's last shape).
 */
export function clipOps(slideIndex: number, slideId: number, next: number, clip: ShapeClip, at: EmuBounds): OfficePatch[] {
  const box = { x: Math.round(at.x), y: Math.round(at.y), cx: Math.max(1, Math.round(at.cx)), cy: Math.max(1, Math.round(at.cy)) };
  const out: OfficePatch[] = [{ op: "pptx_add_text_box", slide_index: slideIndex, slide_id: slideId, ...box, text: clip.text, rtl: clip.rtl }];
  // An empty copy has no run to write a font, a size or bold on: those wait for its first words (`clipHeld`).
  const style = lookStyle(clip.text === "" ? paragraphLook(clip.look) : clip.look);
  if (style) out.push({ op: "pptx_set_shape_style", slide_index: slideIndex, slide_id: slideId, shape: { index: next }, style });
  return out;
}

// ------------------------------------------------------------------------------------------------- inserting

/** A text box drawn by a drag in the Text box tool, in EMUs: the rectangle between the two points, on the slide. */
export function drawnBox(a: { x: number; y: number }, b: { x: number; y: number }, size: SlideSize): EmuBounds {
  const cl = (v: number, hi: number) => Math.max(0, Math.min(hi, v));
  const x0 = cl(Math.min(a.x, b.x), size.w);
  const y0 = cl(Math.min(a.y, b.y), size.h);
  const x1 = cl(Math.max(a.x, b.x), size.w);
  const y1 = cl(Math.max(a.y, b.y), size.h);
  return { x: Math.round(x0), y: Math.round(y0), cx: Math.round(x1 - x0), cy: Math.round(y1 - y0) };
}

/**
 * The box a Text box press makes: the drawn rectangle when it is at least `MIN_SHAPE_EMU` both ways, else a box a
 * third of the slide wide and an eighth tall with its top-left at the press, kept on the slide.
 */
export function insertBox(drawn: EmuBounds, size: SlideSize): EmuBounds {
  if (drawn.cx >= MIN_SHAPE_EMU && drawn.cy >= MIN_SHAPE_EMU) return drawn;
  const cx = Math.round(size.w / 3);
  const cy = Math.round(size.h / 8);
  return { x: Math.max(0, Math.min(size.w - cx, drawn.x)), y: Math.max(0, Math.min(size.h - cy, drawn.y)), cx, cy };
}

// ------------------------------------------------------------------------------------------------- zoom

/** The zoom presets the View menu and the toolbar offer, beside Fit. */
export const ZOOM_PRESETS = [50, 75, 100, 125, 150] as const;
export type Zoom = "fit" | (typeof ZOOM_PRESETS)[number];

/** A slide's width in CSS pixels at a zoom (96 px to the inch at 100%); null for Fit, which the stage sizes. */
export function zoomWidthPx(zoom: Zoom, size: SlideSize): number | null {
  if (zoom === "fit") return null;
  return Math.round((size.w / EMU_PER_INCH) * 96 * (zoom / 100));
}

export const zoomWord = (zoom: Zoom) => (zoom === "fit" ? t("deliverables.ed.fit") : `${zoom}%`);

/** Zoom in or out one preset from `zoom`; from Fit, from the preset nearest the fitted size (`fitPct`). */
export function zoomStep(zoom: Zoom, by: -1 | 1, fitPct = 100): Zoom {
  const at = zoom === "fit" ? fitPct : zoom;
  const list = ZOOM_PRESETS as readonly number[];
  const next = by > 0 ? list.find((z) => z > at + 0.5) : [...list].reverse().find((z) => z < at - 0.5);
  return (next ?? (by > 0 ? list[list.length - 1] : list[0])) as Zoom;
}

// ------------------------------------------------------------------------------------------------- Present

/**
 * The slides a slideshow shows, in order: every slide not hidden, and the one it starts from even if it is (as
 * Google Slides and PowerPoint do). Its indexes into the deck.
 */
export function presentOrder(slides: readonly Pick<SlideSummary, "hidden">[], start: number): number[] {
  return slides.flatMap((s, i) => (!s.hidden || i === start ? [i] : []));
}

/** Where Present from beginning starts: the first slide not hidden (the first of all when every one is). */
export function firstShown(slides: readonly Pick<SlideSummary, "hidden">[]): number {
  const i = slides.findIndex((s) => !s.hidden);
  return i < 0 ? 0 : i;
}

/** What a press let go on a slideshow does: a sideways swipe turns the slide its way; a tap goes on; anything else nothing. */
export function showGesture(dx: number, dy: number, swipe: number): -1 | 0 | 1 {
  const ax = Math.abs(dx);
  const ay = Math.abs(dy);
  if (ax >= swipe && ax > ay) return dx < 0 ? 1 : -1;
  if (ax < swipe && ay < swipe) return 1;
  return 0;
}

/** The clipboard type a copied shape carries beside its words, so a paste knows the shape is still the one copied. */
export const SHAPE_CLIP_TYPE = "application/x-pill-shape";

/**
 * What a paste makes: the shape copied here when the clipboard still holds this very copy (its own mark; or, with no
 * mark at all, exactly its words, never empty ones), else a text box of the clipboard's words, else nothing. A mark
 * from another copy (another deck's) is that copy's words, never this editor's older shape.
 */
export function pasteKind(clip: Pick<ShapeClip, "text" | "nonce"> | null, marker: string, text: string): "shape" | "text" | null {
  if (clip && marker !== "" && marker === clip.nonce) return "shape";
  if (clip && marker === "" && clip.text.length > 0 && text === clip.text) return "shape";
  return text.trim() ? "text" : null;
}

/**
 * One step of a slideshow from position `at` of `count` (`count` itself: the end card): `next` past the last slide
 * shows the end card, and past that ends the show (`null`); `prev` never goes before the first.
 */
export function presentStep(at: number, count: number, by: -1 | 1): number | null {
  if (by < 0) return Math.max(0, Math.min(at, count) - 1);
  return at >= count ? null : at + 1;
}

/** The counter a slideshow shows: `3 / 6`; the end card says it is the end. */
export function presentCounter(at: number, count: number): string {
  return at >= count ? t("deliverables.ed.end") : `${at + 1} / ${count}`;
}

// ------------------------------------------------------------------------------------------------- shortcuts

/** A shortcut as the menus show it: `⌘⇧Z` on a Mac, `Ctrl+Shift+Z` elsewhere. `mod` stands for Cmd or Ctrl. */
export function shortcutWords(keys: string, mac: boolean): string {
  const parts = keys.split("+");
  const glyph: Record<string, [string, string]> = {
    mod: ["⌘", "Ctrl"],
    shift: ["⇧", "Shift"],
    alt: ["⌥", "Alt"],
    enter: ["↩", "Enter"],
    delete: ["⌫", "Delete"],
    esc: ["Esc", "Esc"],
    arrowup: ["↑", "↑"],
    arrowdown: ["↓", "↓"],
  };
  const words = parts.map((p) => glyph[p.toLowerCase()]?.[mac ? 0 : 1] ?? (p.length === 1 ? p.toUpperCase() : p));
  return mac ? words.join("") : words.join("+");
}

/** The same shortcut as `aria-keyshortcuts` says it: both Cmd and Ctrl forms for `mod`. */
export function ariaShortcut(keys: string): string {
  const name = (p: string) => ({ shift: "Shift", alt: "Alt", enter: "Enter", delete: "Delete", esc: "Escape" })[p.toLowerCase()] ?? (p.length === 1 ? p.toUpperCase() : p);
  const parts = keys.split("+");
  if (parts[0]?.toLowerCase() !== "mod") return parts.map(name).join("+");
  const rest = parts.slice(1).map(name).join("+");
  return `Meta+${rest} Control+${rest}`;
}

/** A text box at a box of its own (the Text box tool's drawn rectangle), one undo step. */
export function textBoxAtOps(slideIndex: number, slideId: number, box: EmuBounds, text: string, rtl?: boolean): OfficePatch[] {
  return [{ op: "pptx_add_text_box", slide_index: slideIndex, slide_id: slideId, x: Math.round(box.x), y: Math.round(box.y), cx: Math.max(1, Math.round(box.cx)), cy: Math.max(1, Math.round(box.cy)), text, ...(rtl === undefined ? {} : { rtl }) }];
}

// ------------------------------------------------------------------------------------------------- Slides 1E

/** A paragraph alignment as Format › Align text says it (`label`), and the toolbar's tool for it: its glyph and its tip. */
export const TEXT_ALIGNMENTS: readonly { id: ParagraphAlignment; label: string; tool: string; icon: string }[] = [
  { id: "left", get label() { return t("deliverables.ed.left"); }, get tool() { return t("deliverables.ed.leftAlign"); }, icon: "i-al-l" },
  { id: "center", get label() { return t("deliverables.ed.center"); }, get tool() { return t("deliverables.ed.centerAlign"); }, icon: "i-al-c" },
  { id: "right", get label() { return t("deliverables.ed.right"); }, get tool() { return t("deliverables.ed.rightAlign"); }, icon: "i-al-r" },
  { id: "justify", get label() { return t("deliverables.ed.justified"); }, get tool() { return t("deliverables.ed.justify"); }, icon: "i-al-j" },
];

/**
 * The fonts the Font menu offers: Office's own families whose metric twins Pill ships (`officeFonts.ts`), so a slide set
 * in one lays out the same in PowerPoint and here. Alphabetical, as Google Slides lists them.
 */
export const SLIDE_FONTS: readonly string[] = ["Aptos", "Aptos Display", "Arial", "Calibri", "Cambria", "Courier New", "Times New Roman"];

/** The shapes Insert › Shape offers, in the engine's presets: each one's name, and its preset as the deck reads it back. */
export const SHAPE_PRESETS: readonly { id: ShapePreset; label: string; drawn: string }[] = [
  { id: "rect", get label() { return t("deliverables.ed.rectangle"); }, drawn: "rect" },
  { id: "round_rect", get label() { return t("deliverables.ed.roundedRectangle"); }, drawn: "roundRect" },
  { id: "ellipse", get label() { return t("deliverables.ed.ellipse"); }, drawn: "ellipse" },
  { id: "line", get label() { return t("deliverables.ed.line"); }, drawn: "line" },
  { id: "right_arrow", get label() { return t("deliverables.ed.arrow"); }, drawn: "rightArrow" },
];

/**
 * Where an inserted shape goes: in the middle of the slide, sized to it as Google Slides' click-to-place does. A
 * rectangle a quarter of the slide wide and three tenths tall; an ellipse a circle a third of the slide tall; a line
 * three tenths wide and flat; an arrow a quarter wide and a sixth tall. Whole EMUs.
 */
export function shapeInsertBox(preset: ShapePreset, size: SlideSize): EmuBounds {
  const [fw, fh] =
    preset === "ellipse"
      ? [(size.h * 0.34) / size.w, 0.34]
      : preset === "line"
        ? [0.3, 0]
        : preset === "right_arrow"
          ? [0.25, 1 / 6]
          : [0.25, 0.3];
  const cx = Math.round(size.w * fw);
  const cy = Math.round(size.h * fh);
  return { x: Math.round((size.w - cx) / 2), y: Math.round((size.h - cy) / 2), cx, cy };
}

/** The engine's own room for a picture given no size (7.5 × 5 in, `crates/office`). */
export const SLIDE_IMAGE_MOST = { cx: 6_858_000, cy: 4_572_000 } as const;

/**
 * Where Insert › Image puts a picture of `px` pixels (Wave 5B): its pixels at 96 DPI, shrunk (proportions kept, never
 * grown) to the engine's 7.5 × 5 in or 62% × 72% of a smaller slide, then centred on the slide. Null for no pixels.
 */
export function slideImageBox(px: { width: number; height: number }, size: SlideSize): EmuBounds | null {
  const fit = { width: Math.min(Math.round(size.w * 0.62), SLIDE_IMAGE_MOST.cx), height: Math.min(Math.round(size.h * 0.72), SLIDE_IMAGE_MOST.cy) };
  const emu = imageFitEmu(px, fit);
  if (!emu) return null;
  const cx = emu.width_emu;
  const cy = emu.height_emu;
  return { x: Math.round((size.w - cx) / 2), y: Math.round((size.h - cy) / 2), cx, cy };
}

/** The shapes a stack has (positions run 0 to its count − 1). */
const stackCount = (slide: Pick<SlideSummary, "shapes">) => slide.shapes.reduce((m, s) => Math.max(m, s.shape_index + 1), 0);

/** Whether a shape at `index` can move `order` in its slide's stack: not forward from the top, nor back from the bottom. */
export function canReorder(slide: Pick<SlideSummary, "shapes">, index: number, order: ZOrder): boolean {
  const n = stackCount(slide);
  if (n < 2 || index < 0 || index >= n) return false;
  return order === "front" || order === "forward" ? index < n - 1 : index > 0;
}

/** Where a shape at `index` lands after a move in a stack of `count` (the engine's `pptx_reorder_shape`). */
export function reorderedIndex(index: number, count: number, order: ZOrder): number {
  const last = Math.max(0, count - 1);
  if (order === "front") return last;
  if (order === "back") return 0;
  return order === "forward" ? Math.min(index + 1, last) : Math.max(index - 1, 0);
}

/** Arrange › Order, as Google Slides says it, with its keys. */
export const Z_ORDERS: readonly { id: ZOrder; label: string; keys: string }[] = [
  { id: "front", get label() { return t("deliverables.ed.bringToFront"); }, keys: "mod+shift+ArrowUp" },
  { id: "forward", get label() { return t("deliverables.ed.bringForward"); }, keys: "mod+ArrowUp" },
  { id: "backward", get label() { return t("deliverables.ed.sendBackward"); }, keys: "mod+ArrowDown" },
  { id: "back", get label() { return t("deliverables.ed.sendToBack"); }, keys: "mod+shift+ArrowDown" },
];

/**
 * Whether the engine copies a shape itself (`pptx_duplicate_shape`): a plain shape, a picture or a connector with a
 * box of its own and not a placeholder (a title's or a body's: the engine refuses those, and the editor makes them
 * again as a text box, `canClip`).
 */
export function canEngineDuplicate(shape: Pick<ShapeSummary, "kind" | "placeholder" | "bounds"> | null | undefined): boolean {
  if (!shape || !DRAWN_KINDS.has(shape.kind) || shape.placeholder) return false;
  const b = shape.bounds;
  return !!b && b.cx >= 0 && b.cy >= 0 && b.cx + b.cy > 0;
}

/** How far a duplicate lands from its source: as the first paste would (`pasteBounds`), kept on the slide. */
export function duplicateOffset(b: EmuBounds, size: SlideSize): { dx: number; dy: number } {
  const at = pasteBounds(b, size, 1);
  return { dx: Math.round(at.x - b.x), dy: Math.round(at.y - b.y) };
}

/** The backgrounds Slide › Background offers: paper, soft tints and two darks, as a deck's own backgrounds run. */
export const BACKGROUND_SWATCHES: readonly string[] = ["FFFFFF", "F3F4F6", "E8EEF8", "E7F2EA", "FBF1DE", "F8E5E2", "1F2937", "000000"];

// ------------------------------------------------------------------------------------------------- pending run styles

/** A look's run-level parts: what lives on a text run (`rPr`), never on the paragraph or the shape. */
export const RUN_LOOK_KEYS = ["bold", "italic", "underline", "color", "size_pt", "font_family"] as const;

/**
 * Whether a shape holds its run styles back: a text frame with no text yet (a shape just inserted). Its paragraphs
 * have no run and no end-of-paragraph properties, so the engine has nowhere to write a font, a size or bold: they wait
 * for its first words and go in with them (`textCommitOps`).
 */
export const holdsRunStyle = (shape: Pick<ShapeSummary, "has_text_frame" | "text"> | null | undefined): boolean => !!shape && shape.has_text_frame && shape.text === "";

/** A look's run-level parts alone. */
export function runLook(look: ShapeLook): ShapeLook {
  const out: ShapeLook = {};
  for (const k of RUN_LOOK_KEYS) if (look[k] !== undefined) (out as Record<string, unknown>)[k] = look[k];
  return out;
}

/** A look without its run-level parts (fill, outline, alignment). */
export function paragraphLook(look: ShapeLook): ShapeLook {
  const out: ShapeLook = { ...look };
  for (const k of RUN_LOOK_KEYS) delete out[k];
  return out;
}

/** A style split into its run-level parts (`text`, `font_family`) and the rest (fill, outline, alignment); null for an empty part. */
export function splitRunStyle(style: ShapeStyle): { run: ShapeStyle | null; rest: ShapeStyle | null } {
  const run: ShapeStyle = {};
  const rest: ShapeStyle = { ...style };
  if (style.text) run.text = style.text;
  if (style.font_family) run.font_family = style.font_family;
  delete rest.text;
  delete rest.font_family;
  return { run: Object.keys(run).length ? run : null, rest: Object.keys(rest).length ? rest : null };
}

/**
 * A change as the engine takes it: words put in where no run touches (beside soft breaks alone) go in with the nearest
 * character before them, else after, and take its look. Null where the paragraph holds breaks alone.
 */
function besideRun(text: readonly string[], d: TextEdit): TextEdit | null {
  const noRun = (at: number) => at < 0 || at >= text.length || text[at] === "\u000b";
  if (d.start !== d.end || !noRun(d.start - 1) || !noRun(d.start)) return d;
  let at = d.start - 1;
  while (at >= 0 && noRun(at)) at--;
  if (at >= 0) {
    const kept = text.slice(at, d.start).join("");
    return { start: at, end: d.end, expect: kept, insert: kept + d.insert };
  }
  at = d.end;
  while (at < text.length && noRun(at)) at++;
  if (at >= text.length) return null;
  const kept = text.slice(d.end, at + 1).join("");
  return { start: d.start, end: at + 1, expect: kept, insert: d.insert + kept };
}

/**
 * A shape's new words as its paragraphs' own changes, every run round them kept; null where the engine has no such edit:
 * a paragraph added or taken away, or words for one with none (it has no run to take a look from).
 */
function paragraphEdits(before: string, after: string): (TextEdit & { paragraph: number })[] | null {
  // Split as the engine joins, on `\n` alone: a carriage return ending a paragraph is its own, which the box never shows.
  const was = before.split("\n").map((p) => p.replace(/\r$/, ""));
  const now = after.split("\n");
  if (was.length !== now.length) return null;
  const out: (TextEdit & { paragraph: number })[] = [];
  for (const [paragraph, text] of was.entries()) {
    const d = textDiff(text, now[paragraph]!);
    if (!d) continue;
    const edit = text ? besideRun([...text], d) : null;
    if (!edit) return null;
    out.push({ ...edit, paragraph });
  }
  return out;
}

/**
 * A text edit as one undo step: only the words that changed, so the rest keep their look; the shape's text whole where
 * that can't be said (`paragraphEdits`), every paragraph then in its first run's look. An empty shape's first words go in
 * with the run styles it held back (`pending`, run-level parts only), written onto the runs the words just made.
 */
export function textCommitOps(slideIndex: number, slideId: number, shape: ShapeSelector, before: string, after: string, pending?: ShapeLook | null): OfficePatch[] {
  const edits = before === after || before === "" ? null : paragraphEdits(before, after);
  if (edits)
    return edits.map((e) => ({ op: "pptx_replace_text_range" as const, slide_index: slideIndex, slide_id: slideId, shape, paragraph_index: e.paragraph, start: e.start, end: e.end, expect_text: e.expect, new_text: e.insert }));
  const ops = shapeTextOps(slideIndex, slideId, shape, before, after);
  if (!ops.length || before !== "" || !pending) return ops;
  const style = lookStyle(runLook(pending));
  return style ? [...ops, ...shapeStyleOps(slideIndex, slideId, shape, style)] : ops;
}

/**
 * Where a shape's held run styles are kept: its slide and its id alone, so a reorder (which moves its position) never
 * orphans them; by its position only while it has no id.
 */
export const pendingKeyOf = (slideId: number, shape: Pick<ShapeSummary, "shape_id" | "shape_index">) =>
  `${slideId}:${typeof shape.shape_id === "number" ? shape.shape_id : `i${shape.shape_index}`}`;

/**
 * The held run styles still owed, as the deck stands now: only those of a shape still on its slide and still empty. A
 * shape deleted or undone away takes its held look with it (a shape inserted later, even under the same id, starts
 * clean); one that has words has had them written. The same object when nothing goes.
 */
export function prunePending(pending: Readonly<Record<string, ShapeLook>>, slides: readonly Pick<SlideSummary, "slide_id" | "shapes">[]): Record<string, ShapeLook> {
  const keys = Object.keys(pending);
  if (!keys.length) return pending as Record<string, ShapeLook>;
  const live = new Set<string>();
  for (const s of slides) for (const sh of s.shapes) if (holdsRunStyle(sh)) live.add(pendingKeyOf(s.slide_id, sh));
  if (keys.every((k) => live.has(k))) return pending as Record<string, ShapeLook>;
  const out: Record<string, ShapeLook> = {};
  for (const k of keys) if (live.has(k)) out[k] = pending[k]!;
  return out;
}

/**
 * The run styles an empty shape's first words go in with: the look its empty paragraph already says (`endParaRPr`, a
 * PowerPoint or an agent's styled placeholder, read back by `seedLook`), and over it what was held here. PowerPoint
 * types new words in that look; the engine's new runs would drop it, so it is written with them. Undefined for a
 * shape with words, or when neither says anything run-level.
 */
export function heldLook(shape: (Pick<ShapeSummary, "has_text_frame" | "text"> & Partial<ReadBack>) | null | undefined, held?: ShapeLook | null): ShapeLook | undefined {
  if (!holdsRunStyle(shape)) return undefined;
  const out: ShapeLook = { ...runLook(seedLook(shape)), ...(held ? runLook(held) : {}) };
  return Object.keys(out).length ? out : undefined;
}

/**
 * The run styles a shape losing its last words (`after` is none) holds back for its next ones: its text's own, which its
 * empty paragraph would not say. Undefined while words are left, or when nothing run-level is known.
 */
export function emptiedLook(shape: Pick<ShapeSummary, "text"> & Partial<ReadBack>, after: string): ShapeLook | undefined {
  if (after !== "" || shape.text === "") return undefined;
  const out = runLook(seedLook(shape));
  return Object.keys(out).length ? out : undefined;
}

/** The run styles a pasted empty text shape holds back for its first words (its copy's), or null: it has words, or none. */
export function clipHeld(clip: Pick<ShapeClip, "text" | "look">): ShapeLook | null {
  if (clip.text !== "") return null;
  const run = runLook(clip.look);
  return Object.keys(run).length ? run : null;
}

// ------------------------------------------------------------------------------------------------- Iter 3B: many shapes

/** The box round every one of these (EMUs): what a group drags by and aligns against; null for none. */
export function selectionBox(boxes: readonly EmuBounds[]): EmuBounds | null {
  if (!boxes.length) return null;
  let x0 = Infinity;
  let y0 = Infinity;
  let x1 = -Infinity;
  let y1 = -Infinity;
  for (const b of boxes) {
    x0 = Math.min(x0, b.x);
    y0 = Math.min(y0, b.y);
    x1 = Math.max(x1, b.x + b.cx);
    y1 = Math.max(y1, b.y + b.cy);
  }
  return { x: x0, y: y0, cx: x1 - x0, cy: y1 - y0 };
}

/** The same box round boxes in % of the slide (the canvas's own), for the frame drawn round a group. */
export function selectionHitBox(boxes: readonly HitBox[]): HitBox | null {
  const b = selectionBox(boxes.map((h) => ({ x: h.left, y: h.top, cx: h.width, cy: h.height })));
  const r = (v: number) => Math.round(v * 1000) / 1000;
  return b ? { left: r(b.x), top: r(b.y), width: r(b.cx), height: r(b.cy) } : null;
}

/**
 * Arrange › Align with two shapes or more: each one's edge (or centre) against the box round them all, as Google Slides
 * and PowerPoint align a selection; in the order given. One shape aligns on its slide instead (`alignOnSlide`).
 */
export function alignSelection(boxes: readonly EmuBounds[], how: SlideAlign): EmuBounds[] {
  const box = selectionBox(boxes);
  if (!box) return [];
  return boxes.map((b) => {
    switch (how) {
      case "left":
        return { ...b, x: box.x };
      case "center":
        return { ...b, x: Math.round(box.x + (box.cx - b.cx) / 2) };
      case "right":
        return { ...b, x: box.x + box.cx - b.cx };
      case "top":
        return { ...b, y: box.y };
      case "middle":
        return { ...b, y: Math.round(box.y + (box.cy - b.cy) / 2) };
      case "bottom":
        return { ...b, y: box.y + box.cy - b.cy };
    }
  });
}

/** The fewest shapes Distribute spaces out: the two outer ones stay, so it needs one between them. */
export const MIN_DISTRIBUTE = 3;
export type DistributeAxis = "horizontal" | "vertical";

/**
 * Arrange › Distribute: the shapes between the two outer ones (by centre along the axis) moved so every gap between
 * neighbours is the same; the outer two stay. In the order given; unchanged with fewer than `MIN_DISTRIBUTE`.
 */
export function distributeSelection(boxes: readonly EmuBounds[], axis: DistributeAxis): EmuBounds[] {
  if (boxes.length < MIN_DISTRIBUTE) return boxes.map((b) => ({ ...b }));
  const h = axis === "horizontal";
  const pos = (b: EmuBounds) => (h ? b.x : b.y);
  const len = (b: EmuBounds) => (h ? b.cx : b.cy);
  const order = boxes.map((b, i) => ({ b, i })).sort((a, z) => pos(a.b) + len(a.b) / 2 - (pos(z.b) + len(z.b) / 2) || a.i - z.i);
  const first = order[0]!.b;
  const last = order[order.length - 1]!.b;
  const span = pos(last) + len(last) - pos(first);
  const sum = order.reduce((m, o) => m + len(o.b), 0);
  const gap = (span - sum) / (order.length - 1);
  const out: EmuBounds[] = boxes.map((b) => ({ ...b }));
  let at = pos(first);
  order.forEach((o, k) => {
    const v = k === 0 ? pos(first) : k === order.length - 1 ? pos(last) : Math.round(at);
    out[o.i] = h ? { ...o.b, x: v } : { ...o.b, y: v };
    at += len(o.b) + gap;
  });
  return out;
}

/** Whether every box already stands where `next` puts it (the menu item has nothing to do). */
export function sameBoxes(now: readonly EmuBounds[], next: readonly EmuBounds[]): boolean {
  return now.length === next.length && now.every((b, i) => sameBounds(b, next[i]));
}

/** Two boxes in % share any of the slide (touching edges do not). */
export function boxesMeet(a: HitBox, b: HitBox): boolean {
  return a.left < b.left + b.width && b.left < a.left + a.width && a.top < b.top + b.height && b.top < a.top + a.height;
}

/** The box a drag on the empty slide draws (in %, kept on the slide) between where it began and where it is. */
export function marqueeBox(a: { x: number; y: number }, b: { x: number; y: number }): HitBox {
  const r = (v: number) => Math.round(clamp(v) * 1000) / 1000;
  const left = r(Math.min(a.x, b.x));
  const top = r(Math.min(a.y, b.y));
  return { left, top, width: r(Math.max(a.x, b.x)) - left, height: r(Math.max(a.y, b.y)) - top };
}

/** The keys of the shapes a marquee touches, in the canvas's order. */
export function marqueeHits(box: HitBox, shapes: readonly { key: string; box: HitBox }[]): string[] {
  return shapes.filter((h) => boxesMeet(box, h.box)).map((h) => h.key);
}

// ------------------------------------------------------------------------------------------------- Iter 3B: find

/** One place a search finds, as the engine counts it: a paragraph of a shape's text, in characters (code points). */
export interface DeckMatch {
  slideId: number;
  slideIndex: number;
  shape: Pick<ShapeSummary, "shape_id" | "shape_index">;
  /** The shape's key on the canvas (`shapeKeyOf`). */
  key: string;
  paragraphIndex: number;
  start: number;
  end: number;
  /** The words as the deck has them (their own case). */
  matchText: string;
}

/** The most matches a search counts. */
export const DECK_FIND_MOST = 1000;

/** A character in lower case when that keeps it one character (so every offset stays the engine's). */
const foldChar = (ch: string) => {
  const low = ch.toLowerCase();
  return [...low].length === 1 ? low : ch;
};

/**
 * Every place `query` is in the deck: slide by slide, shape by shape in its stack, paragraph by paragraph (a shape's
 * text split at its newlines, as the engine joins them), left to right and never overlapping. Case aside unless
 * `matchCase`. Offsets are code points, as `pptx_replace_text_range` counts them.
 */
export function deckMatches(slides: readonly Pick<SlideSummary, "slide_id" | "slide_index" | "shapes">[], query: string, matchCase = false, most = DECK_FIND_MOST): DeckMatch[] {
  const q = [...query].map((c) => (matchCase ? c : foldChar(c)));
  const out: DeckMatch[] = [];
  if (!q.length) return out;
  for (const s of slides) {
    for (const sh of s.shapes) {
      if (!sh.has_text_frame || !sh.text) continue;
      // Split as the engine joins (on `\n` alone): a carriage return inside a run is a character of its paragraph.
      sh.text
        .split("\n")
        .forEach((para, paragraphIndex) => {
          const chars = [...para];
          const hay = matchCase ? chars : chars.map(foldChar);
          // A field's words (`a:fld`: a slide number, a date) are never replaced: a match reaching into one is passed by.
          const fields = (sh.field_spans ?? []).filter((f) => f.paragraph_index === paragraphIndex);
          for (let i = 0; i + q.length <= hay.length && out.length < most; ) {
            let k = 0;
            while (k < q.length && hay[i + k] === q[k]) k++;
            if (k < q.length || fields.some((f) => touchesField(f, i, i + q.length))) {
              i++;
              continue;
            }
            out.push({ slideId: s.slide_id, slideIndex: s.slide_index, shape: { shape_id: sh.shape_id ?? null, shape_index: sh.shape_index }, key: shapeKeyOf(s.slide_id, sh), paragraphIndex, start: i, end: i + q.length, matchText: chars.slice(i, i + q.length).join("") });
            i += q.length;
          }
        });
      if (out.length >= most) return out;
    }
  }
  return out;
}

/**
 * Whether `start..end` of a paragraph reaches into a field as `pptx_replace_text_range` refuses it: overlapping a field's
 * words, or holding an empty field strictly inside (one at either end of the range is beside it, and allowed).
 */
export function touchesField(field: Pick<FieldSpan, "start" | "end">, start: number, end: number): boolean {
  if (field.start === field.end) return start < field.start && field.start < end;
  return start < field.end && end > field.start;
}

/**
 * Where Replace goes on after one match is replaced: the first match (of the deck as it stands now) at or after the end
 * of the words just written, in reading order (slide, shape, paragraph, offset); round to the first past the last. A
 * replacement that holds the search's own words is never found again in place.
 */
export function matchAfter(matches: readonly Pick<DeckMatch, "slideIndex" | "shape" | "paragraphIndex" | "start">[], at: Pick<DeckMatch, "slideIndex" | "shape" | "paragraphIndex" | "start">, written: string): number {
  const end = at.start + [...written].length;
  const before = (m: (typeof matches)[number]) =>
    m.slideIndex - at.slideIndex || m.shape.shape_index - at.shape.shape_index || m.paragraphIndex - at.paragraphIndex || m.start - end;
  const i = matches.findIndex((m) => before(m) >= 0);
  return i < 0 ? 0 : i;
}

/** The counter a search shows: `3 / 12`; `0 / 0` when nothing matches; nothing before a word is typed. */
export function findCounter(at: number, total: number, query: string): string {
  if (!query) return "";
  return total ? `${Math.min(Math.max(at, 0), total - 1) + 1} / ${total >= DECK_FIND_MOST ? `${DECK_FIND_MOST}+` : total}` : "0 / 0";
}

/** The next (or previous) match from `at`, round from the last to the first. */
export function findStep(at: number, total: number, by: -1 | 1): number {
  if (total <= 0) return 0;
  return (((at + by) % total) + total) % total;
}

/** Where a new search starts: the first match on the slide in view or after it, else the first. */
export function firstMatchFrom(matches: readonly Pick<DeckMatch, "slideIndex">[], slideIndex: number): number {
  const i = matches.findIndex((m) => m.slideIndex >= slideIndex);
  return i < 0 ? 0 : i;
}

/**
 * Replace (one match) and Replace all, as one undo step: a `pptx_replace_text_range` each, every shape's own run
 * formatting kept. In one paragraph the later matches go first (descending `start`), so an earlier replacement never
 * moves the offsets of one still to come. A line break typed in the replacement becomes the paragraph's own soft break.
 */
export function replaceOps(matches: readonly DeckMatch[], replacement: string): OfficePatch[] {
  const text = replacement.replace(/\r\n?|\n/g, "\u000b");
  const order = [...matches].sort((a, b) => a.slideIndex - b.slideIndex || a.shape.shape_index - b.shape.shape_index || a.paragraphIndex - b.paragraphIndex || b.start - a.start);
  return order
    .filter((m) => m.matchText !== text)
    .map((m) => ({
      op: "pptx_replace_text_range" as const,
      slide_index: m.slideIndex,
      slide_id: m.slideId,
      shape: shapeById(m.shape.shape_id, m.shape.shape_index),
      paragraph_index: m.paragraphIndex,
      start: m.start,
      end: m.end,
      expect_text: m.matchText,
      new_text: text,
    }));
}

// ------------------------------------------------------------------------------------------------- Iter 3B: layouts

export type SlideLayout = "blank" | "title" | "title-body" | "two-columns" | "section";

/** Slide › New slide and the filmstrip's New slide menu, as Google Slides names them; `+` alone makes the first one marked. */
export const SLIDE_LAYOUTS: readonly { id: SlideLayout; label: string }[] = [
  { id: "title-body", get label() { return t("deliverables.ed.titleAndBody"); } },
  { id: "title", get label() { return t("deliverables.ed.titleSlide"); } },
  { id: "section", get label() { return t("deliverables.ed.sectionHeader"); } },
  { id: "two-columns", get label() { return t("deliverables.ed.twoColumns"); } },
  { id: "blank", get label() { return t("deliverables.ed.blank"); } },
];
export const DEFAULT_LAYOUT: SlideLayout = "title-body";
export const isSlideLayout = (v: unknown): v is SlideLayout => SLIDE_LAYOUTS.some((l) => l.id === v);

/** A layout's text box: where it sits (fractions of the slide), its words, its size (pt on a 7.5" tall slide), its alignment. */
export interface LayoutBox {
  x: number;
  y: number;
  w: number;
  h: number;
  text: string;
  pt: number;
  align?: ParagraphAlignment;
}

/** Each layout's placeholders, proportioned to the slide as Google Slides' own sit. */
export function layoutBoxes(layout: SlideLayout): LayoutBox[] {
  const title = { x: 0.06, y: 0.07, w: 0.88, h: 0.15, text: "Title", pt: 32 };
  switch (layout) {
    case "blank":
      return [];
    case "title":
      return [
        { x: 0.08, y: 0.3, w: 0.84, h: 0.22, text: "Title", pt: 44, align: "center" },
        { x: 0.08, y: 0.55, w: 0.84, h: 0.12, text: "Subtitle", pt: 24, align: "center" },
      ];
    case "title-body":
      return [title, { x: 0.06, y: 0.26, w: 0.88, h: 0.64, text: "Text", pt: 20 }];
    case "two-columns":
      return [title, { x: 0.06, y: 0.26, w: 0.425, h: 0.64, text: "Text", pt: 18 }, { x: 0.515, y: 0.26, w: 0.425, h: 0.64, text: "Text", pt: 18 }];
    case "section":
      return [{ x: 0.08, y: 0.4, w: 0.84, h: 0.18, text: "Section title", pt: 36 }];
  }
}

/**
 * Deletes of these shapes of one slide, as one batch the engine takes: connectors first (one still on the slide holds
 * the shape it is attached to), then the rest, each from the top of the stack down. A shape is named by its id, or by
 * its position as it stands after the deletes before it when it has none.
 */
export function deleteShapesOps(slideIndex: number, slideId: number | undefined, all: readonly Pick<ShapeSummary, "kind" | "shape_id" | "shape_index">[], doomed: readonly Pick<ShapeSummary, "kind" | "shape_id" | "shape_index">[]): OfficePatch[] {
  const left = [...all].sort((a, b) => a.shape_index - b.shape_index);
  const gone = new Set(doomed.map((sh) => left.find((x) => x.shape_index === sh.shape_index)).filter((x): x is (typeof left)[number] => !!x));
  const byTop = (a: (typeof left)[number], b: (typeof left)[number]) => b.shape_index - a.shape_index;
  const order = [...[...gone].filter((sh) => sh.kind === "connector").sort(byTop), ...[...gone].filter((sh) => sh.kind !== "connector").sort(byTop)];
  return order.map((sh) => {
    const at = left.indexOf(sh);
    left.splice(at, 1);
    return { op: "pptx_delete_shape" as const, slide_index: slideIndex, ...(slideId === undefined ? {} : { slide_id: slideId }), shape: typeof sh.shape_id === "number" ? { id: sh.shape_id } : { index: at } };
  });
}

/**
 * A new slide in a layout, as one undo step: an empty slide (`pptx_add_slide`, on the deck's blank layout, so no slide
 * in the deck is copied and none can keep it from being made) put at `position`, then the layout's text boxes, each
 * sized and aligned.
 */
export function layoutSlideOps(position: number, layout: SlideLayout, size: SlideSize, rtl?: boolean): OfficePatch[] {
  const ops: OfficePatch[] = [{ op: "pptx_add_slide", position }];
  const scale = size.h / DEFAULT_SLIDE_H;
  layoutBoxes(layout).forEach((b, k) => {
    ops.push({ op: "pptx_add_text_box", slide_index: position, x: Math.round(size.w * b.x), y: Math.round(size.h * b.y), cx: Math.round(size.w * b.w), cy: Math.round(size.h * b.h), text: b.text, ...(rtl === undefined ? {} : { rtl }) });
    const style: ShapeStyle = { text: { size_pt: Math.max(MIN_FONT_PT, Math.round(b.pt * scale)) } };
    if (b.align) style.alignment = b.align;
    ops.push({ op: "pptx_set_shape_style", slide_index: position, shape: { index: k }, style });
  });
  return ops;
}

/**
 * Why New slide is off when the reason is its own: the engine adds no slide to this file. Null otherwise: on (or waiting
 * on an edit in flight), or a file not editable here at all, which the surface's trail already says for every tool.
 * In the surface's voice (`refusalWords.ts`), never the engine's.
 */
export function newSlideOff(mayEdit: boolean, operations: readonly string[] | undefined): string | null {
  if (!mayEdit) return null;
  return operations?.includes("pptx_add_slide") ? null : t("deliverables.ed.cantAddHere");
}
