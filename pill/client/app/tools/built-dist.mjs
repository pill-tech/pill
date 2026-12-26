#!/usr/bin/env node
// Whether dist/ is the build of the sources here, so `npm run test:built`
// builds only when it is not. `npm run build` keeps a key of what it built
// from (its `prebuild` and `postbuild`), beside node_modules and never in
// dist/, which ships. Every file is read: a modification time would miss a
// source copied in with an old one.
//
//   node tools/built-dist.mjs           build (npm run build) unless dist/ is of these sources
//   node tools/built-dist.mjs --begin   a build starts: forget the last one, key the sources
//   node tools/built-dist.mjs --vite    the build itself: vite build, with what `npm run build -- ...` was given
//   node tools/built-dist.mjs --end     it ended: keep the key, if it wrote dist/ and the sources are still the same
//
// Only what the build reads counts, not the commit pill-build.json names.
// A build given arguments of its own is never kept: `--mode test` leaves code
// in that no other build has. Only the build step is told of them (npm hands
// `prebuild` and `postbuild` none), so it notes them.
// --begin and --end never fail a build: with no key, the next check builds.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { constants } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { runDirectly } from "./run-directly.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");

/** What the build reads, from the app's folder: its own files, the sync package, the docs it bundles, both tracks' notes. Its `.env*` files too (`sourceKey`). */
export const INPUTS = [
  "index.html", "package.json", "package-lock.json", "tsconfig.json", "vite.config.ts", "src", "public", "tools/gen-integrations-roster.mjs",
  "node_modules/.package-lock.json", "../sync/package.json", "../sync/package-lock.json", "../sync/tsconfig.json",
  "../sync/node_modules/.package-lock.json", "../sync/src", "../../docs", "../../changelog", "../../plugins/integrations",
];

function* filesUnder(root, rel) {
  const stat = statSync(join(root, rel), { throwIfNoEntry: false });
  if (!stat) return;
  if (!stat.isDirectory()) return void (yield rel);
  for (const name of readdirSync(join(root, rel)).sort()) yield* filesUnder(root, `${rel}/${name}`);
}

/** The sources' key: every input file's path and bytes, the version the build is stamped as, and the NODE_ENV and VITE_* it is built under. */
export function sourceKey(app = APP, env = process.env) {
  const hash = createHash("sha256");
  const add = (text) => hash.update(`${Buffer.byteLength(text)}:`).update(text);
  add(env.PILL_APP_VERSION?.trim() ?? "");
  add(env.NODE_ENV ?? "");
  // Vite puts these in the bundle. One set empty is not one unset: it stands over the same name in a .env file.
  for (const name of Object.keys(env).filter((n) => n.startsWith("VITE_")).sort()) add(`${name}=${env[name]}`);
  const dotenv = readdirSync(app).filter((name) => name.startsWith(".env")).sort();
  for (const input of [...INPUTS, ...dotenv]) {
    for (const file of filesUnder(app, input)) {
      add(file);
      add(readFileSync(join(app, file)));
    }
  }
  return hash.digest("hex");
}

/** When dist/index.html was last written, to the nanosecond, or null with none. */
const written = (app) => statSync(join(app, "dist/index.html"), { bigint: true, throwIfNoEntry: false })?.mtimeNs.toString() ?? null;

/** dist/ as it stands: its index.html and every file's name and size. Null with no dist/index.html. */
export function distKey(app = APP) {
  const dist = join(app, "dist");
  if (!statSync(join(dist, "index.html"), { throwIfNoEntry: false })) return null;
  const hash = createHash("sha256").update(readFileSync(join(dist, "index.html")));
  for (const file of filesUnder(dist, ".")) hash.update(`\0${file}\0${statSync(join(dist, file)).size}`);
  return hash.digest("hex");
}

const record = (app) => join(app, "node_modules/.cache/pill-built-dist.json");

function kept(app) {
  try {
    return JSON.parse(readFileSync(record(app), "utf8"));
  } catch {
    return {};
  }
}

function keep(app, row) {
  mkdirSync(dirname(record(app)), { recursive: true });
  writeFileSync(record(app), `${JSON.stringify(row)}\n`);
}

export function begin(app = APP, env = process.env) {
  rmSync(record(app), { force: true });
  keep(app, { building: sourceKey(app, env), before: written(app) });
}

/** Notes what vite was given beside `build`, for `end`. */
export function given(args, app = APP) {
  if (args.length) keep(app, { ...kept(app), args });
}

/** Keeps the key, or says why not: this build wrote no dist/ (`--outDir` elsewhere), had arguments of its own, or a source changed as it built. */
export function end(app = APP, env = process.env) {
  const source = sourceKey(app, env);
  const dist = distKey(app);
  const { building, before, args } = kept(app);
  let why = null;
  if (building === undefined) why = "no build was begun";
  // Against its own time before the build, never the clock's: a file system's may run a little behind.
  else if (dist === null || written(app) === before) why = "the build did not write dist/";
  else if (args) why = `it was built with ${args.join(" ")}`;
  else if (building !== source) why = "a source changed while it built";
  if (why === null) keep(app, { source, dist });
  else rmSync(record(app), { force: true });
  return why;
}

/** Why dist/ cannot be taken as the build of these sources, or null when it can. */
export function stale(app = APP, env = process.env) {
  const dist = distKey(app);
  if (dist === null) return "there is no dist/index.html";
  const row = kept(app);
  if (!row.source || !row.dist) return "no finished build is on record";
  if (row.dist !== dist) return "dist/ is not what the last build left";
  if (row.source !== sourceKey(app, env)) return "the sources changed since it was built";
  return null;
}

if (runDirectly(import.meta.url)) {
  const [flag, ...more] = process.argv.slice(2);
  if (flag !== "--vite" && (more.length || (flag && flag !== "--begin" && flag !== "--end"))) {
    console.error("usage: node tools/built-dist.mjs [--begin|--vite [vite build's arguments]|--end]");
    process.exit(2);
  }
  if (flag === "--vite") {
    // Unlike the other two, this fails the build: unnoted, a build of another mode would be taken for this one.
    given(more);
    const { status, signal } = spawnSync(process.execPath, [join(APP, "node_modules/vite/bin/vite.js"), "build", ...more], { cwd: APP, stdio: "inherit" });
    // Killed (out of memory, say) is told from failed, as a shell does: the merge train blames no branch for 128 or more.
    if (signal) console.error(`built-dist: vite build was killed (${signal})`);
    process.exit(status ?? (signal ? 128 + (constants.signals[signal] ?? 0) : 1));
  }
  if (flag) {
    try {
      if (flag === "--begin") begin();
      else {
        const why = end();
        if (why !== null) console.error(`built-dist: ${why}; test:built will build again`);
      }
    } catch (e) {
      console.error(`built-dist: ${e.message}; test:built will build again`);
    }
  } else {
    const why = stale();
    if (why === null) console.log("built-dist: dist/ is the build of these sources");
    else {
      console.log(`built-dist: ${why}: building`);
      process.exit(spawnSync("npm", ["run", "build"], { cwd: APP, stdio: "inherit" }).status ?? 1);
    }
  }
}
