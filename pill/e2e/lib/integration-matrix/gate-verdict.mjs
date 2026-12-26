#!/usr/bin/env node
// The release connect-matrix gate's verdict (scripts/release-connect-matrix-gate.sh): what each tier's report says
// blocks, less the known waivers, written to `gate.json`.
//
// A waiver file (`--known-waivers`, none by default) lists breaches known before a release, one `id:kind` (Tier 1,
// e.g. `github:install_asset_404`) or `id:code` (Tier 2, e.g. `linear:stuck-disabled`) a line; `#` starts a comment.
// A line waives that breach in every cell. An id is a manifest's, never `*` (no glob; the only breach recorded under
// the id `*`, `rows-unreadable`, is never waived): a line with `*` in its id is a bad file. Only a breach a tier's
// report names can be waived: a tier that crashed (exit 2), wrote no report, or had a cell that could not run fails
// the gate whatever the file says. A breach that says a check did not run (UNWAIVABLE: `harness_crash`,
// `profile_row_unreadable`, `harness`, `rows-unreadable`) is never waived either: a waiver line naming one is a bad
// file (exit 2).
//
//   node pill/e2e/lib/integration-matrix/gate-verdict.mjs --out DIR --decision '<json>' \
//     [--seatbelt-smoke pass|fail] [--tier1 EXIT] [--tier2 EXIT] [--expect all|ID,ID] [--known-waivers FILE] \
//     [--track redpill|stable] [--error 'why']
//   node pill/e2e/lib/integration-matrix/gate-verdict.mjs --check-waivers FILE
//   node pill/e2e/lib/integration-matrix/gate-verdict.mjs --check-only ID,ID [--track redpill|stable]
//   node pill/e2e/lib/integration-matrix/gate-verdict.mjs --ui-plan all|ID,ID [--track redpill|stable]
//   node pill/e2e/lib/integration-matrix/gate-verdict.mjs --installers all|ID,ID [--track redpill|stable]
//   node pill/e2e/lib/integration-matrix/gate-verdict.mjs --stage-bins DIR --into DIR --need NAME,NAME \
//     [--bin-manifest FILE --expected-commit SHA]
//   node pill/e2e/lib/integration-matrix/gate-verdict.mjs --check-dist DIR [--bin-manifest FILE --expected-commit SHA]
//   node pill/e2e/lib/integration-matrix/gate-verdict.mjs --dist-digest DIR
//   node pill/e2e/lib/integration-matrix/gate-verdict.mjs --write-manifest FILE --programs DIR --need NAME,NAME \
//     [--beside NAME,NAME] --app DIR --expected-commit SHA
//   node pill/e2e/lib/integration-matrix/gate-verdict.mjs --check-receipt GATE_JSON --programs DIR --need NAME,NAME \
//     --app DIR --expected-commit SHA --expect all|ID,ID --track redpill|stable
//
// `--expect` names what the tiers were to try, worked out here from the manifests and never from a report: each
// built-in exactly once in Tier 1, and exactly once in every cell and phase of Tier 2. One missing, there twice or not
// asked for is a harness crash, whatever the tier's exit code says.
// `--track` is the release track the hubs were on: what it holds back is not expected (redpill unless told).
//
// `--seatbelt-smoke` is the Mac's own check (scripts/seatbelt-smoke.sh), `checks.seatbelt_smoke` in gate.json: not a
// breach, so no waiver reaches it.
//
// Writes DIR/gate.json and prints one line. Exits 0 when the gate passes, 1 on new breaches (the smoke failed too or
// not), 3 when a check did not run (a crashed tier, a cell that could not run, an UNWAIVABLE breach, a gap in what was
// tried, --error), new breaches beside it or not, 4 when the Seatbelt smoke alone did not pass, and 2 on a bad call.
//
// `--stage-bins` puts programs built elsewhere where both tiers look (`--into`, by the names cargo gives them), each
// checked before any is put there: a regular file anyone may run and, with `--bin-manifest`, the sha256 it lists for
// programs of the commit expected. What is hashed is the copy that runs. The manifest is `{ commit, binaries: { NAME:
// { sha256, relpath? } }, dist?: { sha256 } }`, `relpath` from the programs' folder. Prints what it staged as JSON;
// exits 1 on any doubt.
//
// `--check-dist` says which built app a run opens, as `{ verified, sha256, files }`: `verified` only when the manifest
// lists its digest and it is that one; a manifest that lists none leaves it unverified, and one that lists another is
// exit 1. `--dist-digest` prints that digest, for whoever writes the manifest (`distDigest`).
//
// The last two are a release's (scripts/release-connect-gate.sh), about the programs and the web app its tarball holds.
// `--write-manifest` writes theirs (`--beside`: programs the gate needs that no release ships), once the web app says it
// was built from the commit. `--check-receipt` answers whether a gate.json is a pass of both tiers on those very bytes,
// at that commit and on that track, the web app checked, that tried all `--expect` names and waived nothing the
// known-waivers.txt beside this file does not; exit 1 says why not. `all` is this checkout's built-ins.

import { createHash } from "node:crypto";
import { accessSync, chmodSync, closeSync, constants, copyFileSync, existsSync, lstatSync, mkdirSync, openSync, readFileSync, readSync, readdirSync, realpathSync, renameSync, rmSync, statSync, writeFileSync } from "node:fs";
import { basename, dirname, isAbsolute, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { CELLS, coverageOf, gateBlocking, manifests, uiPlan } from "../../integration-connect-ui-matrix.mjs";
import { heldBack, loadCatalog, runsOn, trackOf } from "./catalog.mjs";
import { visibleBuiltIns } from "./gate-paths.mjs";

const PLUGINS = fileURLToPath(new URL("../../../plugins/integrations", import.meta.url));

/** The package managers an install runs, which a machine may lack. Homebrew is no Linux machine's to have. */
const INSTALLERS = ["cargo", "npm", "uv"];

/** What the built-ins `ids` install with on Linux: Tier 1 calls one missing the machine's fault, and passes. */
export function installersOf(ids, catalog = loadCatalog(PLUGINS)) {
  const asked = new Set(ids);
  const used = new Set(catalog.filter((m) => asked.has(m.id) && runsOn(m, "linux")).map((m) => m.strategy));
  return INSTALLERS.filter((t) => used.has(t));
}

/** The breaches known before a release: the waivers this checkout tracks. */
const KNOWN_WAIVERS = fileURLToPath(new URL("./known-waivers.txt", import.meta.url));

const LINE = /^[A-Za-z0-9][A-Za-z0-9._-]*:[A-Za-z0-9_.-]+$/;

/**
 * Breaches that say a check did not run, never a known product bug: Tier 1's `harness_crash` and
 * `profile_row_unreadable`, Tier 2's `harness` and `rows-unreadable`. No waiver file may name one, and no verdict
 * subtracts one.
 */
export const UNWAIVABLE = new Set(["harness_crash", "profile_row_unreadable", "harness", "rows-unreadable"]);

/** Whether a breach's kind (Tier 1) or code (Tier 2) can never be waived. */
export const isUnwaivable = (kind) => UNWAIVABLE.has(String(kind ?? ""));

/**
 * A waiver file's breaches: a Set of `id:kind` keys. Throws on a line that is not one, that has `*` in its id (never a
 * glob, and no waivable breach is recorded under it), or that names an UNWAIVABLE kind.
 */
export function parseWaivers(text) {
  const keys = new Set();
  String(text ?? "")
    .split(/\r?\n/)
    .forEach((raw, i) => {
      const line = raw.replace(/#.*/, "").trim();
      if (!line) return;
      const id = line.includes(":") ? line.slice(0, line.indexOf(":")) : line;
      if (id.includes("*")) throw new Error(`waivers line ${i + 1}: "${raw.trim()}" has * in its id: ids are literal, never globs, and no waivable breach is recorded under *`);
      if (!LINE.test(line)) throw new Error(`waivers line ${i + 1}: "${raw.trim()}" is not id:kind`);
      const kind = line.slice(line.indexOf(":") + 1);
      if (isUnwaivable(kind)) throw new Error(`waivers line ${i + 1}: "${kind}" says a check did not run and is never waived`);
      keys.add(line);
    });
  return keys;
}

export function readWaivers(file) {
  if (!file) return new Set();
  if (!existsSync(file)) throw new Error(`no waiver file ${file}`);
  return parseWaivers(readFileSync(file, "utf8"));
}

const readJson = (file) => {
  try {
    return JSON.parse(readFileSync(file, "utf8"));
  } catch {
    return null;
  }
};

/** One tier's breaches from its report: `{ breaches: [{ id, kind, cell? }], unwaivable: [why] }`. */
export function tierBreaches(tier, report) {
  if (!report) return { breaches: [], unwaivable: ["its report could not be read"] };
  if (tier === "tier1") {
    if (!report.gate || !Array.isArray(report.gate.breaches)) return { breaches: [], unwaivable: ["its report has no gate section"] };
    return { breaches: report.gate.breaches.map((b) => ({ id: b.id, kind: b.kind, severity: b.severity })), unwaivable: [] };
  }
  const failed = (report.cells ?? []).filter((c) => c.error).map((c) => `cell ${c.cell} could not run: ${String(c.error).slice(0, 200)}`);
  return { breaches: gateBlocking(report.records ?? []).map((b) => ({ id: b.id, kind: b.code, severity: b.sev, cell: b.cell })), unwaivable: failed };
}

// ------------------------------------------------------------------ what was to be tried

/** The built-ins a run tries: every visible one for `all`, else the ones listed. Throws on none, or one not offered. */
export function expectedBuiltIns(asked, visible = visibleBuiltIns()) {
  if (asked === "all") return [...visible].sort();
  const ids = [...new Set(String(asked).split(",").map((s) => s.trim()).filter(Boolean))];
  if (!ids.length) throw new Error("no built-in named");
  const unknown = ids.filter((id) => !visible.has(id));
  if (unknown.length) throw new Error(`no such built-in offered to connect: ${unknown.join(", ")}`);
  return ids;
}

/** Whether Tier 1's `results` try each of `ids` exactly once: as `coverageOf`, by id. */
export function tier1Coverage(results, ids) {
  const want = new Set(ids);
  const seen = new Map();
  for (const r of Array.isArray(results) ? results : []) seen.set(r?.id, (seen.get(r?.id) ?? 0) + 1);
  const missing = [...want].filter((id) => !seen.has(id)).sort();
  const duplicate = [...seen].filter(([, n]) => n > 1).map(([id]) => id).sort();
  const unexpected = [...seen.keys()].filter((id) => !want.has(id)).map(String).sort();
  return { ok: want.size > 0 && !missing.length && !duplicate.length && !unexpected.length, expected: want.size, swept: want.size - missing.length, missing, duplicate, unexpected };
}

/** What a tier's report covers of `expected` (manifests as the UI matrix reads them), or null with no report to read. */
function coverage(tier, report, expected) {
  if (!report || !expected) return null;
  return tier === "tier1" ? tier1Coverage(report.results, expected.map((m) => m.id)) : coverageOf(report.records, expected, CELLS);
}

/** A coverage's gaps in words, each a check that did not run as planned: `harness_crash`, never waived. */
function gaps(c) {
  if (!c || c.ok) return [];
  const say = (list, what) => (list.length ? [`harness_crash: ${list.length} of ${c.expected} ${what}: ${list.slice(0, 5).join(", ")}${list.length > 5 ? ", …" : ""}`] : []);
  const said = [...say(c.missing, "never tried"), ...say(c.duplicate, "tried more than once"), ...say(c.unexpected, "not asked for")];
  return said.length ? said : ["harness_crash: nothing was to be tried"];
}

// ------------------------------------------------------------------ the verdict

/** Groups breaches by `id:kind`: `[{ key, id, kind, count, cells? }]`. */
function group(list) {
  const by = new Map();
  for (const b of list) {
    const key = `${b.id}:${b.kind}`;
    const g = by.get(key) ?? { key, id: b.id, kind: b.kind, severity: b.severity, count: 0 };
    g.count++;
    if (b.cell) (g.cells ??= []).includes(b.cell) || g.cells.push(b.cell);
    by.set(key, g);
  }
  return [...by.values()].sort((a, b) => a.key.localeCompare(b.key));
}

/**
 * The verdict of one tier that ran with exit `code` and wrote `report`: exit 0 passes; exit 1 passes only when every
 * breach its report names is waived and nothing unwaivable happened; anything else fails. With `expected` (the
 * manifests it was to try) the report is read whatever the exit, and any gap in it is unwaivable. `crashed`: some check
 * did not run, so the breaches named may not be all of them.
 */
export function judgeTier(tier, code, report, waivers = new Set(), expected = null) {
  if (code == null) return null;
  const { breaches, unwaivable } = code === 0 && !expected ? { breaches: [], unwaivable: [] } : tierBreaches(tier, report);
  const covered = coverage(tier, report, expected);
  unwaivable.push(...gaps(covered));
  if (code !== 0 && code !== 1) unwaivable.unshift(`it crashed (exit ${code})`);
  if (code === 1 && !unwaivable.length && !breaches.length) unwaivable.push("it failed with no breach in its report");
  const all = group(breaches);
  // A check that did not run is never waived, whatever set of keys came in.
  const waives = (g) => waivers.has(g.key) && !isUnwaivable(g.kind);
  const waived = all.filter(waives);
  const fresh = all.filter((g) => !waives(g));
  const crashed = unwaivable.length > 0 || fresh.some((g) => isUnwaivable(g.kind));
  return { exit: code, pass: !unwaivable.length && !fresh.length, crashed, unwaivable, waived, new_breaches: fresh, ...(covered ? { coverage: covered } : {}) };
}

/** gate.json: the decision, the Seatbelt smoke's verdict where it ran, each tier's verdict, the waived and new breaches across tiers, and the result. */
export function gateReport({ decision, out, track = null, seatbeltSmoke = null, tier1 = null, tier2 = null, reports = {}, waivers = new Set(), waiversFile = null, error = null, expected = null, bins = null, dist = null }) {
  const tiers = {};
  if (tier1 != null) tiers.tier1 = judgeTier("tier1", tier1, reports.tier1, waivers, expected);
  if (tier2 != null) tiers.tier2 = judgeTier("tier2", tier2, reports.tier2, waivers, expected);
  const ran = Object.values(tiers);
  const tag = (t) => (g) => ({ tier: t, ...g });
  const waived = Object.entries(tiers).flatMap(([t, v]) => v.waived.map(tag(t)));
  const fresh = Object.entries(tiers).flatMap(([t, v]) => v.new_breaches.map(tag(t)));
  const used = new Set(waived.map((w) => w.key));
  const checks = {};
  // Anything but "pass" fails it.
  if (seatbeltSmoke != null) checks.seatbelt_smoke = { status: seatbeltSmoke, pass: seatbeltSmoke === "pass", log: "seatbelt-smoke.log" };
  const checked = Object.values(checks).every((c) => c.pass);
  const pass = !error && checked && (decision?.run === false || (ran.length > 0 && ran.every((v) => v.pass)));
  return {
    decision,
    ...(track ? { track } : {}),
    ...(error ? { error } : {}),
    ...(expected ? { tried: expected.map((m) => m.id) } : {}),
    ...(bins ? { bins } : {}),
    // Said either way: an app only seen to be there is not one checked.
    ...(decision?.run === false ? {} : { dist_verified: dist?.verified === true, ...(dist ? { dist } : {}) }),
    waivers_file: waiversFile,
    waivers: waivers.size,
    unused_waivers: [...waivers].filter((k) => !used.has(k)).sort(),
    checks,
    tiers,
    waived,
    new_breaches: fresh,
    pass,
    // 4: every tier passed, so the smoke is all that failed.
    exit: pass ? 0 : error || !ran.length || ran.some((v) => v.crashed) ? 3 : ran.some((v) => !v.pass) ? 1 : 4,
    out,
  };
}

// ------------------------------------------------------------------ programs built elsewhere

/** Where each program is in a folder of them: its name, but for cargo's examples (which a bundle may keep flat). */
const placesOf = (name) => (name === "stand_in_node" ? ["examples/stand_in_node", "stand_in_node"] : [name]);

/** A full commit, and not git's name for none (all zeros). */
const isCommit = (s) => /^[0-9a-f]{40}$/i.test(String(s ?? "")) && !/^0+$/.test(s);

/**
 * A programs' manifest, checked: `{ commit, binaries, dist }`. Throws on anything that is not one, or not
 * `expectedCommit`'s: hashes alone say the programs are the listed ones, never what they were built from.
 */
export function readBinManifest(file, expectedCommit) {
  if (!isCommit(expectedCommit)) throw new Error("a manifest proves nothing without the full commit expected of it");
  let m;
  try {
    m = JSON.parse(readFileSync(file, "utf8"));
  } catch (e) {
    throw new Error(`the manifest ${file} could not be read: ${String(e.message).split("\n")[0]}`);
  }
  const commit = typeof m?.commit === "string" ? m.commit.toLowerCase() : "";
  if (!isCommit(commit)) throw new Error(`the manifest ${file} names no full commit`);
  if (commit !== expectedCommit.toLowerCase()) throw new Error(`the programs are of commit ${commit}, not ${expectedCommit}`);
  if (!m.binaries || typeof m.binaries !== "object" || Array.isArray(m.binaries)) throw new Error(`the manifest ${file} lists no binaries`);
  if (Object.hasOwn(m, "dist") && !/^[0-9a-f]{64}$/i.test(String(m.dist?.sha256 ?? ""))) throw new Error(`the manifest ${file} gives the built app no sha256`);
  return { commit, binaries: m.binaries, dist: m.dist?.sha256?.toLowerCase() ?? null };
}

function sha256Of(file) {
  const hash = createHash("sha256");
  const fd = openSync(file, "r");
  try {
    const buf = Buffer.allocUnsafe(1 << 20);
    for (let n; (n = readSync(fd, buf, 0, buf.length, null)) > 0; ) hash.update(buf.subarray(0, n));
  } finally {
    closeSync(fd);
  }
  return hash.digest("hex");
}

/**
 * The digest of a built app's folder, `{ sha256, files }`: the sha256 of `sha256sum`'s own lines ("<sha256>  <path>\n")
 * for each file under it, by path in byte order. The same as, in the folder:
 * `find . -type f -printf '%P\0' | LC_ALL=C sort -z | xargs -0 sha256sum | sha256sum`. Throws on an empty folder, and on
 * a link (the folder itself one too) or a name with a line break or backslash, which those lines could not say plainly.
 */
export function distDigest(dir) {
  if (!lstatSync(dir).isDirectory()) throw new Error(`the built app ${dir} is not a folder of its own`);
  const files = [];
  const walk = (at) => {
    for (const e of readdirSync(join(dir, at), { withFileTypes: true })) {
      const path = at ? `${at}/${e.name}` : e.name;
      if (/[\n\r\\]/.test(e.name)) throw new Error(`the built app holds a file with an odd name: ${JSON.stringify(path)}`);
      if (e.isDirectory()) walk(path);
      else if (e.isFile()) files.push(path);
      else throw new Error(`the built app holds ${path}, which is not a file`);
    }
  };
  walk("");
  if (!files.length) throw new Error(`no built app in ${dir}`);
  files.sort((a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b)));
  const hash = createHash("sha256");
  for (const f of files) hash.update(`${sha256Of(join(dir, f))}  ${f}\n`);
  return { sha256: hash.digest("hex"), files: files.length };
}

/** Which built app is in `dir`, `{ verified, sha256, files }`: `verified` by the manifest's digest. Throws on another. */
export function checkDist({ dir, manifest = null, expectedCommit = null }) {
  const want = manifest ? readBinManifest(manifest, expectedCommit).dist : null;
  const got = distDigest(dir);
  if (want && got.sha256 !== want) throw new Error(`the built app in ${dir} has digest ${got.sha256}, the manifest says ${want}`);
  return { verified: !!want, ...got };
}

/** Throws unless the built app in `dir` says it was built from `commit`: by its stamp's commit, its version's `+<sha12>`, or both. */
export function appCommit(dir, commit) {
  const stamp = readJson(join(dir, "pill-build.json"));
  if (!stamp) throw new Error("the web app says nothing of its build (pill-build.json)");
  const of = /\+([0-9a-f]{12})$/.exec(String(stamp.app_version ?? ""))?.[1];
  const said = [stamp.commit, of].filter(Boolean).map(String);
  if (!said.length) throw new Error("the web app names no commit it was built from (pill-build.json)");
  const other = said.find((c) => c !== commit && c !== commit.slice(0, 12));
  if (other) throw new Error(`the web app was built from ${other}, not ${commit}`);
}

/** The manifest of a release's programs in `dir` (`names`) and its web app in `app`, both of `commit`. */
export function releaseManifest({ dir, names, app, commit }) {
  if (!isCommit(commit)) throw new Error("a manifest names the full commit");
  // Before anything in it is read: a link would be hashed as what it points to.
  if (!lstatSync(app).isDirectory()) throw new Error(`the web app ${app} is not a folder of its own`);
  for (const n of names) if (!lstatSync(join(dir, n)).isFile()) throw new Error(`${n} is not a file of its own`);
  appCommit(app, commit);
  return { commit, binaries: Object.fromEntries(names.map((n) => [n, { sha256: sha256Of(join(dir, n)) }])), dist: { sha256: distDigest(app).sha256 } };
}

/**
 * Why a gate.json does not say that these programs (`names` in `dir`) and this web app, of `commit`, passed both tiers
 * on `track` with every built-in in `ids` tried, nothing waived but `waivers`: `[why]`, empty when it does. Read as
 * whatever it holds: a file that is no gate's is refused, never thrown on.
 */
export function receiptProblems(g, { dir, names, app, commit, ids, track, waivers = new Set() }) {
  const want = releaseManifest({ dir, names, app, commit });
  const why = [];
  if (g?.pass !== true || g.exit !== 0 || g.error) why.push(`it is not a pass${g?.error ? `: ${g.error}` : ""}`);
  if (g?.decision?.run !== true) why.push("it says no gate was run");
  if (!track || g?.track !== track) why.push(`it is of the ${g?.track ?? "(no)"} track, not ${track}`);
  for (const t of ["tier1", "tier2"]) {
    const v = g?.tiers?.[t];
    if (v?.pass !== true) why.push(`${t} did not run and pass`);
    // Every verdict says it, one way or the other.
    if (v?.crashed !== false) why.push(`${t} has a check that did not run`);
  }
  // In each list it keeps of them: the run's, and each tier's own.
  const lists = [g?.waived, g?.tiers?.tier1?.waived, g?.tiers?.tier2?.waived];
  if (!lists.every(Array.isArray)) why.push("it does not say what it waived");
  const ad = [...new Set(lists.filter(Array.isArray).flat().map((w) => String(w?.key)))].filter((key) => !waivers.has(key));
  if (ad.length) why.push(`it waived what this checkout's known-waivers.txt does not: ${ad.slice(0, 5).join(", ")}${ad.length > 5 ? ", …" : ""}`);
  if (g?.bins?.verified !== true) why.push("its programs were not checked against a manifest");
  if (g?.bins?.commit !== commit) why.push(`it is of commit ${g?.bins?.commit ?? "(none)"}, not ${commit}`);
  for (const n of names) if (g?.bins?.binaries?.[n]?.sha256 !== want.binaries[n].sha256) why.push(`it ran another ${n}`);
  if (g?.dist_verified !== true) why.push("dist_verified is not true");
  if (g?.dist?.sha256 !== want.dist.sha256) why.push("it opened another web app");
  const tried = new Set(Array.isArray(g?.tried) ? g.tried : []);
  const left = ids.filter((id) => !tried.has(id));
  if (left.length) why.push(`${left.length} built-in(s) to try were not: ${left.slice(0, 5).join(", ")}${left.length > 5 ? ", …" : ""} (read from this checkout: check out ${commit.slice(0, 12)}, the release's commit, if it is at another)`);
  return why;
}

const realOr = (path) => {
  try {
    return realpathSync(path);
  } catch {
    return null;
  }
};

/**
 * Copies the programs `need` names from `dir` to `into`, where the tiers look for them, and answers
 * `{ commit, verified, binaries: { name: { path, sha256 } } }`. All are checked first and put in place only if every one
 * passes; a program already in its place is checked there. Throws with every problem found. Each is put in place by a
 * rename, never written through: cargo's `release/pill-hub` is a hard link to a file it reads again. The renames are one
 * by one, not all or nothing: should one fail, those before it stay, and this throws, so the gate runs neither tier on
 * the mix (it stops, or builds every program again).
 */
export function stageBins({ dir, into, need, manifest = null, expectedCommit = null }) {
  if (expectedCommit && !manifest) throw new Error("a commit is expected and no manifest says which these are");
  const listed = manifest ? readBinManifest(manifest, expectedCommit) : null;
  const problems = [];
  const staged = [];
  try {
    for (const name of need) {
      try {
        const entry = listed ? (Object.hasOwn(listed.binaries, name) ? listed.binaries[name] : null) : {};
        if (!entry) throw new Error("the manifest does not list it");
        const want = listed ? String(entry.sha256 ?? "").toLowerCase() : null;
        if (listed && !/^[0-9a-f]{64}$/.test(want)) throw new Error("the manifest gives it no sha256");
        const rel = entry.relpath;
        if (rel != null && (typeof rel !== "string" || !rel || isAbsolute(rel) || rel.split(/[\\/]/).includes(".."))) throw new Error(`its relpath ${JSON.stringify(rel)} leaves the folder`);
        const places = rel != null ? [rel] : placesOf(name);
        const from = join(dir, places.find((p) => existsSync(join(dir, p))) ?? places[0]);
        const real = realOr(from);
        if (!real) throw new Error(`no ${from}`);
        if (!statSync(real).isFile()) throw new Error(`${from} is not a file`);
        try {
          accessSync(real, constants.X_OK);
        } catch {
          throw new Error(`${from} may not be run`);
        }
        const to = join(into, placesOf(name)[0]);
        const inPlace = realOr(to) === real;
        const copy = inPlace ? to : join(dirname(to), `.${basename(to)}.staged-${process.pid}`);
        if (!inPlace) {
          mkdirSync(dirname(to), { recursive: true });
          staged.push({ copy, to });
          copyFileSync(real, copy, constants.COPYFILE_FICLONE);
          chmodSync(copy, 0o755);
        }
        const got = sha256Of(copy);
        if (want && got !== want) throw new Error(`${from} has sha256 ${got}, the manifest says ${want}`);
        staged.push({ name, to, sha256: got });
      } catch (e) {
        problems.push(`${name}: ${e.message}`);
      }
    }
    if (problems.length) throw new Error(problems.join("; "));
    for (const s of staged) if (s.copy) renameSync(s.copy, s.to);
  } finally {
    for (const s of staged) if (s.copy) rmSync(s.copy, { force: true });
  }
  return { commit: listed?.commit ?? null, verified: !!listed, binaries: Object.fromEntries(staged.filter((s) => s.name).map((s) => [s.name, { path: s.to, sha256: s.sha256 }])) };
}

// ------------------------------------------------------------------ the command line

function parseArgs(argv) {
  const o = { out: null, decision: null, seatbeltSmoke: null, tier1: null, tier2: null, waivers: null, error: null, check: null, expect: null, checkOnly: null, uiPlan: null, stage: null, into: null, need: null, checkDist: null, distDigest: null, binManifest: null, expectedCommit: null, writeManifest: null, checkReceipt: null, programs: null, beside: [], app: null, track: null, installers: null };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const val = () => {
      const v = argv[++i];
      if (v == null) throw new Error(`${a} needs a value`);
      return v;
    };
    const code = (v) => {
      if (!/^\d+$/.test(v)) throw new Error(`${a} is an exit code, got ${JSON.stringify(v)}`);
      return Number(v);
    };
    switch (a) {
      case "--out": o.out = val(); break;
      case "--decision": o.decision = JSON.parse(val()); break;
      case "--seatbelt-smoke":
        o.seatbeltSmoke = val();
        if (!["pass", "fail"].includes(o.seatbeltSmoke)) throw new Error(`${a} is pass or fail, got ${JSON.stringify(o.seatbeltSmoke)}`);
        break;
      case "--tier1": o.tier1 = code(val()); break;
      case "--tier2": o.tier2 = code(val()); break;
      case "--known-waivers": o.waivers = val() || null; break;
      case "--error": o.error = val(); break;
      case "--check-waivers": o.check = val(); break;
      case "--expect": o.expect = val(); break;
      case "--check-only": o.checkOnly = val(); break;
      case "--ui-plan": o.uiPlan = val(); break;
      case "--installers": o.installers = val(); break;
      case "--stage-bins": o.stage = val(); break;
      case "--check-dist": o.checkDist = val(); break;
      case "--dist-digest": o.distDigest = val(); break;
      case "--into": o.into = val(); break;
      case "--need": o.need = val().split(",").filter(Boolean); break;
      case "--bin-manifest": o.binManifest = val(); break;
      case "--expected-commit": o.expectedCommit = val(); break;
      case "--write-manifest": o.writeManifest = val(); break;
      case "--check-receipt": o.checkReceipt = val(); break;
      case "--programs": o.programs = val(); break;
      case "--beside": o.beside = val().split(",").filter(Boolean); break;
      case "--app": o.app = val(); break;
      case "--track":
        o.track = val();
        if (!["redpill", "stable"].includes(o.track)) throw new Error(`${a} is redpill or stable, got ${JSON.stringify(o.track)}`);
        break;
      default: throw new Error(`unknown flag ${a}`);
    }
  }
  return o;
}

export function main(argv = process.argv.slice(2)) {
  const o = parseArgs(argv);
  if (o.check != null) {
    const n = readWaivers(o.check).size;
    console.log(`waivers: ${n}`);
    return 0;
  }
  // Those a hub on that release track offers: one it holds back is neither expected nor to be named.
  const visible = () => visibleBuiltIns(undefined, heldBack(trackOf(o.track ?? undefined).features));
  if (o.checkOnly != null) {
    console.log(expectedBuiltIns(o.checkOnly, visible()).join(","));
    return 0;
  }
  if (o.installers != null) {
    console.log(installersOf(expectedBuiltIns(o.installers, visible()), loadCatalog(PLUGINS, trackOf(o.track ?? undefined).features)).join(" "));
    return 0;
  }
  if (o.uiPlan != null) {
    const { workers, shards } = uiPlan({ manifests: expectedBuiltIns(o.uiPlan, visible()).length });
    console.log(`${workers} ${shards}`);
    return 0;
  }
  if (o.distDigest != null) {
    console.log(distDigest(resolve(o.distDigest)).sha256);
    return 0;
  }
  if (o.checkDist != null) {
    try {
      console.log(JSON.stringify(checkDist({ dir: resolve(o.checkDist), manifest: o.binManifest, expectedCommit: o.expectedCommit })));
      return 0;
    } catch (e) {
      console.error(`[connect-gate] ${e.message}`);
      return 1;
    }
  }
  if (o.stage != null) {
    if (!o.into || !o.need?.length) throw new Error("--stage-bins needs --into and --need");
    try {
      console.log(JSON.stringify(stageBins({ dir: resolve(o.stage), into: resolve(o.into), need: o.need, manifest: o.binManifest, expectedCommit: o.expectedCommit })));
      return 0;
    } catch (e) {
      console.error(`[connect-gate] ${e.message}`);
      return 1;
    }
  }
  if (o.checkReceipt != null && !o.track) throw new Error("--check-receipt needs --track");
  if (o.writeManifest != null || o.checkReceipt != null) {
    if (!o.programs || !o.need?.length || !o.app || !o.expectedCommit) throw new Error("--write-manifest and --check-receipt need --programs, --need, --app and --expected-commit");
    const release = { dir: resolve(o.programs), app: resolve(o.app), commit: o.expectedCommit };
    try {
      if (o.writeManifest != null) {
        writeFileSync(o.writeManifest, JSON.stringify(releaseManifest({ ...release, names: [...o.need, ...o.beside] }), null, 2) + "\n");
        return 0;
      }
      const g = readJson(o.checkReceipt);
      const why = receiptProblems(g, { ...release, names: o.need, ids: expectedBuiltIns(o.expect ?? "all", visible()), track: o.track, waivers: readWaivers(KNOWN_WAIVERS) });
      if (why.length) throw new Error(`${o.checkReceipt} does not clear this release: ${why.join("; ")}`);
      console.log(`connect gate: passed on this release's own programs (commit ${g.bins.commit}, dist_verified ${g.dist_verified}, ${g.tried.length} built-in(s) tried)`);
      return 0;
    } catch (e) {
      console.error(`[connect-gate] ${e.message}`);
      return 1;
    }
  }
  if (!o.out) throw new Error("--out is required");
  const out = resolve(o.out);
  mkdirSync(out, { recursive: true });
  const waivers = readWaivers(o.waivers);
  const reports = { tier1: o.tier1 != null ? readJson(join(out, "tier1.json")) : null, tier2: o.tier2 != null ? readJson(join(out, "tier2.json")) : null };
  let expected = null;
  if (o.expect != null) {
    const ids = new Set(expectedBuiltIns(o.expect, visible()));
    expected = manifests(trackOf(o.track ?? undefined).features).filter((m) => ids.has(m.id));
  }
  const g = gateReport({ expected, bins: readJson(join(out, "bins.json")), dist: readJson(join(out, "dist.json")), decision: o.decision, out, track: o.track, seatbeltSmoke: o.seatbeltSmoke, tier1: o.tier1, tier2: o.tier2, reports, waivers, waiversFile: o.waivers ? resolve(o.waivers) : null, error: o.error });
  writeFileSync(join(out, "gate.json"), JSON.stringify(g, null, 2) + "\n");
  const t = Object.entries(g.tiers).map(([k, v]) => `${k} exit ${v.exit}${v.waived.length ? ` (${v.waived.length} waived)` : ""}${v.new_breaches.length ? ` ${v.new_breaches.length} new` : ""}${v.unwaivable.length ? ` ${v.unwaivable.length} unwaivable` : ""}${v.coverage ? ` (tried ${v.coverage.swept}/${v.coverage.expected})` : ""}`);
  if (g.checks.seatbelt_smoke) t.unshift(`seatbelt smoke ${g.checks.seatbelt_smoke.status}`);
  console.log(`connect gate: ${g.pass ? "PASS" : "FAIL"}${t.length ? ` · ${t.join(" · ")}` : ""}${g.error ? ` · ${g.error}` : ""} · ${join(out, "gate.json")}`);
  if (!g.pass) for (const b of g.new_breaches.slice(0, 20)) console.error(`[connect-gate] new: ${b.tier} ${b.key}${b.cells ? ` (${b.cells.join(", ")})` : ""}`);
  for (const [tier, v] of Object.entries(g.tiers)) for (const why of v.unwaivable) console.error(`[connect-gate] did not run: ${tier} ${why}`);
  return g.exit;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exit(main());
  } catch (e) {
    console.error(`[connect-gate] ${e.message}`);
    process.exit(2);
  }
}
