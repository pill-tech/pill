// The member's theme in a mini-app of Pill's card kit (`src/chat/kitTheme.ts`): in every palette, Dark and Light, the
// kit's colours are what the app's own sheets give a card it draws; each reads on what it stands on; and they go into the
// page after its policy and the kit's sheet, before anything of the page's own.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { SHEETS, TOKENS, resolved, rootTokens } from "../tools/gen-card-kit.mjs";
import { BRIDGE, KIT, POLICY, withKit } from "./cards-fixture.mjs";
import { loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const src = (p) => readFileSync(resolve(here, "../src", p), "utf8");
const [K, P, S, C, { afterPolicy }] = await loadMany(["chat/kitTheme", "appearance/palettes", "appearance/sheet", "appearance/color", "views/fonts"]);
const root = rootTokens(SHEETS.map((s) => src(`design/${s}`)));
const SHADES = ["dark", "light"];
const low = (o) => Object.fromEntries(Object.entries(o).map(([k, v]) => [k, v.toLowerCase()]));
/** Each of the kit's names as the app's sheets have it, with a palette's own roles (`sheet.ts`) over them. */
const inApp = (shade, roles = {}) => {
  const of = new Map([...root[shade], ...Object.entries(roles)]);
  return low(Object.fromEntries(TOKENS.map(([kit, app]) => [`--${kit}`, resolved(of, app)])));
};
const own = (c, base) => P.paletteOfCustom({ id: "x", name: "x", ...(base ? { base } : {}), dark: c, light: c });
const NIGHT = { ground: "#10141F", panel: "#181D2B", control: "#252C3F", text: "#E6EAF4", text_muted: "#A3ACC2" };
const DAY = { ground: "#FBF7EF", panel: "#EFE8DA", control: "#E0D6C2", text: "#2B2419", text_muted: "#5F5545" };

test("in every palette the kit's colours are a native card's: what is said, and what is left as the kit has it", () => {
  assert.ok(P.PALETTES.length > 10);
  for (const p of P.PALETTES)
    for (const shade of SHADES) assert.deepEqual({ ...inApp(shade), ...low(K.kitColors(p, shade)) }, inApp(shade, S.paletteVars(p, shade)), `${p.id} ${shade}`);
});

/** A theme's sheet, name by name. */
const rule = (css) => Object.fromEntries(/^:root\{([^{}<>]*)\}$/.exec(css)[1].split(";").map((d) => [d.slice(0, d.indexOf(":")), d.slice(d.indexOf(":") + 1).toLowerCase()]));

test("it says which of Dark and Light it is outright, never leaving it to the device: every colour that turns with it", () => {
  const page = withKit("");
  const turns = Object.keys(inApp("dark")).filter((k) => inApp("dark")[k] !== inApp("light")[k]);
  for (const p of P.PALETTES)
    for (const shade of SHADES) {
      const got = rule(K.kitTheme(page, p, shade));
      assert.equal(got["color-scheme"], shade, `${p.id} ${shade}`);
      const want = inApp(shade, p.id === "pill" ? {} : S.paletteVars(p, shade));
      const percent = (k, v) => (k === "--wash" ? `${+(Number(v) * 100).toFixed(2)}%` : v);
      for (const k of turns) assert.equal(got[k], percent(k, want[k]), `${p.id} ${shade} ${k}`);
    }
  // By the ground's tone, whatever the mode is called.
  assert.equal(rule(K.kitTheme(page, own(NIGHT), "light"))["color-scheme"], "dark");
  assert.equal(rule(K.kitTheme(page, own(NIGHT), "light"))["--blue"], inApp("dark")["--blue"]);
  assert.equal(rule(K.kitTheme(page, own(DAY), "dark"))["--thumb"], inApp("light")["--thumb"]);
  // A colour that is none reaches no page; a page that is none of the kit's is told nothing.
  const bad = { ...P.PALETTES[1], dark: { ...P.PALETTES[1].dark, text: "red}</style><script>" } };
  assert.equal(K.kitTheme(page, bad, "dark"), K.kitTheme(page, P.PILL, "dark"));
  assert.equal(K.kitTheme("<p>x</p>", P.PALETTES[1], "dark"), "");
  // Nor one whose kit starts another way: its scheme is not said without its colours, and the page is as it came.
  const other = page.replace("@media (prefers-color-scheme", "@media screen and (prefers-color-scheme");
  assert.notEqual(other, page);
  for (const p of [P.PILL, P.PALETTES[1]]) assert.equal(K.afterKit(other, K.kitTheme(other, p, "dark")), other);
});

test("what is written reads on what it stands on, in a member's own theme too, whatever its button and its mode's name", () => {
  const themes = [
    ...P.PALETTES,
    ...[undefined, "pill", "nord"].flatMap((base) => [NIGHT, DAY].flatMap((c) => [own(c, base), own({ ...c, button: "#F5C542" }, base), own({ ...c, button: "#1B2A6B", on_button: "#FFFFFF" }, base)])),
  ];
  for (const p of themes)
    for (const shade of SHADES) {
      const c = K.kitColors(p, shade);
      for (const [ink, on] of [["--text", "--card"], ["--text", "--raised"], ["--soft", "--card"], ["--on", "--text"]]) assert.ok(C.contrast(c[ink], c[on]) >= 4.5, `${p.id} ${shade} ${JSON.stringify(p[shade].ground)}: ${ink} on ${on} ${C.contrast(c[ink], c[on])}`);
    }
  // By the ground's tone: a dark ground is the same named Light, with Dark's thumb.
  for (const c of [NIGHT, DAY]) assert.deepEqual(K.kitColors(own(c), "light"), K.kitColors(own(c), "dark"));
  assert.ok("--thumb" in K.kitColors(own(NIGHT), "light") && !("--thumb" in K.kitColors(own(DAY), "dark")));
});

test("it goes after the policy, the bridge and the kit's sheet, and before all of the page's own; the typeface still comes first", () => {
  const mine = `<style>:root{--blue:red}</style><p>x</p>`;
  const page = withKit(mine);
  const css = K.kitTheme(page, P.PALETTES[1], "dark");
  const got = K.afterKit(page, css);
  const sheet = KIT.slice(0, KIT.indexOf("</style>") + 8);
  assert.ok(got.startsWith(`<!doctype html>${POLICY}${BRIDGE}${sheet}<style>${css}</style><script>`));
  assert.ok(got.endsWith(`${KIT.slice(sheet.length)}${mine}`), "nothing after it changed");
  const [, script] = /<\/style><script>([\s\S]*?)<\/script>/.exec(got.slice(got.indexOf(css)));
  assert.equal(got.replace(`<style>${css}</style><script>${script}</script>`, ""), page);
  const faced = afterPolicy(got, "@font-face{}");
  assert.ok(faced.startsWith(`<!doctype html>${POLICY}<style>@font-face{}</style>${BRIDGE}`) && faced.includes(css));
  // Not as the hub starts a kit page: as it came.
  for (const other of ["", "<p>x</p>", ` ${page}`, `<!doctype html>${POLICY}${BRIDGE}<p>x</p><style>a{}</style>`, `<!doctype html>${POLICY}<script>never shut`, `<!doctype html>${BRIDGE}${KIT}`]) assert.equal(K.afterKit(other, css), other);
});

test("its script takes a theme from the app alone, and keeps it from the page", () => {
  const got = K.afterKit(withKit(""), "a");
  const [, script] = /<style>a<\/style><script>([\s\S]*?)<\/script>/.exec(got);
  const sheet = { textContent: "a" };
  const parent = {};
  let hear;
  new Function("document", "parent", "addEventListener", script)({ currentScript: { previousElementSibling: sheet } }, parent, (type, f) => (assert.equal(type, "message"), (hear = f)));
  const say = (source, data) => {
    let kept = false;
    hear({ source, data, stopImmediatePropagation: () => (kept = true) });
    return kept;
  };
  assert.equal(say(parent, K.themeMessage(":root{--text:#FFFFFF}")), true);
  assert.equal(sheet.textContent, ":root{--text:#FFFFFF}");
  assert.equal(say({}, K.themeMessage("x")), false, "another window's");
  for (const other of [null, "x", { pillCard: "size" }, { type: "mine" }]) assert.equal(say(parent, other), false, "a message of the page's own is its own");
  assert.equal(sheet.textContent, ":root{--text:#FFFFFF}");
  assert.equal(say(parent, K.themeMessage("")), true);
  assert.equal(sheet.textContent, "");
});

test("a page that calls something of its own `parent` is still told, and still hears nothing of it", () => {
  const [, script] = /<style>a<\/style><script>([\s\S]*?)<\/script>/.exec(K.afterKit(withKit(""), "a"));
  for (const own of ["const parent = {};", "let parent = 1;", "var parent = {};", "function parent() {}", "parent = null;"]) {
    const app = {};
    const sheet = { textContent: "a" };
    let hear;
    // As a frame has it: a global the page may replace, and one scope for all of the page's scripts.
    const frame = vm.createContext({ parent: app, document: { currentScript: { previousElementSibling: sheet } }, addEventListener: (_, f) => (hear = f) });
    vm.runInContext(script, frame);
    vm.runInContext(own, frame);
    let kept = false;
    hear({ source: app, data: K.themeMessage("b"), stopImmediatePropagation: () => (kept = true) });
    assert.deepEqual([sheet.textContent, kept], ["b", true], own);
  }
});

test("a frame is told of a theme only once its page is there to hear, and only one of the card kit's", () => {
  const card = src("chat/InAppCard.tsx");
  assert.match(card, /createMemo\(\(\) => \(props\.kit \? kitTheme\(page\(\), palette\(\), shadeFor\(mode\(\)\)\) : ""\)\)/);
  assert.match(card, /if \(!props\.kit \|\| !hears \|\| css === worn\) return;/);
  assert.match(card, /if \(m\.kind === "size"\) \{\s*hears = true;\s*dress\(untrack\(theme\)\);/);
});
