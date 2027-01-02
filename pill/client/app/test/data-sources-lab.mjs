// The Data sources lab (Foundations F2, UI Quality Gate layer 3): the real Data sources sheet
// (`views/DataSourcesSheet.tsx`) drawn through Vite with the app's own stylesheets, the hub's `view_contract.*` answers
// stood in by the fixture page (`test/fixtures/data-sources-lab/main.tsx`). Read by the contact sheet
// (test/data-sources-shots.mjs, in a browser). Runs with no hub and no node.

import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import solid from "@solidjs/vite-plugin";
import { appSheetImports } from "./app-sheets.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";

export const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const SRC = resolve(APP, "src");

// What stands in for each module, by its path under `src/`, and for `@pill/sync`. The world they read is
// `globalThis.__ds`: `{ answer(name, args) => Promise, reads: [] }`.
const STUBS = {
  sync: `
    const w = () => globalThis.__ds;
    export const read = (name, args) => { w().reads.push([name, args]); return w().answer(name, args); };
    export const send = () => ({ answer: Promise.resolve({ ok: true, output: {} }) });
    export const asked = () => Promise.reject(new Error("no hub"));
    export const status = () => ({ member: "mem_lab", line: "open" });
    export const link = () => null;
    export const useHealth = () => () => null;
    export const useRow = () => () => null;
    export const useRows = () => () => [];
    export const useRowsOf = () => () => [];
    export const useRowsLoaded = () => ({ rows: () => [], loaded: () => true });
    export const useList = () => () => [];
    export const the = () => ({ row: () => undefined, rows: () => [] });`,
  route: `
    export const phone = () => typeof innerWidth === "number" && innerWidth <= 600;
    export const go = () => {};
    export const settingsAt = (...at) => ({ settings: at });
    export const discussBrief = () => {};
    export const place = () => ({ project: null, screen: { kind: "none" } });
    export const previousPlace = () => null;
    export const onAddressChange = () => () => {};
    export const stepInFlight = () => false;`,
  model: `export const useModel = () => ({ projects: () => [], asks: () => [], places: () => [], workspace: () => ({ local_node: "" }) });`,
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

/** Every stylesheet the app loads, in its own order (`app-sheets.mjs`). */
function appCss() {
  const main = appSheetImports();
  const sheets = [...main.matchAll(/^import\s+"(\.\/[^"]+\.css)";/gm)].map((m) => resolve(SRC, m[1]));
  // The no-focus-outline sheet stays last, as it is in the app.
  const last = sheets.filter((p) => p.endsWith("no-focus-outline.css"));
  return [...new Set([...sheets.filter((p) => !last.includes(p)), ...last])].map((p) => `import ${JSON.stringify(p)};`).join("\n");
}

function labStubs() {
  return {
    name: "data-sources-lab-stubs",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (source === "@pill/sync") return "\0ds:@pill/sync";
      if (source === "virtual:data-sources-lab-css") return "\0ds:css";
      if (!importer || !source.startsWith(".")) return null;
      const r = await this.resolve(source, importer, { ...options, skipSelf: true });
      const path = r?.id?.split("?")[0];
      if (!path?.startsWith(SRC + "/")) return null;
      const key = path.slice(SRC.length + 1).replace(/\.(tsx?|jsx?)$/, "");
      return STUBS[key] !== undefined ? `\0ds:${key}` : null;
    },
    load(id) {
      if (!id.startsWith("\0ds:")) return null;
      const key = id.slice(4);
      if (key === "css") return appCss();
      return key === "@pill/sync" ? PILL_SYNC : STUBS[key];
    },
  };
}

/** The lab's Vite server, served on `port` for a browser. */
export async function labServer({ port = 0 } = {}) {
  return createServer({
    configFile: false,
    // `@pill/sync` itself is stood in; a module of it named by its path (the language store reads `uiPrefs`) is the real one.
    resolve: { alias: [SYNC_ALIAS[0]] },
    root: APP,
    logLevel: "error",
    appType: "spa",
    // This lab's page alone is scanned for dependencies. Vite scans every lab's by default, fails on their `virtual:` styles,
    // then finds the dependencies mid-load and can refuse the page a module (504): with no HMR to reload it, it never draws.
    optimizeDeps: { entries: ["test/fixtures/data-sources-lab/main.tsx"] },
    server: { port, strictPort: !!port, host: "127.0.0.1", hmr: false, fs: { allow: [resolve(APP, "../..")] } },
    plugins: [labStubs(), solid()],
    css: { postcss: { plugins: [] } },
  });
}
