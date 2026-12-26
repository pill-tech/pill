// Large files as people make them, for the tests and pictures of files of any size (`deliverables-large-shots.mjs`,
// `no-too-large-browser.test.mjs`): each is drawn from numbers alone, so a run needs no file of its own, and each reads as
// what it is once it is on screen (a view over a lake, a forest, a knot, a settings page), never as noise.

import { crc32, deflateSync } from "node:zlib";

export const MiB = 1 << 20;

/** `px` (RGB rows, each led by a filter byte of 0) as a PNG, stored rather than squeezed so it weighs what a real capture does. */
function png(w, h, px) {
  const chunk = (type, data) => {
    const body = Buffer.concat([Buffer.from(type), data]);
    const len = Buffer.alloc(4), crc = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    crc.writeUInt32BE(crc32(body) >>> 0);
    return Buffer.concat([len, body, crc]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(w, 0);
  head.writeUInt32BE(h, 4);
  head.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from("89504e470d0a1a0a", "hex"), chunk("IHDR", head), chunk("IDAT", deflateSync(px, { level: 0 })), chunk("IEND", Buffer.alloc(0))]);
}

/** A settings screen: its side list, and rows with a mark each. */
export function screenshot(w, h, seed) {
  const row = w * 3 + 1;
  const px = Buffer.alloc(row * h);
  const hues = [[86, 124, 141], [122, 140, 92], [150, 108, 120], [104, 112, 156]];
  const [r, g, b] = hues[seed % hues.length];
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const at = y * row + 1 + x * 3;
      const side = x < w * 0.28;
      const line = !side && y > 40 && (y - 40) % 46 < 34 && x > w * 0.34 && x < w * 0.94;
      const mark = line && x < w * 0.34 + 26 && (y - 40) % 46 > 6 && (y - 40) % 46 < 28;
      const c = mark ? [r, g, b] : line ? [255, 255, 255] : side ? [232, 230, 224] : [244, 242, 237];
      px[at] = c[0]; px[at + 1] = c[1]; px[at + 2] = c[2];
    }
  return png(w, h, px);
}

const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * Math.max(0, Math.min(1, t)));
/** A ridge's height at `x` (0 to 1), as a part of the picture's own. */
const ridge = (x, base, high, k) => base - high * (0.5 + 0.28 * Math.sin(x * 5.1 + k) + 0.16 * Math.sin(x * 11.7 + k * 2.3) + 0.06 * Math.sin(x * 31 + k * 5));

/** A photograph's stand-in: a low sun over ridges and a lake, `w` by `h`. */
export function lake(w, h) {
  const row = w * 3 + 1;
  const px = Buffer.alloc(row * h);
  const shore = 0.64;
  const layers = [
    { c: [148, 158, 168], base: 0.6, high: 0.24, k: 0.4 },
    { c: [103, 119, 128], base: 0.63, high: 0.17, k: 2.2 },
    { c: [58, 78, 80], base: 0.655, high: 0.09, k: 4.1 },
  ];
  const tops = layers.map((l) => Float32Array.from({ length: w }, (_, x) => ridge(x / w, l.base, l.high, l.k)));
  /** What stands at a point over the shore. */
  const above = (x, y) => {
    for (let i = layers.length - 1; i >= 0; i--) if (y >= tops[i][x]) return layers[i].c;
    const d = Math.hypot((x / w - 0.66) * (w / h), y - 0.3);
    if (d < 0.052) return [255, 244, 214];
    return mix(mix([116, 147, 176], [244, 206, 166], (y / shore) ** 1.4), [255, 236, 196], Math.max(0, 1 - d / 0.42) ** 2 * 0.8);
  };
  for (let py = 0; py < h; py++) {
    const y = py / h;
    for (let x = 0; x < w; x++) {
      let c;
      if (y < shore) c = above(x, y);
      else {
        const deep = (y - shore) / (1 - shore);
        const sway = Math.round(Math.sin(py * 0.21 + x * 0.004) * (2 + deep * w * 0.006));
        const from = Math.max(0, Math.min(w - 1, x + sway));
        c = mix(above(from, shore - deep * shore * 0.92), [38, 58, 74], 0.28 + deep * 0.4);
        if (Math.sin(py * 0.9 / (0.3 + deep) + Math.sin(x * 0.011) * 3) > 0.93) c = mix(c, [255, 240, 210], 0.16);
      }
      const at = py * row + 1 + x * 3;
      px[at] = c[0]; px[at + 1] = c[1]; px[at + 2] = c[2];
    }
  }
  return png(w, h, px);
}

/** A drawing of at least `bytes`: hills under a low sun, a path of its own for every pine on them. */
export function forest(bytes, w = 1200, h = 800) {
  const hills = [
    { base: 0.62, high: 0.3, k: 1.1, hill: "#9FB0A8", pine: ["#8FA39A", "#869B92"], size: 5 },
    { base: 0.78, high: 0.26, k: 3.0, hill: "#64806F", pine: ["#547162", "#4C6859"], size: 9 },
    { base: 0.98, high: 0.24, k: 5.2, hill: "#33503F", pine: ["#2A4435", "#243C2F"], size: 16 },
  ];
  const top = (l, x) => ridge(x / w, l.base, l.high, l.k) * h;
  let seed = 7;
  const any = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const pine = (x, y, s, fill) => {
    const n = (v) => v.toFixed(1);
    return `<path d="M${n(x)} ${n(y - s * 2)}l${n(-s * 0.42)} ${n(s * 0.8)}h${n(s * 0.2)}l${n(-s * 0.34)} ${n(s * 0.9)}h${n(s * 1.12)}l${n(-s * 0.34)} ${n(-s * 0.9)}h${n(s * 0.2)}z" fill="${fill}"/>`;
  };
  const out = [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><defs><linearGradient id="sky" x2="0" y2="1"><stop stop-color="#B9CCD3"/><stop offset=".7" stop-color="#F3E3C8"/></linearGradient></defs><rect width="${w}" height="${h}" fill="url(#sky)"/><circle cx="${w * 0.68}" cy="${h * 0.24}" r="${h * 0.07}" fill="#FFF6DF"/>`,
  ];
  const each = Math.ceil(bytes / hills.length / 84);
  for (const l of hills) {
    out.push(`<path d="M0 ${h}${Array.from({ length: 121 }, (_, i) => `L${(i * w) / 120} ${top(l, (i * w) / 120).toFixed(1)}`).join("")}L${w} ${h}z" fill="${l.hill}"/>`);
    // Back to front, so each stands before the one up the hill from it.
    const trees = Array.from({ length: each }, () => {
      const x = any() * w;
      return { x, y: top(l, x) + l.size * 0.4 + any() ** 1.6 * (h - top(l, x)) };
    }).sort((a, b) => a.y - b.y);
    for (const t of trees) out.push(pine(t.x, t.y, l.size * (0.8 + any() * 0.5), l.pine[any() < 0.5 ? 0 : 1]));
  }
  out.push("</svg>");
  return Buffer.from(out.join(""));
}

/** A knot as a binary STL of about `bytes`. */
export function knot(bytes) {
  const around = 120;
  const along = Math.ceil(bytes / 50 / 2 / around);
  const at = (t) => {
    const r = 2 + Math.cos(3 * t);
    return [r * Math.cos(2 * t), r * Math.sin(2 * t), 1.15 * Math.sin(3 * t)];
  };
  const sub = (a, b) => a.map((v, i) => v - b[i]);
  const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
  const unit = (a) => a.map((v) => v / (Math.hypot(...a) || 1));
  const ring = Array.from({ length: along }, (_, i) => {
    const t = (i / along) * 2 * Math.PI;
    const p = at(t);
    const dir = unit(sub(at(t + 1e-3), p));
    const side = unit(cross(dir, [0, 0, 1]));
    const up = cross(side, dir);
    return Array.from({ length: around }, (_, j) => {
      const a = (j / around) * 2 * Math.PI;
      return p.map((v, k) => 12 * (v + 0.52 * (Math.cos(a) * side[k] + Math.sin(a) * up[k])));
    });
  });
  const count = along * around * 2;
  const out = Buffer.alloc(84 + count * 50);
  out.write("a knot", 0);
  out.writeUInt32LE(count, 80);
  let o = 84;
  const face = (a, b, c) => {
    for (const v of [unit(cross(sub(b, a), sub(c, a))), a, b, c]) for (const n of v) o = out.writeFloatLE(n, o);
    o += 2;
  };
  for (let i = 0; i < along; i++)
    for (let j = 0; j < around; j++) {
      const a = ring[i], b = ring[(i + 1) % along], k = (j + 1) % around;
      face(a[j], b[j], b[k]);
      face(a[j], b[k], a[k]);
    }
  return out;
}

/** A TypeScript file of at least `bytes`, as a code generator writes one. */
export function generated(bytes) {
  const out = ["// Made by the route generator. Do not edit by hand.\n\nimport { route } from \"./router\";\n\n"];
  for (let i = 0, n = 0; n < bytes; i++) {
    out.push(`export const order${i} = route({\n  path: "/orders/${i}",\n  method: "${i % 3 ? "GET" : "POST"}",\n  cache: ${i % 7 === 0},\n});\n\n`);
    n += out.at(-1).length;
  }
  return Buffer.from(out.join(""));
}

/** A recording's first bytes, then as many as asked: read by its name and type, never played. */
export const recording = (bytes) => Buffer.concat([Buffer.from("0000001c6674797069736f6d0000020069736f6d69736f326d703431", "hex"), Buffer.alloc(bytes, 0x21)]);

/** Lines made by `line(i)` until they weigh `bytes`. */
export const linesOf = (bytes, line) => {
  const out = [];
  for (let i = 0, n = 0; n < bytes; i++) {
    out.push(line(i));
    n += out[i].length + 1;
  }
  return out.join("\n");
};
