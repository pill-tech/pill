// Wave U5-D's page mounted and drawn (Review 1, minor; Step 3 audit #10114): `ProjectPage` rendered by Solid on the
// server through Vite, the real components and the kit, with only the hub, the router and the heavy screens they lean
// on stood in. What a project's page draws for a hub with G35 and G38 and for one without (main): one column in the
// kit's Page (no second `.u-col`), every row's control at its end, twin controls named by their section, the switches
// left out where the hub's command does not take their field, and the page's last things. Runs with no browser and no
// hub. (New project is a sheet now, drawn in a browser by `new-project-sheet.test.mjs`.)

import { test, after } from "node:test";
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import solid from "@solidjs/vite-plugin";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const SRC = resolve(APP, "src");

// What stands in for each module, by its path under `src/` (any extension), and for `@pill/sync`.
const STUBS = {
  model: `export const useModel = () => globalThis.__u5d.model;`,
  sync: `
    export const send = (name, args) => { globalThis.__u5d.sent.push([name, args]); return { answer: Promise.resolve({ ok: true }) }; };
    export const read = () => Promise.reject(new Error("no hub"));
    export const useHealth = () => () => null;
    export const link = () => 0;
    export const status = () => null;
    export const hubTakesSignInCodes = () => true;
    export const lineDown = () => false;
    export const useRow = (kind) => () => globalThis.__u5d.row[kind] ?? null;
    export const useRows = (kind) => () => globalThis.__u5d.rows[kind] ?? [];
    export const useRowsLoaded = (kind) => ({ rows: () => globalThis.__u5d.rows[kind] ?? [], loaded: () => true });
    export const the = () => ({});`,
  route: `
    export const phone = () => false;
    export const go = (to) => globalThis.__u5d.went.push(to);
    export const discussBrief = () => {};
    export const place = () => ({ project: null, screen: { kind: "none" } });
    export const onAddressChange = () => () => {};
    export const stepInFlight = () => false;`,
  // A page's trail reads the app's structure: none here.
  "shell/ScreenTrail": `export const ScreenTrail = () => null;`,
  "kit/Crumbs": `export const Crumbs = () => null;`,
  "shell/breadcrumbs": `export const climb = () => {}; export const sayAbove = () => () => {}; export const isCrumbOf = () => false; export const nameCrumb = () => {};`,
  "shell/IconPicker": `export const IconPicker = () => "[icon picker]";`,
  "settings/Settings": `export const openSystem = () => {}; export const useSettings = () => () => [];`,
  "settings/Places": `export const BuildWithAgent = (p) => p.label;`,
  "shell/Stops": `export const StopsList = () => null;`,
  "settings/Reach": `export const useReaching = () => ({ covers: () => true, ofProject: () => null });`,
  "settings/PlaceTargetPicker": `export const useTargets = () => () => ({ groups: [] });`,
  "settings/Git": `export const gitLabel = (g) => String(g.login ?? "git"); export const gitWords = (r, f) => f; export const gitReason = () => "Not signing in";`,
  "thread/Picker": `export const Picker = (p) => "[" + p.label + "]";`,
  "board/RoleBotAvatar": `export const RoleBotAvatar = () => null;`,
  // The kit's Page draws the sync's words and its offline bar: none here (the real module reads the window, via the theme).
  "shell/InitialSync": `export const SyncChromeStatus = () => null; export const SyncOfflineBar = () => null;`,
  // The theme shown, which the real module reads off the window as it loads: a View's icon is drawn for it (`ViewIcon`).
  theme: `export const mode = () => "ink"; export const theme = () => "dark";`,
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

function stubs() {
  return {
    name: "u5d-stubs",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (source === "@pill/sync") return "\0u5d:@pill/sync";
      if (!importer || !source.startsWith(".")) return null;
      const r = await this.resolve(source, importer, { ...options, skipSelf: true });
      const path = r?.id?.split("?")[0];
      if (!path?.startsWith(SRC + "/")) return null;
      const key = path.slice(SRC.length + 1).replace(/\.(tsx?|jsx?)$/, "");
      return STUBS[key] !== undefined ? `\0u5d:${key}` : null;
    },
    load(id) {
      if (!id.startsWith("\0u5d:")) return null;
      const key = id.slice(5);
      return key === "@pill/sync" ? PILL_SYNC : STUBS[key];
    },
  };
}

const server = await createServer({
  configFile: false,
  root: APP,
  logLevel: "error",
  appType: "custom",
  // What this test loads alone is scanned for dependencies, not every lab's page (Vite's default, which fails on their styles).
  optimizeDeps: { entries: ["test/fixtures/u5d-render/entry.tsx"] },
  server: { middlewareMode: true, hmr: false, ws: false },
  plugins: [stubs(), solid()],
  // `@pill/sync/<module>` is one module of the sync package alone, from its source, as the app's own config has it
  // (`SYNC_ALIAS`, vite.config.ts): the secret form's checks (`vault`). The package itself stays stood in.
  resolve: { alias: [{ find: /^@pill\/sync\/(.+)$/, replacement: `${resolve(APP, "../sync/src")}/$1.ts` }] },
  ssr: { noExternal: true },
  css: { postcss: { plugins: [] } },
});
after(() => server.close());
const pages = await server.ssrLoadModule("/test/fixtures/u5d-render/entry.tsx");

const PROJECT = { id: "prj_atlas", name: "Atlas", state: "running", settings: { hive_heartbeat_mins: 30, memory: { on: true, interests: { mode: "only", projects: ["prj_north"], projectless: true } } } };
const OTHERS = [PROJECT, { id: "prj_north", name: "Northwind", state: "running" }];
const command = (name, properties) => ({ name, args: { type: "object", properties: Object.fromEntries(properties.map((p) => [p, {}])) } });
const listed = (g35, g38) => [
  ...["Name", "Icon", "Stuck if silent for", "Memory", "Memory filters", "Pause", "Stop", "Archive"].map((name) => ({ name, scope: "project" })),
  { name: "Hive check-in", scope: "project", commands: [command("project.set_hive_heartbeat", ["project", "minutes", ...(g35 ? ["skip_when_inactive"] : [])])] },
  { name: "Wiki", scope: "project", commands: [command("wiki.review_schedule_set", ["project", "cadence", ...(g35 ? ["skip_when_inactive"] : [])])] },
  ...(g38 ? [{ name: "Notices", scope: "project", commands: [command("project.set_notices", ["project", "on"])] }] : []),
];
function world() {
  globalThis.__u5d = {
    sent: [],
    went: [],
    model: { projects: () => OTHERS, asks: () => [], places: () => [], workspace: () => ({ default_model: null, local_node: "" }) },
    row: { wiki_review_schedule: { cadence: "every_day" } },
    rows: {},
  };
}
const text = (html) => html.replace(/<!--[^]*?-->/g, "").replace(/<[^>]+>/g, " ").replace(/&amp;/g, "&").replace(/\s+/g, " ").trim();
const count = (html, re) => (html.match(re) ?? []).length;

test("ProjectPage, drawn: one page in the kit's Page, the sections in order, every row's control at its end", () => {
  world();
  const html = pages.projectPage(PROJECT, listed(true, true));
  assert.match(html, /class="[^"]*u-page[^"]*pjp/, "the kit's Page");
  assert.equal(count(html, /class="[^"]*\bu-col\b/g), 1, "one column: the Page's own, none nested in it");
  const words = text(html);
  const order = ["Atlas", "Project", "Name", "State", "Running", "Agents", "Stuck if silent for", "Can notify you", "Hive check-in", "How often", "Disable when inactive", "Wiki review", "Memory", "Memory interests", "Interested in", "Integrations", "Places for Atlas", "Pause", "Stop", "Archive"];
  let at = -1;
  for (const w of order) {
    const i = words.indexOf(w, at + 1);
    assert.ok(i > at, `"${w}" after the one before it in: ${words}`);
    at = i;
  }
  // Twin controls named by their section (P2-4), the switches the kit's.
  for (const n of ["How often, Hive check-in", "How often, Wiki review", "Disable when inactive, Hive check-in", "Disable when inactive, Wiki review", "Disable when inactive, Hive check-in help", "Disable when inactive, Wiki review help"]) assert.ok(html.includes(`aria-label="${n}"`), n);
  assert.ok(count(html, /class="u-switch"/g) >= 5, "the kit's switch");
  // Every ledger row ends in its control (A21).
  const rows = html.split(/<div class="pjr" data-a21[^>]*>/).slice(1);
  assert.ok(rows.length >= 8, `${rows.length} rows`);
  for (const r of rows) {
    const row = r.slice(0, r.indexOf("</div>"));
    assert.ok(row.indexOf('class="pjr-e"') > row.indexOf('class="pjr-t"'), `its control at its end: ${row.slice(0, 200)}`);
  }
  // Sheet rows say they open a dialog; Interested in names its choice ("Personal & Home" never counted).
  assert.match(html, /aria-haspopup="dialog" aria-label="Name, Atlas"/);
  assert.match(html, /aria-label="Interested in, Northwind and Personal &amp; Home"/);
  // The last things: Archive in the danger style.
  assert.match(html, /<button[^>]*class="u-btn danger"[^>]*><span>Archive<\/span>/);
  assert.match(html, /<button[^>]*class="u-btn"[^>]*><span>Pause<\/span>/);
  assert.equal(globalThis.__u5d.sent.length, 0, "drawing it sends nothing");
});

test("ProjectPage, drawn for a hub without G35 and G38 (main): no Disable when inactive; Can notify you by its own command", () => {
  world();
  const words = text(pages.projectPage(PROJECT, listed(false, false)));
  assert.ok(!words.includes("Disable when inactive"), "a hub that drops skip_when_inactive would reset the check-in to 10 minutes");
  // Mobile M5: every hub takes `project.set_notifications` (M3), so Can notify you no longer waits on a "Notices" row.
  assert.ok(words.includes("Can notify you") && words.includes("Allow agent pings") && words.includes("Your notification overrides"), words);
  assert.ok(words.includes("Hive check-in") && words.includes("Wiki review"), "the schedules themselves stay");
});

test("ProjectPage, drawn with the check-in Off: its switch left out, its choice kept", () => {
  world();
  const html = pages.projectPage({ ...PROJECT, settings: { ...PROJECT.settings, hive_heartbeat_mins: 0 } }, listed(true, true));
  assert.ok(!html.includes('aria-label="Disable when inactive, Hive check-in"'));
  assert.ok(html.includes('aria-label="Disable when inactive, Wiki review"'));
});
