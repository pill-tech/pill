#!/usr/bin/env node
// Which changes make a release run the integration connect matrix
// (scripts/release-connect-matrix-gate.sh). A change to a built-in's
// manifest, the hub's or node's integration code, the integrations wire model,
// a hosted server's sign-in, the plugin installer, Pill's own helper programs,
// the record's integration rows, the way in, Settings → Integrations (and its
// styles), or the gate's own harness runs it; anything else (docs, styles
// elsewhere, other crates) skips it.
//
// Paths are from the repository's root (`git diff --name-only`), e.g.
// `pill/crates/hub/src/integrations.rs`; a path from the inner `pill/` folder
// (`crates/hub/src/integrations.rs`) is read as under it. A trigger matches
// itself, anything under it (`…/integrations/x.rs`) and a file of its name
// (`…/integrations.rs`, `…/Integrations.tsx`): case does not matter. A
// `git diff --name-status` line counts by its paths (both, for a rename).
//
//   node pill/e2e/lib/integration-matrix/gate-paths.mjs \
//     [--changed-paths BASE..HEAD [--repo DIR]] [--files a,b] [--stdin] [--force] [--force-full] \
//     [--track redpill|stable]
//
// `--track`: the release track the hubs are on, whose hidden built-ins are not offered (redpill unless told).
//
// Prints the decision as one JSON line: { run, reason, files, matched, scope,
// slugs, scope_reason, confinement }. `scope` is `none` (a skip), `full` (every visible
// built-in) or `manifests`: every change is inside the folders of built-ins
// that are still here and offered, or changes none of them (INERT), so the
// matrix need try only those and the ones that sign in with them, or that they
// sign in with (`slugs`). Anything else is `full`: shared
// code beside a manifest, a file at the manifests' root, a built-in removed,
// renamed, held back or unknown, a path that cannot be read plainly, --force
// and --force-full. `confinement` lists the changed files that confine a run on the
// node, which only a Mac's Seatbelt smoke proves there.
// Exits 0 on a decision (run or skip), 2 on a bad call.

import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { heldBack, trackOf } from "./catalog.mjs";

/** The built-ins' manifests in this checkout, the ones the matrix would run. */
const PLUGINS = fileURLToPath(new URL("../../../plugins/integrations", import.meta.url));

/** The trigger paths, from the repository's root. */
export const TRIGGER_PATHS = Object.freeze([
  "pill/plugins/integrations",
  "pill/crates/hub/src/integrations",
  "pill/crates/hub/src/way_in.rs",
  "pill/crates/node/src/integrations",
  // What holds a call from elsewhere: the Seatbelt and Landlock rules, and its network.
  "pill/crates/node/src/integration_egress",
  "pill/crates/plugin/src/integration",
  "pill/crates/plugin/src/installer",
  // The node's BUILT_IN_HELPERS, each by name: the channels' programs beside them (pill-telegram, …) go with the hub,
  // and neither tier runs one.
  "pill/crates/plugin/src/bin/pill-dropbox-sign.rs",
  "pill/crates/plugin/src/bin/pill-quickbooks.rs",
  "pill/crates/plugin/src/bin/pill-zoho-cliq.rs",
  // What hands a config its secret (`{{secret_env_helper}}`), beside the node too.
  "pill/crates/node/src/bin/pill-printenv.rs",
  "pill/crates/record/src/reduce/integrations",
  "pill/client/app/src/settings/integrations",
  // The integrations wire model: the commands Tier 1 drives, the rows both tiers read.
  "pill/crates/proto/src/integrations.rs",
  "pill/crates/proto/src/integrations_exec.rs",
  // What each release track offers: a sign-in moved to another track is tried there (`trackFeatures`).
  "pill/crates/proto/src/features.rs",
  // A hosted server's sign-in from Settings → Integrations, and each check's result.
  "pill/crates/hub/src/remote_mcp_oauth.rs",
  // Every `.um-int-*` element Tier 2 measures.
  "pill/client/app/src/design/integrations.css",
  // The gate's own harness: a change to it is proved by running it.
  "pill/e2e/integration-connect-matrix.mjs",
  "pill/e2e/integration-connect-ui-matrix.mjs",
  "pill/e2e/lib/integration-matrix",
  "pill/e2e/scripts/release-connect-matrix-gate.sh",
  "pill/scripts/release-connect-gate.sh",
  "pill/e2e/scripts/seatbelt-smoke.sh",
  "pill/e2e/scripts/integration-matrix-macos.sh",
  "pill/client/app/test/integrations-live-node.mjs",
]);

/** What holds a call from elsewhere on the node, which only the Seatbelt smoke proves on a Mac: its rules, and ImageMagick's policy. */
const CONFINEMENT = /^pill\/crates\/node\/src\/(integration_egress([./]|$)|integrations\/imagemagick)/i;

/** A `git diff --name-status` line's status: `M`, `A`, `R100`, `C075`, … and its tab. */
const NAME_STATUS = /^[ACDMRTUX]\d*\t/;

export const SKIP_MESSAGE = "skip: no integration/auth/setup-sheet/node-runner changes";

/**
 * What may change beside a manifest and leave the run to that manifest: these documents, and the release notes (which
 * the app shows, the same whichever built-in is open). An allowlist, so a path nobody thought of runs every built-in.
 * Never all of `docs/`: `docs/plugins/` and the sandbox plugin spec are compiled into the programs and the app.
 */
export const INERT = Object.freeze([/^pill\/docs\/(architecture|licenses|reproducible-builds|sessions-format)\.md$/, /^pill\/changelog\/(redpill|stable)\.json$/, /^pill\/[^/]+\.md$/]);

/** The built-ins the matrix tries: a manifest in `dir`, and not held back by the hub. */
export function visibleBuiltIns(dir = PLUGINS, held = heldBack()) {
  return new Set(readdirSync(dir).filter((id) => existsSync(join(dir, id, "pill-plugin.json")) && !held.has(id)));
}

/** Every `requires_integrations` in a manifest, wherever it is: its way in's, or one of several ways'. */
function requiredIn(o, out = []) {
  if (!o || typeof o !== "object") return out;
  for (const [k, v] of Object.entries(o)) {
    if (k !== "requires_integrations") requiredIn(v, out);
    else if (Array.isArray(v) && v.every((id) => typeof id === "string")) out.push(...v);
    else throw new Error("requires_integrations is not a list of ids");
  }
  return out;
}

/**
 * The built-ins here as a change is scoped by: `{ visible, beside }`, `beside` each one's neighbours: those it signs in
 * with (`requires_integrations`) and those that sign in with it (whose setup installs it, and which its own page
 * names). Throws where any manifest cannot be read, or names one that is not here: then nothing says what a change
 * reaches.
 */
export function builtInCatalog(dir = PLUGINS, held = heldBack()) {
  const slugOf = new Map();
  const needs = new Map();
  for (const slug of readdirSync(dir)) {
    const file = join(dir, slug, "pill-plugin.json");
    if (!existsSync(file)) continue;
    let m;
    try {
      m = JSON.parse(readFileSync(file, "utf8"));
      if (typeof m?.id !== "string") throw new Error("it has no id");
      needs.set(slug, requiredIn(m));
    } catch (e) {
      throw new Error(`${slug}'s manifest could not be read: ${e.message}`);
    }
    slugOf.set(slug, slug).set(m.id, slug);
  }
  const beside = new Map([...needs.keys()].map((slug) => [slug, new Set()]));
  for (const [slug, ids] of needs) {
    for (const id of ids) {
      const other = slugOf.get(id);
      if (!other) throw new Error(`${slug} requires ${id}, which is not here`);
      beside.get(slug).add(other);
      beside.get(other).add(slug);
    }
  }
  return { visible: visibleBuiltIns(dir, held), beside };
}

/** A path as the repository's root names it: forward slashes, no `./`, under `pill/`. */
export function normalizePath(p) {
  let s = String(p ?? "").trim().replace(/\\/g, "/");
  // A `git diff --name-status` line keeps only its (last: a rename's new) path; a quoted one, what is inside.
  if (NAME_STATUS.test(s)) s = s.replace(NAME_STATUS, "").split("\t").at(-1).trim();
  s = s.replace(/^"(.*)"$/, "$1");
  while (s.startsWith("./")) s = s.slice(2);
  s = s.replace(/^\/+/, "").replace(/\/+/g, "/");
  if (!s) return "";
  if (!/^pill\//i.test(s)) s = `pill/${s}`;
  return s;
}

/** The trigger a path falls under, or null. */
export function matchTrigger(path) {
  const p = normalizePath(path).toLowerCase();
  if (!p) return null;
  for (const t of TRIGGER_PATHS) {
    const tl = t.toLowerCase();
    if (p === tl || p.startsWith(`${tl}/`)) return t;
    // A file named for it: `integrations.rs` beside `integrations/`, `Integrations.tsx`.
    if (p.startsWith(`${tl}.`) && !p.slice(tl.length + 1).includes("/")) return t;
  }
  return null;
}

/**
 * Lines of a file list (newline, comma or NUL separated), blanks and `#` comments dropped. A `git diff --name-status`
 * line gives its paths: both of a rename or copy, so a file moved off a trigger path still counts.
 */
export function parseFileList(text) {
  return String(text ?? "")
    .split(/[\n\r,\0]+/)
    .map((s) => s.trim())
    .filter((s) => s && !s.startsWith("#"))
    .flatMap((s) => (NAME_STATUS.test(s) ? s.replace(NAME_STATUS, "").split("\t").map((x) => x.trim()).filter(Boolean) : [s]));
}

/**
 * Which built-ins a change to `paths` (normalized, one of them a trigger) needs tried: `{ scope: "manifests", slugs }`
 * when each is inside a visible built-in's own folder or INERT, else `{ scope: "full" }` with the first reason why.
 * `slugs` takes in every neighbour, and theirs (`builtInCatalog`).
 */
export function scopeOf(paths, catalog = null) {
  const full = (why) => ({ scope: "full", slugs: [], scope_reason: why });
  if (!catalog) return full("the built-ins here could not all be read");
  const { visible, beside } = catalog;
  const slugs = new Set();
  for (const p of paths) {
    if (p.split("/").some((part) => part === "." || part === "..")) return full(`${p} is not a plain path`);
    const slug = /^pill\/plugins\/integrations\/([^/]+)\/./.exec(p)?.[1];
    if (slug && visible.has(slug)) slugs.add(slug);
    else if (slug) return full(`${slug} is not a built-in offered here (removed, renamed, held back or unknown)`);
    else if (matchTrigger(p) || !INERT.some((re) => re.test(p))) return full(`${p} is shared by every built-in, or not known not to be`);
  }
  if (!slugs.size) return full("no built-in's own folder changed");
  const changed = slugs.size;
  const reached = new Set(slugs);
  // A Set grown while it is walked: each neighbour's own neighbours too.
  for (const slug of reached) for (const next of beside.get(slug) ?? []) reached.add(next);
  const tried = [...reached].filter((slug) => visible.has(slug)).sort();
  return { scope: "manifests", slugs: tried, scope_reason: `only ${changed} built-in folder(s) changed${tried.length > changed ? `, and ${tried.length - changed} more sign in with one or are signed in with` : ""}` };
}

/**
 * The decision: `{ run, reason, files, matched: [{ path, trigger }], confinement: [path], scope, slugs, scope_reason }`.
 * `confinement`: node confinement code. `catalog`: the built-ins here (`builtInCatalog()`); without it a run is never
 * narrowed.
 */
export function decide({ files = [], force = false, forceFull = false, catalog = null } = {}) {
  const uniq = [...new Set(files.map(normalizePath).filter(Boolean))];
  const matched = uniq.map((path) => ({ path, trigger: matchTrigger(path) })).filter((m) => m.trigger);
  const said = { files: uniq.length, matched, confinement: uniq.filter((path) => CONFINEMENT.test(path)) };
  if (force || forceFull) return { run: true, reason: "forced", ...said, scope: "full", slugs: [], scope_reason: "forced" };
  if (matched.length) return { run: true, reason: `${matched.length} integration path(s) changed`, ...said, ...scopeOf(uniq, catalog) };
  return { run: false, reason: SKIP_MESSAGE, ...said, scope: "none", slugs: [], scope_reason: SKIP_MESSAGE };
}

/** The files a `BASE..HEAD` (or `BASE...HEAD`) range changes, by `git diff --name-only`. */
export function changedPaths(range, repo = process.cwd()) {
  if (!/^[^\s-][^\s]*\.\.\.?[^\s]+$/.test(String(range ?? ""))) throw new Error(`--changed-paths wants BASE..HEAD, got ${JSON.stringify(range)}`);
  const out = execFileSync("git", ["-C", repo, "diff", "--name-only", "--no-renames", range, "--"], { stdio: ["ignore", "pipe", "pipe"], maxBuffer: 64 << 20 });
  return parseFileList(out.toString());
}

export function parseArgs(argv) {
  const o = { range: null, repo: null, files: [], stdin: false, force: false, forceFull: false, track: undefined };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const [flag, inline] = a.startsWith("--") && a.includes("=") ? [a.slice(0, a.indexOf("=")), a.slice(a.indexOf("=") + 1)] : [a, null];
    const val = () => {
      const v = inline ?? argv[++i];
      if (v == null) throw new Error(`${flag} needs a value`);
      return v;
    };
    switch (flag) {
      case "--changed-paths": o.range = val(); break;
      case "--repo": o.repo = val(); break;
      case "--files": o.files.push(...parseFileList(val())); break;
      case "--stdin": o.stdin = true; break;
      case "--force": o.force = true; break;
      case "--force-full": o.forceFull = true; break;
      case "--track": o.track = val(); break;
      default: throw new Error(`unknown flag ${a}`);
    }
  }
  if (!o.force && !o.forceFull && !o.range && !o.stdin && !o.files.length) throw new Error("give --changed-paths BASE..HEAD, --files a,b, --stdin, --force or --force-full");
  return o;
}

export function main(argv = process.argv.slice(2), { stdinText = null } = {}) {
  const o = parseArgs(argv);
  const held = heldBack(trackOf(o.track).features);
  const files = [...o.files];
  if (o.range) files.push(...changedPaths(o.range, o.repo ?? process.cwd()));
  if (o.stdin) files.push(...parseFileList(stdinText ?? readFileSync(0, "utf8")));
  let catalog = null;
  try {
    catalog = builtInCatalog(undefined, held);
  } catch (e) {
    console.error(`[gate-paths] every built-in is tried: ${e.message}`);
  }
  return decide({ files, force: o.force, forceFull: o.forceFull, catalog });
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    console.log(JSON.stringify(main()));
  } catch (e) {
    console.error(`[gate-paths] ${e.message}`);
    process.exit(2);
  }
}
