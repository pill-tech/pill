// The web deploy release lab (NI-W1): the real Deliverable Surface with the real release adapter and its Web Deploy
// Release Card (`deliverables/release/`), drawn through Vite with the app's own stylesheets, in each place a release
// deliverable stands: a thread's card, the panel beside a thread, Expanded, the phone's Full screen, Compare, and a
// Notice's page in Inbox. Only the hub's line (`sync.ts`) and the model are stood in: every export of `sync.ts` is
// answered from `globalThis.__rl`, and a command sent (`send`) is kept in `globalThis.__wdSent` and answered from
// `globalThis.__wdAnswers[name]` (else a plain yes), so the card's Promote to Prod and Roll back are pressed as the
// member presses them. The snapshots are this folder's JSON files. Read by test/web-deploy-release-browser.test.mjs.

import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import solid from "@solidjs/vite-plugin";
import { SYNC_ALIAS } from "../../sync-alias.mjs";
import { appSheetImports } from "../../app-sheets.mjs";

export const APP = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");
export const SRC = resolve(APP, "src");
/** The lab page, under the server's root. */
export const LAB_PATH = "/test/fixtures/web-deploy-release-lab/index.html";

/** The names a module exports, read from its source. */
function exportsOf(rel) {
  const text = readFileSync(resolve(SRC, rel), "utf8");
  const names = new Set([...text.matchAll(/^export (?:async function|function|const|let|class) ([A-Za-z0-9_$]+)/gm)].map((m) => m[1]));
  for (const m of text.matchAll(/^export \{([^}]*)\};?/gm)) for (const part of m[1].split(",")) {
    const name = part.trim().split(/\s+as\s+/).pop();
    if (name && !/^type\s/.test(part.trim())) names.add(name);
  }
  return [...names];
}

const SYNC_KNOWN = `
  const w = () => globalThis.__rl ?? { list: {} };
  const answer = (name, args) => {
    (globalThis.__wdSent ??= []).push({ name, args });
    const said = globalThis.__wdAnswers?.[name];
    return { answer: Promise.resolve(said ?? { ok: true, output: {} }) };
  };
  const known = {
    send: answer,
    read: () => Promise.reject(new Error("no hub")),
    asked: () => Promise.reject(new Error("no hub")),
    status: () => w().status ?? null,
    link: () => 1,
    lineReady: () => true,
    useHealth: () => () => null,
    useRow: () => () => null,
    useRows: (kind) => () => w().list[kind] ?? [],
    useRowsOf: (kind) => () => w().list[kind] ?? [],
    useRowsLoaded: (kind) => ({ rows: () => w().list[kind] ?? [], loaded: () => true }),
    useList: () => () => [],
    useListLoaded: () => ({ rows: () => [], loaded: () => true }),
    usePage: () => ({ rows: () => [], loaded: () => true, more: () => false, next: () => {} }),
    useThread: () => () => null,
    the: () => ({ row: () => undefined, send: answer, rows: () => [], status: w().status ?? null }),
    hubConfig: () => null,
  };
  const quiet = () => () => undefined;
`;
function syncStub() {
  const lines = [SYNC_KNOWN];
  for (const name of exportsOf("sync.ts")) lines.push(`export const ${name} = known.${name} ?? quiet;`);
  return lines.join("\n");
}
function stubOf(rel, known) {
  const lines = [`const known = ${known};`, "const quiet = () => () => undefined;"];
  for (const name of exportsOf(rel)) lines.push(`export const ${name} = known.${name} ?? quiet;`);
  return lines.join("\n");
}
const STUBS = {
  sync: syncStub,
  model: () =>
    stubOf(
      "model.ts",
      `{
    asksMember: () => false,
    makeModel: () => ({}),
    pastClaimsOf: () => [],
    pastCountOf: () => 0,
    ModelContext: {},
    useModel: () => ({ projects: () => [], asks: () => [], places: () => [], roles: () => [], workspace: () => (globalThis.__rl?.list?.workspace ?? [])[0] }),
  }`,
    ),
  pictures: () =>
    stubOf(
      "pictures.ts",
      `{
    usePicture: () => () => null,
    isPictureSrc: () => false,
    loadPicture: () => Promise.resolve(null),
    warmPicture: () => {},
    seedPicture: () => {},
    picturesIdle: () => Promise.resolve(),
    detectPictureMediaType: () => null,
    PICTURE_ACCEPT: "image/png",
  }`,
    ),
};

/** Every stylesheet the app loads, in its own order (`app-sheets.mjs`), then the thread's, the surface's and Inbox's. */
function appCss() {
  const main = appSheetImports();
  const sheets = [...main.matchAll(/^import\s+"(\.\/[^"]+\.css)";/gm)].map((m) => resolve(SRC, m[1]));
  const late = ["design/thread-unified.css", "thread/thread-lineage.css", "deliverables/deliverables.css", "deliverables/adapters/adapters.css", "asks/ask-view.css", "design/asks-focus.css"].map((p) => resolve(SRC, p));
  const last = sheets.filter((p) => p.endsWith("no-focus-outline.css"));
  const all = [...new Set([...sheets.filter((p) => !last.includes(p)), ...late, ...last])];
  return all.map((p) => `import ${JSON.stringify(p)};`).join("\n");
}

function labStubs() {
  return {
    name: "web-deploy-release-lab-stubs",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (source === "virtual:wd-lab-css") return "\0wd:css";
      if (!importer || !source.startsWith(".")) return null;
      const r = await this.resolve(source, importer, { ...options, skipSelf: true });
      const path = r?.id?.split("?")[0];
      if (!path?.startsWith(SRC + "/")) return null;
      const key = path.slice(SRC.length + 1).replace(/\.(tsx?|jsx?)$/, "");
      return STUBS[key] !== undefined ? `\0wd:${key}` : null;
    },
    load(id) {
      if (!id.startsWith("\0wd:")) return null;
      const key = id.slice(4);
      if (key === "css") return appCss();
      return STUBS[key]();
    },
  };
}

/** The lab's Vite server, served on `port` for a browser. */
export async function labServer({ port = 0 } = {}) {
  return createServer({
    configFile: false,
    root: APP,
    // Its own: the labs draw different modules, and one that finds another's dependencies cached here may never draw.
    cacheDir: resolve(APP, "node_modules/.vite-web-deploy-lab"),
    logLevel: "error",
    appType: "spa",
    // This lab's page alone is scanned for dependencies. Vite scans every lab's by default, fails on their `virtual:` styles,
    // then finds the dependencies mid-load and can refuse the page a module (504): with no HMR to reload it, it never draws.
    optimizeDeps: { entries: ["test/fixtures/web-deploy-release-lab/main.tsx"] },
    define: { __PILL_APP_VERSION__: JSON.stringify("") },
    server: { port, strictPort: !!port, host: "127.0.0.1", hmr: false, fs: { allow: [resolve(APP, "../..")] } },
    resolve: { alias: SYNC_ALIAS },
    plugins: [labStubs(), solid()],
    css: { postcss: { plugins: [] } },
  });
}
