#!/usr/bin/env node
// The share sheet's drawings (Wave N6 round 2, waves/active #41744 section 6), written from the official files, never
// drawn by hand: Glossy Buddy's two cuts (the small one from the web app's own `client/app/src/design/`, the full one
// copied verbatim from the brand kit into `pill/mobile/share-brand/`), each cropped to the spec's view box, and the
// sheet's glyphs lifted from the web app's sprite (`client/app/src/design/sprite.svg`): ten of its own (`i-x`
// twice: Close, and Clear) and the 22 project glyphs of `GLYPH_DRAWINGS` (ui.tsx), all at the icon system's one line
// (`LINE`), but a bare sign's own heavier one (`i-x` carries 2.5): `sprite-glyph.mjs` reads each symbol and writes it for each platform, its lines as
// lines with round caps and joins, its solid parts solid.
//
//   node scripts/gen-share-assets.mjs           writes them
//   node scripts/gen-share-assets.mjs --check   exits 1 when a written file differs from what it would write
//
// iOS: `ios/PillShareExtension/Assets.xcassets` (one SVG per image set, vector kept; glyphs as templates tinted by the
// sheet) and `ios/PillShareExtension/ShareGlyphs.swift` (the names). Android: `res/drawable/share_*.xml`
// VectorDrawables and `share/ShareGlyphs.kt` (every drawable by its R id, so none is looked up by a built string).
// Its own paths only: Wave N7b's widget assets (`gen-widget-assets.mjs`, `PillWidgets/`, `widget_*`) are not touched.
// The SVG reading and writing below is N7b's, as proven there.

import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { androidGlyph, attrs, fmt, iosGlyph, num, pathOf, symbolOf } from "./sprite-glyph.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const MOBILE = resolve(HERE, "..");
const DESIGN = resolve(MOBILE, "../client/app/src/design");
const SPRITE = join(DESIGN, "sprite.svg");
const UI = resolve(MOBILE, "../client/app/src/ui.tsx");
const XCASSETS = join(MOBILE, "ios/PillShareExtension/Assets.xcassets");
const SWIFT = join(MOBILE, "ios/PillShareExtension/ShareGlyphs.swift");
const DRAWABLE = join(MOBILE, "android/app/src/main/res/drawable");
const KOTLIN = join(MOBILE, "android/app/src/main/java/dev/pill/app/share/ShareGlyphs.kt");
const check = process.argv.includes("--check");

/** Glossy Buddy's cuts: source file, crop (the spec's view box). Full color, never a template. */
export const MARKS = [
  { name: "buddy_small", path: join(DESIGN, "pill-dev-mascot-small.svg"), from: "client/app/src/design/pill-dev-mascot-small.svg", crop: [76, 6, 360, 500] },
  { name: "buddy_full", path: join(MOBILE, "share-brand/pill-dev-mascot.svg"), from: "share-brand/pill-dev-mascot.svg", crop: [91, 25, 330, 466] },
];

/** The icon system's one line, on its 24 grid (assets/brand/icon-system/README.md). */
const LINE = 2;
/** The sheet's own glyphs: its name, the sprite symbol, the stroke. */
export const ICONS = [
  { name: "close", symbol: "i-x", stroke: LINE },
  { name: "doc", symbol: "i-doc", stroke: LINE },
  { name: "mic", symbol: "i-mic", stroke: LINE },
  { name: "link", symbol: "i-link", stroke: LINE },
  { name: "words", symbol: "i-words", stroke: LINE },
  { name: "img", symbol: "i-img", stroke: LINE },
  { name: "bubble", symbol: "i-bubble", stroke: LINE },
  // Seven or more places (#43189): `All projects` and the list's field, its Back, and Clear (at 12 in a 28 circle).
  { name: "search", symbol: "i-search", stroke: LINE },
  { name: "back", symbol: "i-back", stroke: LINE },
  { name: "clear", symbol: "i-x", stroke: LINE },
];

/** The project glyph names the app draws (`GLYPH_DRAWINGS` in ui.tsx) and their sprite symbols, read from the source. */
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
  const svg = readSvg(readFileSync(mark.path, "utf8"));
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
<!-- Generated by pill/mobile/scripts/gen-share-assets.mjs from ${mark.from} (crop ${mark.crop.join(" ")}). Do not edit. -->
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
  const text = readFileSync(mark.path, "utf8").trim();
  const [x, y, w, h] = mark.crop;
  return text.replace(/viewBox="[^"]*" width="[^"]*" height="[^"]*"/, `viewBox="${x} ${y} ${w} ${h}" width="${w}" height="${h}"`).replace(/<title>.*?<\/title>/, "") + "\n";
};
const imageset = (file, template) =>
  JSON.stringify({ images: [{ filename: file, idiom: "universal" }], info: { author: "xcode", version: 1 }, properties: { "preserves-vector-representation": true, ...(template ? { "template-rendering-intent": "template" } : { "template-rendering-intent": "original" }) } }, null, 2) + "\n";

// ---------------------------------------------------------------------------------------------------- name maps

const camel = (s) => s.replace(/(^|_)([a-z])/g, (_, __, c) => c.toUpperCase());

function swiftMap(icons, projectGlyphs) {
  const line = (k, v) => `        "${k}": "${v}",`;
  return `// Generated by pill/mobile/scripts/gen-share-assets.mjs. Do not edit.
//
// The share sheet's drawings by name, as image sets in \`Assets.xcassets\`: Glossy Buddy's two cuts, the sheet's own
// glyphs, and the 22 project glyphs (\`share.targets\` \`glyph\`). Compiled into the extension, and into the app in Debug
// for the visual preview.

#if DEBUG || PILL_SHARE_EXTENSION
enum ShareArt {
    static let buddySmall = "ShareBuddySmall"
    static let buddyFull = "ShareBuddyFull"
${icons.map((i) => `    static let ${i.name} = "ShareIcon${camel(i.name)}"`).join("\n")}

    /** The image set of a project glyph, or nil for a name this build cannot draw (the letter tile shows). */
    static func glyph(_ name: String?) -> String? {
        guard let name else { return nil }
        return glyphs[name]
    }

    private static let glyphs: [String: String] = [
${projectGlyphs.map((g) => line(g.name, `ShareGlyph${camel(g.name)}`)).join("\n")}
    ]
}
#endif
`.replace("/** The image set of a project glyph, or nil for a name this build cannot draw (the letter tile shows). */", "/// The image set of a project glyph, or nil for a name this build cannot draw (the letter tile shows).");
}

function kotlinMap(icons, projectGlyphs) {
  return `// Generated by pill/mobile/scripts/gen-share-assets.mjs. Do not edit.
package dev.pill.app.share

import dev.pill.app.R

/**
 * The share sheet's drawings by name, each by its R id (none looked up by a built string, so resource shrinking keeps
 * them): Glossy Buddy's two cuts, the sheet's own glyphs, and the 22 project glyphs (\`share.targets\` \`glyph\`).
 * Plain vals, not constants: AGP 8's R ids are not final, so a \`const\` of one would not be a constant.
 */
object ShareGlyphs {
    val BUDDY_SMALL = R.drawable.share_buddy_small
    val BUDDY_FULL = R.drawable.share_buddy_full
${icons.map((i) => `    val ${i.name.toUpperCase()} = R.drawable.share_icon_${i.name}`).join("\n")}

    private val GLYPHS: Map<String, Int> = mapOf(
${projectGlyphs.map((g) => `        "${g.name}" to R.drawable.share_glyph_${g.name},`).join("\n")}
    )

    /** A project glyph's drawable, or null for a name this build cannot draw (the letter tile shows). */
    fun glyph(name: String?): Int? = name?.let { GLYPHS[it] }
}
`;
}

// ---------------------------------------------------------------------------------------------------- run

/** Every file and what it holds, its glyphs drawn from `sprite` (the app's, unless a test brings another). */
export function plan(sprite = readFileSync(SPRITE, "utf8")) {
  const files = new Map();
  files.set(join(XCASSETS, "Contents.json"), JSON.stringify({ info: { author: "xcode", version: 1 } }, null, 2) + "\n");
  for (const mark of MARKS) {
    const set = `Share${camel(mark.name)}.imageset`;
    files.set(join(XCASSETS, set, `share_${mark.name}.svg`), iosMarkSvg(mark));
    files.set(join(XCASSETS, set, "Contents.json"), imageset(`share_${mark.name}.svg`, false));
    files.set(join(DRAWABLE, `share_${mark.name}.xml`), androidMark(mark));
  }
  const projectGlyphs = glyphs();
  const all = [
    ...ICONS.map((i) => ({ file: `share_icon_${i.name}`, set: `ShareIcon${camel(i.name)}`, symbol: i.symbol, stroke: i.stroke })),
    ...projectGlyphs.map((g) => ({ file: `share_glyph_${g.name}`, set: `ShareGlyph${camel(g.name)}`, symbol: g.symbol, stroke: LINE })),
  ];
  for (const g of all) {
    const symbol = symbolOf(sprite, g.symbol);
    files.set(join(XCASSETS, `${g.set}.imageset`, `${g.file}.svg`), iosGlyph(symbol, g.stroke));
    files.set(join(XCASSETS, `${g.set}.imageset`, "Contents.json"), imageset(`${g.file}.svg`, true));
    files.set(join(DRAWABLE, `${g.file}.xml`), androidGlyph(symbol, g.stroke, `Generated by pill/mobile/scripts/gen-share-assets.mjs from sprite.svg (${g.symbol}). Do not edit; tinted by the share sheet.`));
  }
  files.set(SWIFT, swiftMap(ICONS, projectGlyphs));
  files.set(KOTLIN, kotlinMap(ICONS, projectGlyphs));
  return files;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const files = plan();
  let stale = 0;
  for (const [path, text] of files) {
    const now = existsSync(path) ? readFileSync(path, "utf8") : null;
    if (now === text) continue;
    stale++;
    if (check) console.error(`stale: ${path}`);
    else {
      mkdirSync(dirname(path), { recursive: true });
      writeFileSync(path, text);
    }
  }
  // Nothing left over from an earlier run: every share_* drawable and image set is one this run writes.
  const extra = [
    ...(existsSync(DRAWABLE) ? readdirSync(DRAWABLE).filter((f) => f.startsWith("share_") && f.endsWith(".xml")).map((f) => join(DRAWABLE, f)) : []),
    ...(existsSync(XCASSETS) ? readdirSync(XCASSETS).filter((f) => f.endsWith(".imageset")).map((f) => join(XCASSETS, f, "Contents.json")) : []),
  ].filter((p) => !files.has(p));
  for (const p of extra) {
    stale++;
    if (check) console.error(`left over: ${p}`);
    else rmSync(p.endsWith("Contents.json") ? dirname(p) : p, { recursive: true });
  }
  if (check && stale) process.exit(1);
  console.log(check ? `share assets current (${files.size} files)` : `share assets written (${files.size} files, ${stale} changed)`);
}
