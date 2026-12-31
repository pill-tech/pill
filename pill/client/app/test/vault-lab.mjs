// The vault lab (VC-3, VS-3): the real components of the `pill.link/secret` form (`secret-form/`), a `secret` part
// asking for a typed secret (`asks/SecretPart.tsx`), the card badge of a `spend` part, and Settings > Vault
// (`settings/VaultSection.tsx` and its pages: the list, an entry's, a source's, Add source and the conflict sheet), drawn through Vite with the app's own stylesheets. Only the hub, the router, the
// model and the picture store are stood in; `@pill/sync` is the real one, from its source. The world they read is
// `globalThis.__vault`: `{ rows: { kind: { id: row } }, list: { kind: [rows] }, reads: { name: answer }, refuse: {}, deleted: [names],
// outputs: { command: output }, health, workspace, projects, sent: [], went: [], features, delay, echo, line }`. As the
// real hub is, and unlike a stand-in that agrees at once: an answer comes `delay` ms after its command, its revision
// (`status().rev`) `echo` ms after that, the row it changed (with that `rev` of its own) `rowsLate` ms later still, and with `line` "offline" a command is held, never refused, until
// `__vaultSet({ line: "open" })`. `__vaultSet(change)` changes the world under a page that is drawn. Read by the contact sheet (test/vault-shots.mjs, in a browser). No hub.

import { existsSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import solid from "@solidjs/vite-plugin";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { appSheetImports } from "./app-sheets.mjs";

export const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
export const SRC = resolve(APP, "src");

const STUBS = {
  sync: `
    import { createSignal } from "solid-js";
    const w = () => globalThis.__vault;
    const [tick, setTick] = createSignal(0, { ownedWrite: true });
    globalThis.__vaultTick = tick;
    const held = [];
    let made = 0;
    globalThis.__vaultSet = (change) => {
      Object.assign(w(), change);
      setTick((n) => n + 1);
      if ((w().line ?? "open") === "open") for (const go of held.splice(0)) go();
    };
    const later = (f, ms) => (ms ? setTimeout(f, ms) : queueMicrotask(f));
    // What the hub writes in the workspace's row for a command it takes, once the row is in. A change to how a source reaches
    // its manager lifts its hold; its error's code stays until it syncs.
    const MENDS = ["mode", "locality", "machine_pool", "scope", "settings", "node_settings"];
    const row = (name, args, rev) => {
      const ws = w().workspace;
      const { id, credential, ...change } = args;
      const next =
        name === "vault.source_update" && ws
          ? { ...ws, vault_sources: (ws.vault_sources ?? []).map((s) => (s.id === id ? { ...s, ...change, ...(credential || MENDS.some((k) => k in change) ? { status: { ...s.status, halted: false, consecutive_failures: 0 } } : {}) } : s)) }
          : name === "secret.set_policy" && ws
            ? { ...ws, vault_policies: [...(ws.vault_policies ?? []).filter((p) => p.secret !== args.secret), ...(args.clear ? [] : [{ ...args, projects: sorted(args.projects) }])] }
            : name === "vault.source_add" && ws
              ? { ...ws, vault_sources: [...(ws.vault_sources ?? []), { id: w().outputs["vault.source_add"].id, ...change, has_credential: !!credential }] }
              : ws;
      if (next !== ws) globalThis.__vaultSet({ workspace: { ...next, rev } });
    };
    // As the hub keeps a policy's projects: by id.
    const sorted = (o) => Object.fromEntries(Object.entries(o ?? {}).sort(([a], [b]) => (a < b ? -1 : 1)));
    // As the engine says a batch (\`sync/src/engine.ts\`, \`case "rows"\`): its revision first, its rows in a message after.
    const batch = (name, args, rev) => {
      globalThis.__vaultSet({ rev });
      setTimeout(() => row(name, args, rev), w().rowsLate ?? 5);
    };
    const answer = (name, args) => {
      w().sent.push([name, args]);
      return {
        answer: new Promise((resolve) => {
          const go = () =>
            later(() => {
              const said = w().refuse?.[name];
              const no = typeof said === "function" ? said(args) : said;
              const out = w().outputs?.[name];
              if (no) return resolve({ ok: false, reason: no });
              const rev = ++made;
              if (name === "secret.delete") (w().deleted ??= []).push(args.name);
              resolve({ ok: true, rev, output: typeof out === "function" ? out(args) : (out ?? {}) });
              later(() => batch(name, args, rev), w().echo ?? 0);
            }, w().delay ?? 0);
          (w().line ?? "open") === "open" ? go() : held.push(go);
        }),
      };
    };
    export const send = answer;
    export const read = (name, args) => (w().offline ? (w().sent.push(["read:" + name, args]), Promise.reject(new Error("offline"))) : w().reads?.[name] !== undefined ? Promise.resolve(typeof w().reads[name] === "function" ? w().reads[name](args) : w().reads[name]) : Promise.reject(new Error("no hub")));
    // \`features: null\`: a hub that has not welcomed the app yet; else what its welcome said.
    export const status = () => (tick(), { member: "mem_lab", line: w().line ?? "open", waiting: 0, caughtUp: !w().wait, rev: w().rev ?? 0, ...(w().features === null ? {} : { features: w().features ?? ["feat:vault_sync_ui"] }) });
    // Lines opened, as the app counts them; the lab opens one (\`__vaultLine()\`) after a page that started with none.
    const [line, setLine] = createSignal(0, { ownedWrite: true });
    export const link = line;
    globalThis.__vaultLine = () => (w().offline = false, setLine((n) => n + 1));
    export const hydrator = { get: () => null, put: () => {}, has: () => false };
    export const mayCrossRelay = () => true;
    export const isSlowRelay = () => false;
    export const pairedRelay = () => null;
    export const workingSetActive = () => false;
    export const useHealth = () => () => w().health ?? null;
    export const useRow = (kind, key) => () => { const k = key(); return k ? (w().rows[kind]?.[k] ?? null) : null; };
    export const useRows = (kind) => () => w().list[kind] ?? [];
    export const useRowsOf = (kind) => () => w().list[kind] ?? [];
    export const useList = () => () => [];
    export const useListLoaded = () => ({ rows: () => [], loaded: () => true });
    export const usePage = () => () => null;
    export const usePicks = () => () => [];
    export const useReachParents = () => () => [];
    export const the = () => ({ row: (kind, id) => w().rows[kind]?.[id], send: answer, rows: () => [] });
    // What main's app imports of the line since VC-3's base (none of it reached by the lab's parts): stood in, inert.
    export const asked = () => Promise.reject(new Error("no hub"));
    export const editHub = () => ({ why: "no hub" });
    export const hubConfig = () => null;
    export const lineDown = (e) => (e instanceof Error ? e.message : e) === "offline";
    export const lineTakesBytes = () => true;
    export const lineTakesFileBytes = () => true;
    export const pageSecure = () => true;
    export const stopForSignOut = () => ({ name: "", stopped: Promise.resolve() });
    export const trustHubKey = () => {};
    export const useRouteNow = () => {};
    export const useRowsLoaded = () => ({ rows: () => [], loaded: () => (tick(), !w().wait) });
    export const warm = () => {};`,
  route: `
    import { createSignal } from "solid-js";
    export const phone = () => typeof innerWidth === "number" && innerWidth <= 600;
    export const go = (to) => globalThis.__vault.went.push(to);
    export const settingsAt = (...at) => ({ settings: at });
    export const hashOf = () => "#";
    export const openThread = () => {};
    export const drawer = () => null;
    export const reading = () => false;
    // An address that moves (\`__vaultGo\`): the app's own frame closes what floats over the page as it does (kit/frame.ts).
    const [placeNow, setPlaceNow] = createSignal({ project: null, screen: { kind: "none" } }, { ownedWrite: true });
    export const place = placeNow;
    globalThis.__vaultMoved = () => void setPlaceNow({ project: null, screen: { kind: "none" } });
    export const stepInFlight = () => false;
    export const SETTINGS_AREAS = ["general", "notifications", "models", "skills", "integrations", "memory", "vault", "voice", "places", "isolated-vms", "devices", "updates", "projects"];
    export const settingsOfTab = (tab) => ({ settings: [tab] });
    export const goBack = (to) => globalThis.__vault.went.push(to);
    export const back = () => false;
    export const upOf = () => null;
    export const previousPlace = () => null;
    export const nextPlace = () => null;
    export const currentEntryIsJump = () => false;
    export const beforeFlow = () => null;
    export const closeTo = () => {};
    export const replacePlace = () => {};
    export const taskPlace = () => null;
    export const discuss = () => {};
    export const discussBrief = () => {};
    export const onLeave = () => () => {};
    export const onAddressChange = () => () => {};
    // What the app's route module exports besides (nav history, outcomes, the Assistant's tabs): inert in the lab.
    export const ASSISTANT_TABS = ["approved", "lines", "requests"];
    export const USAGE_RANGES = ["24h", "7d", "30d", "90d", "all"];
    export const OTHER_OUTCOME = "other";
    export const marks = { asked: 0, shown: 0, thread: null };
    export const asJump = (p) => p;
    export const beforeLeave = () => () => {};
    export const canGoBack = () => false;
    export const canGoBackHistory = () => false;
    export const canGoForwardHistory = () => false;
    export const depthOf = () => 0;
    export const goForward = () => false;
    export const isAncestor = () => false;
    export const isOtherOutcome = (o) => o === "other";
    export const isTabName = () => false;
    export const leaveCheckInFlight = () => false;
    export const linkMove = () => null;
    export const moved = () => false;
    export const navTransition = () => null;
    export const onNavTransition = () => () => {};
    export const openChat = () => {};
    export const outcomeKey = (o) => String(o ?? "");
    export const parentOf = () => null;
    export const replaceAddress = () => {};
    export const settingsPageOf = () => null;
    export const taskRefPlace = () => null;`,
  model: `
    const w = () => globalThis.__vault;
    export const useModel = () => ({ projects: () => w().projects ?? [], asks: () => [], places: () => [], models: () => [], workspace: () => (globalThis.__vaultTick?.(), w().wait ? undefined : w().workspace), projectOf: () => null, seen: () => 0 });`,
  pictures: `
    export const usePicture = () => () => null;
    export const PICTURE_ACCEPT = "image/png,image/jpeg,image/gif,image/webp";
    export const detectPictureMediaType = () => null;
    export const forgetPictures = () => {};
    export const loadPicture = () => Promise.resolve(null);
    export const awaitPicture = () => () => {};
    export const pictureInMemory = () => null;
    export const picturesOnline = () => true;
    export const prepareIconUpload = () => Promise.reject(new Error("no uploads in the lab"));
    export const seedPicture = () => {};`,
};

/** Every stylesheet the app loads, in its own order (`app-sheets.mjs`), then those of an ask's page and its thread. */
function appCss() {
  const main = appSheetImports();
  const sheets = [...main.matchAll(/^import\s+"(\.\/[^"]+\.css)";/gm)].map((m) => resolve(SRC, m[1]));
  const late = ["design/thread-unified.css", "asks/ask-view.css", "asks/ask-origin.css", "design/asks-focus.css", "design/project-page.css", "design/settings-lineless.css", "design/settings-ends.css", "design/settings-surfaces.css"].map((p) => resolve(SRC, p));
  const last = sheets.filter((p) => p.endsWith("no-focus-outline.css"));
  const all = [...new Set([...sheets.filter((p) => !last.includes(p)), ...late, ...last])];
  return all.map((p) => `import ${JSON.stringify(p)};`).join("\n");
}

function labStubs() {
  return {
    name: "vault-lab-stubs",
    enforce: "pre",
    async resolveId(source, importer, options) {
      if (source === "virtual:vault-lab-css") return "\0vault:css";
      if (!importer || !source.startsWith(".")) return null;
      const r = await this.resolve(source, importer, { ...options, skipSelf: true });
      const path = r?.id?.split("?")[0];
      if (!path?.startsWith(SRC + "/")) return null;
      const key = path.slice(SRC.length + 1).replace(/\.(tsx?|jsx?)$/, "");
      return STUBS[key] !== undefined ? `\0vault:${key}` : null;
    },
    load(id) {
      if (!id.startsWith("\0vault:")) return null;
      const key = id.slice(7);
      return key === "css" ? appCss() : STUBS[key] + inertRest(key, STUBS[key]);
    },
  };
}

/**
 * Every value the real module exports that its stand-in does not, as an inert function (never called by what the lab
 * draws): the app's modules grow exports the lab need not know of, and a module whose import names one missing would
 * stop the lab from loading at all.
 */
function inertRest(key, stub) {
  const file = ["ts", "tsx"].map((x) => resolve(SRC, `${key}.${x}`)).find((f) => existsSync(f));
  if (!file) return "";
  const real = readFileSync(file, "utf8");
  const names = new Set();
  for (const m of real.matchAll(/^export\s+(?:async\s+)?(?:function\*?|const|let|var|class)\s+([A-Za-z_$][\w$]*)/gm)) names.add(m[1]);
  for (const m of real.matchAll(/^export\s*\{([^}]*)\}(?!\s*from)/gm))
    for (const part of m[1].split(",")) {
      const t = part.trim();
      if (!t || t.startsWith("type ")) continue;
      names.add(t.split(/\s+as\s+/).pop().trim());
    }
  const have = new Set([...stub.matchAll(/export\s+(?:const|function|let)\s+([A-Za-z_$][\w$]*)/g)].map((m) => m[1]));
  const missing = [...names].filter((n) => !have.has(n) && n !== "default");
  return missing.length ? `\n${missing.map((n) => `export const ${n} = () => undefined;`).join("\n")}\n` : "";
}

/** The lab's Vite server, served on `port` for a browser. */
export async function vaultLabServer({ port = 0 } = {}) {
  return createServer({
    configFile: false,
    root: APP,
    logLevel: "error",
    appType: "spa",
    resolve: { alias: SYNC_ALIAS },
    server: { port, strictPort: !!port, host: "127.0.0.1", hmr: false, fs: { allow: [resolve(APP, "../..")] } },
    plugins: [labStubs(), solid()],
    css: { postcss: { plugins: [] } },
  });
}
