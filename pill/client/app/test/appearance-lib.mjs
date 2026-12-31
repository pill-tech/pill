// What the Appearance tests share: the engine's modules loaded as they are (they name each other with no extension, as
// the app's bundler reads them), and a small seeded random source, so a failing case can be drawn again.

import { registerHooks } from "node:module";
import { dirname, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

export const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const SRC = resolve(APP, "src");

/** Solid as a browser has it: node's own build of it runs no effects. */
let solid;
const browserSolid = () => (solid ??= import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js"));

/** A page's own platform: a browser tab's. The real one asks for the native shells' plugins. */
const PLATFORM = `data:text/javascript,${encodeURIComponent('export const getPlatform = () => ({ kind: "web" }); export const isConnectOnly = () => false;')}`;

registerHooks({
  resolve: (name, at, next) => {
    if (!at.parentURL?.includes("/src/")) return next(name, at);
    // The sync package as the bundler has it: its sources, which name each other `.js`.
    if (name.startsWith("@pill/sync/")) return next(pathToFileURL(resolve(APP, `../sync/src/${name.slice(11)}.ts`)).href, at);
    if (at.parentURL.includes("/sync/src/")) return next(name.replace(/^(\..*)\.js$/, "$1.ts"), at);
    if (name === "solid-js") return next(browserSolid(), at);
    // The catalogs have a namespace of that name, which is only words.
    if ((name === "./platform" || name === "../platform/index") && !at.parentURL.includes("/i18n/catalogs/")) return { url: PLATFORM, format: "module", shortCircuit: true };
    return next(/^\.\.?\/[\w./-]*[\w-]$/.test(name) && !/\.(?:[cm]?[jt]sx?|json|css|svg)$/.test(name) ? `${name}.ts` : name, at);
  },
});

export const load = (name) => import(pathToFileURL(resolve(SRC, name)).href);

/** Mulberry32: the same numbers from the same seed, on every machine. */
export function random(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
export const randomHex = (rnd) => `#${Math.floor(rnd() * 0x1000000).toString(16).padStart(6, "0").toUpperCase()}`;
