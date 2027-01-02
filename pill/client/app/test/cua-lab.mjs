// The computer use setup lab (CUA Slice 6B): the real components of a `computer_use` ask and of the thread's recovery
// card (`asks/ComputerUsePart.tsx`, `cua/CuaAccessPanel.tsx`, the shared permission rows), drawn through Vite with the
// app's own stylesheets, with only the hub, the router and the picture store stood in by the fixtures of
// `src/demo/cuaFixtures.ts`. Read by the render test (test/cua-ask-ui.test.mjs, on the server) and by the Layer 3
// contact sheet (test/cua-ask-shots.mjs, in a browser). Runs with no hub and no node.

import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import solid from "@solidjs/vite-plugin";
import { appSheetImports } from "./app-sheets.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";

export const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const SRC = resolve(APP, "src");

// What stands in for each module, by its path under `src/` (any extension), and for `@pill/sync`. The world they read
// is `globalThis.__cua`: `{ rows: { kind: { id: row } }, list: { kind: [rows] }, health, sent: [], went: [] }`.
const STUBS = {
  sync: `
    const w = () => globalThis.__cua;
    const answer = (name, args) => { w().sent.push([name, args]); return { answer: Promise.resolve(w().refuse?.[name] ? { ok: false, reason: w().refuse[name] } : { ok: true, output: {} }) }; };
    export const send = answer;
    export const read = () => Promise.reject(new Error("no hub"));
    export const asked = () => Promise.reject(new Error("no hub"));
    export const status = () => ({ member: "mem_lab", line: "open" });
    export const link = () => null;
    export const useHealth = () => () => w().health ?? null;
    export const useRow = (kind, key) => () => { const k = key(); return k ? (w().rows[kind]?.[k] ?? null) : null; };
    export const useRows = (kind) => () => w().list[kind] ?? [];
    export const useRowsOf = (kind) => () => w().list[kind] ?? [];
    export const useRowsLoaded = (kind) => ({ rows: () => w().list[kind] ?? [], loaded: () => true });
    export const useList = () => () => [];
    export const the = () => ({ row: (kind, id) => w().rows[kind]?.[id], send: answer, rows: () => [] });`,
  route: `
    export const phone = () => typeof innerWidth === "number" && innerWidth <= 600;
    export const go = (to) => globalThis.__cua.went.push(to);
    export const settingsAt = (...at) => ({ settings: at });
    export const discussBrief = () => {};
    export const place = () => ({ project: null, screen: { kind: "none" } });
    export const previousPlace = () => null;
    export const onAddressChange = () => () => {};
    export const stepInFlight = () => false;`,
  model: `export const useModel = () => ({ projects: () => [], asks: () => [], places: () => [], workspace: () => ({ local_node: "" }) });`,
  // The device's picture store (IndexedDB), read by \`ui.tsx\`'s pictures: none here.
  pictures: `
    export const usePicture = () => () => null;
    export const isPictureSrc = () => false;
    export const loadPicture = () => Promise.resolve(null);
    export const awaitPicture = () => () => {};
    export const pictureInMemory = () => null;
    export const picturesOnline = () => true;
    export const warmPicture = () => {};
    export const seedPicture = () => {};
    export const picturesIdle = () => Promise.resolve();
    export const detectPictureMediaType = () => null;
    export const PICTURE_ACCEPT = "image/png";`,
};
const PILL_SYNC = `export const allTargets = () => []; export const rowId = (p) => p + "01TEST";`;

/** Every stylesheet the app loads, in its own order (`app-sheets.mjs`), then those of the thread and the ask's page. */
function appCss() {
  const main = appSheetImports();
  const sheets = [...main.matchAll(/^import\s+"(\.\/[^"]+\.css)";/gm)].map((m) => resolve(SRC, m[1]));
  const late = ["design/thread-unified.css", "design/peer-consult.css", "thread/cua-preview.css", "asks/ask-view.css", "asks/ask-origin.css", "design/asks-focus.css", "design/secret.css"].map((p) => resolve(SRC, p));
  // The no-focus-outline sheet stays last, as it is in the app.
  const last = sheets.filter((p) => p.endsWith("no-focus-outline.css"));
  const all = [...new Set([...sheets.filter((p) => !last.includes(p)), ...late, ...last])];
  return all.map((p) => `import ${JSON.stringify(p)};`).join("\n");
}

export function labStubs() {
  return {
    name: "cua-lab-stubs",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (source === "@pill/sync") return "\0cua:@pill/sync";
      if (source === "virtual:cua-lab-css") return "\0cua:css";
      if (!importer || !source.startsWith(".")) return null;
      const r = await this.resolve(source, importer, { ...options, skipSelf: true });
      const path = r?.id?.split("?")[0];
      if (!path?.startsWith(SRC + "/")) return null;
      const key = path.slice(SRC.length + 1).replace(/\.(tsx?|jsx?)$/, "");
      return STUBS[key] !== undefined ? `\0cua:${key}` : null;
    },
    load(id) {
      if (!id.startsWith("\0cua:")) return null;
      const key = id.slice(5);
      if (key === "css") return appCss();
      return key === "@pill/sync" ? PILL_SYNC : STUBS[key];
    },
  };
}

/** The lab's Vite server: `ssr` for the render test (middleware, no port), else served on `port` for a browser. */
export async function labServer({ ssr = false, port = 0 } = {}) {
  return createServer({
    configFile: false,
    // `@pill/sync` itself is stood in; a module of it named by its path (the language store reads `uiPrefs`) is the real one.
    resolve: { alias: [SYNC_ALIAS[0]] },
    root: APP,
    logLevel: "error",
    appType: ssr ? "custom" : "spa",
    // This lab's page alone is scanned for dependencies. Vite scans every lab's by default, fails on their `virtual:` styles,
    // then finds the dependencies mid-load and can refuse the page a module (504): with no HMR to reload it, it never draws.
    // The render test, which has no page, is served the same: both find the one cache.
    optimizeDeps: { entries: ["test/fixtures/cua-ask-lab/main.tsx"] },
    server: ssr ? { middlewareMode: true, hmr: false, ws: false } : { port, strictPort: !!port, host: "127.0.0.1", hmr: false, fs: { allow: [resolve(APP, "../..")] } },
    // One module of the package (`@pill/sync/uiPrefs`, the app's language) is its own source; the whole of it is stood in.
    resolve: { alias: SYNC_ALIAS.slice(0, 1) },
    plugins: [labStubs(), solid()],
    ssr: { noExternal: true },
    css: { postcss: { plugins: [] } },
  });
}
