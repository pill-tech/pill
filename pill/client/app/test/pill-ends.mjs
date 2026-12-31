// Whether a control is a pill as it is painted, never as its box says. A finger's taller target keeps a clear border
// round its face (`background-clip: padding-box`), and the browser takes that border off a corner's two radii, each by
// its own side: 999px on a 44px target with 6px clear above and below, and none beside, paints ends 22px wide and 16px
// tall, an egg's (itm_01MB4BWC3YCSZNSX01MMVFN5QC). Its `border-radius` alone cannot tell one from the other.

/**
 * In the page, of an element: its face (what is painted: `w`, `h`), and how far `off` a pill's its ends are, in px: of
 * its four corners, the most one's two radii differ by, or are from half the face's shorter side. 0 is a half circle.
 */
export const ENDS = `((e) => {
  const s = getComputedStyle(e), b = e.getBoundingClientRect(), px = (v) => parseFloat(v) || 0;
  const [t, r, d, l] = ['Top', 'Right', 'Bottom', 'Left'].map((k) => (s.backgroundClip === 'padding-box' ? px(s['border' + k + 'Width']) : 0));
  const said = ['TopLeft', 'TopRight', 'BottomRight', 'BottomLeft'].map((k) => { const v = s['border' + k + 'Radius'].split(' '); return [px(v[0]), px(v[1] ?? v[0])]; });
  // Radii too long for a side are all made shorter by one share, as the browser does.
  const fit = Math.min(1, ...[[b.width, 0, 1, 0], [b.height, 1, 2, 1], [b.width, 2, 3, 0], [b.height, 3, 0, 1]].map(([side, i, j, way]) => side / (said[i][way] + said[j][way] || 1)));
  const inner = said.map(([x, y], i) => [x * fit - [l, r, r, l][i], y * fit - [t, t, d, d][i]].map((n) => Math.max(0, n)));
  const w = b.width - l - r, h = b.height - t - d, half = Math.min(w, h) / 2;
  return { w, h, radii: inner.map((c) => c.map((n) => Math.round(n * 100) / 100).join(' / ')), off: Math.max(...inner.flatMap(([x, y]) => [Math.abs(x - y), Math.abs(x - half), Math.abs(y - half)])) };
})`;
/** The most an end may be off by: a pixel's rounding, never an egg's 6px (or Done's 2px with a mouse). */
export const ROUND = 0.5;
