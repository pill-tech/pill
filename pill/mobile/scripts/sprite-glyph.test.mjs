// The native glyphs are the app's icons as they look at rest (`sprite-glyph.mjs`): lines stay lines, solid parts are
// solid, a cut stays cut, on iOS and Android alike. Run on two sprites: the one from before the icon system (lines
// alone) and the app's own now. Each written file is drawn and laid over the symbol it came from.
//
//   node --test pill/mobile/scripts/sprite-glyph.test.mjs

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { coverage } from "../../../assets/brand/icon-system/tools/raster.mjs";
import { plan as sharePlan } from "./gen-share-assets.mjs";
import { plan as widgetPlan } from "./gen-widget-assets.mjs";
import { androidGlyph, iosGlyph, shapesOf, symbolOf } from "./sprite-glyph.mjs";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
const SPRITES = {
  "before the icon system": readFileSync(join(ROOT, "assets/brand/icon-system/inventory/sprite-before.svg"), "utf8"),
  "the app's own": readFileSync(join(ROOT, "pill/client/app/src/design/sprite.svg"), "utf8"),
};
const sym = (body, grid = 24) => symbolOf(`<symbol id="t" viewBox="0 0 ${grid} ${grid}">${body}</symbol>`, "t");
const PILL = '<rect fill="currentColor" stroke="none" x="10" y="6" width="4" height="8" rx="2"/>';

/** A VectorDrawable as the SVG it means. */
const vectorSvg = (xml) => {
  const grid = /viewportWidth="(\d+)"/.exec(xml)[1];
  const paths = [...xml.matchAll(/<path\s([^>]*)\/>/g)].map(([, raw]) => {
    const a = Object.fromEntries([...raw.matchAll(/android:(\w+)="([^"]*)"/g)].map((m) => [m[1], m[2]]));
    return `<path d="${a.pathData}" fill="${a.fillColor ? "#000000" : "none"}" fill-rule="${a.fillType === "evenOdd" ? "evenodd" : "nonzero"}" stroke="${a.strokeColor ? "#000000" : "none"}" stroke-width="${a.strokeWidth ?? 0}"/>`;
  });
  return `<svg viewBox="0 0 ${grid} ${grid}">${paths.join("")}</svg>`;
};
/** The symbol as the app paints it at rest, its CSS put in by hand here: never by the code under test. */
const atRest = ({ grid, body }, width) =>
  `<svg viewBox="0 0 ${grid} ${grid}" fill="none" stroke="currentColor" stroke-width="${width}">${body
    .replaceAll('style="fill:var(--ic-body,none)"', 'fill="none"')
    .replaceAll('style="fill:var(--ic-dose,none)"', 'fill="none"')
    .replaceAll('style="opacity:var(--ic-back,1)"', "")}</svg>`;
const ink = (svg, size) => {
  assert.doesNotMatch(svg, /style=|var\(/);
  const px = new Float32Array(size * size);
  for (const { op, cov } of coverage(svg, size)) cov.forEach((c, i) => (px[i] += (1 - px[i]) * c * op));
  return px;
};
const alike = (a, b, what, size = 24) => {
  const [x, y] = [ink(a, size), ink(b, size)];
  const worst = Math.max(...x.map((v, i) => Math.abs(v - y[i])));
  // One sample of the sixteen in a pixel may fall either side of an edge.
  assert.ok(worst < 0.07, `${what}: a pixel is ${worst.toFixed(2)} off`);
  assert.ok(Math.max(...y) > 0.5, `${what}: blank`);
};

for (const [name, sprite] of Object.entries(SPRITES)) {
  for (const [script, plan] of [["gen-widget-assets.mjs", widgetPlan], ["gen-share-assets.mjs", sharePlan]]) {
    test(`${script}, ${name}: every glyph is native and whole`, () => {
      let ios = 0, android = 0;
      for (const [path, text] of plan(sprite)) {
        const f = path.split("/").at(-1);
        if (!/glyph_|share_icon_/.test(f)) continue;
        assert.doesNotMatch(text, /var\(|style=|currentColor|data-|<g\b|transform/, `${f}: CSS, or a wrapper, left in`);
        if (f.endsWith(".svg")) {
          ios++;
          assert.match(text, /^<svg xmlns="http:\/\/www\.w3\.org\/2000\/svg" viewBox="0 0 (24|48) \1" width="24" height="24" fill="none" stroke="#000000" stroke-width="[\d.]+" stroke-linecap="round" stroke-linejoin="round">(<(path|rect|circle|ellipse) [^<>]*\/>)+<\/svg>\n$/, f);
        } else {
          android++;
          const paths = text.match(/<path\s[^>]*\/>/g);
          for (const p of paths) {
            assert.match(p, /android:(fillColor|strokeColor)="#FF000000"/, `${f}: a path with no paint`);
            if (p.includes("strokeColor")) assert.match(p, /strokeWidth="[\d.]+"\s+android:strokeLineCap="round"\s+android:strokeLineJoin="round"/, f);
          }
        }
      }
      assert.deepEqual([ios, android], script === "gen-widget-assets.mjs" ? [24, 24] : [32, 32]);
    });
  }

  test(`${name}: each symbol, drawn on iOS and on Android, is the icon the app shows`, () => {
    const ids = [...sprite.matchAll(/<symbol id="([ih]-[\w-]+)" viewBox="0 0 (24|48) \2"/g)].map((m) => m[1]);
    assert.ok(ids.length > 150);
    for (const id of ids) {
      const s = symbolOf(sprite, id), app = atRest(s, (2 * s.grid) / 24);
      alike(app, iosGlyph(s, 2), `${id} on iOS`);
      alike(app, vectorSvg(androidGlyph(s, 2, "")), `${id} on Android`);
    }
  });
}

test("a box whose corners are not round is an error, never drawn as if they were", () => {
  const box = (r) => sym(`<rect x="4" y="4" width="16" height="16" ${r}/>`);
  for (const r of ['rx="2" ry="4"', 'rx="0" ry="3"']) for (const draw of [iosGlyph, (s, w) => androidGlyph(s, w, "")]) assert.throws(() => draw(box(r), 2), /corners \d by \d/, r);
  for (const r of ['rx="3"', 'ry="3"', 'rx="3" ry="3"']) assert.match(androidGlyph(box(r), 2, ""), /a3 3 0 0 1 3 3/, r);
});

test("the Pill capsule is solid beside a line, on both", () => {
  const s = sym(`<circle style="fill:var(--ic-body,none)" cx="12" cy="12" r="8.5"/>${PILL}`);
  assert.equal(iosGlyph(s, 1.7).split("round\">")[1], '<circle cx="12" cy="12" r="8.5"/><rect x="10" y="6" width="4" height="8" rx="2" fill="#000000" stroke="none"/></svg>\n');
  const [body, pill] = androidGlyph(s, 1.7, "").match(/<path\s[^>]*\/>/g);
  assert.match(body, /strokeColor="#FF000000"\s+android:strokeWidth="1.7"\s+android:strokeLineCap="round"\s+android:strokeLineJoin="round"/);
  assert.doesNotMatch(body, /fillColor/);
  assert.match(pill, /fillColor="#FF000000"/);
  assert.doesNotMatch(pill, /stroke/);
});

test("a hallmark is solid on its 48 grid, its cut pill open, 24 across", () => {
  const s = symbolOf(SPRITES["the app's own"], "h-vault"), ios = iosGlyph(s, 1.7), android = androidGlyph(s, 1.7, "");
  assert.match(ios, /viewBox="0 0 48 48" width="24" height="24"/);
  assert.match(android, /android:width="24dp"[\s\S]*android:viewportWidth="48"\s+android:viewportHeight="48"/);
  assert.equal(ios.match(/fill-rule="evenodd"/g).length, 1);
  assert.equal(android.match(/fillType="evenOdd"/g).length, 1);
  assert.doesNotMatch(android, /stroke/);
  // Two shapes and no third: the cut pill itself is not drawn.
  assert.equal(android.match(/<path/g).length, 2);
  const px = ink(vectorSvg(android), 48);
  assert.equal(px[33 * 48 + 24], 0, "the keyhole");
  assert.equal(px[33 * 48 + 15], 1, "the body beside it");
});

test("a turned or moved pill lands where the app draws it", () => {
  for (const t of ["rotate(45 12 10)", "rotate(-45 12 10)", "rotate(90 12 10)", "translate(3 2)", "translate(12 10) rotate(45) translate(-12 -10)", "translate(4 4) scale(.5)"]) {
    const body = PILL.replace("<rect", `<rect transform="${t}"`), s = sym(body);
    alike(atRest(s, 2), iosGlyph(s, 2), `${t} on iOS`, 48);
    alike(atRest(s, 2), vectorSvg(androidGlyph(s, 2, "")), `${t} on Android`, 48);
  }
  // Every letter path data has, turned, and a group's turn on top of its shape's. Off the raster's own sample points, where a rounding shows.
  const all = sym('<g transform="rotate(45 12 12)"><path d="M4 8h4v3l2-2H12V6L14 5C15 5 16 6 16 8S15 10 14 11q1 1 2 0t2 0M5 14a3 2 30 0 1 5 2ZM12 15a2 2 0 014 0" transform="translate(1.03 .96)"/></g>');
  alike(atRest(all, 2), iosGlyph(all, 2), "all letters on iOS", 48);
  alike(atRest(all, 2), vectorSvg(androidGlyph(all, 2, "")), "all letters on Android", 48);
});

test("arc flags run into the next number are set apart, which Android needs; other paths stay as written", () => {
  assert.equal(shapesOf(sym('<path d="M4 4a2 2 0 014 0a2 2 0 11.5.5"/>'), 2)[0].d, "M4 4a2 2 0 0 1 4 0a2 2 0 1 1 0.5 0.5");
  assert.equal(shapesOf(sym('<path d="M4 4a2 2 0 0 1-2-2l.700.700"/>'), 2)[0].d, "M4 4a2 2 0 0 1-2-2l.700.700");
});

test("a line of its own width, a see-through part and a state's property keep to what the app shows at rest", () => {
  const [a, b, c] = shapesOf(sym('<path d="M4 4h4" stroke-width="2.5"/><path d="M4 8h4"/><g style="opacity:var(--ic-back,.4)"><path d="M4 12h4v4Z" fill="currentColor" stroke="none" fill-opacity=".5"/></g>'), 1.7);
  assert.deepEqual([a.width, b.width, c.width, c.fill, c.fillAlpha], [2.5, 1.7, null, true, 0.2]);
});

test("what cannot be drawn as the app draws it is an error, never a glyph with a part missing", () => {
  for (const [body, why] of [
    ['<path d="M4 4h4" stroke="#FF4019"/>', /one ink, not #FF4019/],
    ['<path d="M4 4h4" style="stroke:var(--x)"/>', /says no value at rest/],
    ['<path d="M4 4h4" mask="url(#m)"/>', /mask, which is not drawn/],
    ['<path d="M4 4h4" style="display:none"/>', /display, which is not drawn/],
    ['<path d="M4 4h4" stroke-dasharray="1 2"/>', /stroke-dasharray, which is not drawn/],
    ['<line x1="4" y1="4" x2="8" y2="8"/>', /<line> /],
    ['<polyline points="1 1 2 2"/><path d="M4 4h4"/>', /<polyline> /],
    ['<use href="#i-x"/>', /<use> /],
    ['<path d="M4 4h4" transform="skewX(10)"/>', /only turns, moves and even scales/],
    ['<path d="M4 4h4" transform="scale(-1 1)"/>', /only turns, moves and even scales/],
    ['<g><path d="M4 4h4"/>', /never closed/],
    ['<path d="M4 4h4"/></g>', /stray/],
    ['<path d="M4 4h4"/>word', /cannot read word/],
    ['<path d="M4 4 5"/>', /takes 2 numbers/],
    ['<path d="M4 4h4" fill="none" stroke="none"/>', /draws nothing/],
  ]) assert.throws(() => shapesOf(sym(body), 2), why, body);
  assert.throws(() => symbolOf('<symbol id="i-cbx" viewBox="0 0 18 18"><path d="M4 4h4"/></symbol>', "i-cbx"), /no symbol i-cbx on the 24 or 48 grid/);
});
