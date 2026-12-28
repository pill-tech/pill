import solid from "@solidjs/vite-plugin";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { readFile, readdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { brotliCompress, constants as zlib } from "node:zlib";
import { defineConfig, searchForWorkspaceRoot } from "vite";
import type { Plugin } from "vite";
import MagicString from "magic-string";
import { licenseIndex } from "./tools/license-index.mjs";
import { pillAppearance } from "./tools/postcss-appearance.mjs";
import { cascade, cascadeInDev, codeSplitting, quietSync } from "./chunks.ts";

/** What a build says it was built from: a full commit, and whether `pill/client` or `pill/docs` differed from it. */
export type Stamp = { commit: string | null; dirty: boolean | null };

/** A commit as git names it in full. */
const COMMIT = /^[0-9a-f]{40}$/;

/**
 * What this build was built from. A checkout says it itself, and nothing else is asked. Where there is no repository
 * (a Boat sandbox is sent the tree without `.git`), the machine that sent it says it: `PILL_BUILD_COMMIT`, a full
 * commit, and `PILL_BUILD_DIRTY`, `true` or `false`. Anything else is not taken: no commit, or a commit and no word on
 * its changes, which `pill/scripts/deploy-app-pages.py` refuses for production either way. `git` runs git here and
 * answers null where it can't; `warn` hears what was set and not taken.
 */
export function stampOf(git: (...args: string[]) => string | null, env: Record<string, string | undefined>, warn: (why: string) => void = () => {}): Stamp {
  const said = env.PILL_BUILD_COMMIT?.trim();
  const commit = git("rev-parse", "HEAD");
  if (commit !== null) {
    if (said && said !== commit) warn(`PILL_BUILD_COMMIT (${said}) ignored: this checkout is at ${commit}`);
    const changed = git("status", "--porcelain", "--untracked-files=all", "--", ":/pill/client", ":/pill/docs");
    return { commit, dirty: changed === null ? null : changed !== "" };
  }
  if (!said) return { commit: null, dirty: null };
  if (!COMMIT.test(said)) {
    warn("PILL_BUILD_COMMIT ignored: not a full commit (40 lowercase hex)");
    return { commit: null, dirty: null };
  }
  const state = env.PILL_BUILD_DIRTY?.trim();
  const dirty = state === "false" ? false : state === "true" ? true : null;
  if (dirty === null) warn("PILL_BUILD_DIRTY is not true or false: the build does not say whether it differed from its commit");
  return { commit: said, dirty };
}

/**
 * `pill-build.json` beside the build: the commit it was built from and whether the sources it holds (`pill/client`,
 * and `pill/docs`, which it bundles) differed from that commit (`stampOf`). `pill/scripts/deploy-app-pages.py`
 * publishes to production only a build of the commit checked out, clean. Both are null where nothing can say. And
 * `app_version`, the version the bundle is built as (`APP_VERSION`, empty when none): a release checks it is the one
 * its hub says (`pill/scripts/pill-redpill-release`).
 */
export function buildStamp(): Plugin {
  const git = (...args: string[]): string | null => {
    try {
      return execFileSync("git", ["-C", fileURLToPath(new URL(".", import.meta.url)), ...args], { encoding: "utf8", stdio: ["ignore", "pipe", "ignore"] }).trim();
    } catch {
      return null;
    }
  };
  return {
    name: "pill-build-stamp",
    apply: "build",
    generateBundle() {
      const stamp = { ...stampOf(git, process.env, (why) => this.warn(why)), app_version: APP_VERSION };
      this.emitFile({ type: "asset", fileName: "pill-build.json", source: `${JSON.stringify(stamp)}\n` });
    },
  };
}

/**
 * The app version this bundle is built as, when the build names one (the same `PILL_APP_VERSION` its hub is started
 * with): a cached bundle then sees at once that the hub serves a newer app. Empty otherwise, and the first welcome's
 * version is the session's.
 */
const APP_VERSION = process.env.PILL_APP_VERSION?.trim() ?? "";

/** The release tracks whose notes the app carries. */
export const WHATS_NEW_CHANNELS = ["stable", "redpill"] as const;

/**
 * A track's notes as the app carries them: `pill/changelog/<channel>.json` checked as JSON and kept as written, or an
 * empty feed of that track when the file is not there. A file that does not read fails the build.
 */
export function whatsNewAsset(channel: string, read: (channel: string) => string | null): string {
  const text = read(channel);
  if (text === null) return `${JSON.stringify({ schema: 1, channel, releases: [] })}\n`;
  const feed = JSON.parse(text) as { schema?: unknown; channel?: unknown; releases?: unknown };
  if (feed?.schema !== 1 || feed.channel !== channel || !Array.isArray(feed.releases)) throw new Error(`pill/changelog/${channel}.json is not a schema 1 ${channel} feed`);
  return text.endsWith("\n") ? text : `${text}\n`;
}

/**
 * `whats-new-<channel>.json` beside the build, from `pill/changelog/<channel>.json`: the notes of each track, so a
 * hub with no network still serves them (`<app_dir>/whats-new-<channel>.json`) and the app can show them offline.
 */
function whatsNewFeeds(): Plugin {
  const read = (channel: string): string | null => {
    const at = fileURLToPath(new URL(`../../changelog/${channel}.json`, import.meta.url));
    return existsSync(at) ? readFileSync(at, "utf8") : null;
  };
  return {
    name: "pill-whats-new-feeds",
    // The dev server serves them too, at the same names.
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const m = /^\/whats-new-(stable|redpill)\.json(?:\?.*)?$/.exec(req.url ?? "");
        if (!m) return next();
        res.setHeader("content-type", "application/json");
        res.setHeader("cache-control", "no-store");
        res.end(whatsNewAsset(m[1]!, read));
      });
    },
    generateBundle() {
      for (const channel of WHATS_NEW_CHANNELS) {
        let source: string;
        try {
          source = whatsNewAsset(channel, read);
        } catch (e) {
          return this.error(e instanceof Error ? e.message : String(e));
        }
        if (read(channel) === null) this.warn(`pill/changelog/${channel}.json is missing: whats-new-${channel}.json is an empty feed`);
        this.emitFile({ type: "asset", fileName: `whats-new-${channel}.json`, source });
      }
    },
  };
}

/**
 * The hashed files a hub sends brotli'd when a browser asks for it (`pill/crates/hub/src/front.rs`): text,
 * WebAssembly and raw TrueType fonts (the office viewer needs some `.ttf` byte for byte); never a source map, or a
 * `.woff2`, which is compressed already.
 */
export const BROTLI_FILE = /\.(?:js|mjs|css|svg|json|wasm|ttf)$/;

/**
 * What a file is brotli'd to beside it, or null when that is no smaller. Brotli's best (quality 11): it is done once,
 * at build time, so the hub never compresses a hashed asset for a browser that takes brotli.
 */
export async function brotliOf(bytes: Uint8Array): Promise<Buffer | null> {
  const packed = await promisify(brotliCompress)(bytes, { params: { [zlib.BROTLI_PARAM_QUALITY]: 11, [zlib.BROTLI_PARAM_SIZE_HINT]: bytes.length } });
  return packed.length < bytes.length ? packed : null;
}

/**
 * Vite 8 / Rolldown writes random per-build `ROLLDOWN_FILE_URL_<token>` placeholders inside `sourcesContent` of
 * generated `.map` files (the `.js` outputs resolve them deterministically, leaving only the source map
 * non-reproducible across rebuilds). Replace each unique token in order of appearance with a deterministic index
 * (`ROLLDOWN_FILE_URL_0`, `_1`, ...).
 */
const ROLLDOWN_FILE_URL_RE = /\bROLLDOWN_FILE_URL_[A-Za-z0-9_$]+\b/g;

export function normalizeSourceMap(raw: string): string {
  if (!raw.includes("ROLLDOWN_FILE_URL_")) return raw;
  const map = JSON.parse(raw) as { sourcesContent?: unknown };
  if (!Array.isArray(map.sourcesContent)) return raw;
  const seen = new Map<string, string>();
  let changed = false;
  map.sourcesContent = map.sourcesContent.map((entry) => {
    if (typeof entry !== "string" || !entry.includes("ROLLDOWN_FILE_URL_")) return entry;
    return entry.replace(ROLLDOWN_FILE_URL_RE, (tok) => {
      let rep = seen.get(tok);
      if (!rep) {
        rep = `ROLLDOWN_FILE_URL_${seen.size}`;
        seen.set(tok, rep);
      }
      if (rep !== tok) changed = true;
      return rep;
    });
  });
  if (!changed) return raw;
  const out = JSON.stringify(map);
  return raw.endsWith("\n") ? `${out}\n` : out;
}

/**
 * Strip per-build random Rolldown placeholder tokens out of emitted `.map` files under `dist/` once the build (and
 * its worker bundles) have written them, so two independent builds produce identical bytes.
 */
function normalizeSourceMaps(): Plugin {
  const walk = async (dir: string): Promise<string[]> => {
    if (!existsSync(dir)) return [];
    const out: string[] = [];
    for (const entry of await readdir(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name);
      if (entry.isDirectory()) out.push(...(await walk(full)));
      else if (entry.isFile() && entry.name.endsWith(".map")) out.push(full);
    }
    return out;
  };
  return {
    name: "pill-normalize-sourcemaps",
    apply: "build",
    writeBundle: {
      order: "post",
      async handler(options) {
        const root = options.dir ?? fileURLToPath(new URL("./dist", import.meta.url));
        const files = await walk(root);
        await Promise.all(
          files.map(async (at) => {
            const raw = await readFile(at, "utf8");
            const next = normalizeSourceMap(raw);
            if (next !== raw) await writeFile(at, next, "utf8");
          }),
        );
      },
    },
  };
}

/**
 * `<name>.br` beside every hashed text file under `assets/` once the build has written it, for the hub to send a
 * browser that names `br` (a fifth or so smaller than gzip for the app's scripts and styles). The bytes on disk, so
 * whatever a later plugin did to a chunk is what is compressed. A file brotli cannot shrink gets none, and the hub
 * gzips it as before.
 */
function brotliAssets(): Plugin {
  return {
    name: "pill-brotli-assets",
    apply: "build",
    writeBundle: {
      order: "post",
      async handler(options) {
        const dir = join(options.dir ?? fileURLToPath(new URL("./dist", import.meta.url)), "assets");
        const names = existsSync(dir) ? (await readdir(dir)).filter((n) => BROTLI_FILE.test(n)) : [];
        await Promise.all(
          names.map(async (name) => {
            const packed = await brotliOf(await readFile(join(dir, name)));
            if (packed) await writeFile(join(dir, `${name}.br`), packed);
          }),
        );
      },
    },
  };
}

/**
 * `@pill/sync` is the sync package's source; `@pill/sync/<module>` one module of it alone (the secret form's bundle,
 * `vite.secrets.config.ts`, takes `vault` and `secretIntake` and nothing else of the package).
 */
export const SYNC_ALIAS = [
  { find: /^@pill\/sync\/(.+)$/, replacement: `${fileURLToPath(new URL("../sync/src/", import.meta.url))}$1.ts` },
  { find: /^@pill\/sync$/, replacement: fileURLToPath(new URL("../sync/src/index.ts", import.meta.url)) },
];

/** `r.toString=i;`, as a minifier writes it: a name `Object.prototype` holds, assigned as a statement of its own. */
const HELD_NAME = /(?<=[;{}])([\w$]+)\.(constructor|toString|toLocaleString|valueOf|hasOwnProperty|isPrototypeOf|propertyIsEnumerable)=([\w$]+)(?=[;}])/g;

/**
 * `code` with each such assignment made a property of the object's own, which a frozen `Object.prototype` allows, or null
 * where it has none. The object and the value stay where they were, so the source map places both exactly.
 */
export function ownNamesIn(code: string): MagicString | null {
  let out: MagicString | null = null;
  for (const m of code.matchAll(HELD_NAME)) {
    const [whole, object, name, value] = m as unknown as [string, string, string, string];
    const end = m.index + whole.length;
    out ??= new MagicString(code);
    out.appendLeft(m.index, "Object.defineProperty(");
    out.update(m.index + object.length, end - value.length, `,"${name}",{value:`);
    out.appendRight(end, ",writable:!0,enumerable:!0,configurable:!0})");
  }
  return out;
}

export const ownNames = (code: string): string => ownNamesIn(code)?.toString() ?? code;

/**
 * xterm.js and its WebGL addon assign `toString` on a plain object as they load (their `KeyCodeUtils`). The desktop app
 * freezes `Object.prototype` (pill/desktop/tauri.conf.json `freezePrototype`), where that throws and the Terminal never
 * opens. `test/freeze-prototype-chunks.test.mjs` loads every chunk so.
 */
function frozenPrototype(): Plugin {
  return {
    name: "pill-frozen-prototype",
    apply: "build",
    transform: {
      filter: { id: /[\\/]node_modules[\\/]@xterm[\\/].+\.m?js$/ },
      handler(code, id) {
        const next = ownNamesIn(code);
        // Column by column: each of these files is one long line.
        return next && { code: next.toString(), map: next.generateMap({ hires: true, source: id, includeContent: true }) };
      },
    },
  };
}

/** `H.valueOf=function(){…}`: such a name assigned on anything named plainly (`a`, `a.prototype`), whatever its value. */
const HELD_TARGET = /(?<![\w$.\])])((?:[\w$]+\.)*[\w$]+)\.(constructor|toString|toLocaleString|valueOf|hasOwnProperty|isPrototypeOf|propertyIsEnumerable)=(?![=>])/g;

/** `Object.assign`, called or handed on: it assigns too, whatever names its sources carry. */
const ASSIGN = /(?<![\w$.])Object\.assign(?![\w$])/g;

/**
 * `pillOwnName` gives `o` a `k` of its own, with what it reads now, unless it has one, and answers `k`. `pillAssign` is
 * `Object.assign`, a source that carries a held name copied key by key, in the same order.
 */
const OWN_HELPERS =
  "const pillOwnName=(o,k)=>(Object.hasOwn(o,k)||Object.defineProperty(o,k,{value:o[k],writable:!0,enumerable:!0,configurable:!0}),k);" +
  'const pillHeld=["constructor","toString","toLocaleString","valueOf","hasOwnProperty","isPrototypeOf","propertyIsEnumerable"];' +
  "const pillAssign=(o,...from)=>{o=Object.assign(o);const has=Object.prototype.propertyIsEnumerable;" +
  "for(const s of from)if(s!=null&&pillHeld.some(k=>has.call(s,k))){for(const k of Reflect.ownKeys(s))if(has.call(s,k))o[pillHeld.includes(k)?pillOwnName(o,k):k]=s[k]}else Object.assign(o,s);return o};";

/**
 * `script` (a classic one) with each such name made the object's own just before it is assigned, so the assignment is
 * made as written where `Object.prototype` is frozen, and does the same where it is not (but for an object that inherits
 * a setter for the name: it gets a property of its own, and the setter is not called). A value may be a whole function,
 * whose end no pattern finds, so only the name's place is rewritten: `H[pillOwnName(H,"valueOf")]=function…`.
 * `ownTargets`, `frozenMermaid` and the own-property helpers they inject are, to the extent they modify elkjs, offered
 * under EPL-2.0 as well as MIT (THIRD_PARTY_NOTICES.md).
 */
export function ownTargets(script: string): string {
  const next = script.replace(HELD_TARGET, '$1[pillOwnName($1,"$2")]=').replace(ASSIGN, "pillAssign");
  if (next === script) return script;
  // After the directive, which counts only as a script's first statement.
  const strict = /^\s*(["'])use strict\1;/.exec(next)?.[0] ?? "";
  return `${strict}${OWN_HELPERS}${next.slice(strict.length)}`;
}

/**
 * Mermaid's bundle, taken as text (`src/wiki/mermaidScript.ts`) and run in the diagram frame. WebView2 runs the desktop
 * app's `freezePrototype` in every frame, not the page's alone, and there Mermaid's own libraries threw: dayjs, d3 and
 * js-yaml as they loaded, so no diagram was drawn on Windows, and cytoscape as it drew a mindmap. Before Vite's own
 * `?raw`, so the text is still a script. `test/freeze-prototype-chunks.test.mjs` draws every kind of diagram so.
 * THIRD_PARTY_NOTICES.md says what this changes, elkjs (EPL-2.0) by its two places: keep it true.
 */
function frozenMermaid(): Plugin {
  return {
    name: "pill-frozen-mermaid",
    apply: "build",
    enforce: "pre",
    load: {
      filter: { id: /[\\/]node_modules[\\/]mermaid[\\/]dist[\\/]mermaid\.min\.js\?raw$/ },
      async handler(id) {
        return `export default ${JSON.stringify(ownTargets(await readFile(id.slice(0, -"?raw".length), "utf8")))};`;
      },
    },
  };
}

export default defineConfig({
  plugins: [cascade(), cascadeInDev(), quietSync(), solid(), frozenPrototype(), frozenMermaid(), buildStamp(), whatsNewFeeds(), normalizeSourceMaps(), brotliAssets()],
  // `__PILL_LICENSES__`: every text in public/licenses, for Open Source Licenses (src/settings/licenses/catalog.ts).
  define: { __PILL_APP_VERSION__: JSON.stringify(APP_VERSION), __PILL_LICENSES__: JSON.stringify(licenseIndex(fileURLToPath(new URL("public/licenses", import.meta.url)))) },
  resolve: { alias: SYNC_ALIAS },
  optimizeDeps: { exclude: ["@ui-sdk/core"] },
  worker: { format: "es" },
  // The app's sheets follow the member's text size and motion (wiki design/appearance-and-theming): said once, there.
  css: { postcss: { plugins: [pillAppearance()] } },
  // A capsule's pictures (craft/art) are fetched when one is drawn, never carried by everyone in the script.
  // Its files, scripts and stylesheets both, are chunks.ts's to say.
  build: { target: "es2022", sourcemap: true, assetsInlineLimit: (file) => (/[\\/]craft[\\/]art[\\/]/.test(file) ? false : undefined), rolldownOptions: { output: { codeSplitting } } },
  // The dev server may read the sync package and the docs it serves as downloads (the sandbox plugin spec, `?raw`).
  server: { host: "127.0.0.1", fs: { allow: [searchForWorkspaceRoot(process.cwd()), fileURLToPath(new URL("../sync", import.meta.url)), fileURLToPath(new URL("../../docs", import.meta.url))] } },
});
