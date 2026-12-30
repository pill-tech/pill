// The app's pure modules, for tests that need no page: each source compiled
// with the TypeScript the build uses into a scratch folder, its relative
// imports pointed at the compiled files, and imported.

import { existsSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");

/**
 * Imports `src/<path>.ts`, the relative modules it imports and the packages they name (type-only imports are dropped).
 * `stubs` stands code in for an import a module needs no page for (`{ "../ui": "const str = …;" }`): its
 * `import { … } from "<spec>";` (or `import name from`) line.
 */
/** `thread/blocks` reads `startOf` from the sync package: the real one, from its source. */
export const SYNC_FRAMES = { "@pill/sync": 'import { startOf } from "../../../sync/src/frames";' };

/**
 * `model` for its plain functions: stand-ins for the imports that need a page (its rows, pictures, timers, and the
 * review queue, which reads the route and so `location` and `window` as it loads). Spread it and override one to vary it.
 */
export const MODEL_STUBS = {
  "./pictures": "const warmPicture = () => {};",
  "./sync": "const status = () => null, useRow = () => () => undefined, useRows = () => () => [], useRowsIn = () => ({ rows: () => [], loaded: () => true }), useRowsOf = () => () => [];",
  "./ui": "const str = (v) => (typeof v === 'string' ? v : '');",
  "./shell/grouping": "const snoozedUntil = () => 0;",
  "./shell/wake": "const wakeAt = () => {}, wakeNow = () => 0;",
  "./seen": "const makeSeen = () => ({});",
  "./asks/reviewQueue": "const reviewQueueHasActed = () => false, syncReviewQueueRejoin = () => {};",
  "./asks/reviewQueuePalette": "const registerQuickReviewPaletteCommand = () => () => {};",
  "./settings/integrations/rows": "const integrationRows = () => ({ requests: () => [] });",
  "./settings/vaultLock": "const vaultLockFrom = () => () => {};",
};

/**
 * `features` for a module under `settings/integrations`: whether the hub said a part, read off the `status` its own
 * `../../sync` stand-in has (none there: no part is on). `features.test.mjs` holds the real one.
 */
export const FEATURES_STUB = { "../../features": "const hasFeature = (id) => typeof status === 'function' && status()?.features?.includes('feat:' + id) === true;" };

/**
 * The app's language with no page (`i18n/store.ts` keeps it on the device, by the hub, in signals): what `i18n/current.ts`
 * reads, English until a test says another (`localeReadBy`). What a hub says of it before any pairing goes to `__unpaired`.
 */
const LOCALE_STORE = 'export { localeNow as activeLocale } from "./current"; export const offerUnpaired = (offered) => void globalThis.__unpaired?.push(offered);';

export async function load(path, stubs = {}) {
  return (await loadMany([path], stubs))[0];
}

/** As `load`, several modules compiled together: one copy of each module they share (its state seen by all). `head`: code
 *  put first in every one (globals of their own, say). */
export async function loadMany(paths, stubs = {}, head = "") {
  const out = mkdtempSync(join(tmpdir(), "pill-app-units-"));
  const done = new Set();
  const compile = (rel) => {
    if (done.has(rel)) return;
    done.add(rel);
    // A `.tsx` module (no `.ts` of that name) for its plain functions alone: its JSX compiles to a call that throws, so
    // a component is never drawn here.
    const tsx = !existsSync(resolve(SRC, `${rel}.ts`)) && existsSync(resolve(SRC, `${rel}.tsx`));
    let text = rel === "i18n/store" ? LOCALE_STORE : readFileSync(resolve(SRC, `${rel}.${tsx ? "tsx" : "ts"}`), "utf8");
    // A stylesheet a module pulls in (`import "./x.css";`) means nothing with no page.
    text = text.replace(/^import\s+"[^"]+\.css";[ \t]*$/gm, "");
    for (const [spec, code] of Object.entries(stubs)) text = text.replace(new RegExp(`import\\s*(?:\\{[^}]*\\}|\\w+)\\s*from\\s*"${spec.replace(/[.*+?^${}()|[\]\\/]/g, "\\$&")}";`), code);
    const jsx = tsx ? { jsx: ts.JsxEmit.React, jsxFactory: "__jsx", jsxFragmentFactory: "__jsx" } : {};
    let js = ts.transpileModule(text, { fileName: `${rel}.${tsx ? "tsx" : "ts"}`, compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, verbatimModuleSyntax: false, ...jsx } }).outputText;
    if (head) js = `${head}\n${js}`;
    if (tsx) js = `const __jsx = () => { throw new Error("a component is not drawn in a unit test"); };\n${js}`;
    // A module imported for what it does alone (a namespace's English words, `import "../i18n/catalogs/en/shell";`) is
    // brought as a named one is; one of the sync package's by its own name (`@pill/sync/uiPrefs`) from its source.
    const fixed = js.replace(/(from\s+|^import\s+)"(\.\.?\/[^"]+|@pill\/sync\/[^"]+)"/gm, (_, how, spec) => {
      // A module of the sync package names its neighbours as `./frames.js`: the source is `frames.ts`.
      const next = spec.startsWith("@pill/sync/") ? `../../sync/src/${spec.slice(11)}` : join(dirname(rel), spec.replace(/\.js$/, ""));
      compile(next);
      return `${how}"./${next.replaceAll("/", "__")}.mjs"`;
    });
    // A package (solid-js, say) is the one the app has, found from here.
    const packaged = fixed.replace(/from\s+"([^."/][^"]*)"/g, (_, spec) => `from "${import.meta.resolve(spec)}"`);
    writeFileSync(join(out, `${rel.replaceAll("/", "__")}.mjs`), packaged);
  };
  for (const path of paths) compile(path);
  return Promise.all(paths.map((path) => import(pathToFileURL(join(out, `${path.replaceAll("/", "__")}.mjs`)).href)));
}
