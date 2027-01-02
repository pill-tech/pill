// The trail's lab: the real `kit/Crumbs`, `shell/useTrail`, resolver, router and Back keys, drawn through Vite with the app's
// own stylesheets in a header of the lab's own (no screen of the app draws a trail yet). Only the hub is stood in: the world
// is `globalThis.__lab` (`rows` by `kind id`, a row left out answered as not held; `above`, what `threads.index` says).
// Read by test/crumbs-browser.test.mjs, in a browser. No hub.

import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import solid from "@solidjs/vite-plugin";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { appSheetImports } from "./app-sheets.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const SRC = resolve(APP, "src");

const SYNC = `
  import { createSignal } from "solid-js";
  const w = () => globalThis.__lab;
  const watchers = new Map();
  const [tick, setTick] = createSignal(0, { ownedWrite: true });
  const rowAt = (kind, id) => w().rows[kind + " " + id] ?? null;
  globalThis.__labPut = (rows) => {
    Object.assign(w().rows, rows);
    setTick((n) => n + 1);
    for (const key of Object.keys(rows)) for (const fn of watchers.get(key) ?? []) fn(rows[key], false);
  };
  const pill = {
    view() {},
    row: rowAt,
    list: () => [],
    watchRow: (kind, id, fn) => {
      const key = kind + " " + id;
      if (!watchers.has(key)) watchers.set(key, new Set());
      watchers.get(key).add(fn);
      return () => watchers.get(key).delete(fn);
    },
    workingSetActive: false,
  };
  export const the = () => pill;
  export const warm = () => {};
  export const link = () => 0;
  export const useRow = (kind, key) => () => (tick(), key() ? rowAt(kind, key()) : null);
  export const useRows = () => () => [];
  export const threadsAbove = (id) => {
    w().asked.push(id);
    return new Promise((done, failed) => w().answers.push((all) => (all ? done(all) : failed(new Error("offline")))));
  };`;

/** Every name the app imports from its sync module that the stand-in has no use for: a function that says nothing. */
function rest() {
  const have = new Set([...SYNC.matchAll(/export const (\w+)/g)].map((m) => m[1]));
  const names = new Set();
  for (const f of readdirSync(SRC, { recursive: true })) {
    if (!/\.tsx?$/.test(f)) continue;
    for (const m of readFileSync(resolve(SRC, f), "utf8").matchAll(/import\s*\{([^}]*)\}\s*from\s*"(?:\.\.?\/)+sync"/g))
      for (const part of m[1].split(",")) {
        const name = part.trim().split(/\s+as\s+/)[0];
        if (/^[A-Za-z_$][\w$]*$/.test(name) && !have.has(name)) names.add(name);
      }
  }
  return [...names].map((n) => `export const ${n} = () => undefined;`).join("\n");
}

function appCss() {
  const main = appSheetImports();
  return [...main.matchAll(/^import\s+"(\.\/[^"]+\.css)";/gm)].map((m) => `import ${JSON.stringify(resolve(SRC, m[1]))};`).join("\n");
}

/** The lab's Vite server, served on `port` for a browser. */
export async function crumbsLabServer({ port = 0 } = {}) {
  const sync = resolve(SRC, "sync.ts");
  return createServer({
    configFile: false,
    root: APP,
    logLevel: "error",
    appType: "spa",
    resolve: { alias: SYNC_ALIAS },
    // This lab's page alone is scanned for dependencies. Vite scans every lab's by default, fails on their `virtual:` styles,
    // then finds the dependencies mid-load and can refuse the page a module (504): with no HMR to reload it, it never draws.
    optimizeDeps: { entries: ["test/fixtures/crumbs-lab/main.tsx"] },
    server: { port, strictPort: !!port, host: "127.0.0.1", hmr: false, fs: { allow: [resolve(APP, "../..")] } },
    plugins: [
      {
        name: "crumbs-lab-stubs",
        enforce: "pre",
        async resolveId(source, importer, options) {
          if (source === "virtual:crumbs-lab-css") return "\0crumbs:css";
          if (!importer || !source.startsWith(".")) return null;
          const r = await this.resolve(source, importer, { ...options, skipSelf: true });
          return r?.id?.split("?")[0] === sync ? "\0crumbs:sync" : null;
        },
        load: (id) => (id === "\0crumbs:css" ? appCss() : id === "\0crumbs:sync" ? `${SYNC}\n${rest()}` : null),
      },
      solid(),
    ],
    css: { postcss: { plugins: [] } },
  });
}
