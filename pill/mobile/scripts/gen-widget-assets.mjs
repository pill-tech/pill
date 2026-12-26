#!/usr/bin/env node
// The widgets' marks and glyphs (Wave N7b, wiki `ux/widgets` §2 and §8), written from the official files, never drawn
// by hand: the brand kit's SVGs (copied verbatim into `pill/mobile/widgets-brand/`) cropped to the spec's boxes, and the
// 22 project glyphs plus `i-mic` and `i-compose` lifted from the web app's own sprite (`client/app/src/design/sprite.svg`).
// `sprite-glyph.mjs` reads a symbol and writes it for each platform, its lines as lines and its solid parts solid.
//
//   node scripts/gen-widget-assets.mjs           writes the iOS asset catalog and the Android vector drawables
//   node scripts/gen-widget-assets.mjs --check   exits 1 when a written file differs from what it would write
//
// iOS: `ios/PillWidgets/Assets.xcassets`, one SVG per image set (vector kept; glyphs and the one-color marks as
// templates, tinted by the widget). Android: `android/app/src/main/res/drawable/widget_*.xml` VectorDrawables (the
// SVG's own geometry: ellipses, circles and rects written as arcs, gradients as `aapt:attr` gradients).

import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { androidGlyph, attrs, fmt, iosGlyph, num, pathOf, symbolOf } from "./sprite-glyph.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const MOBILE = resolve(HERE, "..");
const BRAND = join(MOBILE, "widgets-brand");
const SPRITE = resolve(MOBILE, "../client/app/src/design/sprite.svg");
const UI = resolve(MOBILE, "../client/app/src/ui.tsx");
const XCASSETS = join(MOBILE, "ios/PillWidgets/Assets.xcassets");
const DRAWABLE = join(MOBILE, "android/app/src/main/res/drawable");
const check = process.argv.includes("--check");

/**
 * The marks: source file, crop (the spec's viewBox), whether it is one color (a template on iOS), and the tallest it is
 * drawn on iOS, in points (`WidgetViews.swift`): the size its image set declares. WidgetKit refuses to archive an image
 * with too many pixels, counted at the image's own size and not its frame's (`WIDGET_IMAGE_MAX_PX`), so a mark never goes
 * in at the brand file's size (360 x 500 pt is 1080 x 1500 at 3x).
 */
export const MARKS = [
  { name: "buddy_small", file: "pill-dev-mascot-small.svg", crop: [76, 6, 360, 500], template: false, points: 24 },
  { name: "buddy_full", file: "pill-dev-mascot.svg", crop: [91, 25, 330, 466], template: false, points: 150 },
  { name: "buddy_mono", file: "pill-dev-mascot-mono-white.svg", crop: [91, 25, 330, 466], template: true, points: 150 },
  { name: "capsule_mono", file: "pill-dev-capsule-mono-white.svg", crop: [0, 0, 170.71, 170.71], template: true, points: 16 },
];

/**
 * The most pixels an image set may hold at 3x. Apple gives no number. The limits developers report move with the device
 * and the widget's size: Wikipedia's iOS app met one of about 422,840 px on an iPad (wikimedia/wikipedia-ios PR 6036),
 * and three of them fit 4.4 times the widget's own area in pixels, which for the smallest widget here, a 72 pt Lock
 * Screen circle, would be about 205,000 px at 3x. This stays under that; the largest mark is 143,550 px.
 */
export const WIDGET_IMAGE_MAX_PX = 150_000;

/** The glyph names the app draws (`GLYPH_DRAWINGS` in ui.tsx) and their sprite symbols, read from the source. */
export function glyphs() {
  const ui = readFileSync(UI, "utf8");
  const block = ui.slice(ui.indexOf("export const GLYPH_DRAWINGS"), ui.indexOf("};", ui.indexOf("export const GLYPH_DRAWINGS")));
  const out = [...block.matchAll(/^\s*([a-z]+): \["[^"]+", "(i-[a-z-]+)"\]/gm)].map((m) => ({ name: m[1], symbol: m[2] }));
  if (out.length !== 22) throw new Error(`expected 22 glyphs in GLYPH_DRAWINGS, found ${out.length}`);
  return out;
}

// ---------------------------------------------------------------------------------------------------- SVG reading

/** The bounding box of path data (endpoints and arc extremes, enough for these marks' gradients). */
function bbox(d) {
  const toks = d.match(/[a-zA-Z]|-?(?:\d+\.?\d*|\.\d+)(?:e-?\d+)?/g);
  let i = 0, x = 0, y = 0, sx = 0, sy = 0, cmd = "";
  const xs = [], ys = [];
  const add = (px, py) => (xs.push(px), ys.push(py));
  const n = () => Number(toks[i++]);
  while (i < toks.length) {
    if (/[a-zA-Z]/.test(toks[i])) cmd = toks[i++];
    const rel = cmd === cmd.toLowerCase();
    switch (cmd.toUpperCase()) {
      case "M": { const nx = n(), ny = n(); x = rel ? x + nx : nx; y = rel ? y + ny : ny; sx = x; sy = y; add(x, y); cmd = rel ? "l" : "L"; break; }
      case "L": { const nx = n(), ny = n(); x = rel ? x + nx : nx; y = rel ? y + ny : ny; add(x, y); break; }
      case "H": { const nx = n(); x = rel ? x + nx : nx; add(x, y); break; }
      case "V": { const ny = n(); y = rel ? y + ny : ny; add(x, y); break; }
      case "Q": { n(); n(); const nx = n(), ny = n(); x = rel ? x + nx : nx; y = rel ? y + ny : ny; add(x, y); break; }
      case "A": {
        const r = n(), r2 = n(); n(); n(); n();
        const nx = n(), ny = n();
        const ex = rel ? x + nx : nx, ey = rel ? y + ny : ny;
        // These marks' arcs are half circles across their chord: the far point sits r off the chord's middle.
        const mx = (x + ex) / 2, my = (y + ey) / 2;
        if (Math.abs(ey - y) < 1e-6 && Math.abs(Math.abs(ex - x) - 2 * r) < 1e-6) add(mx, my + (ex > x ? -r2 : r2));
        x = ex; y = ey; add(x, y);
        break;
      }
      case "Z": x = sx; y = sy; cmd = ""; break;
      default: throw new Error(`bbox: unsupported ${cmd}`);
    }
  }
  return { x0: Math.min(...xs), y0: Math.min(...ys), x1: Math.max(...xs), y1: Math.max(...ys) };
}

function readSvg(text) {
  const grads = {};
  for (const m of text.matchAll(/<(linearGradient|radialGradient)([^>]*)>(.*?)<\/\1>/g)) {
    const a = attrs(m[2]);
    grads[a.id] = { kind: m[1], a, stops: [...m[3].matchAll(/<stop([^>]*)\/>/g)].map((s) => attrs(s[1])) };
  }
  const g = /<g transform="translate\(([-\d.]+) ([-\d.]+)\) rotate\(([-\d.]+)\)">(.*?)<\/g>/.exec(text);
  if (!g) throw new Error("expected one <g transform=translate rotate>");
  const shapes = [...g[4].matchAll(/<(path|circle|ellipse|rect)\b([^>]*?)\/>/g)].map((m) => ({ kind: m[1], a: attrs(m[2]) }));
  return { grads, tx: num(g[1]), ty: num(g[2]), rot: num(g[3]), shapes };
}

// ---------------------------------------------------------------------------------------------------- writers

const color = (c, opacity) => {
  let hex = c.toUpperCase();
  if (hex === "#FFF") hex = "#FFFFFF";
  if (!/^#[0-9A-F]{6}$/.test(hex)) throw new Error(`color ${c}`);
  const alpha = opacity === undefined ? "FF" : Math.round(num(opacity) * 255).toString(16).toUpperCase().padStart(2, "0");
  return `#${alpha}${hex.slice(1)}`;
};

function gradientXml(grad, box) {
  const w = box.x1 - box.x0, h = box.y1 - box.y0;
  const items = grad.stops.map((s) => `                <item android:offset="${fmt(num(s.offset))}" android:color="${color(s["stop-color"])}"/>`).join("\n");
  let head;
  if (grad.kind === "linearGradient") {
    const p = (k, d) => num(grad.a[k] ?? d);
    head = `android:type="linear" android:startX="${fmt(box.x0 + p("x1", 0) * w)}" android:startY="${fmt(box.y0 + p("y1", 0) * h)}" android:endX="${fmt(box.x0 + p("x2", 1) * w)}" android:endY="${fmt(box.y0 + p("y2", 0) * h)}"`;
  } else {
    // objectBoundingBox radii stretch into an ellipse on a box that is not square; a VectorDrawable's radial is a
    // circle, so its radius is the mean of the two.
    const r = num(grad.a.r ?? 0.5) * (w + h) / 2;
    head = `android:type="radial" android:centerX="${fmt(box.x0 + num(grad.a.cx ?? 0.5) * w)}" android:centerY="${fmt(box.y0 + num(grad.a.cy ?? 0.5) * h)}" android:gradientRadius="${fmt(r)}"`;
  }
  return `            <aapt:attr name="android:fillColor">\n              <gradient ${head}>\n${items}\n              </gradient>\n            </aapt:attr>`;
}

function androidMark(mark) {
  const svg = readSvg(readFileSync(join(BRAND, mark.file), "utf8"));
  const [cx, cy, cw, ch] = mark.crop;
  const height = 24, width = Math.round((cw / ch) * height * 1000) / 1000;
  let usesAapt = false;
  const paths = svg.shapes.map(({ kind, a }) => {
    const d = pathOf(kind, a);
    const lines = [`android:pathData="${d}"`];
    const fill = a.fill ?? (a.stroke && kind === "path" && !a.fill ? "none" : "#000000");
    let inner = "";
    if (fill.startsWith("url(#")) {
      usesAapt = true;
      inner = gradientXml(svg.grads[fill.slice(5, -1)], bbox(d));
    } else if (fill !== "none") lines.push(`android:fillColor="${color(fill, a["fill-opacity"])}"`);
    if (a["fill-rule"] === "evenodd") lines.push(`android:fillType="evenOdd"`);
    if (a.stroke) {
      lines.push(`android:strokeColor="${color(a.stroke, a["stroke-opacity"])}"`, `android:strokeWidth="${a["stroke-width"] ?? 1}"`);
      if (a["stroke-linecap"]) lines.push(`android:strokeLineCap="${a["stroke-linecap"]}"`);
      if (a["stroke-linejoin"]) lines.push(`android:strokeLineJoin="${a["stroke-linejoin"]}"`);
    }
    const open = `        <path\n            ${lines.join("\n            ")}`;
    return inner ? `${open}>\n${inner}\n        </path>` : `${open}/>`;
  });
  return `<?xml version="1.0" encoding="utf-8"?>
<!-- Generated by pill/mobile/scripts/gen-widget-assets.mjs from widgets-brand/${mark.file} (crop ${mark.crop.join(" ")}). Do not edit. -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"${usesAapt ? `\n    xmlns:aapt="http://schemas.android.com/aapt"` : ""}
    android:width="${width}dp"
    android:height="${height}dp"
    android:viewportWidth="${cw}"
    android:viewportHeight="${ch}">
    <group android:translateX="${fmt(-cx)}" android:translateY="${fmt(-cy)}">
      <group android:translateX="${fmt(svg.tx)}" android:translateY="${fmt(svg.ty)}" android:rotation="${fmt(svg.rot)}">
${paths.join("\n")}
      </group>
    </group>
</vector>
`;
}

const iosMarkSvg = (mark) => {
  const text = readFileSync(join(BRAND, mark.file), "utf8").trim();
  const [x, y, w, h] = mark.crop;
  return text.replace(/viewBox="[^"]*" width="[^"]*" height="[^"]*"/, `viewBox="${x} ${y} ${w} ${h}" width="${fmt((mark.points * w) / h)}" height="${mark.points}"`).replace(/<title>.*?<\/title>/, "") + "\n";
};
const imageset = (file, template) =>
  JSON.stringify({ images: [{ filename: file, idiom: "universal" }], info: { author: "xcode", version: 1 }, properties: { "preserves-vector-representation": true, ...(template ? { "template-rendering-intent": "template" } : { "template-rendering-intent": "original" }) } }, null, 2) + "\n";

// ---------------------------------------------------------------------------------------------------- inline capsule

// The Lock Screen's inline family draws an image at its own size and ignores any frame, so the capsule it shows is a
// bitmap already 19 pt square (`ux/widgets` §4: "capsule 19 and `4 waiting`"): the one-color capsule's own geometry
// (its file's path data, read below), filled 8 x 8 samples to the pixel, written as uncompressed PNGs so the bytes are
// the same on every machine.

/** The capsule file's two halves, as numbers: translate, rotation, seam and radius from its path data. */
function capsuleGeometry() {
  const svg = readSvg(readFileSync(join(BRAND, "pill-dev-capsule-mono-white.svg"), "utf8"));
  const view = /viewBox="0 0 ([\d.]+) ([\d.]+)"/.exec(readFileSync(join(BRAND, "pill-dev-capsule-mono-white.svg"), "utf8"));
  const left = /^M(-?[\d.]+) (-?[\d.]+) H(-?[\d.]+) A([\d.]+) /.exec(svg.shapes[0].a.d.replace(/\s+/g, " "));
  if (!view || !left || svg.shapes.length !== 2) throw new Error("the capsule file is not the two halves it was");
  return { box: num(view[1]), tx: svg.tx, ty: svg.ty, rot: svg.rot, seam: -num(left[1]), half: -num(left[2]), end: -num(left[3]), r: num(left[4]) };
}

function capsuleAlpha(size) {
  const g = capsuleGeometry();
  const inside = (x, y) => {
    // Back from the drawing's space into the halves' own (undoing translate, then rotate).
    const a = (-g.rot * Math.PI) / 180;
    const dx = x - g.tx, dy = y - g.ty;
    const u = dx * Math.cos(a) - dy * Math.sin(a), v = dx * Math.sin(a) + dy * Math.cos(a);
    if (Math.abs(v) > g.half) return false;
    const au = Math.abs(u);
    if (au < g.seam) return false;
    if (au <= g.end) return true;
    return (au - g.end) ** 2 + v * v <= g.r * g.r;
  };
  const S = 8;
  const out = new Uint8Array(size * size);
  for (let py = 0; py < size; py++)
    for (let px = 0; px < size; px++) {
      let n = 0;
      for (let sy = 0; sy < S; sy++)
        for (let sx = 0; sx < S; sx++) if (inside(((px + (sx + 0.5) / S) / size) * g.box, ((py + (sy + 0.5) / S) / size) * g.box)) n++;
      out[py * size + px] = Math.round((n / (S * S)) * 255);
    }
  return out;
}

const CRC = new Uint32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
const crc32 = (buf) => {
  let c = 0xffffffff;
  for (const b of buf) c = CRC[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
};

/** A white RGBA PNG with the given alpha, its image data in stored (uncompressed) deflate blocks. */
export function pngOf(size, alpha) {
  const raw = Buffer.alloc(size * (1 + size * 4));
  for (let y = 0; y < size; y++) {
    raw[y * (1 + size * 4)] = 0;
    for (let x = 0; x < size; x++) raw.set([255, 255, 255, alpha[y * size + x]], y * (1 + size * 4) + 1 + x * 4);
  }
  const blocks = [];
  for (let at = 0; at < raw.length || at === 0; at += 65535) {
    const piece = raw.subarray(at, at + 65535);
    const last = at + 65535 >= raw.length ? 1 : 0;
    blocks.push(Buffer.from([last, piece.length & 0xff, piece.length >> 8, ~piece.length & 0xff, (~piece.length >> 8) & 0xff]), piece);
    if (last) break;
  }
  let a = 1, b = 0;
  for (const byte of raw) ((a = (a + byte) % 65521), (b = (b + a) % 65521));
  const adler = Buffer.alloc(4);
  adler.writeUInt32BE(((b << 16) | a) >>> 0);
  const idat = Buffer.concat([Buffer.from([0x78, 0x01]), ...blocks, adler]);
  const chunk = (type, data) => {
    const head = Buffer.alloc(8);
    head.writeUInt32BE(data.length);
    head.write(type, 4, "ascii");
    const crc = Buffer.alloc(4);
    crc.writeUInt32BE(crc32(Buffer.concat([head.subarray(4), data])));
    return Buffer.concat([head, data, crc]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr.set([8, 6, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", ihdr), chunk("IDAT", idat), chunk("IEND", Buffer.alloc(0))]);
}

/** The inline capsule's points, and its image set at 1x, 2x and 3x. */
export const INLINE_CAPSULE_PT = 19;

// ---------------------------------------------------------------------------------------------------- run

/** Every file and what it holds, its glyphs drawn from `sprite` (the app's, unless a test brings another). */
export function plan(sprite = readFileSync(SPRITE, "utf8")) {
  const files = new Map();
  files.set(join(XCASSETS, "Contents.json"), JSON.stringify({ info: { author: "xcode", version: 1 } }, null, 2) + "\n");
  const camel = (s) => s.replace(/(^|_)([a-z])/g, (_, __, c) => c.toUpperCase());
  for (const mark of MARKS) {
    const set = `${camel(mark.name)}.imageset`;
    files.set(join(XCASSETS, set, `${mark.name}.svg`), iosMarkSvg(mark));
    files.set(join(XCASSETS, set, "Contents.json"), imageset(`${mark.name}.svg`, mark.template));
    files.set(join(DRAWABLE, `widget_${mark.name}.xml`), androidMark(mark));
  }
  // The icon system's one line, on its 24 grid (assets/brand/icon-system/README.md).
  const LINE = 2;
  const all = [...glyphs().map((g) => ({ name: `glyph_${g.name}`, symbol: g.symbol, stroke: LINE })), { name: "glyph_mic", symbol: "i-mic", stroke: LINE }, { name: "glyph_compose", symbol: "i-compose", stroke: LINE }];
  for (const g of all) {
    const symbol = symbolOf(sprite, g.symbol);
    const set = `${camel(g.name)}.imageset`;
    files.set(join(XCASSETS, set, `${g.name}.svg`), iosGlyph(symbol, g.stroke));
    files.set(join(XCASSETS, set, "Contents.json"), imageset(`${g.name}.svg`, true));
    files.set(join(DRAWABLE, `widget_${g.name}.xml`), androidGlyph(symbol, g.stroke, `Generated by pill/mobile/scripts/gen-widget-assets.mjs from sprite.svg (${g.symbol}). Do not edit; tinted by the widget.`));
  }
  const inline = join(XCASSETS, "CapsuleMonoInline.imageset");
  const scales = [1, 2, 3];
  for (const k of scales) files.set(join(inline, `capsule_mono_inline@${k}x.png`), pngOf(INLINE_CAPSULE_PT * k, capsuleAlpha(INLINE_CAPSULE_PT * k)));
  files.set(
    join(inline, "Contents.json"),
    JSON.stringify({ images: scales.map((k) => ({ filename: `capsule_mono_inline@${k}x.png`, idiom: "universal", scale: `${k}x` })), info: { author: "xcode", version: 1 }, properties: { "template-rendering-intent": "template" } }, null, 2) + "\n",
  );
  return files;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const files = plan();
  let stale = 0;
  for (const [path, text] of files) {
    const binary = Buffer.isBuffer(text);
    const now = existsSync(path) ? readFileSync(path, binary ? undefined : "utf8") : null;
    if (binary ? now !== null && now.equals(text) : now === text) continue;
    stale++;
    if (check) console.error(`stale: ${path}`);
    else {
      mkdirSync(dirname(path), { recursive: true });
      writeFileSync(path, text);
    }
  }
  // Nothing left over from an earlier run: every widget_* drawable and image set is one this run writes.
  const extra = [
    ...(existsSync(DRAWABLE) ? readdirSync(DRAWABLE).filter((f) => f.startsWith("widget_") && f.endsWith(".xml")).map((f) => join(DRAWABLE, f)) : []),
    ...(existsSync(XCASSETS) ? readdirSync(XCASSETS).filter((f) => f.endsWith(".imageset")).map((f) => join(XCASSETS, f, "Contents.json")) : []),
  ].filter((p) => !files.has(p));
  for (const p of extra) {
    stale++;
    if (check) console.error(`left over: ${p}`);
    else rmSync(p.endsWith("Contents.json") ? dirname(p) : p, { recursive: true });
  }
  if (check && stale) process.exit(1);
  console.log(check ? `widget assets current (${files.size} files)` : `widget assets written (${files.size} files, ${stale} changed)`);
}
