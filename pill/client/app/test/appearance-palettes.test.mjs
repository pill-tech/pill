// The curated palettes, the accents and the contrast repair (src/appearance/palettes.ts, color.ts; wiki
// design/appearance-and-theming/ui-and-palettes/palette-checks, section 2): every pair the app draws reads at its floor
// in all twelve palettes, Dark and Light, so an edited hex cannot ship unreadable; and any theme at all, however random,
// reads once it is fixed.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { SRC, load, random, randomHex } from "./appearance-lib.mjs";

const C = await load("appearance/color.ts");
const P = await load("appearance/palettes.ts");
const SHADES = ["dark", "light"];
const { contrast } = C;

const each = (f) => {
  for (const p of P.PALETTES) for (const shade of SHADES) f(p, p[shade], shade, `${p.id} ${shade}`);
};

test("twelve palettes, Pill Default first, each id once and one the hub takes", () => {
  assert.deepEqual(P.PALETTES.map((p) => p.id), ["pill", "catppuccin", "tokyo-night", "gruvbox", "nord", "rose-pine", "dracula", "solarized", "github", "one", "true-black", "high-contrast"]);
  for (const p of P.PALETTES) assert.match(p.id, /^[a-z0-9-]{1,32}$/);
  each((p, m, _s, at) => {
    for (const [k, v] of Object.entries(m)) if (typeof v === "string") assert.ok(C.isHex(v), `${at} ${k} ${v}`);
  });
  assert.deepEqual(P.PALETTES.filter((p) => p.style === "quiet").map((p) => p.id), ["pill", "true-black", "high-contrast"]);
});

test("every pair the app draws: 4.5:1 or more in every palette, 7:1 in High Contrast", () => {
  const low = [];
  each((p, m, _shade, at) => {
    const need = p.id === "high-contrast" ? 7 : 4.5;
    for (const r of P.contrastRows(m, need)) {
      for (const pair of r.pairs) {
        // Pill Default's change colors are not held to the ground: they are drawn on the panel, and stay as they are.
        if (p.id === "pill" && pair.on === "ground" && ["added", "deleted", "modified", "renamed"].includes(r.token)) continue;
        if (pair.ratio < need) low.push(`${at}: ${r.token} on ${pair.on} ${pair.ratio.toFixed(2)}`);
      }
    }
  });
  assert.deepEqual(low, []);
});

test("the surfaces are steps that can be seen", () => {
  each((_p, m, _s, at) => {
    const dl = (a, b) => Math.abs(C.oklch(a)[0] - C.oklch(b)[0]) * 100;
    assert.ok(dl(m.ground, m.panel) >= 3, `${at}: ground to panel ${dl(m.ground, m.panel).toFixed(1)}`);
    assert.ok(dl(m.panel, m.float) >= 2.4, `${at}: panel to float ${dl(m.panel, m.float).toFixed(1)}`);
    assert.ok(contrast(m.ground, m.panel) >= 1.09 && contrast(m.panel, m.float) >= 1.08, at);
  });
});

test("every accent on every palette: its fill 3:1 on each surface, never moved, its words 4.5:1", () => {
  each((_p, m, shade, at) => {
    for (const a of P.ACCENTS) {
      const got = P.accentOn(a.id, m, shade);
      assert.ok(got && !got.moved, `${at} ${a.id} moved`);
      for (const s of [m.ground, m.panel, m.float]) assert.ok(contrast(got.fill, s) >= 3, `${at} ${a.id}`);
      assert.ok(contrast(got.on, got.fill) >= 4.5, `${at} ${a.id} words`);
    }
  });
  assert.equal(P.accentOn(undefined, P.PILL.dark, "dark"), null, "Default is no accent at all");
  assert.equal(P.accentOn("not-one", P.PILL.dark, "dark"), null);
  assert.equal(P.accentOn("red;}body{", P.PILL.dark, "dark"), null);
});

test("any accent the member picks is drawn: its hue kept, 3:1 on the surfaces, its words 4.5:1", () => {
  const rnd = random(7);
  for (let i = 0; i < 4000; i++) {
    const p = P.PALETTES[i % 12];
    const shade = SHADES[i % 2];
    const hex = randomHex(rnd);
    const got = P.accentOn(hex, p[shade], shade);
    assert.ok(got, `${hex} on ${p.id}`);
    for (const s of [p[shade].ground, p[shade].panel, p[shade].float]) assert.ok(contrast(got.fill, s) >= 3, `${hex} on ${p.id} ${shade}`);
    assert.ok(contrast(got.on, got.fill) >= 4.5);
  }
});

test("Pill Default is unified.css to the letter, so choosing it writes nothing over the page", () => {
  const css = readFileSync(resolve(SRC, "design/unified.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const block = (at) => {
    const i = css.indexOf(at);
    assert.ok(i >= 0, at);
    return Object.fromEntries([...css.slice(i, css.indexOf("}", i)).matchAll(/(--u-[\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]));
  };
  const root = block(":root {");
  const said = { dark: root, light: { ...root, ...block('html[data-mode="paper"],') } };
  const read = (vars, k) => {
    const v = vars[k];
    const m = /^var\((--[\w-]+)\)$/.exec(v);
    return m ? read(vars, m[1]) : v.toUpperCase();
  };
  const TOKENS = { "--u-ground": "ground", "--u-panel": "panel", "--u-control": "control", "--u-control-g": "control_g", "--u-float": "float", "--u-float-step": "float_step", "--u-text": "text", "--u-text-2": "text_muted", "--u-line": "line", "--u-button": "button", "--u-on-button": "on_button", "--u-fault": "fault" };
  for (const shade of SHADES) {
    for (const [k, f] of Object.entries(TOKENS)) assert.equal(read(said[shade], k), P.PILL[shade][f], `${shade} ${k}`);
    assert.equal(said[shade]["--u-switch-mix"], `${P.PILL[shade].switch_mix}%`);
  }
});

const core = (rnd) => ({ ground: randomHex(rnd), panel: randomHex(rnd), control: randomHex(rnd), text: randomHex(rnd), text_muted: randomHex(rnd) });
/** A random theme, with a random share of what it may leave out. */
const theme = (rnd) => {
  const t = core(rnd);
  for (const k of ["float", "line", "button", "on_button", "fault"]) if (rnd() < 0.5) t[k] = randomHex(rnd);
  if (rnd() < 0.7) {
    t.syntax = {};
    for (const k of ["key", "string", "number", "name", "added", "deleted", "modified", "renamed"]) if (rnd() < 0.6) t.syntax[k] = randomHex(rnd);
  }
  return t;
};

test("Fix all: random themes from every base, every pair of every one reads at 4.5:1, drawn as the app draws it", () => {
  const rnd = random(20261225);
  const low = [];
  // 100 themes for each of the twelve bases and both modes, and Pill Default's again with no base said.
  for (let i = 0; i < 2600; i++) {
    const shade = SHADES[i % 2];
    const base = P.PALETTES[(i >> 1) % 13]?.id;
    const t = theme(rnd);
    const as = (half) => P.paletteOfCustom({ id: "x", name: "x", ...(base ? { base } : {}), dark: half, light: half })[shade];
    const fixed = P.autoFixContrast(t, shade, P.baseOf({ base }));
    for (const r of P.contrastRows(as(fixed))) if (r.least < 4.5) low.push(`${i} ${base} ${shade} ${r.token} ${r.least.toFixed(2)} ${JSON.stringify(t)}`);
    for (const v of [...Object.values(fixed).filter((x) => typeof x === "string"), ...Object.values(fixed.syntax ?? {})]) assert.ok(C.isHex(v), v);
  }
  assert.deepEqual(low.slice(0, 5), [], `${low.length} low`);
});

test("Fix all: a theme already good is left as it was, and so is one fixed before", () => {
  let good = 0;
  each((p, m, shade, at) => {
    if (p.id === "pill") return;
    const said = { ground: m.ground, panel: m.panel, control: m.control, text: m.text, text_muted: m.text_muted, float: m.float, line: m.line, fault: m.fault, syntax: { key: m.key, string: m.string, number: m.number, name: m.name, added: m.added, deleted: m.deleted, modified: m.modified, renamed: m.renamed } };
    if (P.contrastRows(P.wholeCustom(said, shade)).some((r) => r.least < 4.5)) return;
    good++;
    assert.deepEqual(P.autoFixContrast(said, shade, P.PILL), said, at);
  });
  assert.ok(good >= 12, `${good} presets read as a theme of their own`);
  const rnd = random(5);
  for (let i = 0; i < 480; i++) {
    const base = P.PALETTES[(i >> 1) % 12];
    const once = P.autoFixContrast(theme(rnd), SHADES[i % 2], base);
    assert.deepEqual(P.autoFixContrast(once, SHADES[i % 2], base), once, `${base.id}: fixed once, never moved again`);
  }
});

test("a theme as it is drawn never locks anyone out: its text 3:1 on the page and the panel, whatever it says", () => {
  const rnd = random(11);
  const greys = Array.from({ length: 256 }, (_, v) => `#${v.toString(16).padStart(2, "0").repeat(3)}`);
  const low = [];
  let none = 0;
  for (let i = 0; i < 2400; i++) {
    const shade = SHADES[i % 2];
    const t = core(rnd);
    const m = P.wholeCustom(t, shade, P.PALETTES[i % 12]);
    const least = (c) => Math.min(contrast(c, m.ground), contrast(c, m.panel));
    if (contrast(t.text, t.ground) >= 3 && contrast(t.text, t.panel) >= 3) assert.equal(m.text, t.text, "a readable text is drawn as said");
    if (least(m.text) >= 3) continue;
    // A page and a panel far apart may have no color that is 3:1 on both: then the best there is, on the worse of the two.
    none++;
    const best = Math.max(...greys.map(least));
    if (best >= 3 || least(m.text) < best - 1e-9 || least(m.text) < 2) low.push(`${i} ${shade} ${m.text} ${least(m.text).toFixed(2)} of ${best.toFixed(2)} ${JSON.stringify(t)}`);
  }
  assert.deepEqual(low.slice(0, 5), [], `${low.length} low`);
  assert.ok(none < 480, `${none} with no color for both`);
  // A black page with a white panel: grey, where a color picked for the page alone was white on white.
  const split = P.wholeCustom({ ground: "#000000", panel: "#FFFFFF", control: "#FFFFFF", text: "#FFFFFF", text_muted: "#FFFFFF" }, "dark");
  assert.ok(contrast(split.text, "#000000") >= 3 && contrast(split.text, "#FFFFFF") >= 3, split.text);
});

test("a theme's palette: its base's syntax style, hued with none; one gone or unknown is Pill Default", () => {
  const five = { ground: "#101010", panel: "#1C1C1C", control: "#282828", text: "#EEEEEE", text_muted: "#AAAAAA" };
  const t = { id: "mine", name: "Mine", dark: five, light: { ground: "#FFFFFF", panel: "#EEEEEE", control: "#FFFFFF", text: "#111111", text_muted: "#555555" } };
  assert.equal(P.paletteOfCustom(t).style, "hued");
  assert.equal(P.paletteOfCustom({ ...t, base: "true-black" }).style, "quiet");
  assert.equal(P.paletteFor({ theme: "custom:mine", custom_themes: [t] }).dark.ground, "#101010");
  assert.equal(P.paletteFor({ theme: "custom:gone", custom_themes: [t] }).id, "pill");
  assert.equal(P.paletteFor({ theme: "from-a-newer-app" }).id, "pill");
  assert.equal(P.paletteFor(null).id, "pill");
});
