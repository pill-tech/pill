// The mini-app card kit the hub is built with (`crates/hub/src/cards/kit`, put into a page made with `kit: 1`): written
// from its sources as they are now, its colours the app's own in Dark and in Light, no larger than it may be, and nothing
// in it that would end the element it goes in, reach outside its page or run a string as code.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";
import { KIT_GZIP_MOST, OUT, SHEETS, TOKENS, cardKit, heldInline, kitCss, plotJs, resolved, rootTokens, tokensCss } from "../tools/gen-card-kit.mjs";
import { BRIDGE, KIT, POLICY, withKit } from "./cards-fixture.mjs";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const src = (p) => readFileSync(resolve(here, "../src", p), "utf8");
const kept = (f) => readFileSync(resolve(OUT, f), "utf8");
const sheets = () => SHEETS.map((s) => src(`design/${s}`));

test("the hub's card kit is what its sources say, and within its size", async () => {
  const { files, total } = await cardKit();
  for (const [name, text] of Object.entries(files)) assert.ok(kept(name) === text, `${name} is out of date: run node pill/client/app/tools/gen-card-kit.mjs`);
  assert.equal(KIT_GZIP_MOST, 16 * 1024);
  assert.ok(total <= KIT_GZIP_MOST, `${total} B gzipped`);
  assert.ok(gzipSync(KIT, { level: 9 }).length <= KIT_GZIP_MOST, "and as it goes into a page");
});

test("its geometry, built with only the curves it draws with, is the app's to the last digit", async () => {
  const code = await plotJs();
  assert.doesNotMatch(code, /Basis|Cardinal|CatmullRom/, "the curves nothing draws with are left out");
  const built = await import(`data:text/javascript;base64,${Buffer.from(code).toString("base64")}`);
  const own = await load("cards2/plot");
  assert.deepEqual(Object.keys(built).sort(), Object.keys(own).sort());
  for (const values of [[], [3], [3, 9], [1, 4, 2, 2, 8, -5, 0], [5, 5, 5], [1, NaN, 3, 4], [1, 2, NaN, 7, NaN, 6, 5]]) {
    const drawn = (m) => m.paths(values, m.scaleOf(values), 300);
    assert.deepEqual(drawn(built), drawn(own), `${values}`);
    if (values.length > 1) assert.match(drawn(built).line, /^M.*[CL]/s);
  }
  for (const shares of [[1], [3, 2, 1], [0, 1, 0.001]]) assert.deepEqual(built.ring(shares, 40, 60), own.ring(shares, 40, 60));
});

test("its tokens are the app's own colours, each down to the colour, in both modes", () => {
  const { dark, light } = rootTokens(sheets());
  const css = kept("kit.css");
  const [d, l] = [/^:root\{([^}]*)\}/.exec(css)[1], /^:root\{[^}]*\}@media \(prefers-color-scheme:light\)\{:root\{([^}]*)\}\}/.exec(css.replace("(prefers-color-scheme: light)", "(prefers-color-scheme:light)"))[1]];
  const of = (block) => Object.fromEntries([...block.matchAll(/--([\w-]+):([^;]+)/g)].map((m) => [m[1], m[2].trim()]));
  const [inDark, inLight] = [of(d), { ...of(d), ...of(l) }];
  assert.deepEqual(Object.keys(inDark).sort(), TOKENS.map(([k]) => k).sort());
  for (const [kit, app, as] of TOKENS)
    for (const [mode, from, given] of [["Dark", dark, inDark], ["Light", light, inLight]]) {
      const want = resolved(from, app);
      assert.equal(given[kit], as === "%" ? `${+(Number(want) * 100).toFixed(2)}%` : want, `--${kit} in ${mode}`);
      assert.ok(!given[kit].includes("var("), `--${kit} stands alone`);
    }
  // One scheme each, never both: WebKit paints a frame whose device is in the other mode on a ground of its own.
  assert.match(css, /^:root\{color-scheme:dark;/);
  assert.match(l, /^color-scheme:light;/);
  assert.doesNotMatch(css, /color-scheme:\s*(?:light dark|dark light)/);
  // Two of them by hand, so that both sides are not wrong together.
  assert.deepEqual([inDark.text, inLight.text, inDark.blue, inLight.blue], ["#f4f4f1", "#121311", "#3388fb", "#1f55de"]);
  // What rises and falls is written in the inks made for words, not in a chart's.
  assert.deepEqual([inDark.up, inLight.up, inDark.down, inLight.down], ["#4bd584", "#085c2f", "#ff8590", "#971a25"]);
  assert.deepEqual([inDark.card, inLight.card, inDark.wash, inLight.wash], ["#1d1e1b", "#e7e7e2", "24%", "16%"]);
});

test("a colour changed in the app's sheets changes the kit's, and one taken away stops it", () => {
  const was = sheets();
  const now = was.map((css) => css.replace("--c2-blue: #3388fb;", "--c2-blue: #0000ff;"));
  assert.notDeepEqual(now, was);
  assert.match(tokensCss(now), /--blue: #0000ff;/);
  assert.throws(() => tokensCss(was.map((css) => css.replaceAll(/--c2-teal: [^;]+;/g, ""))), /--c2-teal is not on the root/);
  const round = new Map([["--a", "var(--b)"], ["--b", "var(--a)"]]);
  assert.throws(() => resolved(round, "--a"), /goes round/);
  assert.equal(resolved(new Map([["--a", "mix(var(--x, var(--b, red)) 3%, var(--b))"], ["--b", "blue"]]), "--a"), "mix(blue 3%, blue)");
});

test("the kit's own sheet writes no colour, no left or right a page's direction would turn, and no ring", () => {
  const css = src("cards2/kit/kit.css").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.deepEqual(css.match(/#[0-9a-f]{3,8}\b|\b(?:rgb|hsl|oklch|oklab)a?\(/gi), null);
  // A plot and a figure read left to right on any page, so theirs are what they say.
  const turned = css.split("\n").filter((line) => !/^pill-(?:figure|chart)\b|^:root/.test(line) && /(?:margin|padding|border)-(?:left|right)|[{;]\s*(?:left|right)\s*:|text-align:\s*(?:left|right)/.test(line));
  assert.deepEqual(turned, []);
  assert.doesNotMatch(css.replace(/@media \(forced-colors: active\) \{[\s\S]*?\n\}/, ""), /outline:(?!\s*none)|box-shadow:(?!\s*none)/);
  const used = new Set([...css.matchAll(/var\(--([\w-]+)/g)].map((m) => m[1]));
  const own = ["pad", "wide", "to", "turn", "tick", "size", "big", "small", "room", "fit", "x", "after", "k", "n", "i", "f"];
  assert.deepEqual([...used].filter((name) => !own.includes(name) && !TOKENS.some(([k]) => k === name)), [], "a token it reads is one it is given");
});

test("both parts sit whole in a page, and reach nothing outside it", () => {
  for (const f of ["kit.css", "kit.js"]) heldInline(f, kept(f));
  assert.throws(() => heldInline("x", "a</SCRIPT>b"), /would end or change/);
  assert.throws(() => heldInline("x", "a<!--b"), /would end or change/);
  // The one picture in it, a tick, is written in it.
  const css = src("cards2/kit/kit.css");
  assert.equal(css.match(/url\(/g).length, 1);
  assert.match(css, /url\("data:image\/svg\+xml,%3Csvg /);
  assert.doesNotMatch(KIT.replace('url("data:image/svg+xml,', ""), /\beval\(|new Function|[^.\w]Function\(|\bimport\(|\bfetch\(|XMLHttpRequest|sendBeacon|WebSocket|EventSource|@import|url\(|localStorage|document\.cookie|postMessage/);
  assert.equal(KIT.replaceAll("http://www.w3.org/", "").includes("://"), false);
  assert.ok(kitCss().length < 16_000);
  assert.match(withKit("<p>x</p>"), /^<!doctype html><meta http-equiv="Content-Security-Policy"[^>]*><script>[\s\S]*?<\/script><style>[\s\S]*?<\/style><script>[\s\S]*?<\/script><p>x<\/p>$/);
});

test("what a page writes itself is dressed in a layer, so its own sheet wins; the kit's own parts and tokens stand outside it", () => {
  const css = kept("kit.css");
  const open = css.indexOf("@layer pill-kit{");
  let [depth, end] = [0, open];
  do {
    if (css[end] === "{") depth++;
    if (css[end] === "}") depth--;
    end++;
  } while (depth || !css.slice(open, end).includes("{"));
  const [layer, out] = [css.slice(open, end), css.slice(0, open) + css.slice(end)];
  for (const said of ["button:hover{", "button:focus-visible{", 'input[type="range"]{', "a{", "h3{", "min-height:44px"]) assert.ok(layer.includes(said), said);
  assert.doesNotMatch(layer, /[},]pill-(?:figure|tabs|chart)[ {.\[:]/);
  for (const said of ["pill-tabs button{", "pill-chart .hair{", "pill-figure{"]) assert.ok(out.includes(said), said);
  // Out there a page's own controls are given their room alone, by an element's name: a class outweighs it, a bare reset does not.
  assert.match(out, /[}]button\{padding:0 16px\}/);
  assert.doesNotMatch(out.replace(/@media \(forced-colors: active\)\{(?:[^{}]*\{[^{}]*\})*\}/, ""), /[},](?:button|a|table|label)(?::[\w-]+)?\{(?!padding)/);
});

test("the app gives such a page its typeface right after the policy, never before it, and leaves any other start as it is", async () => {
  const { afterPolicy, faceRule } = await load("views/fonts");
  const rule = faceRule("Instrument Sans", "400 700", "AAAA");
  const page = withKit("<p>x</p>");
  const got = afterPolicy(page, rule);
  assert.ok(got.startsWith(`<!doctype html>${POLICY}<style>@font-face{font-family:"Instrument Sans";src:url(data:font/woff2;base64,AAAA)`));
  assert.equal(got.replace(`<style>${rule}</style>`, ""), page, "and nothing else changed");
  assert.ok(got.indexOf(rule) < got.indexOf(BRIDGE), "before anything of the page's");
  assert.equal(afterPolicy(page, ""), page, "a face that did not load");
  for (const other of ["", "<p>x</p>", `<!doctype html><p>x</p>${POLICY}`, ` ${page}`, `<!doctype html><meta charset="utf-8">${POLICY}`]) assert.equal(afterPolicy(other, rule), other);
});

test("a typeface that comes in time leaves no timer waiting; one that does not leaves the page as it is", async () => {
  const { sansFont } = await load("views/fonts");
  const real = { fetch: globalThis.fetch, set: globalThis.setTimeout, clear: globalThis.clearTimeout };
  const left = new Set();
  let come;
  globalThis.fetch = () => new Promise((ok) => (come = () => ok({ ok: true, arrayBuffer: async () => new Uint8Array([1, 2, 3]).buffer })));
  globalThis.setTimeout = (run, ms) => { const t = real.set(() => { left.delete(t); run(); }, ms); left.add(t); return t; };
  globalThis.clearTimeout = (t) => { left.delete(t); real.clear(t); };
  try {
    assert.equal(await sansFont(20), "", "not within its time");
    const second = sansFont(60_000);
    assert.equal(left.size, 1);
    come();
    assert.match(await second, /^@font-face\{font-family:"Instrument Sans";/);
    assert.equal(left.size, 0, "its timer is put away");
    assert.match(await sansFont(60_000), /^@font-face/, "kept for the next");
    assert.equal(left.size, 0);
  } finally {
    Object.assign(globalThis, { fetch: real.fetch, setTimeout: real.set, clearTimeout: real.clear });
  }
});

test("a figure's sign is a currency's own, never something every object has; its width is measured once for the app and the kit", async () => {
  const { ems, said: words, signOf } = await load("cards2/num");
  for (const name of ["toString", "constructor", "__proto__", "hasOwnProperty"]) assert.deepEqual(signOf(name), { sign: "", code: name });
  assert.deepEqual(signOf("USD"), { sign: "$", code: "" });
  assert.equal(words({ value: 10, currency: "toString", unit: "", decimals: 0 }), "toString 10");
  assert.ok(ems({ code: "AED", text: "446,400", unit: "" }).big > ems({ code: "", text: "98", unit: "" }).big);
  for (const f of ["cards2/Figure.tsx", "cards2/kit/kit.ts"]) assert.doesNotMatch(src(f), /0\.64/, `${f} has no measure of its own`);
});
