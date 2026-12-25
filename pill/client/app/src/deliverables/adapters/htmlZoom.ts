// The steps, bounds and keys of a web page's zoom in its Preview (`CodeAndDocsAdapter`). How a zoom draws the page's frame
// is the view's own (`viz/zoomFit.ts`). Pure, no page.

export const HTML_ZOOM_LEAST = 0.5;
export const HTML_ZOOM_MOST = 4;
/** One press of a step, in or out. */
export const HTML_ZOOM_STEP = 1.25;
/** This near to 100%, a zoom is 100%: a pinch back lands on the page as it was, its text drawn unscaled. */
const NEAR_ONE = 0.015;

/** A zoom within its bounds. One that is no number is 100%. */
export function htmlZoomOf(z: number): number {
  if (!Number.isFinite(z)) return 1;
  const held = Math.min(HTML_ZOOM_MOST, Math.max(HTML_ZOOM_LEAST, z));
  return Math.abs(held - 1) < NEAR_ONE ? 1 : held;
}

/** The zoom one step in (`1`) or out (`-1`): never past 100% without stopping on it, whatever a pinch left it at. */
export function htmlZoomStep(z: number, way: 1 | -1): number {
  const next = way > 0 ? z * HTML_ZOOM_STEP : z / HTML_ZOOM_STEP;
  return htmlZoomOf((z < 1 && next > 1) || (z > 1 && next < 1) ? 1 : next);
}

/** A key's zoom from `z` (`+` and `=` in, `-` out, `0` back to 100%), or null for any other key. */
export function htmlZoomKey(key: string, z: number): number | null {
  if (key === "+" || key === "=") return htmlZoomStep(z, 1);
  if (key === "-") return htmlZoomStep(z, -1);
  return key === "0" ? 1 : null;
}
