// The web app's sprite symbols as native glyphs: one reading of a symbol, two ways of writing it (an iOS template SVG,
// an Android VectorDrawable). Shared by `gen-widget-assets.mjs` and `gen-share-assets.mjs`.
//
// An icon is lines, solid shapes, or both (`assets/brand/icon-system/README.md`): a line of the width asked for, with a
// solid pill beside it, on the 24 grid; or a hallmark, all solid, on the 48 grid. The app paints it with CSS, which
// neither platform reads, so each shape's paint is worked out here as the icon looks at rest: `var(--x,rest)` is its
// `rest`, `currentColor` is the ink the platform tints. A shape with neither fill nor line (a pill cut out of its body,
// which the body's own even-odd path already leaves open) is not written. A turned or moved shape is written where it
// lands. Anything this cannot draw as the app does is an error, never a glyph with a part missing.

export const attrs = (tag) => Object.fromEntries([...tag.matchAll(/([a-zA-Z][a-zA-Z0-9:-]*)="([^"]*)"/g)].map((m) => [m[1], m[2]]));
export const num = (v) => {
  const n = Number(v);
  if (!Number.isFinite(n)) throw new Error(`not a number: ${v}`);
  return n;
};
export const fmt = (n) => {
  const r = Math.round(n * 1000) / 1000;
  return Object.is(r, -0) ? "0" : String(r);
};

/** An element's outline as path data: `path` as written, the rest as the same shape in arcs and lines. */
export function pathOf(kind, a) {
  if (kind === "path") return a.d;
  if (kind === "circle" || kind === "ellipse") {
    const cx = num(a.cx ?? 0), cy = num(a.cy ?? 0);
    const rx = num(kind === "circle" ? a.r : a.rx), ry = num(kind === "circle" ? a.r : a.ry);
    return `M${fmt(cx - rx)} ${fmt(cy)}a${fmt(rx)} ${fmt(ry)} 0 1 0 ${fmt(2 * rx)} 0a${fmt(rx)} ${fmt(ry)} 0 1 0 ${fmt(-2 * rx)} 0Z`;
  }
  if (kind === "rect") {
    const x = num(a.x ?? 0), y = num(a.y ?? 0), w = num(a.width), h = num(a.height);
    const [rx, ry] = [num(a.rx ?? a.ry ?? 0), num(a.ry ?? a.rx ?? 0)];
    if (rx !== ry) throw new Error(`a <rect> with corners ${rx} by ${ry}: only round ones, rx the same as ry`);
    const r = Math.min(rx, w / 2, h / 2);
    if (!r) return `M${fmt(x)} ${fmt(y)}h${fmt(w)}v${fmt(h)}h${fmt(-w)}Z`;
    return `M${fmt(x + r)} ${fmt(y)}h${fmt(w - 2 * r)}a${fmt(r)} ${fmt(r)} 0 0 1 ${fmt(r)} ${fmt(r)}v${fmt(h - 2 * r)}a${fmt(r)} ${fmt(r)} 0 0 1 ${fmt(-r)} ${fmt(r)}h${fmt(-(w - 2 * r))}a${fmt(r)} ${fmt(r)} 0 0 1 ${fmt(-r)} ${fmt(-r)}v${fmt(-(h - 2 * r))}a${fmt(r)} ${fmt(r)} 0 0 1 ${fmt(r)} ${fmt(-r)}Z`;
  }
  throw new Error(`cannot convert <${kind}>`);
}

// ---------------------------------------------------------------------------------------------------- path data

const ARGS = { M: 2, L: 2, H: 1, V: 1, C: 6, S: 4, Q: 4, T: 2, A: 7, Z: 0 };

/** Path data as its segments, each with its own letter; `packed` when an arc's flags run into the number after them. */
function segments(d) {
  const out = [];
  let packed = false;
  for (const [, cmd, rest] of d.matchAll(/([a-zA-Z])([^a-zA-Z]*)/g)) {
    const size = ARGS[cmd.toUpperCase()];
    if (size === undefined) throw new Error(`path data: unknown ${cmd}`);
    const n = [];
    let r = rest;
    while (r.trim() && r.trim() !== ",") {
      const flag = size === 7 && (n.length % 7 === 3 || n.length % 7 === 4);
      const m = flag ? /^[\s,]*([01])/.exec(r) : /^[\s,]*([-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?)/.exec(r);
      if (!m) throw new Error(`path data: cannot read "${r.trim()}" in ${d}`);
      n.push(Number(m[1]));
      r = r.slice(m[0].length);
      if (flag && /^[\d.]/.test(r)) packed = true;
    }
    if (size === 0 ? n.length : !n.length || n.length % size) throw new Error(`path data: ${cmd} takes ${size} numbers, not ${n.length}: ${d}`);
    if (!size) out.push({ cmd, n });
    for (let i = 0; size && i < n.length; i += size) out.push({ cmd: i && cmd === "M" ? "L" : i && cmd === "m" ? "l" : cmd, n: n.slice(i, i + size) });
  }
  return { segs: out, packed };
}
const written = (segs) => segs.map(({ cmd, n }) => cmd + n.map(fmt).join(" ")).join("");
/** The same path with room around every arc flag: Android reads `0 01-4 3` as two numbers, not three. */
const spaced = (d) => {
  const { segs, packed } = segments(d);
  return packed ? written(segs) : d;
};

const mul = (a, b) => [a[0] * b[0] + a[2] * b[1], a[1] * b[0] + a[3] * b[1], a[0] * b[2] + a[2] * b[3], a[1] * b[2] + a[3] * b[3], a[0] * b[4] + a[2] * b[5] + a[4], a[1] * b[4] + a[3] * b[5] + a[5]];

/** An SVG `transform` as a matrix: turns, moves and even scales, which keep a line one width and a pill's ends round. */
function matrixOf(transform) {
  let m = [1, 0, 0, 1, 0, 0];
  if (!transform) return m;
  if (transform.replace(/\w+\([^()]*\)/g, "").trim()) throw new Error(`transform ${transform}`);
  for (const [, fn, args] of transform.matchAll(/(\w+)\(([^()]*)\)/g)) {
    const n = args.trim().split(/[\s,]+/).map(num);
    if (fn === "rotate" && (n.length === 1 || n.length === 3)) {
      const t = (n[0] * Math.PI) / 180, c = Math.cos(t), s = Math.sin(t), [x, y] = [n[1] ?? 0, n[2] ?? 0];
      m = mul(m, [c, s, -s, c, x - c * x + s * y, y - s * x - c * y]);
    } else if (fn === "translate" && n.length <= 2) m = mul(m, [1, 0, 0, 1, n[0], n[1] ?? 0]);
    else if (fn === "scale" && n.length <= 2 && n[0] > 0 && (n[1] ?? n[0]) === n[0]) m = mul(m, [n[0], 0, 0, n[0], 0, 0]);
    else throw new Error(`transform ${transform}: only turns, moves and even scales`);
  }
  return m;
}

/** Path data where `m` puts it. */
function placed(d, m) {
  const k = Math.hypot(m[0], m[1]), turn = (Math.atan2(m[1], m[0]) * 180) / Math.PI;
  const at = (x, y) => [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];
  let x = 0, y = 0, sx = 0, sy = 0;
  return written(segments(d).segs.map(({ cmd, n }) => {
    const C = cmd.toUpperCase(), [ox, oy] = cmd === C ? [0, 0] : [x, y];
    if (C === "Z") return ([x, y] = [sx, sy]), { cmd: "Z", n: [] };
    if (C === "H" || C === "V") return ([x, y] = C === "H" ? [ox + n[0], y] : [x, oy + n[0]]), { cmd: "L", n: at(x, y) };
    if (C === "A") return ([x, y] = [ox + n[5], oy + n[6]]), { cmd: "A", n: [n[0] * k, n[1] * k, n[0] === n[1] ? 0 : n[2] + turn, n[3], n[4], ...at(x, y)] };
    const to = [];
    for (let i = 0; i < n.length; i += 2) to.push(...at(ox + n[i], oy + n[i + 1]));
    [x, y] = [ox + n.at(-2), oy + n.at(-1)];
    if (C === "M") [sx, sy] = [x, y];
    return { cmd: C, n: to };
  }));
}

// ---------------------------------------------------------------------------------------------------- a symbol

const GEOMETRY = { path: ["d"], rect: ["x", "y", "width", "height", "rx", "ry"], circle: ["cx", "cy", "r"], ellipse: ["cx", "cy", "rx", "ry"] };
const PAINT = ["fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "fill-rule"];
const CLEAR = ["opacity", "fill-opacity", "stroke-opacity"];

/** A CSS value as it stands at rest: a property the app sets for a state is not set here, so its fallback holds. */
const rest = (v) => {
  const m = /^var\(\s*--[\w-]+\s*(?:,\s*(.*))?\)$/.exec(v.trim());
  if (!m) return v.trim();
  if (!m[1]) throw new Error(`${v} says no value at rest`);
  return rest(m[1]);
};
const inked = (v) => {
  if (v === "none") return false;
  if (v === "currentColor") return true;
  throw new Error(`a glyph is one ink, not ${v}`);
};

/** The symbol `id` of a sprite: its grid (24 or 48) and what it draws. */
export function symbolOf(sprite, id) {
  const m = new RegExp(`<symbol id="${id}" viewBox="0 0 (24|48) \\1">([\\s\\S]*?)</symbol>`).exec(sprite);
  if (!m) throw new Error(`no symbol ${id} on the 24 or 48 grid in sprite.svg`);
  return { id, grid: Number(m[1]), body: m[2] };
}

/**
 * What a symbol draws at rest, in order: each shape's element (`kind` and `geometry`, as in the sprite) and its path
 * data `d`, whether it is `fill`ed (`even`: by the even-odd rule), and its line's `width` (none: no line). A line is
 * `width` units of a 24 grid wide, unless the drawing gives it a width of its own.
 */
export function shapesOf({ id, grid, body }, width) {
  const out = [];
  const stack = [{ fill: "none", stroke: "currentColor", "stroke-width": (width * grid) / 24, "stroke-linecap": "round", "stroke-linejoin": "round", "fill-rule": "nonzero", opacity: 1, m: [1, 0, 0, 1, 0, 0] }];
  try {
    const left = body.replace(/<(\/?)([\w:-]+)((?:\s+[\w:-]+="[^"]*")*)\s*(\/?)>/g, (_, close, kind, raw, self) => {
      if (close) {
        if (kind !== "g" || stack.length === 1) throw new Error(`a stray </${kind}>`);
        stack.pop();
        return "";
      }
      const { style, transform, ...a } = attrs(raw), top = stack.at(-1), now = { ...top };
      const own = { ...a, ...Object.fromEntries((style ?? "").split(";").filter((s) => s.trim()).map((s) => [s.slice(0, s.indexOf(":")).trim(), s.slice(s.indexOf(":") + 1)])) };
      for (const k of PAINT) if (k in own) now[k] = rest(own[k]);
      // `clip-rule` says nothing outside a clip path, and `data-*` names a part.
      for (const k of Object.keys(own)) if (![...PAINT, ...CLEAR, ...(GEOMETRY[kind] ?? []), "clip-rule"].includes(k) && !k.startsWith("data-")) throw new Error(`<${kind}> has ${k}, which is not drawn here`);
      now.opacity *= num(rest(own.opacity ?? "1"));
      now.m = transform ? mul(top.m, matrixOf(transform)) : top.m;
      if (kind === "g") {
        if ("fill-opacity" in own || "stroke-opacity" in own) throw new Error("a <g> with a fill or stroke opacity");
        if (!self) stack.push(now);
        return "";
      }
      if (!GEOMETRY[kind] || !self) throw new Error(`<${kind}> is not drawn here`);
      const fill = inked(now.fill), line = inked(now.stroke) && num(now["stroke-width"]) > 0;
      if (!["nonzero", "evenodd"].includes(now["fill-rule"])) throw new Error(`fill-rule ${now["fill-rule"]}`);
      const fillAlpha = now.opacity * num(rest(own["fill-opacity"] ?? "1")), lineAlpha = now.opacity * num(rest(own["stroke-opacity"] ?? "1"));
      if (!(fill && fillAlpha) && !(line && lineAlpha)) return "";
      const still = now.m.every((v, i) => v === [1, 0, 0, 1, 0, 0][i]);
      const d = still ? spaced(pathOf(kind, a)) : placed(pathOf(kind, a), now.m);
      const geometry = still && kind !== "path" ? Object.fromEntries(Object.entries(a).filter(([k]) => GEOMETRY[kind].includes(k))) : { d };
      out.push({
        kind: still ? kind : "path", geometry, d, fill, even: fill && now["fill-rule"] === "evenodd", fillAlpha,
        width: line ? num(now["stroke-width"]) * Math.hypot(now.m[0], now.m[1]) : null, cap: now["stroke-linecap"], join: now["stroke-linejoin"], lineAlpha,
      });
      return "";
    });
    if (left.trim()) throw new Error(`cannot read ${left.trim().slice(0, 60)}`);
    if (stack.length > 1) throw new Error("a <g> is never closed");
    if (!out.length) throw new Error("draws nothing");
  } catch (e) {
    throw new Error(`${id}: ${e.message}`);
  }
  return out;
}

// ---------------------------------------------------------------------------------------------------- writers

/** The glyph as an iOS template image: black on nothing, tinted where it is shown, 24 points whatever its grid. */
export function iosGlyph(symbol, width) {
  const line = (width * symbol.grid) / 24;
  const shapes = shapesOf(symbol, width).map((s) => {
    const a = { ...s.geometry };
    if (s.fill) a.fill = "#000000";
    if (s.even) a["fill-rule"] = "evenodd";
    if (s.fill && s.fillAlpha !== 1) a["fill-opacity"] = fmt(s.fillAlpha);
    if (s.width === null) a.stroke = "none";
    else {
      if (s.width !== line) a["stroke-width"] = fmt(s.width);
      if (s.cap !== "round") a["stroke-linecap"] = s.cap;
      if (s.join !== "round") a["stroke-linejoin"] = s.join;
      if (s.lineAlpha !== 1) a["stroke-opacity"] = fmt(s.lineAlpha);
    }
    return `<${s.kind} ${Object.entries(a).map(([k, v]) => `${k}="${v}"`).join(" ")}/>`;
  });
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${symbol.grid} ${symbol.grid}" width="24" height="24" fill="none" stroke="#000000" stroke-width="${fmt(line)}" stroke-linecap="round" stroke-linejoin="round">${shapes.join("")}</svg>\n`;
}

/** The glyph as an Android VectorDrawable, 24dp whatever its grid; `note` is its first line's comment. */
export function androidGlyph(symbol, width, note) {
  const paths = shapesOf(symbol, width).map((s) => {
    const a = [`pathData="${s.d}"`];
    if (s.fill) {
      a.push(`fillColor="#FF000000"`);
      if (s.even) a.push(`fillType="evenOdd"`);
      if (s.fillAlpha !== 1) a.push(`fillAlpha="${fmt(s.fillAlpha)}"`);
    }
    if (s.width !== null) {
      a.push(`strokeColor="#FF000000"`, `strokeWidth="${fmt(s.width)}"`);
      if (s.lineAlpha !== 1) a.push(`strokeAlpha="${fmt(s.lineAlpha)}"`);
      a.push(`strokeLineCap="${s.cap}"`, `strokeLineJoin="${s.join}"`);
    }
    return `    <path\n${a.map((v) => `        android:${v}`).join("\n")}/>`;
  });
  return `<?xml version="1.0" encoding="utf-8"?>
<!-- ${note} -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="24dp"
    android:height="24dp"
    android:viewportWidth="${symbol.grid}"
    android:viewportHeight="${symbol.grid}">
${paths.join("\n")}
</vector>
`;
}
