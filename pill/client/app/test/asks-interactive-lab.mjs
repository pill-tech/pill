// The interactive asks lab (slice 2): the real components of a `model` part, a proposal edited in place and a whole new
// project's setup (`asks/ModelPart.tsx`, `asks/ProposalEditor.tsx`, `asks/ProjectSetupEditor.tsx`), drawn through Vite
// with the app's own stylesheets inside the markup of each surface they live in (Inbox's ask page and list, a
// thread's card). Only the hub, the router, the catalogue and the picture store are stood in, by the fixtures of
// `src/demo/asksInteractiveFixtures.ts`. Read by the Layer 3 contact sheet (test/asks-interactive-shots.mjs). Runs with
// no hub and no node.

import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import solid from "@solidjs/vite-plugin";
import { appSheetImports } from "./app-sheets.mjs";
import { inertRest } from "./lab-inert-rest.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";

export const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const SRC = resolve(APP, "src");
const SYNC_SRC = resolve(APP, "../sync/src");

// What stands in for each module, by its path under `src/`. The world they read is `globalThis.__aki`:
// `{ rows: { kind: { id: row } }, sent: [], went: [] }`.
const STUBS = {
  sync: `
    const w = () => globalThis.__aki;
    const answer = (name, args) => { w().sent.push([name, args]); return { answer: Promise.resolve({ ok: true, output: {} }) }; };
    export const send = answer;
    export const read = () => Promise.reject(new Error("no hub"));
    export const asked = () => Promise.reject(new Error("no hub"));
    export const status = () => ({ member: "mem_lab", line: "open" });
    export const hubSaidFeatures = () => true;
    export const link = () => null;
    export const useHealth = () => () => null;
    export const useRow = (kind, key) => () => { const k = typeof key === "function" ? key() : key; return k ? (w().rows[kind]?.[k] ?? null) : null; };
    export const useRows = () => () => [];
    export const useRowsOf = () => () => [];
    export const useRowsLoaded = () => ({ rows: () => [], loaded: () => true });
    export const useList = () => () => [];
    export const the = () => ({ row: (kind, id) => w().rows[kind]?.[id], send: answer, rows: () => [] });`,
  route: `
    export const phone = () => typeof innerWidth === "number" && innerWidth <= 600;
    export const go = (to) => globalThis.__aki.went.push(to);
    export const goBack = () => {};
    export const settingsAt = (...at) => ({ settings: at });
    export const discuss = () => {};
    export const discussBrief = () => {};
    export const setDrawer = () => {};
    export const openThread = () => {};
    export const hashOf = () => "#/";
    export const place = () => ({ project: null, screen: { kind: "none" } });
    export const previousPlace = () => null;
    export const nextPlace = () => null;
    export const parentOf = () => null;
    export const back = () => false;
    export const onAddressChange = () => () => {};
    export const stepInFlight = () => false;`,
  model: `export const useModel = () => ({ projects: () => [], asks: () => [], places: () => [], models: () => [], workspace: () => ({ local_node: "" }) });`,
  // The screen's shared catalogue (thread/pickerData.ts): the fixtures' models, no stars.
  "thread/pickerData": `
    import { indexRows } from "./kit/modelPick";
    import { LAB_MODELS } from "./demo/asksInteractiveFixtures";
    const rows = () => LAB_MODELS;
    const index = indexRows(LAB_MODELS);
    export const usePickerData = () => ({ baseRows: rows, index: () => index, iconOf: () => null, favs: { has: () => false, toggle: () => {} } });`,
  "settings/Settings": `export const useSettings = () => () => [];`,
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
    export const prepareIconUpload = () => Promise.reject(new Error("no uploads in the lab"));
    export const PICTURE_ACCEPT = "image/png";`,
};
const PILL_SYNC = `export const allTargets = () => []; export const rowId = (p) => p + "01TEST"; export const favoriteModelKey = (h, m) => h + "\\u0001" + m; export const resolveMemberUiPrefs = () => ({}); export const toggleFavoriteModel = (l) => l;`;

/** Every stylesheet the app loads, in its own order (`app-sheets.mjs`), then those of the thread and the ask's page. */
function appCss() {
  const main = appSheetImports();
  const sheets = [...main.matchAll(/^import\s+"(\.\/[^"]+\.css)";/gm)].map((m) => resolve(SRC, m[1]));
  const late = ["design/thread-unified.css", "asks/ask-view.css", "asks/ask-origin.css", "design/asks-focus.css", "design/new-project.css", "design/asks-interactive.css"].map((p) => resolve(SRC, p));
  const last = sheets.filter((p) => p.endsWith("no-focus-outline.css"));
  const all = [...new Set([...sheets.filter((p) => !last.includes(p)), ...late, ...last])];
  return all.map((p) => `import ${JSON.stringify(p)};`).join("\n");
}

export function labStubs() {
  return {
    name: "asks-interactive-lab-stubs",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (source === "@pill/sync") return "\0aki:@pill/sync";
      if (source === "virtual:aki-lab-css") return "\0aki:css";
      if (!importer || !source.startsWith(".")) return null;
      // The stand-ins' own imports are the app's real modules.
      if (importer.startsWith("\0aki:")) return this.resolve(source, resolve(SRC, "x.ts"), { ...options, skipSelf: true });
      const r = await this.resolve(source, importer, { ...options, skipSelf: true });
      const path = r?.id?.split("?")[0];
      if (!path?.startsWith(SRC + "/")) return null;
      const key = path.slice(SRC.length + 1).replace(/\.(tsx?|jsx?)$/, "");
      return STUBS[key] !== undefined ? `\0aki:${key}` : null;
    },
    load(id) {
      if (!id.startsWith("\0aki:")) return null;
      const key = id.slice(5);
      if (key === "css") return appCss();
      return key === "@pill/sync" ? PILL_SYNC + inertRest(SYNC_SRC, "index", PILL_SYNC) : STUBS[key] + inertRest(SRC, key, STUBS[key]);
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
    optimizeDeps: { entries: ["test/fixtures/asks-interactive-lab/main.tsx"] },
    server: { port, strictPort: !!port, host: "127.0.0.1", hmr: false, fs: { allow: [resolve(APP, "../..")] } },
    plugins: [labStubs(), solid()],
    css: { postcss: { plugins: [] } },
  });
}
