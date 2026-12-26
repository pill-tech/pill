// Sidebar Pages (S3): the native kit (kit: 1). The kit is warm monochrome with no orange, resets every OS accent,
// switches density on the frame and pointer (never the width), and has every primitive the spec names; `<pill-icon>`
// draws only its 27 icons. The lint has its own tests (sidebar-pages-lint.test.mjs).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { Doc } from "./sidebar-pages-dom.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const KIT = readFileSync(resolve(HERE, "../src/sidebar-pages/kit.css"), "utf8");
const SPRITE = readFileSync(resolve(HERE, "../src/design/sprite.svg"), "utf8");
const { ICONS, ICON_BOXES, ICON_NAMES, ICON_SYMBOLS, defineIcons } = await load("sidebar-pages/icons");
const { tokensFor, TOKEN_NAMES, PUSHED_TOKENS, PALETTES, tokensCss } = await load("sidebar-pages/tokens");
const { KIT_VERSION } = await load("sidebar-pages/types");

/** Hue (0-360) and saturation (0-1) of a #rrggbb. */
function hsl(hex) {
  const v = hex.length === 4 ? hex.slice(1).split("").map((c) => parseInt(c + c, 16) / 255) : [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
  const [r, g, b] = v;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  const d = max - min;
  if (!d) return { h: 0, s: 0 };
  const s = d / (1 - Math.abs(2 * l - 1));
  const h = max === r ? 60 * (((g - b) / d) % 6) : max === g ? 60 * ((b - r) / d + 2) : 60 * ((r - g) / d + 4);
  return { h: (h + 360) % 360, s };
}
const orange = (hex) => {
  const { h, s } = hsl(hex);
  return s > 0.35 && h >= 10 && h <= 50;
};

test("no orange anywhere: not in the kit, not in either palette", () => {
  const hexes = [...KIT.matchAll(/#[0-9a-f]{6}\b|#[0-9a-f]{3}\b/gi)].map((m) => m[0]);
  assert.ok(hexes.length > 10);
  for (const h of [...hexes, ...Object.values(PALETTES.dark), ...Object.values(PALETTES.light)].filter((x) => x.startsWith("#"))) assert.ok(!orange(h), `${h} is orange`);
  assert.ok(orange("#FF4019"), "the logo's signal is orange (the check works)");
  assert.ok(!/\borange\b|#ff4019/i.test(KIT));
});

test("the OS accent is reset to Pill's tokens", () => {
  for (const sel of ["accent-color: var(--u-text)", "caret-color: var(--u-text)", "scrollbar-color:", "-webkit-tap-highlight-color: transparent", "::selection", ":focus-visible", ":-webkit-autofill", "\na {"]) assert.ok(KIT.includes(sel), sel);
  assert.match(KIT, /input\[type="checkbox"\][^{]*\{ accent-color: var\(--u-text\)/);
});

test("density follows the frame and the pointer, never the width; columns reflow by container", () => {
  assert.ok(!/@media[^{]*(?:min|max)-width/.test(KIT), "no width media queries");
  assert.match(KIT, /html\[data-frame="phone"\] \{ --u-row: 52px; --u-tap: 44px; --u-fs: 15px; --u-fs-input: 15px; \}/);
  assert.match(KIT, /html\[data-pointer="coarse"\] \{ --u-tap: 44px; \}/);
  assert.match(KIT, /@container u-page \(max-width: 560px\)/);
  assert.match(KIT, /\.u-input, \.u-select, textarea\.u-input \{[^}]*font: 400 var\(--u-fs-input\)/, "fields take the frame's own type");
  assert.match(KIT, /\ninput, select, textarea \{ font-size: var\(--u-fs-input\); \}/, "and so do bare, unclassed controls");
});

test("flat: no gradients, no fixed positions, no 100vh; no shadow but autofill's repaint and, in WebKit, a table row's own tone", () => {
  // The one gradient is a mask, which paints nothing: the fade at the end of a switch too wide for its place.
  assert.ok(!/gradient\(/.test(KIT.replace(/(?:-webkit-)?mask-image: linear-gradient\([^;]*;/g, "")));
  assert.ok(!/position:\s*fixed/.test(KIT));
  assert.ok(!/100vh/.test(KIT));
  const shadows = [...KIT.matchAll(/[\w-]*box-shadow:[^;]*/g)].map((m) => m[0]);
  // The second is no depth: a cell's own tone, unblurred and moved sideways alone, to reach past the words where WebKit
  // places nothing against a table's row.
  assert.deepEqual(shadows, ["-webkit-box-shadow: 0 0 0 1000px var(--u-panel) inset", "box-shadow: var(--_rs, 0 0) var(--_rc, var(--_tone)), var(--_re) var(--_rc, var(--_tone))"]);
  for (const [, v] of KIT.matchAll(/--_r[se]: ([^;]*);/g)) assert.match(v, /^(?:initial|(?:var\(--_r[xj]\)|calc\(-1 \* var\(--_rx\)\)) 0)$/, "sideways alone");
  assert.match(KIT, /\.u-panel \.u-panel \{ background: transparent; padding: 0; border-radius: 0; \}/, "never a panel inside a panel");
});

test("every primitive the spec names is in the kit", () => {
  for (const c of ["u-page", "u-sec", "u-h2", "u-panel", "u-grid", "u-row", "u-list", "u-note", "u-num", "u-chip", "u-btn", "u-seg", "u-field", "u-input", "u-select", "u-fold", "u-empty", "u-fail", "u-sk", "u-actionbar", "u-table", "u-vt", "u-kanban", "u-kcol", "u-kcard", "u-chart-readout"]) assert.match(KIT, new RegExp(`\\.${c}\\b`), c);
  for (const k of ["pri", "quiet", "danger"]) assert.match(KIT, new RegExp(`\\.u-btn\\.${k}`));
  assert.ok(KIT.includes('.u-btn.pri, .u-btn[data-kind="pri"], .u-btn[data-kind="primary"] {'), "primary is an alias of pri");
  assert.match(KIT, /\.u-page \{[^}]*max-width: calc\(760px \+ 2 \* var\(--u-gutter\)\)/);
  assert.match(KIT, /\.u-page\[data-layout="wide"\] \{ max-width: calc\(960px/);
  assert.match(KIT, /\.u-page\[data-layout="full"\] \{ max-width: none; \}/);
  assert.match(KIT, /form\.u-form \{ max-width: 560px; \}/);
  assert.match(KIT, /\.u-num \{ font-family: var\(--u-mono\); font-variant-numeric: tabular-nums; text-align: end;/);
  assert.match(KIT, /\.u-actionbar \{\s*position: sticky; bottom: 0;[^}]*max\(var\(--u-safe-b\), var\(--u-kb\)\)/);
  for (const p of ['[data-prio="2"]', '[data-prio="3"]']) assert.ok(KIT.includes(`.u-table ${p}`));
  assert.ok(!/\.u-chip[^{]*\{[^}]*::before/.test(KIT), "chips have no dots");
});

test("tokens: the canonical 22 (wiki v2) all in the kit; every pushed one in each push; desk and phone densities; values that cannot break out", () => {
  assert.deepEqual([...TOKEN_NAMES], ["--u-ground", "--u-panel", "--u-step", "--u-rule", "--u-text", "--u-text-2", "--u-fault", "--u-ok", "--u-focus", "--u-select", "--u-safe-b", "--u-kb", "--u-gutter", "--u-row", "--u-tap", "--u-fs", "--u-fs-input", "--u-sans", "--u-mono", "--u-r", "--u-r-s", "--u-r-pill"]);
  for (const n of TOKEN_NAMES) assert.ok(KIT.includes(`${n}:`), n);
  const desk = tokensFor({ mode: "dark", frame: "desk", pointer: "fine", safeB: 0, kb: 0 });
  const phone = tokensFor({ mode: "light", frame: "phone", pointer: "coarse", safeB: 34.4, kb: -3 });
  for (const n of PUSHED_TOKENS) assert.ok(n in desk && n in phone, n);
  assert.deepEqual(Object.keys(desk).sort(), [...PUSHED_TOKENS].sort(), "the push is exactly the pushed tokens");
  assert.equal(desk["--u-row"], "36px");
  assert.equal(desk["--u-tap"], "32px");
  assert.equal(phone["--u-row"], "52px");
  assert.equal(phone["--u-fs-input"], "15px");
  assert.equal(phone["--u-safe-b"], "34px");
  assert.equal(phone["--u-kb"], "0px");
  assert.equal(phone["--u-ground"], "#F4F4F1");
  assert.equal(tokensCss({ "--u-a": "1px", "--u-b": "red;}", color: "red", "--u-c": "x/*" }), ":root{--u-a:1px}");
  assert.equal(KIT_VERSION, 2);
});

test("icons: exactly the curated 27 (wiki v2, book-open for a pinned Wiki doc, shield and message for Built-In Views), each the sprite's own symbol", () => {
  assert.deepEqual([...ICON_NAMES], ["layout-dashboard", "bar-chart", "table", "kanban", "inbox", "bug", "git-pull-request", "wallet", "calendar", "check-square", "terminal", "activity", "database", "layers", "sliders", "compass", "file-text", "clock", "tag", "bookmark", "search", "folder", "globe", "users", "book-open", "shield", "message"]);
  for (const [name, body] of Object.entries(ICONS)) {
    const tags = [...body.matchAll(/<([a-z]+)\b/g)].map((m) => m[1]);
    assert.ok(tags.length > 0 && tags.every((t) => ["path", "rect", "circle", "ellipse", "g"].includes(t)), name);
    assert.ok(!/style=|<script|on\w+=/.test(body), name);
    // The symbol the app draws for the same name, on that symbol's grid, at rest: without the app's own hooks.
    const symbol = SPRITE.match(new RegExp(`<symbol id="${ICON_SYMBOLS[name]}" viewBox="${ICON_BOXES[name] ?? "0 0 24 24"}">(.*?)</symbol>`))?.[1];
    assert.equal(body, symbol?.replace(/ style="(?:fill:var\(--ic-body,none\)|opacity:var\(--ic-back,1\))"/g, "").replace(/ style="fill:var\(--ic-dose,none\)"/g, ' fill="none"'), name);
  }
  assert.match(KIT, /pill-icon > svg \{ width: 100%; height: 100%; fill: none; stroke: currentColor; stroke-width: 2;/);
});

test("<pill-icon>: a known name draws its SVG; an unknown one draws nothing and says so once", () => {
  const doc = new Doc();
  const defined = new Map();
  const warned = [];
  const was = console.warn;
  console.warn = (m) => warned.push(m);
  try {
    class Base {}
    defineIcons(ICONS, { customElements: { get: (n) => defined.get(n), define: (n, c) => defined.set(n, c) }, HTMLElement: Base }, ICON_BOXES);
    defineIcons(ICONS, { customElements: { get: (n) => defined.get(n), define: () => assert.fail("defined twice") }, HTMLElement: Base });
    const Icon = defined.get("pill-icon");
    assert.deepEqual(Icon.observedAttributes, ["name", "label"]);
    // The element's own callbacks, run on a stand-in element (no browser here to upgrade one).
    const make = (name) => {
      const el = doc.createElement("pill-icon");
      el.setAttribute("name", name);
      el.connectedCallback = () => Icon.prototype.connectedCallback.call(el);
      return el;
    };
    const k = make("kanban");
    k.connectedCallback();
    assert.match(k.innerHTML, /^<svg xmlns="http:\/\/www\.w3\.org\/2000\/svg" viewBox="0 0 24 24" focusable="false"><rect /);
    assert.equal(k.getAttribute("aria-hidden"), "true");
    // Pill's own mark is on its own grid.
    const box = make("inbox");
    box.connectedCallback();
    assert.match(box.innerHTML, /viewBox="0 0 48 48"/);
    const r = make("rocket");
    r.connectedCallback();
    r.connectedCallback();
    assert.equal(r.innerHTML, "");
    assert.equal(warned.length, 1);
    assert.match(warned[0], /no icon named "rocket"/);
  } finally {
    console.warn = was;
  }
});
