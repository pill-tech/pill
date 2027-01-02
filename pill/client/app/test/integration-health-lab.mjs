// The integration health lab (IH-2): the real components of Inbox's sign-in part (`asks/ConnectPart.tsx`) and of
// Settings → Integrations' Health and Sign-in sections (`settings/integrations/Detail.tsx`, `Profile.tsx`), drawn through
// Vite with the app's own stylesheets. Only the hub's line (`sync.ts`), the model and the picture store are stood in;
// every export of `sync.ts` the screens import is answered from `globalThis.__ih` (the `@pill/sync` package itself is
// the real one):
// `{ rows: { kind: { id: row } }, list: { kind: [rows] }, health, sent: [], went: [] }`, and where a page says how the
// hub answers, `answer(name, args)` and `read(name, args)` (each a promise, or nothing for the lab's own). Read by the
// screenshot sheet (test/integration-health-shots.mjs), the setup sheets' focus (integrations-setup-focus-browser.test.mjs) and a note's Attach window (deliverables-note-attach-window-browser.test.mjs). Runs with no hub and no node, so every state IH-1 records is reached at once.

import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import solid from "@solidjs/vite-plugin";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { appSheetImports } from "./app-sheets.mjs";

export const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const SRC = resolve(APP, "src");

/** The names a module exports, read from its source: functions, consts, classes and `export { a, b as c }`. */
function exportsOf(rel) {
  const text = readFileSync(resolve(SRC, rel), "utf8");
  const names = new Set([...text.matchAll(/^export (?:async function|function|const|let|class) ([A-Za-z0-9_$]+)/gm)].map((m) => m[1]));
  for (const m of text.matchAll(/^export \{([^}]*)\};?/gm)) for (const part of m[1].split(",")) {
    const name = part.trim().split(/\s+as\s+/).pop();
    if (name && !/^type\s/.test(part.trim())) names.add(name);
  }
  return [...names];
}

// What answers in place of the hub: every export of `sync.ts`, those the screens read answered from the lab's world.
const SYNC_KNOWN = `
  const w = () => globalThis.__ih;
  const answer = (name, args) => { w().sent.push([name, args]); const own = w().answer?.(name, args); if (own) return { answer: own }; const r = w().refuse?.[name]; return { answer: Promise.resolve(r ? { ok: false, reason: r } : { ok: true, output: w().output?.[name] ?? {} }) }; };
  const known = {
    send: answer,
    read: (name, args) => w().read?.(name, args) ?? Promise.reject(new Error("no hub")),
    asked: () => Promise.reject(new Error("no hub")),
    status: () => ({ member: "mem_lab", line: "open", caughtUp: true }),
    link: () => 1,
    lineReady: () => true,
    useHealth: () => () => w().health ?? null,
    useRow: (kind, key) => () => { const k = key(); return k ? (w().rows[kind]?.[k] ?? null) : null; },
    useRows: (kind) => () => w().list[kind] ?? [],
    useRowsIn: (kind) => ({ rows: () => w().list[kind] ?? [], loaded: () => true }),
    useRowsOf: (kind) => () => w().list[kind] ?? [],
    useRowsLoaded: (kind) => ({ rows: () => w().list[kind] ?? [], loaded: () => true }),
    useList: () => () => [],
    useListLoaded: () => ({ rows: () => [], loaded: () => true }),
    usePage: () => ({ rows: () => [], loaded: () => true, more: () => false, next: () => {} }),
    useThread: () => () => null,
    the: () => ({ row: (kind, id) => w().rows[kind]?.[id], send: answer, rows: () => [] }),
    hubConfig: () => null,
  };
  const quiet = () => () => undefined;
`;
function syncStub() {
  const lines = [SYNC_KNOWN];
  for (const name of exportsOf("sync.ts")) lines.push(`export const ${name} = known.${name} ?? quiet;`);
  return lines.join("\n");
}

/** A stand-in for `src/<rel>`: every name it exports, those in `known` (a JS object literal) answered, the rest quiet. */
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
    asksMember: (a) => !a.for_hive && !a.held,
    makeModel: () => ({}),
    pastClaimsOf: () => [],
    pastCountOf: () => 0,
    ModelContext: {},
    useModel: () => ({ projects: () => globalThis.__ih.list.project ?? [], asks: () => [], places: () => [], roles: () => [], workspace: () => ({ local_node: "" }) }),
  }`,
    ),
  // The device's picture store (IndexedDB), read by \`ui.tsx\`'s pictures: none here.
  pictures: () =>
    stubOf(
      "pictures.ts",
      `{
    usePicture: () => () => null,
    isPictureSrc: () => false,
    loadPicture: () => Promise.resolve(null),
    awaitPicture: () => () => {},
    pictureInMemory: () => null,
    picturesOnline: () => true,
    warmPicture: () => {},
    seedPicture: () => {},
    picturesIdle: () => Promise.resolve(),
    detectPictureMediaType: () => null,
    PICTURE_ACCEPT: "image/png",
  }`,
    ),
};

/** Every stylesheet the app loads, in its own order (`app-sheets.mjs`), then those of the ask's page and the part. */
function appCss() {
  const main = appSheetImports();
  const sheets = [...main.matchAll(/^import\s+"(\.\/[^"]+\.css)";/gm)].map((m) => resolve(SRC, m[1]));
  const late = ["design/thread-unified.css", "asks/ask-view.css", "asks/ask-origin.css", "design/asks-focus.css", "design/connect-part.css"].map((p) => resolve(SRC, p));
  const last = sheets.filter((p) => p.endsWith("no-focus-outline.css"));
  const all = [...new Set([...sheets.filter((p) => !last.includes(p)), ...late, ...last])];
  return all.map((p) => `import ${JSON.stringify(p)};`).join("\n");
}

function labStubs() {
  return {
    name: "ih-lab-stubs",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (source === "virtual:ih-lab-css") return "\0ih:css";
      if (!importer || !source.startsWith(".")) return null;
      const r = await this.resolve(source, importer, { ...options, skipSelf: true });
      const path = r?.id?.split("?")[0];
      if (!path?.startsWith(SRC + "/")) return null;
      const key = path.slice(SRC.length + 1).replace(/\.(tsx?|jsx?)$/, "");
      return STUBS[key] !== undefined ? `\0ih:${key}` : null;
    },
    load(id) {
      if (!id.startsWith("\0ih:")) return null;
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
    logLevel: "error",
    appType: "spa",
    // The pages this server is asked for alone are scanned for dependencies. Vite scans every lab's by default, fails on their
    // `virtual:` styles, then finds the dependencies mid-load and can refuse the page a module (504): with no HMR to reload it,
    // it never draws. All three, as they share one cache: the first one served says what the others find in it.
    optimizeDeps: { entries: ["integration-health-lab", "note-attach-lab", "setup-focus-lab"].map((lab) => `test/fixtures/${lab}/main.tsx`) },
    server: { port, strictPort: !!port, host: "127.0.0.1", hmr: false, fs: { allow: [resolve(APP, "../..")] } },
    resolve: { alias: SYNC_ALIAS },
    plugins: [labStubs(), solid()],
    css: { postcss: { plugins: [] } },
  });
}
