#!/usr/bin/env node
// Writes the mini-app card kit the hub puts into a page made with `kit: 1` (`crates/hub/src/cards/kit/kit.css` and
// `kit.js`, taken into the hub as it is built, which needs no Node), from `src/cards2/kit/`:
//
//   kit.css  the tokens, then `src/cards2/kit/kit.css`. The tokens are read from the app's own sheets each time, Dark and
//            Light, each down to the colour itself: none is written here, so a page in a card never has another tone than
//            the card round it.
//   kit.js   `src/cards2/kit/kit.ts` and the two small libraries it draws with, as one script.
//
// Both go inside a page's `<style>` and `<script>` as they are, so neither may hold what would end one, and both are held
// to a size (`KIT_GZIP_MOST`): every such page carries them.
//
//   node pill/client/app/tools/gen-card-kit.mjs           write both (each left alone when up to date)
//   node pill/client/app/tools/gen-card-kit.mjs --check   exit 1 when either is not what its sources say

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";
import postcss from "postcss";
import { runDirectly } from "./run-directly.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const DESIGN = resolve(APP, "src/design");
export const OUT = resolve(APP, "../../crates/hub/src/cards/kit");

/** The most both may come to, gzipped, in bytes. */
export const KIT_GZIP_MOST = 16 * 1024;

/** The sheets the tokens are read from, in the order the app loads them. */
export const SHEETS = ["unified.css", "motion.css", "cards.css", "cards2.css"];

/** Each of the kit's names, and the app's own it stands for. `%`: a fraction there, a share of a mix here. */
export const TOKENS = [
  ["text", "--u-text"],
  ["soft", "--u-text-2"],
  ["card", "--u-panel"],
  ["raised", "--u-control"],
  ["on", "--u-on-button"],
  ["well", "--iac-well"],
  ["mark", "--iac-mark"],
  ["ground", "--u-ground"],
  ["thumb", "--c2-thumb"],
  ["blue", "--c2-blue"],
  ["teal", "--c2-teal"],
  ["violet", "--c2-violet"],
  ["lime", "--c2-lime"],
  ["pink", "--c2-pink"],
  ["green", "--c2-green"],
  ["quiet", "--c2-quiet"],
  ["up", "--c2-up-ink"],
  ["down", "--c2-down-ink"],
  ["wash", "--c2-wash", "%"],
  ["sans", "--u-sans"],
  ["spring", "--c2-spring"],
];

const DARK = new Set([":root", "html"]);
const LIGHT = 'html[data-mode="paper"]';

/** The custom properties the root has in each mode, as the sheets say them: `{ dark, light }`, Light's over Dark's. */
export function rootTokens(sheets) {
  const [dark, light] = [new Map(), new Map()];
  for (const css of sheets) {
    postcss.parse(css).walkRules((rule) => {
      // What a screen's size or a member's choice changes is not the mode's; `@supports` is what the browser can do.
      for (let up = rule.parent; up && up.type !== "root"; up = up.parent) if (!(up.type === "atrule" && up.name === "supports")) return;
      const into = rule.selectors.some((s) => DARK.has(s)) ? dark : rule.selectors.includes(LIGHT) ? light : null;
      if (into) rule.each((d) => void (d.type === "decl" && d.prop.startsWith("--") && into.set(d.prop, d.value.replace(/\s+/g, " ").trim())));
    });
  }
  return { dark, light: new Map([...dark, ...light]) };
}

/** Where the bracket opened at `open` closes. */
function closeOf(text, open) {
  let depth = 0;
  for (let i = open; i < text.length; i++) {
    if (text[i] === "(") depth++;
    else if (text[i] === ")" && --depth === 0) return i;
  }
  throw new Error(`a bracket is left open in ${text}`);
}

/** A property's value with every `var()` in it followed to its end. One that leads nowhere is an error, never a guess. */
export function resolved(of, name, from = []) {
  if (from.includes(name)) throw new Error(`${[...from, name].join(" -> ")} goes round`);
  if (!of.has(name)) throw new Error(`${name} is not on the root in ${SHEETS.join(", ")}`);
  const put = (value) => {
    let out = value;
    for (let at = out.indexOf("var("); at >= 0; at = out.indexOf("var(")) {
      const end = closeOf(out, at + 3);
      const inner = out.slice(at + 4, end);
      const comma = inner.indexOf(",");
      const named = (comma < 0 ? inner : inner.slice(0, comma)).trim();
      const said = of.has(named) ? resolved(of, named, [...from, name]) : comma < 0 ? resolved(of, named, [...from, name]) : put(inner.slice(comma + 1).trim());
      out = out.slice(0, at) + said + out.slice(end + 1);
    }
    return out;
  };
  return put(of.get(name));
}

/**
 * The kit's tokens as a sheet: Dark's on the root, and under a light scheme those of Light that differ. Each says its own
 * `color-scheme`, never `light dark`: a frame has its element's scheme (the page's own) and WebKit, told both, paints
 * one whose device is in the other mode on a ground of its own, white under Dark's near-white words.
 */
export function tokensCss(sheets) {
  const { dark, light } = rootTokens(sheets);
  const of = (from) =>
    TOKENS.map(([kit, app, as]) => {
      const value = resolved(from, app);
      if (as !== "%") return [kit, value];
      const share = Number(value) * 100;
      if (!(share > 0 && share <= 100)) throw new Error(`${app} is ${value}, not a fraction`);
      return [kit, `${+share.toFixed(2)}%`];
    });
  const [d, l] = [of(dark), of(light)];
  const said = (list) => list.map(([k, v]) => `--${k}: ${v};`).join(" ");
  return `:root { color-scheme: dark; ${said(d)} }\n@media (prefers-color-scheme: light) { :root { color-scheme: light; ${said(l.filter(([, v], i) => v !== d[i][1]))} } }\n`;
}

/** A sheet without its comments and the room between its rules. */
const small = (css) =>
  css
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/\s+/g, " ")
    .replace(/ ?([{};]) ?/g, "$1")
    .replace(/;}/g, "}")
    .replace(/([{;][\w-]+): /g, "$1:")
    .trim();

/** Throws where a text put into a page's `<style>` or `<script>` could end it, or start another within it. */
export function heldInline(name, text) {
  const bad = /<\/?(?:script|style)|<!--|-->/i.exec(text);
  if (bad) throw new Error(`${name} holds \`${bad[0]}\`, which would end or change the element it is put in`);
  return text;
}

export function kitCss() {
  const read = (p) => readFileSync(p, "utf8");
  return `${heldInline("kit.css", small(tokensCss(SHEETS.map((s) => read(resolve(DESIGN, s)))) + read(resolve(APP, "src/cards2/kit/kit.css"))))}\n`;
}

/** Said in the script itself, as it goes into pages that leave Pill. */
const NOTICE = "/*! Pill card kit. d3-shape and d3-path (c) Mike Bostock, ISC. NumberFlow (c) Maxwell Barvian, MIT. esm-env (c) Ben McCann, MIT. */";

const PLOT = resolve(APP, "src/cards2/plot.ts");

/** One of the app's own files and all it draws with, as one script. */
async function bundled(entry, { format, minify, treeshake, plugins }) {
  const { build } = await import("vite");
  const was = process.env.NODE_ENV;
  // The libraries pick their build by it, whatever runs this.
  process.env.NODE_ENV = "production";
  try {
    const made = await build({
      root: APP,
      configFile: false,
      envFile: false,
      publicDir: false,
      logLevel: "error",
      define: { "process.env.NODE_ENV": '"production"' },
      plugins,
      build: { write: false, minify, target: "es2022", lib: { entry, formats: [format], name: "PillCardKit", fileName: () => "kit.js" }, rolldownOptions: treeshake ? { treeshake } : {} },
    });
    const files = [made].flat().flatMap((m) => m.output);
    if (files.length !== 1 || files[0].type !== "chunk") throw new Error(`the kit is one script, not ${files.map((f) => f.fileName).join(", ")}`);
    return files[0].code;
  } finally {
    if (was === undefined) delete process.env.NODE_ENV;
    else process.env.NODE_ENV = was;
  }
}

/**
 * The geometry with d3-shape in it, a module of its own. d3-shape is one file that gives each of its curves its methods by
 * a write as it loads (`Basis.prototype = {…}`), which would keep all of them: told that a write to what nothing uses does
 * nothing, the build leaves out those not drawn with. Told so of these two alone, as it is not true of every library:
 * NumberFlow would lose what it starts from (`NumberFlow.defaultProps = {…}`), and draw nothing.
 */
export const plotJs = () => bundled(PLOT, { format: "es", minify: false, treeshake: { propertyWriteSideEffects: false } });

export async function kitJs() {
  const plot = await plotJs();
  const code = await bundled(resolve(APP, "src/cards2/kit/kit.ts"), {
    format: "iife",
    minify: true,
    plugins: [{ name: "kit-plot", enforce: "pre", load: (id) => (id === PLOT ? plot : null) }],
  });
  return `${NOTICE}\n${heldInline("kit.js", code.replace(/<\/(script|style)/gi, "<\\/$1").trim())}\n`;
}

/** Both, as their sources say them now, and what they weigh. */
export async function cardKit() {
  const files = { "kit.css": kitCss(), "kit.js": await kitJs() };
  const gzip = Object.fromEntries(Object.entries(files).map(([name, text]) => [name, gzipSync(text, { level: 9 }).length]));
  return { files, gzip, total: Object.values(gzip).reduce((a, b) => a + b, 0) };
}

async function main() {
  const check = process.argv.includes("--check");
  const { files, gzip, total } = await cardKit();
  console.log(`card kit: ${Object.entries(gzip).map(([n, b]) => `${n} ${b} B`).join(", ")}, ${total} B of ${KIT_GZIP_MOST} gzipped`);
  if (total > KIT_GZIP_MOST) throw new Error(`the card kit is over its ${KIT_GZIP_MOST} B`);
  const stale = Object.entries(files).filter(([name, text]) => {
    try {
      return readFileSync(resolve(OUT, name), "utf8") !== text;
    } catch {
      return true;
    }
  });
  if (check && stale.length) throw new Error(`${stale.map(([n]) => n).join(" and ")} in crates/hub/src/cards/kit is not what its sources say: run node pill/client/app/tools/gen-card-kit.mjs`);
  if (check || !stale.length) return void console.log("card kit: up to date");
  mkdirSync(OUT, { recursive: true });
  for (const [name, text] of stale) writeFileSync(resolve(OUT, name), text);
  console.log(`card kit: wrote ${stale.map(([n]) => n).join(", ")}`);
}

if (runDirectly(import.meta.url)) {
  main().catch((err) => {
    console.error(`gen-card-kit: ${err.message}`);
    process.exit(1);
  });
}
