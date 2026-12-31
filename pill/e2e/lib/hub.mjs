// A hub of the run's own: `pill-hub init` + `pill-hub run` on the sandbox's
// hub folder, every listener on a free localhost port, and its command line
// (`cmd`, `get`, `read`, `pair`, `device`) as plain async calls. Nodes are
// started beside it: the bundled local node the hub starts itself (when the
// build has `pill-node` beside `pill-hub`), or the stand-in node, paired
// explicitly.

import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { randomBytes } from "node:crypto";
import { createConnection } from "node:net";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { runCommand, sleep, startProcess } from "./proc.mjs";

const here = dirname(fileURLToPath(import.meta.url));
export const PILL_ROOT = resolve(here, "../.."); // pill/

/** The programs under test. */
export function locateBinaries(binDir = process.env.PILL_E2E_BIN_DIR || join(PILL_ROOT, "target/release")) {
  const at = (p) => (existsSync(p) ? p : null);
  const dir = resolve(binDir);
  return {
    dir,
    hub: at(join(dir, "pill-hub")),
    node: at(join(dir, "pill-node")),
    standIn: at(join(dir, "examples/stand_in_node")) ?? at(join(dir, "stand_in_node")),
  };
}

/**
 * What `bins` lacks and the build that makes it, or null. `realNode`: the run needs a real `pill-node`, never the
 * stand-in. `helpers`: Pill's own programs the node runs from beside it, built too (one missing is no reason to stop).
 * Each call drops CARGO_TARGET_DIR: with it set, the build would land where `locateBinaries` does not look.
 */
export function missingBinariesHint(bins, { helpers = [], realNode = false } = {}) {
  const missing = [];
  if (!bins.hub) missing.push("pill-hub");
  if (!bins.node && (realNode || !bins.standIn)) missing.push(realNode ? "pill-node" : "stand_in_node or pill-node");
  if (!missing.length) return null;
  const extra = [...helpers].map((name) => ` --bin ${name}`).join("");
  const builds = [
    // The helpers in the hub's call: one of their own builds what they share with it again.
    extra ? `-p pill-hub --bin pill-hub -p pill-plugin${extra}` : "-p pill-hub",
    // A workspace of its own.
    "--manifest-path crates/node/Cargo.toml --bin pill-node --target-dir target",
    ...(realNode ? [] : ["-p pill-sync --example stand_in_node"]),
  ];
  const build = builds.map((args) => `env -u CARGO_TARGET_DIR cargo build --release ${args}`).join(" && ");
  return `${missing.join(", ")} not found in ${bins.dir}; from pill/, build into target/release with: ${build} (or pass --bin-dir)`;
}

const parse = (text) => {
  const line = String(text).trim().split("\n").filter(Boolean).pop() ?? "";
  try {
    return JSON.parse(line);
  } catch {
    return null;
  }
};

/** Where harness programs are installed, besides PATH: the person's own install folders (read-only use). */
export function harnessBinDirs(home = homedir(), env = process.env) {
  const dirs = [".local/bin", ".bun/bin", ".npm-global/bin", ".opencode/bin", ".cargo/bin", ".deno/bin", "Library/pnpm"].map((d) => join(home, d));
  return [...dirs, "/opt/homebrew/bin", "/usr/local/bin", ...(env.PILL_E2E_HARNESS_PATH ? env.PILL_E2E_HARNESS_PATH.split(":") : [])];
}

/** PATH with every harness install folder on it, the run's own PATH first. */
export function harnessPathEnv(env = process.env, home = homedir()) {
  const seen = new Set();
  return [...String(env.PATH ?? "").split(":"), ...harnessBinDirs(home, env)].filter((d) => d && !seen.has(d) && seen.add(d)).join(":");
}

/** The row id a command made, wherever the answer keeps it. */
export const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;

/**
 * What a throwaway hub and the node it starts must not do to the machine they
 * run on (macOS): register launchd coalition workers in the person's own
 * `gui/<uid>` domain, or probe the privacy grants (`tccd`, `sandboxd`). Many
 * isolated runs at once wedge `sandboxd`, and with it every file read on the
 * Mac. A test that means to exercise either opts in through `extraEnv`.
 */
export const ISOLATED_MAC_ENV = Object.freeze({ PILL_MACOS_COALITION_POOL: "0", PILL_OS_PERMISSIONS_PROBE: "0" });

/**
 * The variables a test hub runs with (over the sandbox's own): `extraEnv` last, so a test may change any. Every port
 * is 0, any free one taken as it is bound: one picked first could be another process's by then. The one exception is
 * the models port (PILL_HUB_MODELS_LISTEN), used with `gateway: true` alone: the hub picks a free one, lets it go and
 * writes it to `models.addr`, and the gateway, its own process, binds it a moment later.
 */
export function hubEnvVars({ bins, data, bundledNode = false, gateway = false, harnessPath = false, extraEnv = {} }) {
  return {
    PILL_HUB_DATA: data,
    PILL_HUB_NODES: "127.0.0.1:0",
    PILL_HUB_CLIENTS: "127.0.0.1:0",
    PILL_HUB_HOOKS: "127.0.0.1:0",
    PILL_HUB_HOOKS_URL: "https://hub.invalid",
    PILL_HUB_MODELS_LISTEN: "127.0.0.1:0",
    ...(gateway ? {} : { PILL_HUB_GATEWAY: "off" }),
    // Live harness runs need the person's harness programs (under ~/.local/bin and the like): their folders
    // go on PATH, while HOME stays the sandbox's. The node gives each harness its own home under its folder
    // (Spec B), which the isolation guard proves.
    ...(harnessPath ? { PATH: harnessPathEnv() } : {}),
    PILL_HUB_LOCAL_NODE: bundledNode && bins.node ? bins.node : "off",
    PILL_HUB_LOCAL_NODE_NAME: "E2E local node",
    PILL_ENGINE_PORT: "0",
    // Never asks releases.pill.dev for a release; a lane that tests updates names a check (and its mirror) in extraEnv.
    PILL_HUB_RELEASE_CHECK_MS: "0",
    // Nor models.dev for what a provider's models can do; a lane that tests that names a stand-in in extraEnv.
    PILL_MODELS_DEV_URL: "http://127.0.0.1:9/api.json",
    // Never installs a connected built-in's pinned version on a machine; a lane that tests it opts in through extraEnv.
    PILL_HUB_INTEGRATION_RECONCILE: "off",
    ...ISOLATED_MAC_ENV,
    ...extraEnv,
  };
}

/**
 * @param {ReturnType<import('./sandbox.mjs').createSandbox>} sandbox
 * @param {{ bins: ReturnType<typeof locateBinaries>, data?: string, bundledNode?: boolean, workspace?: string, owner?: string, extraEnv?: Record<string,string>, keep?: number, onSpawn?: (proc: ReturnType<typeof startProcess>) => void }} opts
 *   `keep`: how much of its output is held, in characters. `onSpawn`: told of its process at once, before it is ready.
 *   One that does not get ready is stopped, its gateway too, and the error says how it ended (`err.hub`).
 */
export async function startHub(sandbox, { bins, data = sandbox.hubData, bundledNode = false, gateway = false, harnessPath = false, workspace = "pill-e2e", owner = "E2E Owner", extraEnv = {}, keep, onSpawn = null } = {}) {
  if (!bins?.hub) throw new Error(missingBinariesHint(bins ?? locateBinaries()) ?? "no pill-hub");
  const env = sandbox.env(hubEnvVars({ bins, data, bundledNode, gateway, harnessPath, extraEnv }));
  const cli = async (args, { input, timeoutMs = 60_000 } = {}) => {
    const r = await runCommand(bins.hub, [...args, "--data", data], { env, input, timeoutMs });
    const json = parse(r.stdout);
    return json ?? { ok: false, error: (r.stderr || r.stdout).slice(-800), code: r.code };
  };
  const timings = {};
  const t0 = Date.now();
  let initOut = null;
  if (!existsSync(join(data, "owner"))) {
    initOut = await cli(["init", "--workspace", workspace, "--owner", owner, "--timezone=UTC"]);
    if (!initOut.ok) throw new Error(`pill-hub init: ${JSON.stringify(initOut)}`);
  }
  timings.initMs = Date.now() - t0;
  // Addresses an earlier run on this folder left are not this run's.
  for (const f of ["clients.addr", "nodes.addr", "hooks.addr"]) if (existsSync(join(data, f))) writeFileSync(join(data, f), "");
  const t1 = Date.now();
  const proc = startProcess(bins.hub, ["run"], { env, keep });
  onSpawn?.(proc);
  const addr = (name) => (existsSync(join(data, name)) ? readFileSync(join(data, name), "utf8").trim() : "");
  try {
    await proc.waitFor(() => addr("clients.addr") && addr("nodes.addr") && existsSync(join(data, "hub.sock")), 60_000, "its addresses and command socket");
  } catch (err) {
    err.hub = { by_itself: !!proc.exited, ...(await proc.stop(10_000)) };
    if (gateway) await cli(["gateway", "stop"]);
    throw err;
  }
  timings.readyMs = Date.now() - t1;

  const hub = {
    data,
    env,
    proc,
    bins,
    timings,
    init: initOut,
    owner: existsSync(join(data, "owner")) ? readFileSync(join(data, "owner"), "utf8").trim() : null,
    get clientsAddr() {
      return addr("clients.addr");
    },
    get nodesAddr() {
      return addr("nodes.addr");
    },
    cli,
    cmd: (name, args = {}, extra = []) => cli(["cmd", name, JSON.stringify(args), ...extra]),
    read: (name, args = {}) => cli(["read", name, JSON.stringify(args)]),
    get: (what, req = {}) => cli(["get", what, JSON.stringify(req)]),
    /**
     * Every row of a kind, page by page (`has_more`, `next_after`). None when the hub does not answer (a lane polls
     * while it starts); one that stops answering part way throws: some of the rows are never given as all.
     */
    async rows(kind) {
      const all = [];
      for (let after = null; ; ) {
        const out = await cli(["get", "rows", JSON.stringify({ kind, limit: 5000, ...(after !== null ? { after } : {}) })]);
        if (!out.ok) {
          if (after !== null) throw new Error(`get rows ${kind}, after ${after}: ${JSON.stringify(out).slice(0, 600)}`);
          return [];
        }
        for (const r of out.result) all.push(r.row);
        if (!out.has_more) return all;
        after = out.next_after;
      }
    },
    pair: (name) => cli(["pair", name]),
    /** Keeps a secret in the hub's store; the value goes on standard input, never on a command line. */
    secret: (name, value) => cli(["secret", name], { input: `${value}\n` }),
    /** The JSON schema of a command's arguments, from the hub's own registry. */
    async argFields(command) {
      if (!this._registry) {
        const out = await cli(["get", "commands"]);
        this._registry = out.ok ? (out.result ?? []) : [];
      }
      const spec = this._registry.find((c) => c.name === command);
      return Object.keys(spec?.args?.properties ?? {});
    },
    device: (name) => cli(["device", name]),
    /** The names of every command the hub takes, and every read beside them. */
    async commandList() {
      const out = await cli(["get", "commands"]);
      if (!out.ok) return [];
      const r = out.result ?? out.commands ?? [];
      return (Array.isArray(r) ? r : Object.keys(r)).map((c) => (typeof c === "string" ? c : c.name)).filter(Boolean);
    },
    async readList() {
      const out = await cli(["get", "reads"]);
      if (!out.ok) return [];
      const r = out.result ?? out.reads ?? [];
      return (Array.isArray(r) ? r : Object.keys(r)).map((c) => (typeof c === "string" ? c : c.name)).filter(Boolean);
    },
    async stop(graceMs = 10_000) {
      return proc.stop(graceMs);
    },
  };
  return hub;
}

/**
 * The stand-in node (pill-sync's example), paired with the hub: it takes every
 * turn the hub starts and answers each order as done. `auto` streams every
 * turn on its own ("<pieces>:<every_ms>").
 */
export async function startStandInNode(hub, { name = "E2E stand-in node", auto = "6:20", carries = null } = {}) {
  if (!hub.bins.standIn) throw new Error("no stand_in_node build");
  const paired = await hub.pair(name);
  if (!paired.ok || !paired.node || !paired.key) throw new Error(`pair: ${JSON.stringify(paired)}`);
  const args = ["--hub", hub.nodesAddr, "--node", paired.node, "--key", paired.key];
  if (auto) args.push("--auto", auto);
  if (carries) args.push("--carries", JSON.stringify(carries));
  const proc = startProcess(hub.bins.standIn, args, { env: hub.env, input: null });
  await proc.waitFor((out) => out.includes('"ready"'), 30_000, "ready");
  return {
    id: paired.node,
    proc,
    async stop() {
      return proc.stop(5_000);
    },
  };
}

/** Waits until `get nodes` shows a node online (any, or the given id). */
export async function waitNodeOnline(hub, id = null, ms = 60_000) {
  const end = Date.now() + ms;
  let last = null;
  while (Date.now() < end) {
    last = await hub.get("nodes");
    const list = Array.isArray(last?.result) ? last.result : (last?.result?.nodes ?? []);
    const online = list.filter((n) => (n.online ?? n.connected ?? n.live ?? (n.state === "online")) && (!id || n.id === id || n.node === id || n.row?.id === id));
    if (online.length) return { nodes: list, online };
    await sleep(250);
  }
  throw new Error(`no node online in ${ms} ms: ${JSON.stringify(last).slice(0, 600)}`);
}

// ---------------------------------------------------------------- transcripts
// `get transcript` answers a page of pieces `{ thread, seq, block, open, entry:
// { kind, ... } }` numbered after `after`, at most `limit` (the hub's default
// 1,000, at most 10,000). Every reader here pages with `after`, so a turn past
// the thousandth piece is still seen, and a check can look only at the pieces
// a turn made (seq above the last one before it was sent).

const entriesOf = (r) => (Array.isArray(r) ? r : Array.isArray(r?.entries) ? r.entries : Array.isArray(r?.pieces) ? r.pieces : []);
const seqOf = (e) => (Number.isFinite(e?.seq) ? e.seq : null);

/** A piece's kind: text, thinking, action, message, compaction, ... */
export const kindOf = (e) => e?.entry?.kind ?? e?.body?.kind ?? e?.kind ?? null;

/** The pieces numbered above `seq`. */
export const entriesAfter = (entries, seq) => entries.filter((e) => (seqOf(e) ?? Infinity) > seq);

/** The text of the pieces of one kind, joined block by block (a block's pieces are deltas). */
export function textOfKind(entries, kind = "text") {
  const blocks = new Map();
  for (const e of entries) {
    if (kindOf(e) !== kind) continue;
    const t = e?.entry?.text ?? e?.body?.text ?? e?.text ?? "";
    const b = e.block ?? e.seq ?? blocks.size;
    blocks.set(b, (blocks.get(b) ?? "") + String(t));
  }
  return [...blocks.values()].join("\n");
}

/**
 * Every piece of a thread numbered after `after`, page by page.
 * @returns {Promise<{ ok: boolean, entries: any[], lastSeq: number, paged: boolean, pages: number, error?: any }>}
 */
export async function readTranscript(hub, thread, { after = 0, limit = 1000, maxPages = 1000 } = {}) {
  const all = [];
  let cursor = after;
  let pages = 0;
  for (; pages < maxPages; ) {
    const out = await hub.get("transcript", { thread, after: cursor, limit });
    pages++;
    if (!out?.ok) return { ok: false, entries: all, lastSeq: cursor, paged: true, pages, error: out };
    const page = entriesOf(out.result);
    // A reader without numbered pieces (an old build or a stub) answers the whole list at once.
    if (page.length && page.some((e) => seqOf(e) === null)) return { ok: true, entries: page, lastSeq: cursor, paged: false, pages };
    const fresh = page.filter((e) => seqOf(e) > cursor);
    all.push(...fresh);
    if (!fresh.length || page.length < limit) {
      if (fresh.length) cursor = Math.max(cursor, ...fresh.map(seqOf));
      break;
    }
    cursor = Math.max(cursor, ...fresh.map(seqOf));
  }
  return { ok: true, entries: all, lastSeq: cursor, paged: true, pages };
}

/** The number of a thread's last piece (0 when it has none). */
export async function lastSeqOf(hub, thread) {
  const r = await readTranscript(hub, thread);
  if (!r.paged) return r.entries.length;
  return r.lastSeq;
}

/**
 * Waits until `test(entries)` holds for the pieces of a thread numbered after
 * `after` (every piece when 0), reading only what is new each time.
 */
export async function waitTranscript(hub, thread, test = (t) => t.length > 0, ms = 60_000, { after = 0, limit = 1000 } = {}) {
  const end = Date.now() + ms;
  let entries = [];
  let cursor = after;
  let last = null;
  while (Date.now() < end) {
    last = await readTranscript(hub, thread, { after: cursor, limit });
    if (last.ok) {
      if (last.paged) {
        entries.push(...last.entries);
        cursor = last.lastSeq;
      } else entries = after ? last.entries.slice(after) : last.entries;
      if (test(entries)) return { entries, lastSeq: cursor };
    }
    await sleep(250);
  }
  throw new Error(`the transcript of ${thread} did not get there in ${ms} ms: ${JSON.stringify(last?.error ?? entries.slice(-5)).slice(0, 600)}`);
}

/**
 * The record's events since `rev` (`get events`), all of them, page by page, each `{ seq, rev, kind, row, detail, ... }`.
 * None when the hub does not answer; one that stops answering part way throws, as `rows` does.
 */
export async function eventsSince(hub, rev = 0) {
  const all = [];
  for (let at = { rev }; ; ) {
    const out = await hub.get("events", { ...at, limit: 5000 });
    if (!out?.ok || !Array.isArray(out.result)) {
      if (at.after_seq !== undefined) throw new Error(`get events, after ${JSON.stringify(at)}: ${JSON.stringify(out).slice(0, 600)}`);
      return [];
    }
    for (const event of out.result) all.push(event);
    if (!out.has_more) return all;
    at = { rev: out.next_rev, after_seq: out.next_seq };
  }
}

// --------------------------------------------------------- the command socket
// The hub's own JSON-line protocol on `hub.sock`, as client/sync/bench/scale.ts
// speaks it: `{ do: "command", as: { kind: "member", member, key }, id, name,
// args }` → one answer line, in order, per connection. One process for a
// thousand commands instead of a thousand `pill-hub cmd` spawns.

class SocketConn {
  constructor(path) {
    this.buf = "";
    this.queue = [];
    this.gone = null;
    this.sock = createConnection(path);
    this.sock.setEncoding("utf8");
    this.sock.on("data", (chunk) => {
      this.buf += chunk;
      let nl;
      while ((nl = this.buf.indexOf("\n")) >= 0) {
        const line = this.buf.slice(0, nl);
        this.buf = this.buf.slice(nl + 1);
        const done = this.queue.shift();
        let answer;
        try {
          answer = JSON.parse(line);
        } catch {
          answer = { ok: false, error: `not JSON: ${line.slice(0, 200)}` };
        }
        done?.(answer);
      }
    });
    const end = (why) => {
      this.gone ??= why;
      for (const q of this.queue.splice(0)) q({ ok: false, error: this.gone, gone: true });
    };
    this.sock.on("error", (e) => end(`socket: ${e.message}`));
    this.sock.on("close", () => end("the command socket closed"));
  }
  ready() {
    return new Promise((ok, fail) => {
      this.sock.once("connect", ok);
      this.sock.once("error", fail);
    });
  }
  send(request) {
    if (this.gone) return Promise.resolve({ ok: false, error: this.gone, gone: true });
    return new Promise((r) => {
      this.queue.push(r);
      this.sock.write(`${JSON.stringify(request)}\n`);
    });
  }
}

/**
 * A pool of connections to a hub's command socket, acting as its owner.
 * @param {string} data the hub's folder (hub.sock, owner, local.key)
 */
export async function openCommandSocket(data, { conns = 8 } = {}) {
  const member = readFileSync(join(data, "owner"), "utf8").trim();
  const key = existsSync(join(data, "local.key")) ? readFileSync(join(data, "local.key"), "utf8").trim() : "";
  const pool = [];
  for (let i = 0; i < conns; i++) {
    const c = new SocketConn(join(data, "hub.sock"));
    await c.ready();
    pool.push(c);
  }
  // Every request id unique across sockets and runs: the hub answers a repeated id as the request it already took.
  const prefix = `e2e-${process.pid}-${Date.now().toString(36)}-${randomBytes(4).toString("hex")}`;
  let n = 0;
  const cmd = (name, args = {}) => {
    const c = pool.reduce((a, b) => (b.queue.length < a.queue.length ? b : a));
    return c.send({ do: "command", as: { kind: "member", member, key }, id: `${prefix}-${++n}`, name, args });
  };
  return {
    cmd,
    /** Runs every command, `width` at a time over the pool; the answers in order. */
    async batch(list, width = conns * 16) {
      const out = new Array(list.length);
      let next = 0;
      await Promise.all(
        Array.from({ length: Math.min(width, list.length) }, async () => {
          while (next < list.length) {
            const i = next++;
            out[i] = await cmd(list[i][0], list[i][1]);
          }
        }),
      );
      return out;
    },
    close() {
      for (const c of pool) c.sock.destroy();
    },
  };
}

/**
 * The load the UI is measured under, written straight to the hub's socket:
 * `threads` threads in `project` and a message-board channel holding `posts`
 * posts (a scroller with room on the board). Seconds, not the minutes of a
 * thousand `pill-hub cmd` spawns.
 */
export async function seedUiLoad(data, { project, threads = 1000, posts = 300, harness = "Claude Code", conns = 8 } = {}) {
  const t0 = Date.now();
  const sock = await openCommandSocket(data, { conns });
  try {
    const made = await sock.batch(Array.from({ length: threads }, (_, i) => ["thread.create", { project, title: `Load thread ${i + 1}`, harness }]));
    const ids = made.map(madeId).filter(Boolean);
    const refused = made.filter((a) => !a?.ok).slice(0, 3);
    // Only agents post on the board; the member seeds tasks, which are messages too.
    const path = `e2e/load-${Date.now().toString(36)}`;
    const made_ = await sock.cmd("board.create_channel", { project, path, topic: "pill-e2e board scroll load" });
    const channel = made_?.ok ? path : null;
    let postsMade = 0;
    if (channel) {
      const answers = await sock.batch(Array.from({ length: posts }, (_, i) => ["board.task_create", { project, channel, text: `Load task ${i + 1}: a note long enough to wrap on a narrow board, left by pill-e2e for whoever reads next.` }]));
      postsMade = answers.filter((a) => a?.ok).length;
    }
    return { threads: ids, channel, posts: postsMade, refused, ms: Date.now() - t0 };
  } finally {
    sock.close();
  }
}
