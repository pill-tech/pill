// What a picture is like and so how its tile hangs it, and what a recording's wave looks like: worked out from a
// thumbnail's points and from samples. Pure.

/** A tile's shape. */
export const TILE_RATIO = 4 / 3;

const lum = (r: number, g: number, b: number): number => 0.2126 * r + 0.7152 * g + 0.0722 * b;

/** What a picture is like, read off a thumbnail of it: how clear, how light, what stands round its edge, where it is. */
export interface Look {
  clear: boolean;
  /** The middle lightness of what is drawn, 0 to 255, and how far from it the rest strays. */
  light: number;
  spread: number;
  /** Its edge's colour, when all round it is one. */
  edge: [number, number, number] | null;
  /** The part of it that is drawn, as fractions: a clear margin is not part of the artwork. */
  box: { x: number; y: number; w: number; h: number };
}

/** Pure: `px` is RGBA, `w * h` of it. */
export function lookOf(px: Uint8ClampedArray, w: number, h: number): Look {
  let [seen, seeThrough, sum, squares] = [0, 0, 0, 0];
  let [x0, y0, x1, y1] = [w, h, -1, -1];
  const rim: [number, number, number][] = [];
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const i = (y * w + x) * 4;
      const a = px[i + 3]!;
      if (a < 250) seeThrough++;
      if (x === 0 || y === 0 || x === w - 1 || y === h - 1) rim.push(a < 250 ? [NaN, 0, 0] : [px[i]!, px[i + 1]!, px[i + 2]!]);
      if (a < 24) continue;
      const l = lum(px[i]!, px[i + 1]!, px[i + 2]!);
      seen++;
      sum += l;
      squares += l * l;
      if (x < x0) x0 = x;
      if (x > x1) x1 = x;
      if (y < y0) y0 = y;
      if (y > y1) y1 = y;
    }
  const light = seen ? sum / seen : 128;
  const mean = [0, 1, 2].map((k) => rim.reduce((t, c) => t + c[k]!, 0) / Math.max(1, rim.length)) as [number, number, number];
  const strays = rim.filter((c) => Math.max(...c.map((v, k) => Math.abs(v - mean[k]!))) > 14).length;
  const clear = seeThrough > w * h * 0.02;
  return {
    clear,
    light,
    spread: seen ? Math.sqrt(Math.max(0, squares / seen - light * light)) : 0,
    edge: !clear && !Number.isNaN(mean[0]) && strays <= rim.length * 0.04 ? (mean.map(Math.round) as [number, number, number]) : null,
    box: x1 < 0 ? { x: 0, y: 0, w: 1, h: 1 } : { x: Math.max(0, x0 - 1) / w, y: Math.max(0, y0 - 1) / h, w: Math.min(w, x1 - x0 + 3) / w, h: Math.min(h, y1 - y0 + 3) / h },
  };
}

/**
 * How a picture is hung. Its shape near the tile's: edge to edge. One plain colour all round it: whole, on that colour,
 * so its edge is not seen. A clear ground: the artwork alone, on whichever mat it stands out from. Anything else whole,
 * on the tile's own ground.
 */
export function hangOf(w: number, h: number, look: Look | null): { fit: "cover" | "mat"; mat: string } {
  const r = w / Math.max(1, h);
  if (look?.clear) return { fit: "mat", mat: look.spread > 62 ? "" : look.light < 96 ? "paper" : look.light > 168 ? "ink" : "" };
  const lost = 1 - Math.min(r, TILE_RATIO) / Math.max(r, TILE_RATIO);
  if (lost <= 0.26 || (lost <= 0.36 && !look?.edge)) return { fit: "cover", mat: "" };
  return { fit: "mat", mat: look?.edge ? `rgb(${look.edge.join(" ")})` : "" };
}

/** Whether a picture's edge is so dark, or so pale, that on a page of the same tone it would have no edge at all. */
export function edgeOf(look: Look | null): "" | "ink" | "paper" {
  if (!look?.edge) return "";
  const l = lum(...look.edge);
  return l < 34 ? "ink" : l > 228 ? "paper" : "";
}

/** The bars a recording is drawn in. */
export const BARS = 44;

/**
 * A recording's shape in `bars`: how loud each stretch of it is on the whole, not its one loudest moment (a minute of
 * talk has one of those in every second, and would be drawn as a comb). The loudest stretch reaches the top and the
 * quietest is near nothing, however low it was recorded. Pure.
 */
export function shapeOf(samples: ArrayLike<number>, bars = BARS): number[] {
  const per = samples.length / bars;
  const loud = Array.from({ length: bars }, (_, b) => {
    const [from, to] = [Math.floor(b * per), Math.min(samples.length, Math.floor((b + 1) * per))];
    const step = Math.max(1, Math.floor((to - from) / 4_096));
    let [sum, n] = [0, 0];
    for (let i = from; i < to; i += step) (sum += samples[i]! * samples[i]!), n++;
    return n ? Math.sqrt(sum / n) : 0;
  });
  const top = Math.max(...loud, 0);
  if (top < 0.0005) return loud.map(() => 0);
  // Counted from a little under the quietest, so what differs is what is seen; a steady tone stays a steady band.
  const floor = Math.min(...loud) * 0.7;
  return loud.map((v) => Math.pow((v - floor) / (top - floor), 0.85));
}
