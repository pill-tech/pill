// Built-In Views: the keyboard's focus shows on what is chosen (itm_01MAM07W2AJ3TQMAB33PZ5MM52). A Page draws no focus
// ring, so a row, a cell or a chip shows its focus by its tone alone; a chosen rule written after an equally specific
// `:focus-visible` one paints that tone away, and focus mostly lands on what is chosen. Read from the stylesheets alone,
// no page; drawn and sampled in the app by test/stock-views-focus-shots.mjs, which shares TARGETS.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { packages } from "./stock-views-shots.mjs";
import { TARGETS } from "./stock-views-focus-shots.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const { PALETTES } = await load("sidebar-pages/tokens");
const bare = (css) => css.replace(/\/\*[\s\S]*?\*\//g, "");
const splitSel = (sel) => sel.split(/,(?![^(]*\))/).map((s) => s.trim());
/** Every innermost rule of a sheet, one entry per selector of its list, in order: `rule` is the rule's own number. */
const rulesOf = (css) => [...bare(css).matchAll(/([^{};]+)\{([^{}]*)\}/g)].flatMap((m, rule) => splitSel(m[1].trim().replace(/\s+/g, " ")).map((sel) => ({ sel, rule, body: m[2].trim() })));
const declOf = (body, prop) => body.split(";").map((d) => d.trim()).filter((d) => d.startsWith(`${prop}:`)).map((d) => d.slice(prop.length + 1).trim()).at(-1);
const VIEWS = new Map(packages().map((p) => [p.manifest.template_id, rulesOf([...p.html.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)].map((m) => m[1]).join("\n"))]));
const KIT = rulesOf(readFileSync(resolve(HERE, "../src/sidebar-pages/kit.css"), "utf8"));

/** A selector's weight, ids aside (no View styles by one): `:not()` and `:is()` weigh as their heaviest, `:where()` nothing. */
function weight(sel) {
  let n = 0;
  const flat = sel.replace(/:where\([^)]*\)/g, "").replace(/:(?:not|is)\(([^)]*)\)/g, (_, list) => ((n += Math.max(...splitSel(list).map(weight))), ""));
  return n + (flat.match(/\.[\w-]+|\[[^\]]+\]|(?<!:):[\w-]+/g) ?? []).length;
}
/** The kit's focus tone and the red that reads on it, each with what an app whose kit lacks it draws instead. */
const LIT = "var(--_lit, var(--u-step))";
const FAULT_LIT = "var(--_fault-lit, var(--u-fault))";
/** The two cells already on --u-step when chosen, in Light: a step past the kit's tone, which hardly shows there. */
const CELL = "color-mix(in srgb, var(--u-text) 10%, var(--u-step))";
const LIGHT = { "investing_markets.portfolio_review .iv-cell": CELL, "product_management.research_evidence .re-cell": CELL };
const CHOSEN = /\[(?:aria-(?:selected|pressed|current)="true"|data-on)\]/;

/** Whether one compound holds for an element of class `cls`, with the attributes `has` and in `states`. */
function holds(compound, { cls, has, states }) {
  const not = [];
  const own = compound.replace(/:not\(([^)]*)\)/g, (_, list) => (not.push(...splitSel(list)), ""));
  const one = (s) => {
    const said = s.match(/\.[\w-]+|\[[^\]]+\]|::?[\w-]+/g) ?? [];
    return said.every((x) => (x[0] === "." ? x === cls : x[0] === "[" ? has.includes(x) : states.includes(x)));
  };
  return one(own) && !not.some(one);
}

/** The background the cascade leaves a target with, in a wide View or a narrow one, in Dark or `light`; `has`: its
 * attributes, how it says it is chosen unless said. */
function painted(t, states, { narrow = false, light = false, chosen = true, has = chosen ? [t.on] : [] }) {
  const child = t.pseudo ?? (t.paint ? ` > ${t.paint}` : "");
  let won = null;
  for (const r of t.kit ? KIT : VIEWS.get(t.id)) {
    const bg = declOf(r.body, "background");
    if (!bg || (child && !r.sel.endsWith(child))) continue;
    const parts = (child ? r.sel.slice(0, -child.length) : r.sel).split(" ");
    const last = parts.pop();
    // Its ancestors: none, the frame in Light, or the View's own root in its narrow layout.
    if (!last.includes(t.sel) || !parts.every((p) => (light && p === 'html[data-mode="light"]') || (narrow && /^\.[\w-]+\[data-narrow\]$/.test(p)))) continue;
    if (!holds(last, { cls: t.sel, has, states })) continue;
    const w = weight(r.sel);
    if (!won || w >= won.w) won = { w, bg, sel: r.sel, body: r.body };
  }
  return won;
}

test("each chosen row, cell and chip takes the focus tone, in a wide View and a narrow one", () => {
  assert.equal(new Set(TARGETS.map((t) => t.id)).size, 16);
  for (const t of TARGETS)
    for (const [narrow, light] of [[false, false], [true, false], [false, true], [true, true]]) {
      const who = `${t.id} ${t.sel}${t.on}${narrow ? ", narrow" : ""}${light ? ", Light" : ""}`;
      // The kit 3 sheet names the kit's tone alone: every app that draws it has it.
      const tone = t.kit3 ? "var(--_lit)" : (light && LIGHT[`${t.id} ${t.sel}`]) || LIT;
      const rest = painted(t, [], { narrow, light });
      const focus = painted(t, [":focus-visible"], { narrow, light });
      assert.ok(rest && focus, who);
      assert.match(focus.sel, /:focus-visible/, `${who}: the chosen tone paints the focus away (${focus.sel})`);
      assert.notEqual(focus.bg, rest.bg, who);
      assert.equal(painted(t, [":focus-visible", ":hover"], { narrow, light }).bg, focus.bg, `${who}: pointed at as well`);
      if (t.inverse) continue;
      assert.equal(focus.bg, tone, who);
      assert.equal(painted(t, [":focus-visible"], { narrow, light, chosen: false }).bg, tone, `${who}: one not chosen, the same`);
    }
});

test("a red word on what is in focus takes the ink that reads there, by its own colour: the kit's tokens are not a View's to set", () => {
  for (const [id, rules] of VIEWS) for (const r of rules) assert.doesNotMatch(r.body, /(?:^|;)\s*--(?:u-|_)[\w-]+\s*:/, `${id} ${r.sel}`);
  for (const t of TARGETS) {
    const rules = VIEWS.get(t.id).filter((r) => declOf(r.body, "color"));
    for (const word of t.red ?? []) {
      const [own, inner] = word[0] === "[" ? [word.slice(0, word.indexOf("]") + 1), word.slice(word.indexOf("]") + 1)] : ["", ` ${word}`];
      const plain = rules.filter((r) => declOf(r.body, "color") === "var(--u-fault)");
      const lit = rules.filter((r) => declOf(r.body, "color") === FAULT_LIT && r.sel.startsWith(`${t.sel}${own}:focus-visible`));
      const said = lit.map((r) => r.sel.replace(/:is\((.*)\)$/, "$1")).join(" ");
      assert.ok(said.includes(inner.trim().replace(/^> /, "")), `${t.id} ${t.sel}: ${word}`);
      assert.ok(plain.length && lit.every((l) => plain.every((p) => weight(l.sel) > weight(p.sel) || (weight(l.sel) === weight(p.sel) && l.rule > p.rule))), `${t.id} ${t.sel}: ${word} outweighs the plain red`);
    }
  }
});

test("on kit 3 an ink in a hue is lifted on what is in focus, over what it is at rest", () => {
  assert.ok(VIEWS.get("cybersecurity.coverage").some((r) => r.sel === ".sk-cell"));
  for (const [id, rules] of VIEWS) {
    const lit = (tone) => rules.filter((r) => r.sel === `:is(.sk-row, .sk-cell):focus-visible [data-tone="${tone}"]`).map((r) => declOf(r.body, "color"));
    if (rules.some((r) => r.sel === ".sk-cell")) for (const tone of ["fault", "warn", "info"]) assert.deepEqual(lit(tone), [`var(--_${tone}-lit)`], `${id} ${tone}`);
  }
});

test("on kit 3 a quiet figure on a ledger row chosen or in focus takes the ink that reads there", () => {
  const SEL = '.sk-row:is([aria-selected="true"], :focus-visible) .u-dim', DIM = KIT.find((r) => r.sel === ".u-dim");
  assert.equal(declOf(DIM.body, "color"), "var(--u-text-3)");
  const ledgers = [...VIEWS].filter(([, rules]) => rules.some((r) => r.sel === ".sk-row"));
  assert.ok(ledgers.length >= 15, `${ledgers.length} Views`);
  for (const [id, rules] of ledgers) {
    const inks = rules.filter((r) => /\.u-dim$/.test(r.sel) && declOf(r.body, "color"));
    assert.deepEqual(inks.map((r) => [r.sel, declOf(r.body, "color")]), [[SEL, "var(--u-text-2)"]], id);
    assert.ok(weight(SEL) > weight(DIM.sel), id);
  }
  for (const [mode, t] of Object.entries(TOKENS)) for (const tone of ["var(--u-step)", "var(--_lit)"]) {
    assert.ok(contrast("var(--u-text-2)", tone, t) >= 4.5, `${mode} ${tone}: ${contrast("var(--u-text-2)", tone, t).toFixed(2)}`);
    assert.ok(contrast("var(--u-text-3)", tone, t) < 4.5, `${mode} ${tone}: the quiet ink reads there now, so the rule may go`);
  }
});

test("the calendar's chips show focus while a slip is previewed: one that moves, where it was, and any other", () => {
  const chip = { id: "marketing.publishing_calendar", sel: ".pc-chip" };
  const said = (has, ...states) => painted(chip, states, { has }).bg;
  const F = ":focus-visible", ON = '[aria-pressed="true"]';
  for (const has of [[], ["[data-group]"], ["[data-group]", "[data-moved]"], ["[data-ghost]"], [ON], ["[data-group]", ON], ["[data-group]", "[data-moved]", ON]]) {
    const focus = said(has, F);
    assert.notEqual(focus, said(has), has.join(""));
    assert.equal(said(has, F, ":hover"), focus, `${has.join("")}: pointed at as well`);
    const ink = has.includes(ON) ? "var(--u-ground)" : "var(--u-text)";
    for (const [mode, t] of Object.entries(TOKENS)) assert.ok(contrast(ink, focus, t) >= 4.5, `${mode} ${has.join("")}: ${contrast(ink, focus, t).toFixed(2)}`);
  }
  // A ghost's words and every chip's time are grey, which does not read there: both take the text's ink in focus.
  const rules = VIEWS.get(chip.id);
  const at = (sel) => rules.find((r) => r.sel === sel && declOf(r.body, "color"));
  assert.equal(declOf(at(".pc-chip:focus-visible").body, "color"), "var(--u-text)");
  assert.ok(at(".pc-chip:focus-visible").rule > at(".pc-chip[data-ghost]").rule);
  assert.equal(declOf(at(".pc-chip:focus-visible > .pc-ct").body, "color"), "inherit");
});

test("no other View writes a chosen tone after an equally specific focus one, but those known", () => {
  // Known, its own piece of work: the chosen week of Cash Planner's bars (itm_01MAMN661K8B50YJPGQEMVWJNH).
  const KNOWN = ["accounting.cash_planner .cp-bar[data-on] .cp-fill"];
  const found = [];
  for (const [id, rules] of VIEWS) {
    const paints = rules.filter((r) => declOf(r.body, "background"));
    const shape = (sel) => sel.replace(CHOSEN, "").replace(":focus-visible", "");
    for (const c of paints.filter((r) => CHOSEN.test(r.sel) && !/:(?:focus|hover|active)/.test(r.sel))) {
      const focus = paints.filter((r) => r.sel.includes(":focus-visible") && !CHOSEN.test(r.sel) && shape(r.sel) === shape(c.sel));
      const both = paints.some((r) => r.sel.includes(":focus-visible") && CHOSEN.test(r.sel) && shape(r.sel) === shape(c.sel));
      if (focus.length && !both && focus.every((f) => f.rule < c.rule)) found.push(`${id} ${c.sel}`);
    }
  }
  assert.deepEqual(found.filter((f) => !KNOWN.includes(f)), []);
});

const TOKENS = Object.fromEntries(
  [["dark", ":root"], ["light", 'html[data-mode="light"]']].map(([mode, sel]) => {
    const said = (name, at) => KIT.filter((r) => r.sel === at).map((r) => declOf(r.body, name)).filter(Boolean).at(-1);
    return [mode, { "--_lit": said("--_lit", sel), "--_fault-lit": said("--_fault-lit", ":root"), ...PALETTES[mode] }];
  }),
);
/** `#rrggbb`, `var(--x)` or `color-mix(in srgb, <colour> <n>%, <colour>)`, as [r, g, b]. */
function colour(value, tokens) {
  if (/^#[0-9a-f]{6}$/i.test(value)) return [1, 3, 5].map((i) => parseInt(value.slice(i, i + 2), 16));
  const named = /^var\((--[\w-]+)\)$/.exec(value);
  if (named) return colour(tokens[named[1]], tokens);
  const mix = /^color-mix\(in srgb, (.+) (\d+)%, (.+)\)$/.exec(value);
  assert.ok(mix, `a colour this test can work out: ${value}`);
  const [a, b, p] = [colour(mix[1], tokens), colour(mix[3], tokens), Number(mix[2]) / 100];
  return a.map((x, i) => x * p + b[i] * (1 - p));
}
const lum = (c) => {
  const [r, g, b] = c.map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const contrast = (ink, tone, t) => {
  const [a, b] = [lum(colour(ink, t)), lum(colour(tone, t))];
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
};

test("in Light the two chosen cells take a further step, and nothing grey is left on it", () => {
  const t = TOKENS.light;
  const step = (tone) => contrast(tone, "var(--u-step)", t);
  assert.ok(step(CELL) >= 1.2 && step("var(--_lit)") < 1.1, `${step(CELL).toFixed(2)}, the kit's ${step("var(--_lit)").toFixed(2)}`);
  for (const ink of ["var(--u-text)", "var(--_fault-lit)"]) assert.ok(contrast(ink, CELL, t) >= 4.5, `${ink}: ${contrast(ink, CELL, t).toFixed(2)}`);
  assert.ok(contrast("var(--u-text-2)", CELL, t) < 4.5, "grey reads on it now: the rules that keep it off may go");
  for (const key of Object.keys(LIGHT)) {
    const [id, sel] = key.split(" ");
    const inks = VIEWS.get(id).filter((r) => r.sel.startsWith(sel) && declOf(r.body, "color"));
    const focus = inks.find((r) => r.sel === `${sel}:focus-visible`);
    assert.equal(declOf(focus?.body ?? "", "color"), "var(--u-text)", key);
    for (const r of inks.filter((x) => !x.sel.includes(":focus-visible") && declOf(x.body, "color") === "var(--u-text-2)")) {
      const [own, inner] = r.sel.split(" > ");
      const over = inner ? inks.find((x) => x.sel === `${own}:focus-visible > ${inner}`) : focus;
      assert.equal(declOf(over?.body ?? "", "color"), "var(--u-text)", `${id} ${r.sel}`);
      assert.ok(weight(over.sel) > weight(r.sel) || (weight(over.sel) === weight(r.sel) && over.rule > r.rule), `${id} ${r.sel}: outweighed in focus`);
    }
  }
});

test("what is written on the focus tone reads at 4.5:1 or more, in Dark and Light", () => {
  for (const [mode, t] of Object.entries(TOKENS)) {
    for (const ink of ["var(--u-text)", "var(--u-text-2)", "var(--_fault-lit)"]) assert.ok(contrast(ink, "var(--_lit)", t) >= 4.5, `${mode} ${ink}: ${contrast(ink, "var(--_lit)", t).toFixed(2)}`);
    for (const x of TARGETS.filter((y) => y.inverse)) {
      const { bg } = painted(x, [":focus-visible"], { narrow: false });
      assert.ok(contrast("var(--u-ground)", bg, t) >= 4.5, `${mode} ${x.id} ${x.sel}: ${contrast("var(--u-ground)", bg, t).toFixed(2)}`);
    }
  }
});
