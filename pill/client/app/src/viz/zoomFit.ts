// A view drawn larger or smaller than it fits its room (`HtmlViewHost.zoom`, a file's own zoom): from how it is fitted
// (`HtmlView` `fitTo`), the frame's width and its scale, and how wide that is drawn. The page is never told: its frame is
// the same one, only its box and its scale change, so nothing in it is loaded again. Pure, no page.
//
//   - larger, the page keeps the width it was laid out at, and what is wider than the room is panned to;
//   - smaller, it is laid out wider, so more of it shows and it still fills the room. A phone on its stage (`staged`)
//     keeps a phone's width either way: that width is what was picked, and it has the stage beside it.
//
// What is wider than the room is panned to, and a room that changes (Expand, Back, a sidebar) keeps the middle of the
// view on the same part of the page: a share of it (`middleOf`, `panTo`), never the pixels it was panned by.
//
// Down the page is always the frame's own scroll: it is as tall as the room over its scale, so drawn it is the room's
// height exactly, and there is one bar down the page, never two.

export interface ViewFit {
  /** The width the page is laid out at; 0: the room's own. */
  width: number;
  scale: number;
}

export interface ZoomedFit {
  /** The width the page is laid out at (px). */
  width: number;
  scale: number;
  /** How wide it is drawn (px). */
  drawn: number;
  /**
   * What holds it, as CSS: a share of the room wherever the page fills it, never pixels. The room is wider the moment a
   * file is Expanded, and measured a frame later: held at the old one's pixels for that frame, the page had nowhere to
   * be panned to, and its place was lost. A phone on its stage is its own width whatever the room is.
   */
  hold: string;
}

/** `fit` in a room `room` px wide, zoomed by `z`; null at 100% or before the room is measured: drawn as it is fitted. */
export function zoomFit(fit: ViewFit, room: number, z: number, staged: boolean): ZoomedFit | null {
  if (!(room > 0) || !(z > 0) || !Number.isFinite(z) || z === 1) return null;
  const own = fit.width || room;
  const width = z < 1 && !staged ? own / z : own;
  const scale = fit.scale * z;
  const drawn = width * scale;
  return { width, scale, drawn, hold: staged ? `${drawn}px` : `${Math.max(1, z) * 100}%` };
}

/** Where the middle of a view `view` px wide, panned by `left`, falls on the `all` px it pans: a share, 0 to 1. */
export function middleOf(left: number, view: number, all: number): number {
  return all > 0 ? Math.min(1, Math.max(0, (left + view / 2) / all)) : 0.5;
}

/** The pan that puts the share `middle` of `all` px in the middle of a view `view` px wide, never past either end. */
export function panTo(middle: number, view: number, all: number): number {
  return Math.min(Math.max(0, all - view), Math.max(0, middle * all - view / 2));
}
