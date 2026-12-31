// Sidebar Pages: the fault's ink on a row in keyboard focus (sidebar-pages/kit.css). The focus tone (--_lit) is the
// strongest a row takes, and --u-fault on it was 4.0:1 in Dark and 4.4:1 in Light, under WCAG AA's 4.5. So a row in focus
// writes its faults in --_fault-lit, the same red a fifth of the way to the text; the tone itself stays, or the focus
// would not show beside a row chosen. Read from the stylesheets and the palettes alone, no page: the ratios here are
// worked out as the browser mixes them. Drawn and sampled in the app by test/sidebar-pages-kit-fault-shots.mjs
// (itm_01MAKGN1R9XPQ70SSTASQ31EFF).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { packages } from "./stock-views-shots.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const { PALETTES } = await load("sidebar-pages/tokens");
const bare = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");
const KIT = bare(readFileSync(resolve(HERE, "../src/sidebar-pages/kit.css"), "utf8"));
const AA = 4.5;

/** Every innermost rule of a sheet, as [selector, declarations], one space for any run of them. */
const rulesOf = (css) => [...css.matchAll(/([^{};]+)\{([^{}]*)\}/g)].map((m) => [m[1].trim().replace(/\s+/g, " "), m[2].trim()]);
const declOf = (body, prop) => body.split(";").map((d) => d.trim()).filter((d) => d.startsWith(`${prop}:`)).map((d) => d.slice(prop.length + 1).trim()).at(-1);
const RULES = rulesOf(KIT);
const kitToken = (sel, name) => RULES.filter(([s]) => s === sel).map(([, body]) => declOf(body, name)).filter(Boolean);

/** The tokens a frame resolves in each mode: the kit's own under the palette the app pushes. */
const LIT = "--_fault-lit";
const TOKENS = {
  dark: { "--_lit": kitToken(":root", "--_lit")[0], [LIT]: kitToken(":root", LIT)[0], ...PALETTES.dark },
  light: { "--_lit": kitToken('html[data-mode="light"]', "--_lit")[0], [LIT]: kitToken(":root", LIT)[0], ...PALETTES.light },
};
/** `#rrggbb`, `var(--x)` (its fallback unused: this kit says every token) or `color-mix(in srgb, <colour> <n>%, <colour>)`, as [r, g, b]. */
function colour(value, tokens) {
  const v = value.trim();
  if (/^#[0-9a-f]{6}$/i.test(v)) return [1, 3, 5].map((i) => parseInt(v.slice(i, i + 2), 16));
  const named = /^var\((--[\w-]+)(?:, .+)?\)$/.exec(v);
  if (named) return colour(tokens[named[1]], tokens);
  const mix = /^color-mix\(in srgb, (.+) (\d+)%, (.+)\)$/.exec(v);
  assert.ok(mix, `a colour this test can work out: ${v}`);
  const [a, b, p] = [colour(mix[1], tokens), colour(mix[3], tokens), Number(mix[2]) / 100];
  return a.map((x, i) => x * p + b[i] * (1 - p));
}
const lum = (c) => {
  const [r, g, b] = c.map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
function contrast(ink, tone, tokens) {
  const [a, b] = [lum(colour(ink, tokens)), lum(colour(tone, tokens))];
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}
const both = (fn) => Object.entries(TOKENS).forEach(([mode, tokens]) => fn(mode, tokens));

test("the ink is one token, said once on :root, mixed from the fault's and the text's, and never from itself", () => {
  const said = RULES.filter(([, body]) => declOf(body, LIT));
  assert.deepEqual(said.map(([sel]) => sel), [":root"], "said on a row it would read the row's own --u-fault, which reads it: a cycle, and no colour at all");
  assert.equal(declOf(said[0][1], LIT), "color-mix(in srgb, var(--u-fault) 80%, var(--u-text))");
  // Nothing in the kit gives --u-fault a value made of --u-fault.
  for (const [sel, body] of RULES) {
    const v = declOf(body, "--u-fault");
    if (v) assert.doesNotMatch(v, /var\(\s*--u-fault\s*[,)]/, sel);
  }
});

test("every kind of kit row takes it in focus, and only in focus: a list's, a table's, a long table's", () => {
  const takes = RULES.filter(([, body]) => declOf(body, "--u-fault") === `var(${LIT})`);
  // Kit 3's two-line row (`.u-wrow`) among them; its group's heading (`.u-group-t`) is drawn on the tone and holds no red.
  assert.deepEqual(takes.map(([sel]) => sel), [":is(.u-row, .u-table tbody tr, .u-vt-row):focus-visible", '.u-wrow:focus-visible, .u-wrow[aria-selected="true"]:focus-visible']);
  // Those are all the rows the kit draws on that tone; a new one must take the ink too.
  const lit = RULES.filter(([, body]) => /:\s*var\(--_lit\)/.test(body)).flatMap(([sel]) => sel.split(/,(?![^(]*\))/).map((s) => s.trim()));
  assert.ok(lit.length >= 5, lit.join(" | "));
  const KIT3 = [".u-wrow:focus-visible", '.u-wrow[aria-selected="true"]:focus-visible', ".u-group-h:focus-visible > .u-group-t"];
  assert.deepEqual(lit.filter((s) => /^\.u-(?:wrow|group)/.test(s)).sort(), [...KIT3].sort());
  // An agent's card in Light has it for its buttons' own step, no row's tone: a red word on one there is a danger button's, lifted as far.
  const CARD = 'html[data-mode="light"] .u-agent';
  assert.deepEqual(RULES.filter(([s, body]) => s === CARD && /var\(--_lit\)/.test(body)).map(([, body]) => body), ["--u-step: var(--_lit);"]);
  assert.equal(kitToken('html[data-mode="light"]', "--_fault-hov")[0], kitToken(":root", LIT)[0]);
  for (const s of lit) if (!KIT3.includes(s) && s !== CARD) assert.match(s, /^(?:\.u-row\b|\.u-table tbody tr\b|\.u-dgrid tbody tr\b|\.u-vt-row\b).*:focus-visible$/, s);
  // The chip and a word read --u-fault where they stand, so the row's reaches them.
  assert.equal(RULES.filter(([s]) => s === '.u-chip[data-tone="fault"]').map(([, b]) => declOf(b, "color"))[0], "var(--u-fault)");
});

test("on the focus tone the ink reads at 4.5:1 or more in Dark and Light, where the fault's own does not", () => {
  both((mode, t) => {
    assert.ok(contrast("var(--u-fault)", "var(--_lit)", t) < AA, `${mode}: the plain ink reads by itself now; this token may go`);
    const got = contrast(`var(${LIT})`, "var(--_lit)", t);
    assert.ok(got >= AA, `${mode}: ${got.toFixed(2)}`);
    // Off that tone the plain red stands: nothing else needed changing.
    for (const tone of ["--u-ground", "--u-panel", "--u-step"]) assert.ok(contrast("var(--u-fault)", `var(${tone})`, t) >= AA, `${mode} ${tone}`);
  });
});

const VIEWS = packages().map((p) => ({ id: p.manifest.template_id, kit: p.manifest.kit, rules: rulesOf(bare([...p.html.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)].map((m) => m[1]).join("\n"))) }));
const view = (id) => VIEWS.find((v) => v.id === id).rules;
const only = (id, sel, prop) => {
  const hit = view(id).filter(([s, body]) => s === sel && declOf(body, prop));
  assert.equal(hit.length, 1, `${id}: ${sel} { ${prop} }`);
  return declOf(hit[0][1], prop);
};

/** The ink as a View writes it: the kit's, or the plain red on an app whose kit has none yet. */
const INK = `var(${LIT}, var(--u-fault))`;
/** And the focus's tone. */
const TONE = "var(--_lit, var(--u-step))";
/**
 * What a View may not write about the kit's tokens: setting one (a `--u-*` is the host's to set, and the hub refuses the
 * publish, crates/hub/src/sidebar_page_lint.rs, though the app's own lint does not say so; a `--_*` is the kit's own); and
 * the focus's ink or its tone with nothing to fall back to, for an app whose kit has none yet.
 */
function refused(rules, kit = 2) {
  const out = [];
  for (const [sel, body] of rules) {
    for (const d of body.split(";").map((x) => x.trim())) {
      if (/^--(?:u-|_)[\w-]*\s*:/.test(d)) out.push(`${sel} { ${d} }: sets a token of the kit's`);
      else if (kit >= 3) continue;
      else if (d.replaceAll(INK, "").includes(LIT)) out.push(`${sel} { ${d} }: write it ${INK}`);
      else if (d.replaceAll(TONE, "").includes("--_lit")) out.push(`${sel} { ${d} }: write it ${TONE}`);
    }
  }
  return out;
}

// Whether a row a View draws on that tone holds a red word at all is its markup's to say, not its stylesheet's: many hold
// none and owe nothing. Each red word that is drawn in one is measured by sidebar-pages-kit-fault-shots.mjs.
// A View of kit 3 is drawn only by an app whose kit has both tokens, so it owes them no fallback; it sets none of them either.
test("a Built-In View writes the focus's ink on the word, each of its tokens with a fallback, and never sets a token of the kit's", () => {
  assert.ok(VIEWS.length >= 56, String(VIEWS.length));
  for (const { id, kit, rules } of VIEWS) assert.deepEqual(refused(rules, kit), [], id);
});

test("that check itself: the word's form passes, a row with no red word owes nothing, a token set on a row is refused", () => {
  const of = (css) => refused(rulesOf(css)).length;
  const tone = ".row:focus-visible { background: var(--_lit, var(--u-step)); }";
  assert.equal(of(tone), 0);
  assert.equal(of(`${tone} .row:focus-visible .late { color: ${INK}; }`), 0);
  assert.equal(of(`${tone} .row { --rv-bg: var(--u-step); }`), 0, "a token of the View's own is its to set");
  assert.equal(of(`${tone} .row:focus-visible .late { color: var(${LIT}); }`), 1);
  assert.equal(of(`${tone} .row:focus-visible { --u-fault: ${INK}; }`), 1);
  assert.equal(of(".row:focus-visible { background: var(--_lit); }"), 1);
  assert.equal(of(`${tone} .row:focus-visible { --u-fault: var(${LIT}); }`), 1);
  const of3 = (css) => refused(rulesOf(css), 3).length;
  assert.equal(of3(`.row:focus-visible { background: var(--_lit); } .row:focus-visible .late { color: var(${LIT}); }`), 0, "kit 3 has both");
  assert.equal(of3(`.row:focus-visible { --u-fault: var(${LIT}); }`), 1, "and still sets neither");
});

/** Where a rule stands in its sheet: of one weight, the later wins. */
const at = (id, sel) => {
  const i = view(id).findIndex(([s]) => s === sel);
  assert.ok(i >= 0, `${id}: ${sel}`);
  return i;
};
const reads = (ink, tone, what) => both((mode, t) => assert.ok(contrast(ink, tone, t) >= AA, `${mode} ${what}: ${contrast(ink, tone, t).toFixed(2)}`));

test("Creative Matrix: a missing crop reads on its thumbnail chosen, pointed at or in focus, and focus is the stronger tone", () => {
  const id = "marketing.creative_matrix";
  const chosen = '.cm-thumb[aria-pressed="true"] .cm-frame', lit = ".cm-thumb:hover .cm-frame, .cm-thumb:focus-visible .cm-frame";
  const ink = only(id, '.cm-thumb:is([aria-pressed="true"], :hover, :focus-visible) .cm-frame[data-state="missing"]', "color");
  assert.equal(ink, INK);
  for (const sel of [chosen, lit]) reads(ink, only(id, sel, "background"), sel);
  // "Not required" is grey, which that stronger tone is too much for: there it takes the text's own ink (#65613 P2-1).
  const off = only(id, '.cm-thumb:is(:hover, :focus-visible) .cm-frame[data-state="off"]', "color");
  reads(off, only(id, lit, "background"), "not required, pointed at or in focus");
  reads(only(id, '.cm-frame[data-state="off"]', "color"), only(id, chosen, "background"), "not required, chosen");
  assert.ok(at(id, lit) > at(id, chosen), "of one weight: focus shows on the one chosen");
  both((mode, t) => assert.ok(contrast(only(id, lit, "background"), "var(--u-ground)", t) > contrast(only(id, chosen, "background"), "var(--u-ground)", t), mode));
});

test("Creative Matrix: a list's row shows its focus when chosen, and its missing word reads on every tone it takes", () => {
  const id = "marketing.creative_matrix";
  const chosen = '.cm-row[aria-selected="true"]', focus = ".cm-row:focus-visible";
  assert.ok(at(id, focus) > at(id, chosen));
  assert.equal(only(id, focus, "background"), TONE);
  assert.equal(only(id, `${focus} .cm-slot[data-state="missing"]`, "color"), INK);
  reads(INK, "var(--_lit)", focus);
  for (const sel of [chosen, ".cm-row:hover"]) reads("var(--u-fault)", only(id, sel, "background"), sel);
});

test("Delivery Matrix: a missing file reads on every tone its cell takes, at every width, and focus shows on the one chosen", () => {
  const id = "video_production.delivery_matrix";
  // Its cells are the shared sheet's (fixtures/stock-kit3/sheet.css): the word in the text's ink, its icon in the red.
  const chosen = '.sk-cell[aria-current="true"], .sk-cell[aria-current="true"]:hover', focus = '.sk-cell:focus-visible, .sk-cell[aria-current="true"]:focus-visible';
  assert.equal(only(id, focus, "background"), "var(--_lit)");
  assert.equal(only(id, ':is(.sk-row, .sk-cell):focus-visible [data-tone="fault"]', "color"), "var(--_fault-lit)");
  assert.ok(at(id, focus) > at(id, chosen), "focus shows on the one chosen");
  reads("var(--_fault-lit)", "var(--_lit)", "in focus");
  reads("var(--u-text)", "var(--_lit)", "its word in focus");
  for (const sel of [chosen, ".sk-cell[data-fine]:hover"]) reads("var(--u-fault)", only(id, sel, "background"), sel);
  reads("var(--u-fault)", "var(--u-ground)", "at rest");
  // The View paints no cell itself, so no layout needs an ink of its own (#64890 P2-1).
  assert.deepEqual(view(id).filter(([s, body]) => /\.dm-cell/.test(s) && declOf(body, "background")), []);
});
