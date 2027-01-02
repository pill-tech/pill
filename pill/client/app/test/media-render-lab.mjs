// The media renders lab (NI-W7): the real render cards (`thread/MediaRenderCard.tsx`), the thread's background group
// (`thread/Tray.tsx`) holding their rows, and the Deliverable Surface's working-asset banner and strip
// (`deliverables/WorkingAssets.tsx`) inside the surface's own markup, drawn through Vite with the app's stylesheets.
// Only the hub and the router are stood in, by the fixtures of `test/fixtures/media-render-lab/fixtures.ts`. Read by
// the render test (test/media-render.test.mjs, on the server) and the contact sheet (test/media-render-shots.mjs, in a
// browser). Runs with no hub and no node.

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

// What stands in for each module, by its path under `src/`, and for `@pill/sync`. The world they read is
// `globalThis.__mrl`: `{ renders: [], deliverables: [], sent: [], went: [], refuse: {} }`. A read answers from it; a
// command is kept in `sent` and answered ok (or refused, by name, from `refuse`), and Approve and Cancel move the
// world as the hub does. `deliverable.promote` (the agent's; the app sends none) moves the deliverable alone: a render
// reads back reconciled from it.
const STUBS = {
  sync: `
    const w = () => globalThis.__mrl;
    const ACTIVE = new Set(["awaiting_approval", "queued", "running"]);
    // As the hub reads renders back: a render whose deliverable was promoted since reads as a Deliverable's, from the
    // deliverable's own role (fixtures.ts reconciled(), the same rule).
    const reconciled = (active) => (w().renders ?? []).filter((r) => !active || ACTIVE.has(r.state)).map((r) => {
      const d = r.deliverable_id ? (w().deliverables ?? []).find((x) => x.id === r.deliverable_id) : undefined;
      return structuredClone(d && r.output_role === "working_asset" && d.role !== "working_asset" ? { ...r, output_role: "final_deliverable" } : r);
    });
    const answer = (name, args) => {
      w().sent.push([name, args]);
      const no = w().refuse?.[name];
      if (no) return { answer: Promise.resolve({ ok: false, reason: no }) };
      const j = (w().renders ?? []).find((r) => r.id === args?.render);
      const now = (j?.updated_at ?? 0) + 1;
      // As the hub moves them: an Approve by the member, a Cancel (a run on the hub's watch is told it may finish).
      if (j && name === "media_render.approve" && j.state === "awaiting_approval") Object.assign(j, { state: "queued", approved_by: "member", approved_at: now, updated_at: now });
      if (j && name === "media_render.cancel" && ACTIVE.has(j.state)) Object.assign(j, { state: "canceled", finished_at: now, updated_at: now, ...(j.state === "running" && j.provider !== "runway" ? { error: "Tracking stopped · provider run may finish" } : {}) });
      // The hub's deliverable.promote moves the deliverable alone, never the render: its card reads it back reconciled.
      const d = (w().deliverables ?? []).find((r) => r.id === args?.deliverable);
      if (d && name === "deliverable.promote") delete d.role;
      return { answer: Promise.resolve({ ok: true, output: j ? { kind: "media_render", render: structuredClone(j) } : { kind: "deliverable", deliverable: { op: "promoted", deliverable: args?.deliverable, role: "final_deliverable" } } }) };
    };
    export const send = answer;
    export const read = (name, args = {}) => {
      w().reads.push([name, args]);
      if (name === "media_renders.list") { const l = reconciled(!!args.active_only); return Promise.resolve({ renders: l, count: l.length, more: false }); }
      if (name === "media_renders.get") { const r = reconciled(false).find((x) => x.id === args.render); return r ? Promise.resolve({ render: r }) : Promise.reject(new Error("not found")); }
      if (name === "deliverables.get") { const d = (w().deliverables ?? []).find((r) => r.id === args.deliverable); return d ? Promise.resolve({ deliverable: d }) : Promise.reject(new Error("not found")); }
      if (name === "deliverables.list") {
        let l = w().deliverables ?? [];
        if (args.parent_deliverable) l = l.filter((d) => d.parent_deliverable === args.parent_deliverable);
        if (args.role) l = l.filter((d) => (d.role ?? "final_deliverable") === args.role);
        else if (!args.include_working_assets && !args.parent_deliverable) l = l.filter((d) => d.role !== "working_asset");
        return Promise.resolve({ deliverables: structuredClone(l), count: l.length, more: false });
      }
      return Promise.reject(new Error("no hub"));
    };
    export const asked = () => Promise.reject(new Error("no hub"));
    // A hub that shows renders, unless the world says otherwise (\`features\`).
    export const status = () => ({ member: "mem_lab", line: "open", features: w()?.features ?? ["feat:media_renders"] });
    export const link = () => null;
    export const useHealth = () => () => null;
    export const useRow = () => () => null;
    export const useRows = () => () => [];
    export const useRowsOf = () => () => [];
    export const useRowsLoaded = () => ({ rows: () => [], loaded: () => true });
    export const useList = () => () => [];
    export const the = () => ({ row: () => undefined, send: answer, rows: () => [] });`,
  route: `
    export const phone = () => typeof innerWidth === "number" && innerWidth <= 600;
    export const go = (to) => globalThis.__mrl.went.push(to);
    export const openThread = (id) => globalThis.__mrl.went.push({ thread: id });
    export const settingsAt = (...at) => ({ settings: at });
    export const discussBrief = () => {};
    export const place = () => ({ project: null, screen: { kind: "none" } });
    export const previousPlace = () => null;
    export const onAddressChange = () => () => {};`,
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
const PILL_SYNC = `export const allTargets = () => []; export const rowId = (p) => p + "01TEST"; export const startOf = (p) => Number(p?.at ?? 0);`;

/** Every stylesheet the app loads, in its own order (`app-sheets.mjs`), then those of the thread and the surface. */
function appCss() {
  const main = appSheetImports();
  const sheets = [...main.matchAll(/^import\s+"(\.\/[^"]+\.css)";/gm)].map((m) => resolve(SRC, m[1]));
  const late = ["design/thread-unified.css", "thread/thread-lineage.css", "deliverables/deliverables.css", "thread/media-render.css"].map((p) => resolve(SRC, p));
  const last = sheets.filter((p) => p.endsWith("no-focus-outline.css"));
  const all = [...new Set([...sheets.filter((p) => !last.includes(p)), ...late, ...last])];
  return all.map((p) => `import ${JSON.stringify(p)};`).join("\n");
}

export function labStubs() {
  return {
    name: "media-render-lab-stubs",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (source === "@pill/sync") return "\0mrl:@pill/sync";
      if (source === "virtual:mrl-lab-css") return "\0mrl:css";
      if (!importer || !source.startsWith(".")) return null;
      const r = await this.resolve(source, importer, { ...options, skipSelf: true });
      const path = r?.id?.split("?")[0];
      if (!path?.startsWith(SRC + "/")) return null;
      const key = path.slice(SRC.length + 1).replace(/\.(tsx?|jsx?)$/, "");
      return STUBS[key] !== undefined ? `\0mrl:${key}` : null;
    },
    load(id) {
      if (!id.startsWith("\0mrl:")) return null;
      const key = id.slice(5);
      if (key === "css") return appCss();
      return key === "@pill/sync" ? PILL_SYNC + inertRest(SYNC_SRC, "index", PILL_SYNC) : STUBS[key] + inertRest(SRC, key, STUBS[key]);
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
    optimizeDeps: { entries: ["test/fixtures/media-render-lab/main.tsx"] },
    server: ssr ? { middlewareMode: true, hmr: false, ws: false } : { port, strictPort: !!port, host: "127.0.0.1", hmr: false, fs: { allow: [resolve(APP, "../..")] } },
    // One module of the package (`@pill/sync/uiPrefs`, the app's language) is its own source; the whole of it is stood in.
    resolve: { alias: SYNC_ALIAS.slice(0, 1) },
    plugins: [labStubs(), solid()],
    ssr: { noExternal: true },
    css: { postcss: { plugins: [] } },
  });
}
