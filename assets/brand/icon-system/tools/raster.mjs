// A small SVG rasteriser for this icon set's own grammar (paths, rects, circles, round-capped strokes, flat fills,
// group opacity and transforms): enough to look at a drawing at 16px while it is being made, with nothing installed.
// The proof sheets are drawn by a real browser (render-proofs.mjs); this is the drawing table.

import { deflateSync } from "node:zlib";

const NUM = /[-+]?(?:\d*\.\d+|\d+\.?)(?:e[-+]?\d+)?/gi;
const attrsOf = (s) => Object.fromEntries([...s.matchAll(/([\w:-]+)\s*=\s*"([^"]*)"/g)].map((m) => [m[1], m[2]]));
const mul = (a, b) => [a[0] * b[0] + a[2] * b[1], a[1] * b[0] + a[3] * b[1], a[0] * b[2] + a[2] * b[3], a[1] * b[2] + a[3] * b[3], a[0] * b[4] + a[2] * b[5] + a[4], a[1] * b[4] + a[3] * b[5] + a[5]];
const apply = (m, [x, y]) => [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];
function transform(s) {
  let m = [1, 0, 0, 1, 0, 0];
  for (const [, f, a] of (s ?? "").matchAll(/(\w+)\(([^)]*)\)/g)) {
    const n = (a.match(NUM) ?? []).map(Number);
    if (f === "translate") m = mul(m, [1, 0, 0, 1, n[0], n[1] ?? 0]);
    else if (f === "scale") m = mul(m, [n[0], 0, 0, n[1] ?? n[0], 0, 0]);
    else if (f === "matrix") m = mul(m, n);
    else if (f === "rotate") {
      const r = (n[0] * Math.PI) / 180, c = Math.cos(r), i = Math.sin(r);
      if (n.length > 1) m = mul(mul(mul(m, [1, 0, 0, 1, n[1], n[2]]), [c, i, -i, c, 0, 0]), [1, 0, 0, 1, -n[1], -n[2]]);
      else m = mul(m, [c, i, -i, c, 0, 0]);
    }
  }
  return m;
}
function arc(x1, y1, rx, ry, phi, fa, fs, x2, y2, out) {
  if (!rx || !ry) return out.push([x2, y2]);
  const p = (phi * Math.PI) / 180, c = Math.cos(p), s = Math.sin(p);
  const dx = (x1 - x2) / 2, dy = (y1 - y2) / 2, a = c * dx + s * dy, b = -s * dx + c * dy;
  const l = (a * a) / (rx * rx) + (b * b) / (ry * ry);
  if (l > 1) (rx *= Math.sqrt(l)), (ry *= Math.sqrt(l));
  const q = Math.sqrt(Math.max(0, (rx * rx * ry * ry - rx * rx * b * b - ry * ry * a * a) / (rx * rx * b * b + ry * ry * a * a))) * (fa === fs ? -1 : 1);
  const cx1 = (q * rx * b) / ry, cy1 = (-q * ry * a) / rx, cx = c * cx1 - s * cy1 + (x1 + x2) / 2, cy = s * cx1 + c * cy1 + (y1 + y2) / 2;
  const t1 = Math.atan2((b - cy1) / ry, (a - cx1) / rx);
  let d = Math.atan2((-b - cy1) / ry, (-a - cx1) / rx) - t1;
  if (fs && d < 0) d += 2 * Math.PI;
  if (!fs && d > 0) d -= 2 * Math.PI;
  const n = Math.max(4, Math.ceil(Math.abs(d) / 0.12));
  for (let i = 1; i <= n; i++) {
    const t = t1 + (d * i) / n, u = rx * Math.cos(t), v = ry * Math.sin(t);
    out.push([c * u - s * v + cx, s * u + c * v + cy]);
  }
}
export function flatten(d) {
  const subs = [];
  let cur = null, x = 0, y = 0, sx = 0, sy = 0, pc = null, last = "";
  for (const [, cmd, rest] of d.matchAll(/([a-zA-Z])([^a-zA-Z]*)/g)) {
    // Arc flags may be packed ("0 01-4 3"): read them one digit each.
    const n = [];
    if (/a/i.test(cmd)) {
      let r = rest.trim(), k = 0;
      while (r.length) {
        const m = k % 7 === 3 || k % 7 === 4 ? r.match(/^[\s,]*([01])/) : r.match(/^[\s,]*([-+]?(?:\d*\.\d+|\d+\.?)(?:e[-+]?\d+)?)/i);
        if (!m) break;
        n.push(Number(m[1])), (r = r.slice(m[0].length)), k++;
      }
    } else n.push(...(rest.match(NUM) ?? []).map(Number));
    const rel = cmd === cmd.toLowerCase(), C = cmd.toUpperCase();
    const size = { M: 2, L: 2, H: 1, V: 1, C: 6, S: 4, Q: 4, T: 2, A: 7, Z: 0 }[C];
    let i = 0, first = true;
    do {
      const a = n.slice(i, i + size);
      i += size;
      const X = (v) => (rel ? x + v : v), Y = (v) => (rel ? y + v : v);
      if (C === "M" && first) subs.push((cur = { p: [[X(a[0]), Y(a[1])]], closed: false })), ([x, y] = cur.p[0]), (sx = x), (sy = y);
      else if (C === "Z") cur && ((cur.closed = true), (x = sx), (y = sy), (cur = { p: [[x, y]], closed: false }), subs.push(cur));
      else if (C === "A") arc(x, y, Math.abs(a[0]), Math.abs(a[1]), a[2], a[3], a[4], X(a[5]), Y(a[6]), cur.p), ([x, y] = [X(a[5]), Y(a[6])]);
      else if ("CSQT".includes(C)) {
        const P = [];
        for (let k = 0; k < a.length; k += 2) P.push([X(a[k]), Y(a[k + 1])]);
        const mir = pc && ("CS".includes(last) === "CS".includes(C)) && "CSQT".includes(last) ? [2 * x - pc[0], 2 * y - pc[1]] : [x, y];
        if (C === "S" || C === "T") P.unshift(mir);
        const p0 = [x, y], N = 24;
        for (let k = 1; k <= N; k++) {
          const t = k / N, u = 1 - t;
          cur.p.push(P.length === 3 ? [0, 1].map((e) => u * u * u * p0[e] + 3 * u * u * t * P[0][e] + 3 * u * t * t * P[1][e] + t * t * t * P[2][e]) : [0, 1].map((e) => u * u * p0[e] + 2 * u * t * P[0][e] + t * t * P[1][e]));
        }
        pc = P.at(-2), ([x, y] = P.at(-1));
      } else {
        const to = C === "H" ? [X(a[0]), y] : C === "V" ? [x, Y(a[0])] : [X(a[0]), Y(a[1])];
        cur.p.push(to), ([x, y] = to);
      }
      last = C, first = false;
    } while (i < n.length);
  }
  return subs.filter((s) => s.p.length > 1 || s.closed || true).filter((s) => s.p.length > 0);
}
const rectPath = ({ x = 0, y = 0, width, height, rx, ry }) => {
  const [X, Y, W, H] = [x, y, width, height].map(Number), r = Math.min(Number(rx ?? ry ?? 0), W / 2, H / 2);
  return r ? `M${X + r} ${Y}H${X + W - r}A${r} ${r} 0 0 1 ${X + W} ${Y + r}V${Y + H - r}A${r} ${r} 0 0 1 ${X + W - r} ${Y + H}H${X + r}A${r} ${r} 0 0 1 ${X} ${Y + H - r}V${Y + r}A${r} ${r} 0 0 1 ${X + r} ${Y}Z` : `M${X} ${Y}h${W}v${H}h${-W}Z`;
};
/** The shapes of an SVG, flat: points in viewBox units, their paint, their opacity. */
export function shapes(svg, base = {}) {
  const box = (svg.match(/viewBox="([^"]+)"/)?.[1] ?? "0 0 24 24").split(/[\s,]+/).map(Number);
  const out = [], stack = [{ fill: "currentColor", stroke: "none", "stroke-width": 1, op: 1, m: [1, 0, 0, 1, 0, 0], ...base }];
  for (const [, close, tag, raw, self] of svg.replace(/<!--[\s\S]*?-->/g, "").matchAll(/<(\/?)(\w+)((?:\s+[\w:-]+\s*=\s*"[^"]*")*)\s*(\/?)>/g)) {
    if (close) { if (tag === "g" || tag === "svg" || tag === "symbol") stack.pop(); continue; }
    const a = attrsOf(raw), top = stack.at(-1);
    const st = { ...top, ...Object.fromEntries(["fill", "stroke", "stroke-width", "fill-rule", "stroke-linecap"].filter((k) => k in a).map((k) => [k, a[k]])), op: top.op * Number(a.opacity ?? 1), m: a.transform ? mul(top.m, transform(a.transform)) : top.m };
    if (tag === "g" || tag === "svg" || tag === "symbol") { if (!self) stack.push(st); continue; }
    const d = tag === "path" ? a.d : tag === "rect" ? rectPath(a) : tag === "circle" || tag === "ellipse" ? ((rx, ry) => `M${a.cx - rx} ${a.cy}a${rx} ${ry} 0 1 0 ${2 * rx} 0a${rx} ${ry} 0 1 0 ${-2 * rx} 0Z`)(Number(a.rx ?? a.r), Number(a.ry ?? a.r)) : null;
    if (!d) continue;
    const subs = flatten(d).map((s) => ({ p: s.p.map((q) => apply(st.m, q)), closed: s.closed }));
    const k = Math.sqrt(Math.abs(st.m[0] * st.m[3] - st.m[1] * st.m[2]));
    out.push({ subs, fill: st.fill, stroke: st.stroke, w: Number(st["stroke-width"]) * k, even: st["fill-rule"] === "evenodd", op: st.op, fop: Number(a["fill-opacity"] ?? 1) });
  }
  return { box, out };
}
const inside = (subs, x, y, even) => {
  let n = 0;
  for (const { p } of subs) for (let i = 0, j = p.length - 1; i < p.length; j = i++) {
    const [ax, ay] = p[j], [bx, by] = p[i];
    if (ay <= y !== by <= y && x < ax + ((y - ay) / (by - ay)) * (bx - ax)) n += by > ay ? 1 : -1;
  }
  return even ? n & 1 : n !== 0;
};
const near = (subs, x, y, r) => {
  const r2 = r * r;
  for (const { p, closed } of subs) {
    if (p.length === 1 && !closed) continue;
    const m = closed ? p.length : p.length - 1;
    for (let i = 0; i < m; i++) {
      const a = p[i], b = p[(i + 1) % p.length], dx = b[0] - a[0], dy = b[1] - a[1], l = dx * dx + dy * dy;
      const t = l ? Math.max(0, Math.min(1, ((x - a[0]) * dx + (y - a[1]) * dy) / l)) : 0, ex = x - a[0] - t * dx, ey = y - a[1] - t * dy;
      if (ex * ex + ey * ey <= r2) return true;
    }
  }
  return false;
};
const hex = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));

/** Each paint of `svg` as its coverage of a `size` px square, kept: an ink, a ground or a zoom changes nothing of it. */
const kept = new Map();
export function coverage(svg, size, base) {
  const key = `${size}|${JSON.stringify(base ?? 0)}|${svg}`;
  if (kept.has(key)) return kept.get(key);
  const { box, out } = shapes(svg, base), k = Math.max(box[2], box[3]) / size, ss = size > 64 ? 3 : size > 32 ? 4 : 8, res = [];
  for (const s of out) for (const [paint, op, r] of [[s.fill, s.op * s.fop, 0], [s.stroke, s.op, s.w / 2]]) {
    if (paint === "none") continue;
    const cov = new Float32Array(size * size), pts = s.subs.flatMap((q) => q.p);
    const lo = (e) => Math.max(0, Math.floor((Math.min(...pts.map((q) => q[e])) - r - box[e]) / k)), hi = (e) => Math.min(size - 1, Math.ceil((Math.max(...pts.map((q) => q[e])) + r - box[e]) / k));
    for (let j = lo(1); j <= hi(1); j++) for (let i = lo(0); i <= hi(0); i++) {
      let n = 0;
      for (let v = 0; v < ss; v++) for (let u = 0; u < ss; u++) {
        const px = box[0] + (i + (u + 0.5) / ss) * k, py = box[1] + (j + (v + 0.5) / ss) * k;
        if (r ? near(s.subs, px, py, r) : inside(s.subs, px, py, s.even)) n++;
      }
      cov[j * size + i] = n / ss / ss;
    }
    res.push({ paint, op, cov });
  }
  kept.set(key, res);
  return res;
}

export class Sheet {
  constructor(w, h, bg) { this.w = w; this.h = h; this.px = new Float32Array(w * h * 3); const c = hex(bg); for (let i = 0; i < w * h; i++) this.px.set(c, i * 3); }
  rect(x, y, w, h, bg) { const c = hex(bg); for (let j = y; j < y + h; j++) for (let i = x; i < x + w; i++) this.px.set(c, (j * this.w + i) * 3); }
  /** `svg` drawn `size` px square at x,y in `color`; `zoom` repeats each pixel (to see what a small size really does). */
  icon(svg, x, y, size, color, { base, zoom = 1 } = {}) {
    const ink = hex(color);
    for (const { paint, op, cov } of coverage(svg, size, base)) {
      const p = paint === "currentColor" ? ink : hex(paint);
      for (let n = 0; n < cov.length; n++) {
        if (!cov[n]) continue;
        const i = n % size, j = (n - i) / size, q = cov[n] * op;
        for (let v = 0; v < zoom; v++) for (let u = 0; u < zoom; u++) {
          const at = ((y + j * zoom + v) * this.w + x + i * zoom + u) * 3;
          for (let e = 0; e < 3; e++) this.px[at + e] += (p[e] - this.px[at + e]) * q;
        }
      }
    }
  }
  png() {
    const raw = Buffer.alloc((this.w * 3 + 1) * this.h);
    for (let j = 0; j < this.h; j++) for (let i = 0; i < this.w * 3; i++) raw[j * (this.w * 3 + 1) + 1 + i] = Math.round(this.px[j * this.w * 3 + i]);
    const crcT = Array.from({ length: 256 }, (_, n) => { for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1; return n >>> 0; });
    const crc = (b) => { let c = 0xffffffff; for (const v of b) c = crcT[(c ^ v) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };
    const chunk = (t, d) => { const l = Buffer.alloc(4), e = Buffer.alloc(4), b = Buffer.concat([Buffer.from(t), d]); l.writeUInt32BE(d.length); e.writeUInt32BE(crc(b)); return Buffer.concat([l, b, e]); };
    const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(this.w, 0); ihdr.writeUInt32BE(this.h, 4); ihdr[8] = 8; ihdr[9] = 2;
    return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
  }
}
