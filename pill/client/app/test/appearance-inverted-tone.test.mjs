// A member's own theme whose ground is the other tone than its mode's name: a dark ground for Light, a light one for Dark
// (src/appearance/palettes.ts `wholeCustom`, sheet.ts `paletteVars`, color.ts `toneOf` and `fixEither`). What the theme
// does not say goes by the ground, never by the mode's name: the shade dims, shadows are dark, a fault is red, code and
// names keep their hues, an accent is drawn. And no fix (Fix all, Fix and save, a row's Fix, an import) turns its page over.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load, random, randomHex } from "./appearance-lib.mjs";

const C = await load("appearance/color.ts");
const P = await load("appearance/palettes.ts");
const S = await load("appearance/sheet.ts");
const R = await load("appearance/themeRows.ts");
const I = await load("appearance/importExport.ts");
const V = await load("sidebar-pages/tokens.ts");
const { ansiFor } = await load("appearance/terminalColors.ts");
const { contrast, luminance, oklch } = C;

const NIGHT = { ground: "#10141F", panel: "#181D2B", control: "#252C3F", text: "#E6EAF4", text_muted: "#A3ACC2" };
const DAY = { ground: "#FBF7EF", panel: "#EFE8DA", control: "#E0D6C2", text: "#2B2419", text_muted: "#5F5545" };
/** Each theme in the mode that is not its tone, from every preset it may be started from and from none. */
const INVERTED = [["dark ground in Light", NIGHT, "light", "dark"], ["light ground in Dark", DAY, "dark", "light"]];
const BASES = [undefined, ...P.PALETTES.map((p) => p.id)];
const own = (c, base) => P.paletteOfCustom({ id: "x", name: "x", ...(base ? { base } : {}), dark: c, light: c });
const each = (f) => {
  for (const [what, c, shade, tone] of INVERTED) for (const base of BASES) f(own(c, base), shade, tone, `${what}, from ${base ?? "none"}`, base);
};
/** `rgb(r g b / a)` over `under`, as the page paints it. */
const over = (css, under) => {
  const [, r, g, b, a] = /^rgb\((\d+) (\d+) (\d+) \/ ([\d.]+)\)$/.exec(css);
  return C.mix(under, C.hexOf([+r, +g, +b]), +a);
};

test("a ground's tone is its mode's wherever the mode's ink reads on it, so every preset is drawn as it was", () => {
  assert.deepEqual([C.toneOf("#10141F", "light"), C.toneOf("#10141F", "dark"), C.toneOf("#FBF7EF", "dark"), C.toneOf("#FBF7EF", "light")], ["dark", "dark", "light", "light"]);
  // In the middle, where both inks read, the mode's own name says.
  assert.deepEqual([C.toneOf("#7A7A7A", "dark"), C.toneOf("#7A7A7A", "light")], ["dark", "light"]);
  // At the edge by Pill's own two inks, where white and black would still say 3:1: these greys were once dark to the page's
  // wordmark and light to its colors.
  for (const v of ["5A", "5D", "60"]) assert.equal(C.toneOf(`#${v.repeat(3)}`, "light"), "dark", v);
  for (const v of ["8E", "91", "94"]) assert.equal(C.toneOf(`#${v.repeat(3)}`, "dark"), "light", v);
  assert.deepEqual([C.toneOf("#616161", "light"), C.toneOf("#8D8D8D", "dark")], ["light", "dark"]);
  for (const p of P.PALETTES) for (const shade of ["dark", "light"]) for (const on of ["ground", "panel"]) assert.equal(C.toneOf(p[shade][on], shade), shade, `${p.id} ${shade} ${on}`);
});

test("the mode's name changes nothing: a theme is worked out the same in Light as in Dark", () => {
  each((p, shade, tone, at) => {
    assert.deepEqual(p[shade], p[tone], at);
    assert.deepEqual(S.paletteVars(p, shade), S.paletteVars(p, tone), at);
    assert.deepEqual(ansiFor(p, shade), ansiFor(p, tone), at);
    for (const accent of ["teal", "amber", "#7A1FA2", "#101010"]) {
      const got = S.accentVars(accent, p, shade);
      assert.deepEqual(got, S.accentVars(accent, p, tone), `${at} ${accent}`);
      for (const on of ["ground", "panel", "float"]) assert.ok(contrast(got["--u-button"], p[shade][on]) >= 3, `${at} ${accent} on ${on}`);
    }
  });
});

test("the scrim dims the page and a shadow is dark, as strong as that ground needs", () => {
  each((p, shade, tone, at) => {
    const m = p[shade];
    const v = S.paletteVars(p, shade);
    assert.equal(m.shade, C.mix(tone === "dark" ? m.ground : m.text, "#000000", 0.6), at);
    assert.ok(v["--u-shade"].endsWith(tone === "dark" ? "/ 0.4)" : "/ 0.1)") && v["--u-scrim"].endsWith(tone === "dark" ? "/ 0.56)" : "/ 0.32)"), `${at}: ${v["--u-shade"]} ${v["--u-scrim"]}`);
    for (const on of ["ground", "panel", "float"]) for (const k of ["--u-scrim", "--u-shade"]) assert.ok(luminance(over(v[k], m[on])) < luminance(m[on]), `${at}: ${k} on ${on}`);
  });
});

test("a fault is red and reads on every surface; code, changes, names and a job's output keep their hues", () => {
  const hue = (c) => oklch(c)[1] >= 0.04;
  each((p, shade, _tone, at, base) => {
    const m = p[shade];
    const v = S.paletteVars(p, shade);
    const [, chroma, h] = oklch(m.fault);
    assert.ok(chroma >= 0.09 && (h <= 40 || h >= 340), `${at}: fault ${m.fault}`);
    for (const on of ["ground", "panel", "control", "float"]) assert.ok(contrast(m.fault, m[on]) >= 4.5, `${at}: fault on ${on}`);
    // A quiet preset's keywords have no hue to keep.
    for (const k of ["string", "number", "name", ...(base && p.style === "hued" ? ["key"] : [])]) assert.ok(hue(m[k]), `${at}: ${k} ${m[k]}`);
    for (const k of ["key", "string", "number", "name"]) assert.ok(contrast(m[k], m.panel) >= 4.5, `${at}: ${k}`);
    for (const k of ["added", "deleted", "modified", "renamed"]) assert.ok(hue(m[k]) && contrast(m[k], m.panel) >= 4.5 && contrast(m[k], m.ground) >= 4.5, `${at}: ${k} ${m[k]}`);
    // Magenta is a mix of the rose and the blue: all but grey in some presets' own modes too.
    for (const k of ["red", "green", "yellow", "blue", "magenta", "cyan"]) assert.ok((k === "magenta" || hue(m.ansi[k])) && contrast(m.ansi[k], m.panel) >= 4.5, `${at}: ${k} ${m.ansi[k]}`);
    for (let i = 0; i < 10; i++) for (const on of ["ground", "panel", "float"]) assert.ok(hue(v[`--u${i}`]) && contrast(v[`--u${i}`], m[on]) >= 4.5, `${at}: --u${i} on ${on}`);
    // A changed line's ground is a tint of its own hue that can be told from the panel, with the text on it readable.
    for (const k of ["tint_added", "tint_deleted"]) assert.ok(contrast(m[k], m.panel) >= 1.17 && contrast(m.text, m[k]) >= 4.5, `${at}: ${k} ${m[k]}`);
  });
});

test("the surfaces it leaves out step the way its own do", () => {
  each((p, shade, tone, at) => {
    const m = p[shade];
    assert.equal(m.float_step, tone === "dark" ? m.panel : m.ground, at);
    assert.ok(contrast(m.line, m.panel) >= 1.08 && luminance(m.line) > luminance(m.panel) === (tone === "dark"), `${at}: line ${m.line}`);
    // A control that is the panel's own tone is no float: the step past the panel is.
    const flat = P.wholeCustom({ ...(tone === "dark" ? NIGHT : DAY), control: m.panel }, shade);
    assert.ok(contrast(flat.float, m.panel) >= 1.08 && luminance(flat.float) > luminance(m.panel) === (tone === "dark"), `${at}: float ${flat.float}`);
  });
});

test("a menu's cursor is a quiet step in it where the page and the panel are of two tones", () => {
  // A light page with dark panels, in either mode: the page's own tone in the menu would glare (13:1).
  const split = { ...DAY, panel: NIGHT.panel, control: NIGHT.control };
  for (const shade of ["dark", "light"]) {
    const m = P.wholeCustom(split, shade);
    assert.equal(m.float_step, m.panel, shade);
    assert.ok(contrast(m.float_step, m.float) < 1.5, `${shade}: ${contrast(m.float_step, m.float)}`);
  }
  for (const p of P.PALETTES) for (const shade of ["dark", "light"]) assert.equal(P.wholeCustom(I.presetAsCustom(p.id, shade), shade, p).float_step, p[shade].float_step, `${p.id} ${shade}`);
});

/** The two themes as they are, and each with colors that do not read: said ones, and a menu's button. */
const LOW = { text_muted: "#7A7A7A", fault: "#8A6A6A", button: "#808080", on_button: "#8A8A8A", syntax: { key: "#6E6A80", string: "#7A7A7A", deleted: "#806A6A", modified: "#6A7080" } };
const eachToFix = (f) => {
  for (const [what, c, shade, tone] of INVERTED)
    for (const base of BASES) for (const [how, half] of [["as it is", c], ["with low colors", { ...c, ...LOW }]]) f({ name: "Mine", ...(base ? { base } : {}), dark: half, light: half }, shade, tone, `${what}, from ${base ?? "none"}, ${how}`);
};
const CORE = ["ground", "panel", "control"];

test("Fix all, and so Fix and save, leaves the page its tone, nothing Low, and nothing to do again", () => {
  let low = 0;
  eachToFix((t, shade, tone, at) => {
    low += R.lowIn(t, shade) > 0;
    const all = R.fixAll(t);
    assert.equal(R.lowIn(all, shade), 0, at);
    // Both themes' surfaces are ones text can read on: none of them moves at all.
    for (const k of CORE) assert.equal(all[shade][k], t[shade][k], `${at}: ${k}`);
    assert.deepEqual(all[shade], R.fixAll({ ...t, [tone]: t[shade] })[tone], `${at}: as the mode of its tone is fixed`);
    assert.equal(R.fixAll(all)[shade], all[shade], `${at}: again`);
  });
  assert.ok(low >= INVERTED.length * BASES.length, `${low} had something to fix`);
});

test("a row's Fix moves that row alone", () => {
  let moved = 0;
  eachToFix((t, shade, _tone, at) => {
    for (const [token, row] of R.rowsOf(t, shade)) {
      if (row.chip?.level !== "Low") continue;
      moved++;
      const one = R.fixRow(t, shade, token);
      const color = R.saidIn(one[shade], token);
      assert.ok(color && color !== row.color, `${at}: ${token} ${color}`);
      assert.deepEqual(one[shade], R.withColor(t[shade], token, color), `${at}: ${token} alone`);
      assert.notEqual(R.rowsOf(one, shade).get(token).chip.level, "Low", `${at}: ${token} ${color}`);
      assert.equal(R.fixRow(one, shade, token), one, `${at}: ${token} again`);
    }
  });
  assert.ok(moved >= 100, `${moved} rows`);
});

test("an import, Adjusted, leaves the page its tone: Pill's own file, and VS Code's", () => {
  eachToFix((t, shade, _tone, at) => {
    const got = I.importTheme(JSON.stringify({ format: "pill-theme", version: 1, ...t }));
    assert.ok(got.ok, at);
    assert.equal(R.lowIn(got.fixed, shade), 0, at);
    for (const k of CORE) assert.equal(got.fixed[shade][k], t[shade][k], `${at}: ${k}`);
  });
  for (const [what, c, shade, tone] of INVERTED) {
    const got = I.importTheme(JSON.stringify({ type: shade, colors: { "editor.background": c.ground, "editor.foreground": c.text, descriptionForeground: "#7A7A7A" } }));
    assert.ok(got.ok && R.lowIn(got.original, shade) > 0, `${what}: something to fix`);
    assert.equal(R.lowIn(got.fixed, shade), 0, what);
    assert.equal(got.fixed[shade].ground, c.ground, what);
    assert.equal(C.toneOf(got.fixed[shade].panel, shade), tone, what);
  }
});

test("a VS Code file said to be the other mode's: the surfaces it leaves out, or says, step as its page does", () => {
  for (const [what, c, shade, tone] of INVERTED) {
    const lighter = (a, b) => luminance(a) > luminance(b);
    const read = (colors, type = shade) => {
      const got = I.importTheme(JSON.stringify({ type, colors: { "editor.background": c.ground, ...colors } }));
      assert.ok(got.ok && got.filled === (type === "dark" ? "light" : "dark"), `${what}: it goes in the mode the file says`);
      return got;
    };
    // Nothing but its page said: each surface is a step that can be seen, lighter on a dark page and deeper on a light one.
    const bare = read({}).original[shade];
    for (const [k, under] of [["panel", c.ground], ["float", bare.panel]]) {
      assert.ok(contrast(bare[k], under) >= 1.12 && lighter(bare[k], under) === (tone === "dark"), `${what}: ${k} ${bare[k]} on ${under}`);
    }
    assert.equal(bare.control, bare.float, what);
    assert.ok(contrast(bare.text, c.ground) >= 7, `${what}: the text it does not say reads: ${bare.text}`);
    // What it says is taken where it steps the page's way, and passed over where it steps the mode's name's.
    const says = { "editorWidget.background": c.panel, "dropdown.background": c.control };
    const said = read(says).original[shade];
    assert.deepEqual([said.panel, said.float], [c.panel, c.control], what);
    const wrong = C.mix(c.ground, tone === "dark" ? "#000000" : "#FFFFFF", 0.9);
    assert.equal(read({ "editorWidget.background": wrong }).original[shade].panel, bare.panel, what);
    // The same file under its true name comes to the same colors.
    for (const colors of [{}, says]) assert.deepEqual(read(colors).original[shade], read(colors, tone).original[tone], what);
  }
});

test("a View's meanings keep their hues and read, on a page of the other tone than its mode's name", () => {
  // The palette's own hue for each, moved in lightness alone; amber is never orange, and purple is purple in all of them.
  const OWN = { ok: "added", info: "modified", added: "added", deleted: "deleted" };
  const HUES = { warn: [70, 112], merged: [280, 330] };
  const apart = (a, b) => Math.abs(((a - b + 540) % 360) - 180);
  each((p, shade, tone, at) => {
    const m = p[shade];
    const s = { ground: m.ground, panel: m.panel, step: m.float, text: m.text, text2: m.text_muted, fault: m.fault };
    const said = V.semanticFor(p, shade, s);
    for (const k of [...Object.keys(OWN), ...Object.keys(HUES)]) {
      const [ink, tint] = [said[`--u-${k}`], said[`--u-tint-${k}`]];
      const [, chroma, h] = oklch(ink);
      assert.ok(chroma >= 0.04 && (OWN[k] ? apart(h, oklch(m[OWN[k]])[2]) <= 8 : h >= HUES[k][0] && h <= HUES[k][1]), `${at}: ${k} ${ink} at ${h.toFixed(0)}`);
      for (const bg of [m.ground, m.panel, m.float, tint]) assert.ok(contrast(ink, bg) >= 4.5, `${at}: ${k} ${ink} on ${bg}`);
      assert.ok(contrast(tint, m.panel) >= 1.17 && luminance(tint) > luminance(m.panel) === (tone === "dark"), `${at}: ${k}'s tint ${tint}`);
    }
    // All of what a View is given is the same in either mode: the ground says, never the name.
    assert.deepEqual(V.colorsFor(shade, p), V.colorsFor(tone, p), at);
  });
});

test("on a panel in the middle, every tint steps the ground's way: none lighter where another is deeper", () => {
  // Each panel's own two inks both read on it, so the mode's name once turned a change's tint and never a warning's.
  for (const [ground, panel] of [["#2E3440", "#6B7280"], ["#5A515C", "#675E69"]]) {
    assert.deepEqual([C.toneOf(ground, "light"), C.toneOf(panel, "light"), C.toneOf(panel, "dark")], ["dark", "light", "dark"], `${panel} on ${ground} is such a one`);
    for (const base of BASES) {
      const p = own({ ground, panel, control: panel, text: "#FFFFFF", text_muted: "#F0F0F0" }, base);
      const m = p.light;
      const said = V.semanticFor(p, "light", { ground, panel, step: m.float, text: m.text, text2: m.text_muted, fault: m.fault });
      for (const k of ["ok", "added", "deleted", "warn", "fault", "info", "merged"]) {
        const tint = said[`--u-tint-${k}`];
        assert.ok(contrast(tint, panel) >= 1.17 && luminance(tint) > luminance(panel), `${panel}, from ${base ?? "none"}: ${k}'s tint ${tint}`);
      }
      assert.deepEqual([m.tint_added, m.tint_deleted], [p.dark.tint_added, p.dark.tint_deleted], `${panel}, from ${base ?? "none"}: as in Dark`);
    }
  }
});

test("any theme at all: Fix all keeps its page's tone, and holds an ordinary one's surfaces as its mode always did", () => {
  const rnd = random(20261230);
  let turned = 0;
  for (let i = 0; i < 1200; i++) {
    const shade = i % 2 ? "dark" : "light";
    const base = P.PALETTES[i % 12];
    const c = { ground: randomHex(rnd), text: randomHex(rnd), text_muted: randomHex(rnd) };
    c.panel = C.mix(c.ground, randomHex(rnd), 0.08);
    c.control = C.mix(c.ground, randomHex(rnd), 0.14);
    const tone = C.toneOf(c.ground, shade);
    const fixed = P.autoFixContrast(c, shade, base);
    assert.equal(C.toneOf(fixed.ground, shade), tone, `${i}: ${c.ground} to ${fixed.ground}`);
    assert.ok(P.contrastRows(P.wholeCustom(fixed, shade, base)).every((r) => r.least >= 4.5), `${i}: ${JSON.stringify(c)}`);
    assert.equal(P.autoFixContrast(fixed, shade, base), fixed, `${i}: again`);
    if (tone !== shade) turned++;
    else if (fixed !== c) for (const k of CORE) assert.equal(fixed[k], C.clampSurface(c[k], shade), `${i}: ${k}`);
  }
  assert.ok(turned >= 200, `${turned} of the other tone`);
});

test("any theme at all: its shade is never lighter than its page, and a fault that can be red is", () => {
  const rnd = random(20261229);
  let kept = 0;
  for (let i = 0; i < 1200; i++) {
    const shade = i % 2 ? "dark" : "light";
    const c = { ground: randomHex(rnd), text: randomHex(rnd), text_muted: randomHex(rnd) };
    // Its panel and control near its page, as a theme's are.
    c.panel = C.mix(c.ground, randomHex(rnd), 0.08);
    c.control = C.mix(c.ground, randomHex(rnd), 0.14);
    const m = P.wholeCustom(c, shade, P.PALETTES[i % 12]);
    assert.ok(luminance(m.shade) <= luminance(m.ground), `${i}: ${m.shade} on ${m.ground}`);
    const surfaces = [m.ground, m.panel, m.control, m.float];
    if (m.fault === m.text) continue;
    kept++;
    for (const s of surfaces) assert.ok(contrast(m.fault, s) >= 4.5, `${i}: ${m.fault} on ${s}`);
  }
  assert.ok(kept >= 1000, `${kept} of 1200 keep their own fault`);
});

test("the page's stylesheet: what goes by a theme's ground is said only where that is not its mode's tone", () => {
  // The kit's parts in the kit's file, the app's own beside their own rules (unified-tokens.test.mjs holds the first).
  const css = ["unified", "places", "app", "asks-dismiss"].map((f) => readFileSync(new URL(`../src/design/${f}.css`, import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "")).join("\n");
  const rules = [...css.matchAll(/([^{};]+)\{([^{}]*)\}/g)].map(([, sel, body]) => [sel.trim(), body]).filter(([sel, body]) => sel.includes("data-ground") && /--_sheet-edge:|--shade:|box-shadow:|var\(--u-scrim\)|color-scheme:/.test(body) && !sel.includes(".u-toast"));
  assert.equal(rules.length, 13, "every one is there");
  // A selector's commas, never one inside `:is(…)`.
  const heads = rules.flatMap(([sel]) => sel.split(/,(?![^(]*\))/).map((s) => s.trim()));
  assert.equal(heads.length, 26);
  for (const s of heads) {
    const [, ground, mode] = /^html\[data-ground="(ink|paper)"\]\[data-mode="(ink|paper)"\]/.exec(s) ?? [];
    assert.ok(ground && mode && ground !== mode, `${s}: a ground and the other mode`);
    // A part that says its own mode says the root's: the rule it stands over does.
    for (const [, own] of s.matchAll(/data-mode="(\w+)"/g)) assert.equal(own, mode, s);
  }
  // Both ways round, each part: a dark page in Light is edged, a light one in Dark is not; both dim by the scrim.
  const of = (ground, part) => rules.filter(([sel]) => sel.split(/,(?![^(]*\))/).some((s) => s.includes(`data-ground="${ground}"`) && s.includes(part))).map(([, body]) => body).join("");
  for (const part of [".u-sheet-in", ".pcf"]) {
    assert.match(of("ink", part), /box-shadow: ?inset 0 0 0 1px var\(--u-rule\), ?var\(--u-shadow-window\)/, part);
    assert.match(of("paper", part), /box-shadow: ?var\(--u-shadow-window\)/, part);
  }
  for (const ground of ["ink", "paper"]) for (const part of [".pdk", ".srw .veil", ".dlw", ".ab-veil", ".akd-veil"]) assert.match(of(ground, part), /background: ?var\(--u-scrim\)/, `${ground} ${part}`);
  // A dialog with a veil of its own is dimmed by that alone: its native backdrop has no tone, in any theme.
  for (const dialog of [".ab-dlg", ".akd"]) {
    const backdrops = [...css.matchAll(/([^{};]+)\{([^{}]*)\}/g)].filter(([, sel]) => sel.includes(`${dialog}::backdrop`)).map(([, sel, body]) => [sel.trim(), body.trim()]);
    assert.deepEqual(backdrops, [[`${dialog}::backdrop`, "background:transparent"]], dialog);
  }
  // The browser's own parts take the ground's tone, on every element whose mode says one (app.css).
  const scheme = (sel) => rules.filter(([, body]) => /color-scheme:/.test(body)).filter(([list]) => list.split(",").some((x) => x.trim() === sel)).map(([, body]) => body.trim());
  for (const [ground, mode, want] of [["ink", "paper", "dark"], ["paper", "ink", "light"]])
    for (const on of ["", " body", ` .scr[data-mode="${mode}"]`]) assert.deepEqual(scheme(`html[data-ground="${ground}"][data-mode="${mode}"]${on}`), [`color-scheme:${want}`], `${ground}${on}`);
  for (const ground of ["ink", "paper"]) assert.match(of(ground, ".s10h"), /--shade: ?var\(--u-shade\)/, ground);
});

test("a mini-app's frame says its scheme outright, by the ground's tone and never by the mode's name over it", () => {
  const css = readFileSync(new URL("../src/design/cards.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
  const said = [...css.matchAll(/([^{};]+)\{([^{}]*color-scheme:[^{}]*)\}/g)].map(([, sel, body]) => [sel.trim(), /color-scheme:\s*([^;]+);/.exec(body)[1]]);
  // Never `inherit`: WebKit answers such a frame with the device's mode (scripts/card-kit-frame-check.mjs draws it).
  const light = 'html[data-ground="paper"] .iac-frame iframe,\nhtml[data-mode="paper"]:not([data-ground="ink"]) .iac-frame iframe';
  assert.deepEqual(said, [[".iac-frame iframe", "dark"], [light, "light"]]);
});
