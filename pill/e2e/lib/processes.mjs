// Which processes a run started, and which of them are still there.
//
// A program can hide from its command line (the hub's bundled `pill-node` is
// told its folder in the environment alone) and outlive the parent it was
// found by, so a run's processes are followed while they run: by their
// parents, their process groups, the run's folder in their command line and,
// on Linux, the run's mark in their environment. Each is known by its id and
// its start together: an id the system gave to another program since is not
// ours, and is never signalled.

import { spawnSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";

/** One `/proc/<pid>/stat`: its command, in brackets, may hold spaces and brackets itself. */
export function parseStat(text) {
  const open = text.indexOf("(");
  const close = text.lastIndexOf(")");
  if (open < 0 || close < open) return null;
  const rest = text.slice(close + 1).trim().split(/\s+/);
  const got = { pid: Number(text.slice(0, open)), state: rest[0], ppid: Number(rest[1]), pgid: Number(rest[2]), start: rest[19], name: text.slice(open + 1, close) };
  return got.pid > 0 && got.start ? got : null;
}

/** `ps -axo pid=,ppid=,pgid=,stat=,lstart=,command=` in the C locale. */
export function parsePs(text) {
  const out = [];
  for (const line of text.split("\n")) {
    const m = line.match(/^\s*(\d+)\s+(\d+)\s+(\d+)\s+(\S+)\s+(\w{3}\s+\w{3}\s+\d+\s+[\d:]+\s+\d{4})\s+(.*)$/);
    if (m) out.push({ pid: Number(m[1]), ppid: Number(m[2]), pgid: Number(m[3]), state: m[4], start: m[5].replace(/\s+/g, " "), command: m[6] });
  }
  return out;
}

const PS = ["-axo", "pid=,ppid=,pgid=,stat=,lstart=,command="];

function fromProc(mark) {
  const out = [];
  for (const name of readdirSync("/proc")) {
    if (!/^\d+$/.test(name)) continue;
    let p;
    try {
      p = parseStat(readFileSync(`/proc/${name}/stat`, "utf8"));
      if (!p) continue;
      p.command = readFileSync(`/proc/${name}/cmdline`, "utf8").replaceAll("\0", " ").trim() || `[${p.name}]`;
    } catch {
      continue; // It ended meanwhile.
    }
    try {
      p.marked = !!mark && readFileSync(`/proc/${name}/environ`, "utf8").split("\0").includes(mark);
    } catch {
      p.marked = false; // Another user's.
    }
    out.push(p);
  }
  return out;
}

/**
 * Every process there is now, but those that ended and wait to be collected.
 * Throws where they cannot be listed: none seen is never said for none there.
 * @param {{ platform?: string, mark?: string|null, ps?: string }} opts `mark`: a `NAME=value` looked for in each one's environment (Linux)
 */
export function listProcesses({ platform = process.platform, mark = null, ps = "ps" } = {}) {
  let all;
  if (platform === "linux") all = fromProc(mark);
  else {
    const r = spawnSync(ps, PS, { env: { PATH: process.env.PATH, LC_ALL: "C" }, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
    if (r.error || r.status !== 0) throw new Error(`processes cannot be listed: ps: ${r.error?.message ?? `exit ${r.status} ${r.stderr.trim().slice(0, 200)}`}`);
    all = parsePs(r.stdout);
  }
  if (!all.some((p) => p.pid === process.pid)) throw new Error(`processes cannot be listed: this one is not among the ${all.length} seen`);
  return all.filter((p) => !p.state.startsWith("Z"));
}

const keyOf = (p) => `${p.pid}@${p.start}`;

/**
 * Follows a run's processes. `look()` answers those there now; call it every
 * few moments, so one whose parent has ended since is still known.
 * @param {{ list: () => object[], folder: string, self?: number }} opts `folder`: the run's own, which no other program names
 */
export function createTracker({ list, folder, self = process.pid }) {
  const known = new Set();
  const roots = new Set();
  let groups = new Set();
  return {
    /** A process the run started itself: its children are the run's too. Look right after: the next look alone finds it by its id. */
    follow(pid) {
      if (pid) roots.add(pid);
    },
    look() {
      const listed = list();
      // The caller's own group holds whoever started it too: never the run's.
      const own = listed.find((p) => p.pid === self)?.pgid ?? null;
      // Nor is any program it runs under, whatever that one's command line says: what is found here is signalled.
      const above = new Set([0, 1]);
      for (let p = listed.find((q) => q.pid === self); p && !above.has(p.pid); p = listed.find((q) => q.pid === p.ppid)) above.add(p.pid);
      const all = listed.filter((p) => !above.has(p.pid));
      const ours = new Map();
      const add = (p) => {
        ours.set(p.pid, p);
        known.add(keyOf(p));
      };
      for (const p of all) if (p.marked || roots.has(p.pid) || known.has(keyOf(p)) || p.command.includes(folder)) add(p);
      // A root's id is looked for once: found, it is known by its start too; not found, it has ended, and its id may be another's next.
      roots.clear();
      // The groups seen at the last look or this one, never remembered longer: a group's id is given again as a process's is.
      const now = new Set([...ours.values()].map((p) => p.pgid));
      const held = new Set([...groups, ...now]);
      held.delete(own);
      for (let grew = true; grew; ) {
        grew = false;
        for (const p of all) {
          if (ours.has(p.pid)) continue;
          // A leader not known, of a group that was: the id went to another program.
          const inGroup = held.has(p.pgid) && p.pid !== p.pgid && !listed.some((q) => q.pid === p.pgid && !ours.has(q.pid));
          if (!inGroup && !ours.has(p.ppid)) continue;
          add(p);
          if (p.pgid !== own) held.add(p.pgid);
          grew = true;
        }
      }
      groups = new Set([...ours.values()].map((p) => p.pgid).filter((g) => g !== own));
      return [...ours.values()].map((p) => ({ pid: p.pid, command: p.command.slice(0, 300) }));
    },
  };
}
