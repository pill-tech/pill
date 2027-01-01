// A place's load as Places and the thread picker draw it, with one machine and cloud sandboxes awake: a sandbox's run, at
// no place, takes none of the machine's room, on its row, its page ("1 of 2 active", "Full with 1 queued") and in the
// picker ("1 free"). The real `PlacesArea` and `Picker`, rendered on the server through the app's own Vite and Solid as
// `other-tasks-render.test.mjs` does, over a hub's rows that `../sync` is stood in to answer. No browser and no hub (the
// count itself, case by case: `place-load.test.mjs`).

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { SYNC_ALIAS } from "./sync-alias.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;

// What stands in for each module, by its path under `src/` (or its package's name). A name one leaves out is undefined
// (`shimMissingExports`): what these pages do not draw.
const STUBS = {
  // The hub's rows, asked for as the pages ask: by kind, and by what `where` says of each (`waits_for.kind` a path).
  sync: `
    const w = () => globalThis.__load;
    const at = (row, path) => path.split(".").reduce((v, k) => v?.[k], row);
    const pick = (kind, spec) => (spec ? (w().rows[kind] ?? []).filter((r) => Object.entries(spec.where ?? {}).every(([k, v]) => at(r, k) === v)) : []);
    export const status = () => ({ member: "mem_1", caughtUp: true, features: [] });
    export const engine = () => null;
    export const link = () => 1;
    export const lineDown = () => false;
    export const caughtUps = () => 1;
    export const read = () => new Promise(() => {});
    export const useHealth = () => () => w().health;
    export const useRow = (kind, key) => () => (w().rows[kind] ?? []).find((r) => r.id === key()) ?? null;
    export const useRows = (kind, spec) => () => pick(kind, spec());
    export const useRowsIn = (kind, spec) => ({ rows: useRows(kind, spec), loaded: () => true });
    export const useRowsLoaded = useRowsIn;
    export const useRowsOf = () => () => [];
    export const useWholeThread = () => () => true;
    export const the = () => ({});`,
  model: `
    const w = () => globalThis.__load;
    const model = new Proxy({ workspace: () => w().workspace, places: () => w().rows.place }, { get: (m, k) => m[k] ?? (() => []) });
    export const useModel = () => model;`,
  route: `
    export const phone = () => false;
    export const place = () => ({ project: null, screen: { kind: "settings" } });
    export const go = () => {}, discussBrief = () => {}, registerStructure = () => {};`,
  // A hub that offers no targets: the picker lists its places, each with its room.
  "settings/useTargets": `
    export const NONE = { groups: [], default: null, safest: null };
    export const useTargets = () => () => NONE;`,
  // Read once per picker on the screen and kept with a timer: here, what its places read of it.
  "thread/pickerData": `
    import { useRows } from ${J(join(SRC, "sync"))};
    export const usePickerData = () => ({ accounts: () => [], placing: () => {}, running: useRows("thread", () => ({ kind: "thread", where: { state: "running" } })), baseRows: () => [] });`,
  // Not drawn here; the theme that InitialSync and Devices bring reads the window as it loads.
  "shell/InitialSync": `export const SyncChromeStatus = () => null, SyncOfflineBar = () => null;`,
  "settings/Settings": `export const SettingsAt = () => null;`,
  "settings/Devices": `export const PairBox = () => null;`,
  // No integration kept on the machine.
  "settings/integrations/api": `
    export const useCatalog = () => () => [], usePlugins = () => () => [], usePluginsAlone = usePlugins, useMachines = () => Object.assign(() => [], { loaded: () => true });
    export const integrationRows = () => ({ connections: () => [], profiles: () => [] });`,
  "settings/LReach": `export const LReachSection = () => null;`,
  "settings/Sandboxes": `export const SandboxesSection = () => null, SandboxesArea = () => null;`,
  "settings/Integrations": `export const IntegrationsPart = () => null;`,
  // Drawn open: a popover's content is only there once pressed.
  "@ui-sdk/solid/popover": `
    export const Popover = (props) => props.children, PopoverTrigger = () => null, PopoverContent = (props) => props.children;`,
};

const stubs = () => ({
  name: "place-load-stubs",
  enforce: "pre",
  async resolveId(source, importer, options) {
    if (STUBS[source] !== undefined) return `\0pld:${source}`;
    if (!importer || !(source.startsWith(".") || source.startsWith(SRC))) return null;
    const r = await this.resolve(source, importer, { ...options, skipSelf: true });
    const path = r?.id?.split("?")[0];
    if (!path?.startsWith(`${SRC}/`)) return null;
    const key = path.slice(SRC.length + 1).replace(/\.tsx?$/, "");
    return STUBS[key] === undefined ? null : `\0pld:${key}`;
  },
  load: (id) => (id.startsWith("\0pld:") ? STUBS[id.slice(5)] : null),
});

let src;
let out;
let app;
before(async () => {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  // The entry sits inside the app, and the bundle inside its node_modules, so what each imports resolves there.
  src = mkdtempSync(join(here, ".pld-ssr-src-"));
  out = mkdtempSync(join(APP, "node_modules", ".pld-ssr-"));
  writeFileSync(
    join(src, "entry.tsx"),
    `import { renderToString } from "@solidjs/web";
import { PlacesArea } from ${J(join(SRC, "settings/Places.tsx"))};
import { Picker } from ${J(join(SRC, "thread/Picker.tsx"))};
const value = { model: null, harness: null, effort: null, place: null, target: "sandbox:auto" };
export const places = (path: string[]) => renderToString(() => <PlacesArea path={path} go={() => {}} />, { manifest: {} as any });
export const picker = () => renderToString(() => <Picker modelless where={{ project: null } as any} value={value} onChange={() => {}} />, { manifest: {} as any });
`,
  );
  await build({
    configFile: false,
    root: src,
    logLevel: "error",
    plugins: [stubs(), solid()],
    resolve: { alias: SYNC_ALIAS },
    ssr: { noExternal: [/^@ui-sdk\//] },
    build: { ssr: join(src, "entry.tsx"), outDir: out, emptyOutDir: true, target: "node22", sourcemap: false, rolldownOptions: { shimMissingExports: true } },
  });
  writeFileSync(join(out, "package.json"), '{"type":"module"}\n');
  const entry = ["entry.mjs", "entry.js"].map((f) => join(out, f)).find((f) => existsSync(f));
  assert.ok(entry, "the server bundle was written");
  app = await import(pathToFileURL(entry).href);
});
after(() => {
  for (const dir of [out, src]) if (dir) rmSync(dir, { recursive: true, force: true });
});

// ------------------------------------------------------------------ one machine, and what runs on it and off it

const MAC = "plc_mac";
const NODE = "nod_mac";
let n = 0;
const run = (more = {}) => ({ id: `thr_${++n}`, state: "running", place: MAC, node: NODE, origin: { kind: "member" }, ...more });
/** Cloud sandboxes awake, as the record writes each: its own provider's, a pool's, one with its own node, one with no `place` at all. */
const sandboxes = () => {
  const { place: _, ...unset } = run({ node: null, target: "sandbox:auto" });
  return [
    run({ place: null, node: null, target: "sandbox:auto" }),
    run({ place: null, node: null, target: "sandbox:sbx_boat", sandbox_provider: "sbx_boat" }),
    run({ place: null, node: "nod_sandbox", target: "sandbox:auto" }),
    unset,
  ];
};
/** A thread in the queue, at rest at the place its last turn ran at, and its entry: what it waits for now. */
const queued = (waits_for, place = MAC) => {
  const t = run({ state: "queued", place });
  return { thread: t, entry: { id: `que_${t.id}`, who: { kind: "thread", thread: t.id }, waits_for } };
};

/** The one machine, two threads at once: paired (its place on its node), or added by its address (`paired: false`). */
function world({ threads, waits = [], paired = true }) {
  globalThis.__load = {
    workspace: { id: "wks_1", hub_state: "running", sandbox_providers: [] },
    health: { places: paired ? [{ kind: "node", id: NODE, name: "Studio", up: true, beat_at: Date.now() }] : [] },
    rows: {
      place: [{ id: MAC, name: "Studio", kind: "node", where: paired ? "here" : "remote", node: paired ? NODE : null, state: "on", at_once: 2 }],
      node: paired ? [{ id: NODE, name: "Studio", state: "running" }] : [],
      thread: [...threads, ...waits.map((q) => q.thread)],
      queue_entry: waits.map((q) => q.entry),
    },
  };
}
/** Places drawn at `path`. It listens for the page shown again (`usePreloadVolumes`): a document of that alone, while it draws. */
const places = (path) => {
  globalThis.document = { visibilityState: "visible", addEventListener() {}, removeEventListener() {} };
  try {
    return app.places(path);
  } finally {
    delete globalThis.document;
  }
};
const words = (html) => html.replace(/<!--.*?-->/g, "").replace(/<[^>]*>/g, " ").replace(/\s+/g, " ");
/** What each says of the machine's threads: "N of 2 active" wherever Places says it (its rows' names too), "N free" in the picker. */
const active = (path) => [...new Set(places(path).match(/\d+ of \d+ active/g) ?? [])];
const free = () => words(app.picker()).match(/Studio , (\d+ free)/)?.[1] ?? null;

test("Places: one machine's row and page count its own runs, never a cloud sandbox's", () => {
  world({ threads: sandboxes() });
  assert.deepEqual(active([]), ["0 of 2 active"], "its row, with four sandboxes awake and nothing on it");
  assert.deepEqual(active([NODE]), ["0 of 2 active"], "the machine's page");
  assert.deepEqual(active([MAC]), ["0 of 2 active"], "its place's page");
  assert.doesNotMatch(words(places([MAC])), /Full/);

  world({ threads: [run(), ...sandboxes()] });
  for (const path of [[], [NODE], [MAC]]) assert.deepEqual(active(path), ["1 of 2 active"], `its own run alone: ${path}`);
  assert.doesNotMatch(words(places([MAC])), /Full/);

  world({ threads: [run(), run(), ...sandboxes()] });
  for (const path of [[], [NODE], [MAC]]) assert.deepEqual(active(path), ["2 of 2 active"], `full by its own two: ${path}`);
  assert.match(words(places([MAC])), /State Full /);
});

test("Places: a machine added by its address, listed under Other machines, counts the same", () => {
  world({ threads: [run({ node: null }), ...sandboxes()], paired: false });
  assert.deepEqual(active([]), ["1 of 2 active"]);
  assert.doesNotMatch(words(places([])), /Full/);
  world({ threads: [run({ node: null }), run({ node: null }), ...sandboxes()], paired: false });
  assert.deepEqual(active([]), ["2 of 2 active"]);
  assert.match(words(places([])), /Full/);
});

test("Places: a full machine's queue is what waits for it, not what last ran on it", () => {
  const here = queued({ kind: "place", place: MAC });
  const fresh = queued({ kind: "place", place: MAC }, null);
  // Last ran on the machine, and still says so in the queue; it waits for a cloud sandbox, or a role.
  const elsewhere = [queued({ kind: "sandbox", provider: "sbx_boat" }), queued({ kind: "role", role: "rol_1" })];
  world({ threads: [run(), run(), ...sandboxes()], waits: [here, fresh, ...elsewhere] });
  const page = words(places([MAC]));
  assert.match(page, /State Full with 2 queued /);
  assert.match(page, /Queue 2 waiting /);
  world({ threads: [run(), run(), ...sandboxes()], waits: elsewhere });
  assert.match(words(places([MAC])), /State Full .*Queue Empty /);
});

test("Picker: one machine's room is what its own runs leave, whatever runs in a cloud sandbox", () => {
  world({ threads: sandboxes() });
  assert.equal(free(), "2 free");
  world({ threads: [run(), ...sandboxes()] });
  assert.equal(free(), "1 free");
  world({ threads: [run(), run(), ...sandboxes()] });
  assert.equal(free(), "0 free");
});
