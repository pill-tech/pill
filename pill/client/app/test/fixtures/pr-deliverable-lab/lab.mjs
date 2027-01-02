// The pull request lab (NI-W2): the real Deliverable Surface with the real pull request adapter
// (`deliverables/pullRequest/`), and the real pre-flight approval part with its pull request actions, drawn through
// Vite with the app's own stylesheets, in each place a pull request stands: a thread's card, the Side Panel, Expanded,
// the phone's Full screen, Compare, and an ask's page in Inbox. Only the hub's line (`sync.ts`), the model, pictures
// and the Deliverable View's reads are stood in: every export of `sync.ts` is answered from `globalThis.__prLab`
// (`send` records each command in `sent` and answers as `reply(name, args)` says), and `DeliverableView` draws the
// lab's own deliverable (LabView.tsx) through the real surface. The snapshots are snapshots.mjs, held on the device as
// the app holds a revision's bytes (a `blob:`). Read by test/pr-deliverable-browser.test.mjs.

import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import solid from "@solidjs/vite-plugin";
import { SYNC_ALIAS } from "../../sync-alias.mjs";
import { appSheetImports } from "../../app-sheets.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
export const APP = resolve(HERE, "../../..");
export const SRC = resolve(APP, "src");
/** The lab page, under the server's root. */
export const LAB_PATH = "/test/fixtures/pr-deliverable-lab/index.html";

/** The names a module exports, read from its source. */
function exportsOf(rel) {
  const text = readFileSync(resolve(SRC, rel), "utf8");
  const names = new Set([...text.matchAll(/^export (?:async function|function|const|let|class) ([A-Za-z0-9_$]+)/gm)].map((m) => m[1]));
  for (const m of text.matchAll(/^export \{([^}]*)\};?/gm))
    for (const part of m[1].split(",")) {
      const name = part.trim().split(/\s+as\s+/).pop();
      if (name && !/^type\s/.test(part.trim())) names.add(name);
    }
  return [...names];
}

const SYNC_KNOWN = `
  const w = () => globalThis.__prLab ?? { rows: {}, list: {}, sent: [] };
  const answer = (name, args) => {
    const lab = w();
    (lab.sent ??= []).push({ name, args });
    const said = lab.reply ? lab.reply(name, args) : null;
    return { answer: Promise.resolve(said ?? { ok: true, output: {} }) };
  };
  const known = {
    send: answer,
    // A deliverable's own row (\`deliverables.get\`), as the hub keeps the lab's: what an ask's pin is read as.
    read: (name, args) => {
      if (w().down?.()) return Promise.reject(new Error("offline"));
      const d = name === "deliverables.get" ? w().deliverables?.[args?.deliverable] : null;
      return d ? Promise.resolve({ deliverable: d.row ?? d.record, head: d.head }) : Promise.reject(new Error("no hub"));
    },
    asked: () => Promise.reject(new Error("no hub")),
    // The line, welcomed by a hub that offers the card and takes its commands unless the lab says otherwise (its hub parameter).
    status: () => (w().status === undefined ? { features: ["integration_pr_card", "feat:git_forges_pr_card"] } : w().status),
    // The line's count, and whether it is down (the lab's line parameter): as the engine says a read made then.
    link: () => w().link?.() ?? 1,
    lineDown: (e) => ["offline", "the line dropped"].includes(e?.message ?? e),
    lineReady: () => true,
    useHealth: () => () => null,
    useRow: (kind, id) => () => w().rows?.[kind]?.[typeof id === "function" ? id() : id] ?? null,
    useRows: (kind) => () => w().list?.[kind] ?? [],
    useRowsOf: (kind) => () => w().list?.[kind] ?? [],
    useRowsLoaded: (kind) => ({ rows: () => w().list?.[kind] ?? [], loaded: () => true }),
    useList: () => () => [],
    useListLoaded: () => ({ rows: () => [], loaded: () => true }),
    usePage: () => ({ rows: () => [], loaded: () => true, more: () => false, next: () => {} }),
    useThread: () => () => null,
    the: () => ({ row: (kind, id) => w().rows?.[kind]?.[id], send: answer, rows: () => [], status: null }),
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
    asksMember: () => true,
    makeModel: () => ({}),
    pastClaimsOf: () => [],
    pastCountOf: () => 0,
    ModelContext: {},
    useModel: () => ({ projects: () => [], asks: () => [], places: () => [], roles: () => [], workspace: () => ({ local_node: "" }) }),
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
/** Modules drawn by a file of the lab's own in their place: the view reads the lab's deliverable, never the hub. */
const OWN = { "deliverables/DeliverableView": resolve(HERE, "LabView.tsx") };

/** Every stylesheet the app loads, in its own order (`app-sheets.mjs`), then the thread's, the surface's and Inbox's. */
function appCss() {
  const main = appSheetImports();
  const sheets = [...main.matchAll(/^import\s+"(\.\/[^"]+\.css)";/gm)].map((m) => resolve(SRC, m[1]));
  const late = ["design/thread-unified.css", "thread/thread-lineage.css", "deliverables/deliverables.css", "deliverables/adapters/adapters.css", "asks/ask-view.css", "design/asks-focus.css", "design/ni-p3-asks.css"].map((p) => resolve(SRC, p));
  const last = sheets.filter((p) => p.endsWith("no-focus-outline.css"));
  const all = [...new Set([...sheets.filter((p) => !last.includes(p)), ...late, ...last])];
  return all.map((p) => `import ${JSON.stringify(p)};`).join("\n");
}

function labStubs() {
  return {
    name: "pr-deliverable-lab-stubs",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (source === "virtual:pr-lab-css") return "\0pr:css";
      if (!importer || !source.startsWith(".")) return null;
      const r = await this.resolve(source, importer, { ...options, skipSelf: true });
      const path = r?.id?.split("?")[0];
      if (!path?.startsWith(SRC + "/")) return null;
      const key = path.slice(SRC.length + 1).replace(/\.(tsx?|jsx?)$/, "");
      // The lab's own view is never put in its own place.
      if (OWN[key] && !importer.startsWith(HERE)) return OWN[key];
      return STUBS[key] !== undefined ? `\0pr:${key}` : null;
    },
    load(id) {
      if (!id.startsWith("\0pr:")) return null;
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
    // This lab's page alone is scanned for dependencies. Vite scans every lab's by default, fails on their `virtual:` styles,
    // then finds the dependencies mid-load and can refuse the page a module (504): with no HMR to reload it, it never draws.
    optimizeDeps: { entries: ["test/fixtures/pr-deliverable-lab/main.tsx"] },
    define: { __PILL_APP_VERSION__: JSON.stringify("") },
    server: { port, strictPort: !!port, host: "127.0.0.1", hmr: false, fs: { allow: [resolve(APP, "../..")] } },
    resolve: { alias: SYNC_ALIAS },
    plugins: [labStubs(), solid()],
    css: { postcss: { plugins: [] } },
  });
}
