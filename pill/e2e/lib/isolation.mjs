// The real-home guard: a listing (path, kind, size, mtime) of the person's
// own harness folders before a run and after it. Anything created, changed or
// removed in between is a write the run may have made.
//
// Two ways to judge it:
// - strict: any change fails (offbox, CI, the self-test: nothing else runs there);
// - attributed: on a Mac where other agents are writing their own homes all the
//   time, only a change that traces back to this run fails: its path or its
//   text names the run's sandbox. The rest is listed as noise, not hidden.
//   In attributed mode a credential or config file (auth.json, settings.json,
//   config.toml, ...) is judged strictly all the same: any change to one fails,
//   traced to the run or not, since a run writing the person's sign-in never
//   leaves the run's name in it.
//   Attributed mode also skips a live host pill-node's runtime folders under
//   ~/.pill/node (threads, ephemeral, engine, sandbox-packs, git-handoffs,
//   run; ATTRIBUTED_PILL_SKIP_DIRS): an accepted gap, a write a run made only
//   there is not seen. Strict mode walks them all.

import { lstatSync, readdirSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, join } from "node:path";

/** The person's harness homes and Pill's own data: the guard lists each (a file or a folder). */
export const HARNESS_HOME_DIRS = [".claude", ".claude.json", ".codex", ".gemini", ".config/opencode", ".config/muse", ".pi", ".pill", ".local/share/pill", "Library/Application Support/pill.dev"];

/** File names judged strictly in attributed mode. */
export const CREDENTIAL_FILES = new Set(["auth.json", ".credentials.json", "oauth_creds.json", "settings.json", "config.toml", "opencode.json", "credentials.json", ".claude.json"]);

export const isCredentialFile = (path) => CREDENTIAL_FILES.has(basename(path));

/**
 * Folders under `~/.pill` that attributed mode does not walk: a live host
 * pill-node's own runtime (threads, ephemeral harness homes, engine journals,
 * sandbox packs, git handoffs, sockets). On a busy Mac they hold hundreds of
 * thousands of entries (each walk blocked the event loop for seconds) and
 * change all the time for reasons no run caused. Strict mode walks them all;
 * everything else under `~/.pill` (node/homes, the node's databases,
 * release-trust.json, ...) stays guarded in both modes.
 */
export const ATTRIBUTED_PILL_SKIP_DIRS = new Set(["node/threads", "node/ephemeral", "node/engine", "node/sandbox-packs", "node/git-handoffs", "node/run"]);

/** The attributed-mode `skip` for `snapshot`: the live node's runtime folders under a `.pill` home. */
export const attributedSkip = (dir, rel) => basename(dir) === ".pill" && ATTRIBUTED_PILL_SKIP_DIRS.has(rel);

export function realHarnessDirs(home = homedir()) {
  return HARNESS_HOME_DIRS.map((d) => join(home, d));
}

/**
 * @param {string[]} dirs
 * @param {{ maxEntries?: number, maxDepth?: number, skip?: ((dir: string, rel: string) => boolean)|null }} opts
 *   `skip(dir, rel)`: an entry it answers true for is neither listed nor walked.
 */
export function snapshot(dirs, { maxEntries = 400_000, maxDepth = 14, skip = null } = {}) {
  const snap = { takenAt: new Date().toISOString(), dirs: {} };
  for (const dir of dirs) {
    const entries = {};
    let count = 0;
    let truncated = false;
    let exists = true;
    let st;
    try {
      st = lstatSync(dir);
    } catch {
      exists = false;
    }
    if (exists) {
      entries["."] = { type: st.isDirectory() ? "dir" : "file", size: st.size, mtimeMs: st.mtimeMs };
      const walk = (abs, rel, depth) => {
        if (truncated || depth > maxDepth) return;
        let list;
        try {
          list = readdirSync(abs, { withFileTypes: true });
        } catch {
          return;
        }
        for (const e of list) {
          const r = rel ? `${rel}/${e.name}` : e.name;
          if (skip && skip(dir, r)) continue;
          if (++count > maxEntries) {
            truncated = true;
            return;
          }
          const a = join(abs, e.name);
          let s;
          try {
            s = lstatSync(a);
          } catch {
            continue;
          }
          const type = s.isSymbolicLink() ? "link" : s.isDirectory() ? "dir" : "file";
          entries[r] = { type, size: s.size, mtimeMs: s.mtimeMs };
          if (type === "dir") walk(a, r, depth + 1);
        }
      };
      walk(dir, "", 0);
    }
    snap.dirs[dir] = { exists, truncated, entries };
  }
  return snap;
}

export function diffSnapshots(before, after) {
  const created = [];
  const modified = [];
  const removed = [];
  const dirs = new Set([...Object.keys(before.dirs), ...Object.keys(after.dirs)]);
  for (const dir of dirs) {
    const b = before.dirs[dir] ?? { exists: false, entries: {} };
    const a = after.dirs[dir] ?? { exists: false, entries: {} };
    for (const [rel, e] of Object.entries(a.entries)) {
      const was = b.entries[rel];
      const path = rel === "." ? dir : join(dir, rel);
      if (!was) created.push({ path, type: e.type });
      // A folder's mtime moves whenever an entry in it is added or removed; that
      // entry is reported itself, so folders are judged by their entries alone.
      else if (e.type !== "dir" && (was.mtimeMs !== e.mtimeMs || was.size !== e.size)) modified.push({ path, type: e.type });
    }
    for (const rel of Object.keys(b.entries)) {
      if (!(rel in a.entries)) removed.push({ path: rel === "." ? dir : join(dir, rel), type: b.entries[rel].type });
    }
  }
  return { created, modified, removed };
}

/**
 * The run's markers as one escaped alternation (each matched literally), so a
 * change is searched once rather than once per marker; null when there is no
 * marker, which attributes nothing.
 * @param {Iterable<string|null|undefined>} markers
 */
export function markerPattern(markers) {
  const marks = [...new Set([...markers].filter(Boolean))];
  if (marks.length === 0) return null;
  return new RegExp(marks.map((m) => m.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|"));
}

/**
 * Whether a change was made by this run: its path or (small) text names the run's marker.
 * @param {{ path: string, type: string }} change
 * @param {RegExp|null|Iterable<string>} markers a `markerPattern`, or the markers themselves
 */
export function attributable(change, markers) {
  const pattern = markers instanceof RegExp || markers === null ? markers : markerPattern(markers);
  if (!pattern) return false;
  if (pattern.test(change.path)) return true;
  if (change.type !== "file") return false;
  try {
    const st = lstatSync(change.path);
    if (st.size > 4 * 1024 * 1024) return false;
    return pattern.test(readFileSync(change.path, "utf8"));
  } catch {
    return false;
  }
}

/**
 * The guard for one run.
 * @param {{ dirs?: string[], mode?: "strict"|"attributed", markers?: string[], maxEntries?: number }} opts
 */
export function createIsolationGuard({ dirs = realHarnessDirs(), mode = "strict", markers = [], maxEntries } = {}) {
  let before = null;
  const markerSet = new Set(markers.filter(Boolean));
  const snapOpts = { maxEntries, ...(mode === "attributed" ? { skip: attributedSkip } : {}) };
  return {
    dirs,
    mode,
    /** The markers a change is attributed by. */
    get markers() {
      return [...markerSet];
    },
    /** More markers (a run's sandbox made after `start()`), judged at `finish()`: a list, one marker, or nothing. */
    addMarkers(more = []) {
      for (const m of [].concat(more ?? [])) if (m) markerSet.add(m);
    },
    start() {
      before = snapshot(dirs, snapOpts);
      return before;
    },
    /** The proof for the report. */
    finish() {
      if (!before) throw new Error("isolation guard: finish() before start()");
      const after = snapshot(dirs, snapOpts);
      const d = diffSnapshots(before, after);
      // Compiled once per finish(): every change is then one search, not one per marker.
      const marks = markerPattern(markerSet);
      const all = [...d.created.map((c) => ({ ...c, change: "created" })), ...d.modified.map((c) => ({ ...c, change: "modified" })), ...d.removed.map((c) => ({ ...c, change: "removed" }))];
      const violations = mode === "strict" ? all : all.filter((c) => (c.type !== "dir" && isCredentialFile(c.path)) || attributable(c, marks));
      const noise = mode === "strict" ? [] : all.filter((c) => !violations.includes(c));
      // Cut short on either side: what lies past the cut was not compared.
      const truncated = Object.keys(after.dirs).filter((k) => after.dirs[k].truncated || before.dirs[k]?.truncated);
      return {
        mode,
        dirs: Object.fromEntries(Object.entries(after.dirs).map(([k, v]) => [k, { exists: v.exists, entries: Object.keys(v.entries).length, truncated: v.truncated }])),
        startedAt: before.takenAt,
        finishedAt: after.takenAt,
        created: d.created.length,
        modified: d.modified.length,
        removed: d.removed.length,
        violations: violations.slice(0, 200),
        noise: noise.length,
        noiseSample: noise.slice(0, 10).map((n) => n.path),
        truncated,
        pass: violations.length === 0,
      };
    },
  };
}
