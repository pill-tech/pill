// `window.pill.charts`: the charts a Page draws, with no colour of its own. A chart takes no colour at all, only
// `emphasis: 'primary' | 'muted'`; at most three series, told apart by tone and dash and named where they end (no
// legend). Bar, stacked bar, line and sparkline; nothing round, nothing filled under a line. Hover, a tap or the arrow
// keys move a readout line above the plot, never a floating tip. SVG by default, Canvas (`renderer: 'canvas'`) for
// many points.
//
// `makeCharts` runs inside the Page's frame (serialized into its bootstrap), so it names nothing outside itself:
// every helper lives inside it. The same function runs in the tests. A Page gets only the drawing calls (`Charts`):
// every one of them checks the spec it is given. The checked shape, the layout and the canvas painter take values no
// Page may choose (a tone, a dash, a colour map), so they are reachable only through `makeCharts(true).internals`,
// which the frame never asks for.

export type ChartType = "bar" | "stacked-bar" | "line" | "sparkline";
export type Emphasis = "primary" | "muted";

export interface SeriesSpec {
  name: string;
  values: (number | null)[];
  emphasis?: Emphasis;
}

export interface ChartSpec {
  type?: ChartType;
  labels?: string[];
  series: SeriesSpec[];
  renderer?: "svg" | "canvas";
  height?: number;
  /** Said after each value in the readout (`ms`, `%`, ` USD`). */
  unit?: string;
  decimals?: number;
  /** A number the value axis always reaches, such as 0: a line of 5, 6, 7 then stands on zero. */
  from?: number | null;
  /** The index of the first period still in progress (today). A line is dashed from the point before it on and ends
   *  in an open ring; a bar is tinted, with a dashed edge. */
  partialFrom?: number | null;
  /** The chart's accessible name. */
  label?: string;
}

export type Tone = "text" | "text-2" | "rule" | "ground";

export type Prim =
  | { k: "line"; x1: number; y1: number; x2: number; y2: number; tone: Tone; dash?: string }
  | { k: "rect"; x: number; y: number; w: number; h: number; tone: Tone; hollow?: boolean; dash?: string; wash?: boolean }
  | { k: "path"; pts: [number, number][]; tone: Tone; dash: string; width: number }
  | { k: "dot"; x: number; y: number; r: number; tone: Tone; /** An open ring, its line this wide. */ ring?: number }
  | { k: "text"; x: number; y: number; text: string; tone: Tone; anchor: "start" | "middle" | "end"; label?: boolean };

export interface Normal {
  type: ChartType;
  labels: string[];
  series: { name: string; values: (number | null)[]; tone: Tone; dash: string; hollow: boolean }[];
  renderer: "svg" | "canvas";
  height: number;
  unit: string;
  decimals: number | null;
  from: number | null;
  partialFrom: number | null;
  label: string;
}

export interface Layout {
  prims: Prim[];
  xs: number[];
  plot: { x: number; y: number; w: number; h: number };
}

export interface ChartHandle {
  update(spec: ChartSpec): void;
  select(index: number | null): void;
  destroy(): void;
}

export interface Readout {
  label: string;
  items: { name: string; value: string }[];
}

/** What a Page gets as `window.pill.charts`: every call checks the spec it is given. */
export interface Charts {
  bar(el: Element, spec: ChartSpec): ChartHandle;
  stackedBar(el: Element, spec: ChartSpec): ChartHandle;
  line(el: Element, spec: ChartSpec): ChartHandle;
  sparkline(el: Element, spec: ChartSpec): ChartHandle;
  render(el: Element, spec: ChartSpec): ChartHandle;
  readout(spec: ChartSpec, at?: number | null): Readout;
  format(v: number | null | undefined, decimals?: number | null): string;
  readonly MAX_SERIES: number;
}

/** The pieces under the drawing calls, for the tests: never on `window.pill.charts`. */
export interface ChartInternals {
  check(spec: ChartSpec): Normal;
  /** `whole`: gridlines at whole numbers only (default false). */
  ticks(lo: number, hi: number, whole?: boolean): { lo: number; hi: number; ticks: number[]; decimals: number };
  layout(n: Normal, w: number, h: number, at?: number | null): Layout;
  svg(n: Normal, w?: number, h?: number, at?: number | null): string;
  drawCanvas(ctx: CanvasRenderingContext2D, n: Normal, w: number, h: number, colors: Record<Tone, string>, at?: number | null): void;
  readout(n: Normal, at?: number | null): Readout;
}

/** The most gridlines an axis draws, however its numbers fall. */
export const MAX_TICKS = 32;

/** What a chart says itself, and the fonts a canvas draws in (it cannot read `var()`). */
export interface ChartWords {
  stackedBar: string;
  bar: string;
  line: string;
  sparkline: string;
  sans: string;
  mono: string;
}

/** `words`: the app's own, in its language (`frameWords.ts`); any left out is said in English. */
export function makeCharts(internals?: false, words?: Partial<ChartWords> | null): Charts;
export function makeCharts(internals: true, words?: Partial<ChartWords> | null): Charts & { readonly internals: ChartInternals };
export function makeCharts(internals?: boolean, words?: Partial<ChartWords> | null): Charts | (Charts & { readonly internals: ChartInternals }) {
  const W: ChartWords = { stackedBar: "Stacked bar chart", bar: "Bar chart", line: "Line chart", sparkline: "Sparkline", sans: "ui-sans-serif, sans-serif", mono: "ui-monospace, monospace", ...words };
  const MAX_SERIES = 3;
  const MOST_TICKS = 32;
  const TYPES = ["bar", "stacked-bar", "line", "sparkline"];
  const ROUND = /^(pie|donut|doughnut|gauge|area|radar|polar|radial|ring|funnel|treemap|sunburst)/i;
  const COLOUR_KEYS = ["color", "colors", "colour", "colours", "fill", "fills", "stroke", "strokes", "palette", "theme", "background", "backgroundColor", "borderColor", "style", "gradient"];
  const DASHES = ["", "6 4", "2 3"];
  // The same three where the period is still in progress: each its own line with the gaps opened up, so it reads as
  // unfinished beside its own finished stretch and is still told from the other two (round ends add 2 to a dash).
  const PARTIAL = ["3 5", "6 8", "0.1 5"];
  // How much of its tone fills a bar in progress, and the open ring a line in progress ends in.
  const WASH = 0.3;
  const RING = { r: 2.5, width: 1.5 };
  const MINUS = "−";
  const LABEL_FONT = '500 11px "Instrument Sans"';
  const fail = (why: string): never => {
    throw new Error(`pill.charts: ${why}`);
  };

  const format = (v: number | null | undefined, decimals?: number | null): string => {
    if (v === null || v === undefined || !Number.isFinite(v)) return "–";
    const d = decimals === null || decimals === undefined ? (Math.abs(v) >= 100 || Number.isInteger(v) ? 0 : Math.abs(v) >= 1 ? 2 : 3) : decimals;
    const s = Math.abs(v).toLocaleString("en-US", { minimumFractionDigits: decimals === null || decimals === undefined ? 0 : d, maximumFractionDigits: d });
    return v < 0 && s.replace(/[0.,]/g, "") !== "" ? MINUS + s : s;
  };

  const banned = (o: unknown, at: string): void => {
    if (!o || typeof o !== "object") return;
    if (Array.isArray(o)) return o.forEach((x, i) => banned(x, `${at}[${i}]`));
    for (const k of Object.keys(o)) {
      if (COLOUR_KEYS.includes(k)) fail(`charts take no colour (\`${at}${at ? "." : ""}${k}\`). Use \`emphasis: 'primary' | 'muted'\`; tone and dash are the kit's`);
      if (k !== "values" && k !== "labels") banned((o as Record<string, unknown>)[k], `${at}${at ? "." : ""}${k}`);
    }
  };

  const check = (spec: ChartSpec): Normal => {
    if (!spec || typeof spec !== "object") fail("a chart needs a spec: { type, labels, series }");
    banned(spec, "");
    const type = (spec.type ?? "bar") as string;
    if (ROUND.test(type)) fail(`no \`${type}\` charts: use \`bar\` or \`stacked-bar\` for parts of a whole, \`line\` for change over time`);
    if (!TYPES.includes(type)) fail(`\`type\` is one of ${TYPES.join(", ")}`);
    const series = spec.series;
    if (!Array.isArray(series) || series.length === 0) fail("a chart needs at least one series");
    if (series.length > MAX_SERIES) fail(`at most ${MAX_SERIES} series (this one has ${series.length}): split it into more charts, or sum the rest into one`);
    if (type === "sparkline" && series.length !== 1) fail("a sparkline draws one series");
    const len = series[0] && Array.isArray(series[0].values) ? series[0].values.length : 0;
    const labels = spec.labels === undefined ? Array.from({ length: len }, (_, i) => String(i + 1)) : spec.labels;
    if (!Array.isArray(labels)) fail("`labels` is a list of strings");
    const out: Normal["series"] = series.map((s, i) => {
      if (!s || typeof s !== "object") fail(`series ${i + 1} is { name, values }`);
      if (typeof s.name !== "string" || !s.name.trim()) fail(`series ${i + 1} needs a \`name\` (it is written where the series ends)`);
      if (!Array.isArray(s.values)) fail(`series \`${s.name}\` needs \`values\``);
      if (s.values.length !== labels.length) fail(`series \`${s.name}\` has ${s.values.length} values for ${labels.length} labels`);
      for (const v of s.values) if (v !== null && (typeof v !== "number" || !Number.isFinite(v))) fail(`series \`${s.name}\` has a value that is not a number or null`);
      if (s.emphasis !== undefined && s.emphasis !== "primary" && s.emphasis !== "muted") fail("`emphasis` is 'primary' or 'muted'");
      const tone: Tone = s.emphasis === "primary" ? "text" : s.emphasis === "muted" ? "text-2" : i === 0 ? "text" : "text-2";
      return { name: s.name.trim().slice(0, 40), values: s.values.slice(), tone, dash: DASHES[i] ?? "", hollow: i === 2 };
    });
    const r = spec.renderer ?? "svg";
    if (r !== "svg" && r !== "canvas") fail("`renderer` is 'svg' or 'canvas'");
    const h = spec.height ?? (type === "sparkline" ? 32 : 200);
    if (typeof h !== "number" || !Number.isFinite(h) || h < 16 || h > 1200) fail("`height` is a number of px from 16 to 1200");
    const base = spec.from ?? null;
    if (base !== null && (typeof base !== "number" || !Number.isFinite(base))) fail("`from` is a number the value axis always reaches (like 0)");
    const partial = spec.partialFrom ?? null;
    if (partial !== null && (typeof partial !== "number" || !Number.isInteger(partial) || partial < 0 || partial >= labels.length)) fail(`\`partialFrom\` is the index of the first period still in progress, counted from 0 (this chart has ${labels.length} labels)`);
    return {
      type: type as ChartType,
      labels: labels.map((l) => String(l).slice(0, 60)),
      series: out,
      renderer: r,
      height: Math.round(h),
      unit: typeof spec.unit === "string" ? spec.unit.slice(0, 12) : "",
      decimals: typeof spec.decimals === "number" && spec.decimals >= 0 && spec.decimals <= 6 ? Math.floor(spec.decimals) : null,
      from: base,
      partialFrom: partial,
      label: typeof spec.label === "string" ? spec.label.slice(0, 120) : "",
    };
  };

  /** A round step for about four gridlines over `span`; `whole`: a whole number, so never under 1 and never 2.5. */
  const nice = (span: number, whole = false): number => {
    if (!(span > 0)) return 1;
    const raw = span / 4;
    if (whole && raw <= 1) return 1;
    const p = Math.pow(10, Math.floor(Math.log10(raw)));
    const f = raw / p;
    return (f <= 1 ? 1 : f <= 2 ? 2 : f <= 2.5 && !(whole && p < 10) ? 2.5 : f <= 5 ? 5 : 10) * p;
  };

  /** The fewest decimals (at most 6) that write every multiple of `step` exactly: 2.5 needs one, 0.25 two, 5 none. */
  const stepDecimals = (step: number): number => {
    for (let d = 0; d < 6; d++) {
      const x = step * Math.pow(10, d);
      if (Math.abs(x - Math.round(x)) <= 1e-9 * Math.max(1, Math.abs(x))) return d;
    }
    return 6;
  };

  /**
   * The axis for values from `lo0` to `hi0`: gridlines at a round step, counted by index (never by adding the step
   * up, which stops moving once the step is below the numbers' precision), at most MOST_TICKS of them. `whole`: only
   * at whole numbers.
   */
  const ticksOf = (lo0: number, hi0: number, whole = false) => {
    const span = hi0 - lo0;
    // Numbers too far apart (or too odd) for a round step: the two ends, as they are.
    const plain = () => {
      const low = Number.isFinite(lo0) ? lo0 : -Number.MAX_VALUE;
      const a = whole ? Math.floor(low) : low;
      const end = Number.isFinite(hi0) && hi0 > a ? hi0 : a + Math.max(1, Math.abs(a) * 1e-12);
      const b = whole ? Math.ceil(end) : end;
      return { lo: a, hi: b, ticks: Number.isFinite(b - a) && b > a ? [a, b] : [a], decimals: 0 };
    };
    if (!Number.isFinite(lo0) || !Number.isFinite(hi0) || !Number.isFinite(span) || !(span > 0)) return plain();
    let step = nice(span, whole);
    // Below about 1e-12 of the numbers' size a step is lost in their precision: never finer than that.
    step = Math.max(step, Math.abs(lo0) * 1e-12, Math.abs(hi0) * 1e-12);
    if (whole && Number.isFinite(step)) step = Math.max(1, Math.ceil(step));
    if (!(step > 0) || !Number.isFinite(step)) step = span;
    let k0 = Math.floor(lo0 / step);
    let k1 = Math.ceil(hi0 / step);
    // A quotient rounded the wrong way would put an end just inside the values: step it out.
    if (k0 * step > lo0) k0 -= 1;
    if (k1 * step < hi0) k1 += 1;
    const lo = k0 * step;
    const top = k1 * step;
    if (!Number.isFinite(lo) || !Number.isFinite(top) || !(top > lo)) return plain();
    const count = Math.max(1, Math.min(1e15, k1 - k0));
    const stride = Math.max(1, Math.ceil(count / (MOST_TICKS - 1)));
    const ticks: number[] = [];
    for (let i = 0; i <= count && ticks.length < MOST_TICKS; i += stride) ticks.push((k0 + i) * step);
    const hi = Math.max(top, ticks[ticks.length - 1] ?? lo);
    return { lo, hi, ticks, decimals: stepDecimals(step) };
  };

  /**
   * Whether the axis counts in whole numbers: asked for with `decimals: 0`, or, where the Page says no decimals, when
   * every value, and the `from` it gives, is whole. There is no 16.25 of a download.
   */
  const wholeAxis = (n: Normal): boolean =>
    n.decimals === null ? (n.from === null || Number.isInteger(n.from)) && n.series.every((s) => s.values.every((v) => v === null || Number.isInteger(v))) : n.decimals === 0;

  const extent = (n: Normal): [number, number] => {
    let lo = Infinity;
    let hi = -Infinity;
    if (n.type === "stacked-bar") {
      for (let i = 0; i < n.labels.length; i++) {
        let pos = 0;
        let neg = 0;
        for (const s of n.series) {
          const v = s.values[i];
          if (v === null || v === undefined) continue;
          if (v >= 0) pos += v;
          else neg += v;
          lo = Math.min(lo, neg);
          hi = Math.max(hi, pos);
        }
      }
    } else {
      for (const s of n.series) for (const v of s.values) if (v !== null) (lo = Math.min(lo, v)), (hi = Math.max(hi, v));
    }
    if (lo === Infinity) return n.from === null ? [0, 1] : [n.from, n.from + 1];
    if (n.type === "bar" || n.type === "stacked-bar") (lo = Math.min(lo, 0)), (hi = Math.max(hi, 0));
    if (n.from !== null) {
      lo = Math.min(lo, n.from);
      hi = Math.max(hi, n.from);
      if (lo === hi) return [lo, lo + 1];
    }
    if (lo === hi) return lo === 0 ? [0, 1] : [Math.min(0, lo), Math.max(0, hi)];
    return [lo, hi];
  };

  // A guess at the width of 11px words, on the wide side: 6.6 is the mono face's own; what that face lacks comes from
  // another, Chinese, Japanese and Korean a whole 11 each, an emoji more. A mark laid over a letter, and what a joiner
  // joins to an emoji, add none.
  const NONE = /[\p{Mn}\p{Me}\p{Cf}\u{1F3FB}-\u{1F3FF}]/u;
  const EMOJI = /\p{Extended_Pictographic}/u;
  const WIDE = /[\u1100-\u115F\u2E80-\uA4CF\uA960-\uA97F\uAC00-\uD7A3\uF900-\uFAFF\uFE30-\uFE6F\uFF00-\uFF60\uFFE0-\uFFE6\u{1F1E6}-\u{1F1FF}\u{20000}-\u{3FFFD}]/u;
  const textW = (s: string) => {
    let w = 0;
    let joined = false;
    for (const c of s) {
      if (c > "\u02FF" && NONE.test(c)) joined = c === "\u200D";
      else {
        if (!joined) w += c <= "\u02FF" ? 6.6 : EMOJI.test(c) ? 15 : WIDE.test(c) ? 11 : 6.6;
        joined = false;
      }
    }
    return w;
  };
  // What is read as one letter, never cut in two: a flag is two code points.
  const letters = typeof Intl.Segmenter === "function" ? new Intl.Segmenter(undefined, { granularity: "grapheme" }) : null;
  /** Words cut to `most` px, with an ellipsis; the readout says them whole. */
  const fit = (s: string, most: number) => {
    if (textW(s) <= most) return s;
    const cs = letters ? Array.from(letters.segment(s), (x) => x.segment) : Array.from(s);
    while (cs.length > 1 && textW(cs.join("")) + 6.6 > most) cs.pop();
    return `${cs.join("").trimEnd()}…`;
  };

  /** Labels down the end of the plot, pushed apart so none sits on another. */
  const spread = (items: { y: number; text: string }[], top: number, bottom: number) => {
    const gap = 12;
    const sorted = items.slice().sort((a, b) => a.y - b.y);
    for (let i = 1; i < sorted.length; i++) {
      const a = sorted[i - 1]!;
      const b = sorted[i]!;
      if (b.y - a.y < gap) b.y = a.y + gap;
    }
    const over = sorted.length ? sorted[sorted.length - 1]!.y - bottom : 0;
    if (over > 0) for (const s of sorted) s.y = Math.max(top, s.y - over);
    return sorted;
  };

  const layout = (n: Normal, w: number, h: number, at: number | null = null): Layout => {
    const prims: Prim[] = [];
    const L = n.labels.length;
    const [lo0, hi0] = extent(n);
    const spark = n.type === "sparkline";
    const axis = spark ? { lo: lo0, hi: hi0, ticks: [] as number[], decimals: 0 } : ticksOf(lo0, hi0, wholeAxis(n));
    const { lo, hi, ticks } = axis;
    const tickText = ticks.map((t) => format(t, axis.decimals));
    const named = !spark && n.series.length > 1;
    // A line whose last point is an open ring has its name 2px further out.
    const ringed = n.type === "line" && n.partialFrom !== null && n.series.some((s) => s.values[L - 1] !== null) ? 2 : 0;
    const right = named ? Math.min(140, Math.max(...n.series.map((s) => textW(s.name))) + 12) + ringed : spark ? 2 : 8;
    const left = spark ? 2 : Math.max(...tickText.map(textW), 8) + 8;
    const top = spark ? 3 : 8;
    const bottom = spark ? 3 : 22;
    const plot = { x: left, y: top, w: Math.max(10, w - left - right), h: Math.max(10, h - top - bottom) };
    const y = (v: number) => plot.y + plot.h - ((v - lo) / (hi - lo || 1)) * plot.h;
    const bars = n.type === "bar" || n.type === "stacked-bar";
    const band = L ? plot.w / L : plot.w;
    const xs = Array.from({ length: L }, (_, i) => (bars || L < 2 ? plot.x + band * (i + 0.5) : plot.x + (plot.w * i) / (L - 1)));

    if (!spark) {
      ticks.forEach((t, i) => {
        const ty = y(t);
        prims.push({ k: "line", x1: plot.x, y1: ty, x2: plot.x + plot.w, y2: ty, tone: "rule" });
        prims.push({ k: "text", x: plot.x - 6, y: ty + 4, text: tickText[i]!, tone: "text-2", anchor: "end" });
      });
      // As many category labels as fit, evenly, 8px apart or more. One whose words would run off the picture's edge moves
      // in until they are whole, and the neighbours it then runs into stand aside. Where two still meet, fewer are drawn,
      // each cut to what leaves the first and the last room for one another.
      const GAP = 8;
      const step = Math.max(1, Math.ceil(L / Math.max(1, Math.floor(plot.w / 64))));
      const most = L > 1 ? Math.max(24, Math.min(w / 2, xs[L - 1]! - xs[0]!) - GAP) : w;
      let cats: { x: number; half: number; text: string; moved: boolean }[] = [];
      const meet = (a: number) => cats[a + 1]!.x - cats[a + 1]!.half - (cats[a]!.x + cats[a]!.half) < GAP - 0.01;
      for (let every = step; ; every += Math.ceil(step / 4)) {
        cats = [];
        for (let i = 0; i < L; i += every) {
          const text = fit(n.labels[i]!, most);
          const half = textW(text) / 2;
          const x = Math.max(half, Math.min(w - half, xs[i]!));
          cats.push({ x, half, text, moved: x !== xs[i] });
        }
        while (cats.length > 2 && cats[cats.length - 1]!.moved && meet(cats.length - 2)) cats.splice(cats.length - 2, 1);
        while (cats.length > 2 && cats[0]!.moved && meet(0)) cats.splice(1, 1);
        if (!cats.some((_, a) => a < cats.length - 1 && meet(a))) break;
      }
      for (const c of cats) prims.push({ k: "text", x: c.x, y: plot.y + plot.h + 18, text: c.text, tone: "text-2", anchor: "middle" });
    }

    const ends: { y: number; text: string }[] = [];
    const going = (i: number) => n.partialFrom !== null && i >= n.partialFrom;
    // With a period in progress, a bar's fill says whose it is and its edge whether it is finished: whole when it is,
    // dashed while it is not. Without one, the third series keeps its dashed edge.
    const look = (s: Normal["series"][number], i: number): { hollow: boolean; dash?: string; wash?: boolean } => {
      if (going(i)) return { hollow: true, dash: "3 2", wash: !s.hollow };
      return s.hollow ? { hollow: true, dash: n.partialFrom === null ? "3 2" : "" } : { hollow: false };
    };
    // Where a series with no last value is named: at zero, or the end of the axis nearest it.
    const rest = y(Math.max(lo, Math.min(hi, 0)));
    if (n.type === "bar") {
      const S = n.series.length;
      const inner = band * 0.72;
      const bw = Math.max(1, inner / S - (S > 1 ? 2 : 0));
      n.series.forEach((s, si) => {
        s.values.forEach((v, i) => {
          if (v === null) return;
          const x = xs[i]! - inner / 2 + si * (inner / S);
          const y0 = y(Math.max(0, v));
          const y1 = y(Math.min(0, v));
          prims.push({ k: "rect", x, y: y0, w: bw, h: Math.max(1, y1 - y0), tone: s.tone, ...look(s, i) });
        });
        const last = s.values[L - 1];
        if (named) ends.push({ y: (last === null || last === undefined ? rest : y(last)) + 4, text: s.name });
      });
    } else if (n.type === "stacked-bar") {
      const bw = Math.max(1, band * 0.6);
      const tops: number[] = [];
      for (let i = 0; i < L; i++) {
        let pos = 0;
        let neg = 0;
        n.series.forEach((s, si) => {
          const v = s.values[i];
          if (v === null || v === undefined || v === 0) return;
          const from = v > 0 ? pos : neg;
          const to = from + v;
          if (v > 0) pos = to;
          else neg = to;
          const y0 = y(Math.max(from, to));
          const y1 = y(Math.min(from, to));
          const hh = y1 - y0;
          // A hairline of ground between segments, so tones never run together.
          prims.push({ k: "rect", x: xs[i]! - bw / 2, y: y0, w: bw, h: Math.max(1, hh > 3 ? hh - 1 : hh), tone: s.tone, ...look(s, i) });
          if (i === L - 1) tops[si] = (y0 + y1) / 2;
        });
      }
      if (named) n.series.forEach((s, si) => ends.push({ y: (tops[si] ?? rest) + 4, text: s.name }));
    } else {
      /** Cuts a line that runs to `at` short, where it meets the outer edge of the ring there. */
      const stop = (pts: [number, number][], at: [number, number]) => {
        const edge = RING.r + RING.width / 2;
        const far = (p: [number, number]) => Math.hypot(p[0] - at[0], p[1] - at[1]);
        while (pts.length > 1 && far(pts[pts.length - 2]!) <= edge) pts.pop();
        if (pts.length < 2 || far(pts[pts.length - 1]!) >= edge) return;
        const [x, y] = pts[pts.length - 2]!;
        const by = edge / far([x, y]);
        pts[pts.length - 1] = [at[0] + (x - at[0]) * by, at[1] + (y - at[1]) * by];
      };
      n.series.forEach((s, si) => {
        // One stretch of the line with no gap in it, finished or still in progress.
        let run: [number, number][] = [];
        let partial = false;
        // The finished stretch the one in progress is joined to, as drawn.
        let finished: [number, number][] | null = null;
        const flush = () => {
          // A stretch in progress ends in an open ring, its line stopping at the ring's outer edge. A sparkline has room
          // for one only where there is no line: a small one, as wide as the dot of a finished point.
          const end = partial && !spark ? run[run.length - 1] : undefined;
          if (end) {
            prims.push({ k: "dot", x: end[0], y: end[1], r: RING.r, tone: s.tone, ring: RING.width });
            stop(run, end);
            if (run.length === 1) {
              // Points closer together than the ring is wide: the finished stretch stops at it instead.
              if (finished) stop(finished, end);
              run = [];
            }
          }
          if (run.length === 1) prims.push({ k: "dot", x: run[0]![0], y: run[0]![1], tone: s.tone, ...(partial ? { r: 1.5, ring: 1 } : { r: 2 }) });
          else if (run.length > 1) prims.push({ k: "path", pts: run, tone: s.tone, dash: partial ? (spark ? "2 4" : PARTIAL[si] ?? "") : spark ? "" : s.dash, width: spark ? 1.5 : 2 });
          run = [];
        };
        s.values.forEach((v, i) => {
          if (v === null) return flush(), (finished = null);
          if (going(i) && !partial) {
            // The stretch in progress starts at the last finished point, where there is one: that point is the join, no
            // dot of its own.
            const join = run[run.length - 1];
            if (run.length > 1) (finished = run), flush();
            run = join ? [join] : [];
          }
          partial = going(i);
          run.push([xs[i]!, y(v)]);
        });
        flush();
        let li = L - 1;
        while (li >= 0 && s.values[li] === null) li--;
        if (named && li >= 0) ends.push({ y: y(s.values[li]!) + 4, text: s.name });
      });
    }
    for (const e of spread(ends, plot.y + 8, plot.y + plot.h)) prims.push({ k: "text", x: plot.x + plot.w + 6 + ringed, y: e.y, text: e.text, tone: "text", anchor: "start", label: true });
    if (at !== null && at >= 0 && at < L && !spark) prims.push({ k: "line", x1: xs[at]!, y1: plot.y, x2: xs[at]!, y2: plot.y + plot.h, tone: "text-2", dash: "2 2" });
    return { prims, xs, plot };
  };

  const esc = (s: string) => s.replace(/[&<>"']/g, (c) => (c === "&" ? "&amp;" : c === "<" ? "&lt;" : c === ">" ? "&gt;" : c === '"' ? "&quot;" : "&#39;"));
  const r1 = (v: number) => Math.round(v * 10) / 10;
  const paint = (t: Tone) => `var(--u-${t})`;

  const readout = (n: Normal, at: number | null = null): Readout => {
    const L = n.labels.length;
    const i = at === null || at < 0 || at >= L ? L - 1 : at;
    return {
      label: n.labels[i] ?? "",
      items: n.series.map((s) => ({ name: s.name, value: format(s.values[i], n.decimals) + (s.values[i] === null || s.values[i] === undefined ? "" : n.unit) })),
    };
  };

  const summary = (n: Normal) => {
    const r = readout(n, null);
    const kind = n.type === "stacked-bar" ? W.stackedBar : n.type === "bar" ? W.bar : n.type === "line" ? W.line : W.sparkline;
    return `${n.label || kind}. ${r.label ? `${r.label}: ` : ""}${r.items.map((x) => `${x.name} ${x.value}`).join(", ")}`;
  };

  // Named by the plot around it (its role and label), so the picture itself is not read out a second time.
  const svg = (n: Normal, w = 640, h?: number, at: number | null = null): string => {
    const H = h ?? n.height;
    const { prims } = layout(n, w, H, at);
    const parts = prims.map((p) => {
      if (p.k === "line") return `<line x1="${r1(p.x1)}" y1="${r1(p.y1)}" x2="${r1(p.x2)}" y2="${r1(p.y2)}" stroke="${paint(p.tone)}" stroke-width="1"${p.dash ? ` stroke-dasharray="${p.dash}"` : ""} shape-rendering="crispEdges"/>`;
      if (p.k === "rect")
        return p.hollow
          ? `<rect x="${r1(p.x + 0.75)}" y="${r1(p.y + 0.75)}" width="${r1(Math.max(0.5, p.w - 1.5))}" height="${r1(Math.max(0.5, p.h - 1.5))}" ${p.wash ? `fill="${paint(p.tone)}" fill-opacity="${WASH}"` : 'fill="none"'} stroke="${paint(p.tone)}" stroke-width="1.5"${p.dash ? ` stroke-dasharray="${p.dash}"` : ""}/>`
          : `<rect x="${r1(p.x)}" y="${r1(p.y)}" width="${r1(p.w)}" height="${r1(p.h)}" fill="${paint(p.tone)}"/>`;
      if (p.k === "path") return `<path d="${p.pts.map(([x, y], i) => `${i ? "L" : "M"}${r1(x)} ${r1(y)}`).join("")}" fill="none" stroke="${paint(p.tone)}" stroke-width="${p.width}" stroke-linejoin="round" stroke-linecap="round"${p.dash ? ` stroke-dasharray="${p.dash}"` : ""}/>`;
      if (p.k === "dot") return `<circle cx="${r1(p.x)}" cy="${r1(p.y)}" r="${p.r}" ${p.ring ? `fill="none" stroke="${paint(p.tone)}" stroke-width="${p.ring}"` : `fill="${paint(p.tone)}"`}/>`;
      return `<text x="${r1(p.x)}" y="${r1(p.y)}" text-anchor="${p.anchor}"${p.label ? ' class="u-chart-label"' : ""}>${esc(p.text)}</text>`;
    });
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${H}" viewBox="0 0 ${w} ${H}" aria-hidden="true" focusable="false">${parts.join("")}</svg>`;
  };

  const drawCanvas = (ctx: CanvasRenderingContext2D, n: Normal, w: number, h: number, colors: Record<Tone, string>, at: number | null = null) => {
    const { prims } = layout(n, w, h, at);
    ctx.clearRect(0, 0, w, h);
    const dash = (d?: string) => ctx.setLineDash(d ? d.split(" ").map(Number) : []);
    for (const p of prims) {
      if (p.k === "line") {
        ctx.strokeStyle = colors[p.tone];
        ctx.lineWidth = 1;
        dash(p.dash);
        ctx.beginPath();
        ctx.moveTo(Math.round(p.x1) + 0.5, Math.round(p.y1) + 0.5);
        ctx.lineTo(Math.round(p.x2) + 0.5, Math.round(p.y2) + 0.5);
        ctx.stroke();
      } else if (p.k === "rect") {
        if (p.hollow) {
          ctx.strokeStyle = colors[p.tone];
          ctx.lineWidth = 1.5;
          dash(p.dash);
          const box: [number, number, number, number] = [p.x + 0.75, p.y + 0.75, Math.max(0.5, p.w - 1.5), Math.max(0.5, p.h - 1.5)];
          if (p.wash) {
            ctx.globalAlpha = WASH;
            ctx.fillStyle = colors[p.tone];
            ctx.fillRect(...box);
            ctx.globalAlpha = 1;
          }
          ctx.strokeRect(...box);
        } else {
          ctx.fillStyle = colors[p.tone];
          ctx.fillRect(p.x, p.y, p.w, p.h);
        }
      } else if (p.k === "path") {
        ctx.strokeStyle = colors[p.tone];
        ctx.lineWidth = p.width;
        ctx.lineJoin = "round";
        ctx.lineCap = "round";
        dash(p.dash);
        ctx.beginPath();
        p.pts.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
        ctx.stroke();
      } else if (p.k === "dot") {
        ctx.beginPath();
        ctx.arc(p.x, p.y, p.r, 0, Math.PI * 2);
        if (p.ring) {
          ctx.strokeStyle = colors[p.tone];
          ctx.lineWidth = p.ring;
          dash("");
          ctx.stroke();
        } else {
          ctx.fillStyle = colors[p.tone];
          ctx.fill();
        }
      } else {
        ctx.fillStyle = colors[p.tone];
        ctx.font = p.label ? `${LABEL_FONT}, ${W.sans}` : `400 11px "JetBrains Mono", ${W.mono}`;
        ctx.textAlign = p.anchor === "middle" ? "center" : p.anchor === "end" ? "right" : "left";
        ctx.fillText(p.text, p.x, p.y);
      }
    }
    dash("");
  };

  const mount = (el: Element, spec: ChartSpec, force?: ChartType): ChartHandle => {
    if (!el || typeof (el as HTMLElement).append !== "function") fail("draw a chart into an element: pill.charts.bar(element, spec)");
    if (force && spec && spec.type !== undefined && spec.type !== force) {
      check(spec); // a pie, a colour or a fourth series says why first
      fail(`this is the \`${force}\` chart; the spec says \`${spec.type}\``);
    }
    let n = check(force ? { ...spec, type: force } : spec);
    const doc = el.ownerDocument;
    const view = doc.defaultView;
    const host = el as HTMLElement;
    host.classList.add(n.type === "sparkline" ? "u-spark" : "u-chart");
    host.textContent = "";
    const out = doc.createElement("div");
    out.className = "u-chart-readout";
    const plot = doc.createElement("div");
    plot.className = "u-chart-plot";
    // The plot is the one thing named; the picture inside it is hidden from assistive tech.
    plot.setAttribute("role", n.type === "sparkline" ? "img" : "group");
    if (n.type !== "sparkline") {
      plot.tabIndex = 0;
      host.append(out);
    }
    // The readout is spoken only while the keys move it: a pointer passing over the plot says nothing.
    const live = (on: boolean) => (on ? out.setAttribute("aria-live", "polite") : out.removeAttribute("aria-live"));
    host.append(plot);
    let at: number | null = null;
    let w = 0;
    let xs: number[] = [];
    let canvas: HTMLCanvasElement | null = null;
    let destroyed = false;
    let asked = "";
    // A canvas keeps the face its words were drawn in, and drawing on one that is in no line of the page may not fetch
    // the face a sign needs (`m²`, `₹`): asked for here, once for the same names, and drawn again when it is in. Before
    // the drawing: WebKit's `check` counts a face a drawing has begun to fetch as one that is in.
    const faces = () => {
      const words = n.series.length > 1 ? n.series.map((s) => s.name).join(" ") : "";
      if (words === asked) return;
      asked = words;
      const fonts = doc.fonts;
      if (!words || !fonts || fonts.check(LABEL_FONT, words)) return;
      fonts.load(LABEL_FONT, words).then(
        (got) => {
          if (got.length && !destroyed && asked === words && n.renderer === "canvas") draw();
        },
        () => {},
      );
    };
    const draw = () => {
      w = Math.max(n.type === "sparkline" ? 40 : 160, Math.round(plot.clientWidth || host.clientWidth || (n.type === "sparkline" ? 120 : 640)));
      const h = n.height;
      plot.setAttribute("aria-label", summary(n));
      if (n.renderer === "canvas") {
        faces();
        if (!canvas) {
          plot.textContent = "";
          canvas = doc.createElement("canvas");
          canvas.setAttribute("aria-hidden", "true");
          plot.append(canvas);
        }
        const dpr = Math.max(1, Math.min(3, (view && view.devicePixelRatio) || 1));
        canvas.width = Math.round(w * dpr);
        canvas.height = Math.round(h * dpr);
        canvas.style.width = `${w}px`;
        canvas.style.height = `${h}px`;
        const ctx = canvas.getContext("2d");
        if (ctx) {
          ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
          const cs = view ? view.getComputedStyle(host) : null;
          const c = (t: Tone, d: string) => (cs && cs.getPropertyValue(`--u-${t}`).trim()) || d;
          drawCanvas(ctx, n, w, h, { text: c("text", "#F4F4F1"), "text-2": c("text-2", "#9FA197"), rule: c("rule", "#2A2B27"), ground: c("ground", "#121311") }, at);
        }
        xs = layout(n, w, h).xs;
      } else {
        canvas = null;
        plot.innerHTML = svg(n, w, h, at);
        xs = layout(n, w, h).xs;
      }
    };
    const say = () => {
      if (n.type === "sparkline") return;
      const r = readout(n, at);
      out.textContent = "";
      if (r.label) {
        const b = doc.createElement("b");
        b.textContent = r.label;
        out.append(b);
      }
      for (const it of r.items) {
        const s = doc.createElement("span");
        s.textContent = `${it.name} ${it.value}`;
        out.append(s);
      }
    };
    const nearest = (x: number) => {
      let best = 0;
      xs.forEach((v, i) => {
        if (Math.abs(v - x) < Math.abs(xs[best]! - x)) best = i;
      });
      return best;
    };
    const select = (i: number | null) => {
      at = i === null ? null : Math.max(0, Math.min(n.labels.length - 1, i));
      draw();
      say();
    };
    const onPoint = (e: PointerEvent) => {
      live(false);
      select(nearest(e.clientX - plot.getBoundingClientRect().left));
    };
    const onLeave = (e: PointerEvent) => {
      if (e.pointerType === "mouse") select(null);
    };
    const onBlur = () => live(false);
    const onKey = (e: KeyboardEvent) => {
      const L = n.labels.length;
      const cur = at === null ? L - 1 : at;
      const next = e.key === "ArrowLeft" ? cur - 1 : e.key === "ArrowRight" ? cur + 1 : e.key === "Home" ? 0 : e.key === "End" ? L - 1 : e.key === "Escape" ? null : undefined;
      if (next === undefined) return;
      e.preventDefault();
      live(true);
      select(next);
    };
    if (n.type !== "sparkline") {
      plot.addEventListener("pointermove", onPoint as EventListener);
      plot.addEventListener("pointerdown", onPoint as EventListener);
      plot.addEventListener("pointerleave", onLeave as EventListener);
      plot.addEventListener("keydown", onKey as EventListener);
      plot.addEventListener("blur", onBlur);
    }
    const RO = view && (view as unknown as { ResizeObserver?: typeof ResizeObserver }).ResizeObserver;
    const ro = RO ? new RO(() => Math.round(plot.clientWidth) !== w && draw()) : null;
    if (ro) ro.observe(plot);
    draw();
    say();
    return {
      update(next: ChartSpec) {
        n = check(force ? { ...next, type: force } : next);
        canvas = null;
        at = null;
        draw();
        say();
      },
      select,
      destroy() {
        destroyed = true;
        if (ro) ro.disconnect();
        plot.removeEventListener("pointermove", onPoint as EventListener);
        plot.removeEventListener("pointerdown", onPoint as EventListener);
        plot.removeEventListener("pointerleave", onLeave as EventListener);
        plot.removeEventListener("keydown", onKey as EventListener);
        plot.removeEventListener("blur", onBlur);
        host.textContent = "";
      },
    };
  };

  const charts: Charts = Object.freeze({
    bar: (el: Element, spec: ChartSpec) => mount(el, spec, "bar"),
    stackedBar: (el: Element, spec: ChartSpec) => mount(el, spec, "stacked-bar"),
    line: (el: Element, spec: ChartSpec) => mount(el, spec, "line"),
    sparkline: (el: Element, spec: ChartSpec) => mount(el, spec, "sparkline"),
    render: (el: Element, spec: ChartSpec) => mount(el, spec),
    readout: (spec: ChartSpec, at: number | null = null) => readout(check(spec), typeof at === "number" && Number.isInteger(at) ? at : null),
    format: (v: number | null | undefined, decimals?: number | null) => format(typeof v === "number" ? v : null, typeof decimals === "number" && decimals >= 0 && decimals <= 6 ? Math.floor(decimals) : null),
    MAX_SERIES,
  });
  if (internals !== true) return charts;
  return Object.freeze({ ...charts, internals: Object.freeze({ check, ticks: ticksOf, layout, svg, drawCanvas, readout }) });
}
