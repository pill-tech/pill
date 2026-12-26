// A real `pill-node` beside the demo's stand-ins, for the live sign-in's browser tests and pictures (§15.3,
// integrations-owner-step-stream-e2e.test.mjs, integrations-owner-step-shots.mjs): paired with the demo's real hub
// as "Live studio", its own folder, and in its integrations' installs two stand-ins for GitHub's CLI (`gh`) and
// WhatsApp's (`wacli`). Each is a plain script the node runs as it runs the real one (its own process group, its
// output scrubbed and read as it comes), and each writes its process id, and its child's, where the test can see them:
//
// - `gh auth login` prints a one-time code, its page and a prompt with no line end, starts a child that would outlive
//   it, then waits until the test approves (the file `approve`) or declines (`decline`: exit 1); `gh api …` passes only once a sign-in finished (never while the file `api-401` is there).
// - `wacli auth --qr-format text` prints each QR on stdout, one line for each code, as wacli v0.28.0 does: WhatsApp's
//   universal link around the payload (`https://wa.me/settings/linked_devices#2@<ref>,<noise key>,<identity key>,
//   <adv secret>,<n>`), then after a moment a new one, then waits the same way; `wacli --json auth status` exits 0
//   either way and says `"authenticated": true` only once a sign-in finished.
//
// Each stand-in is also where the node keeps its manifest's pinned release, so an install the page asks for (a first
// link sends one) links the stand-in and never downloads the real program.
//
// Nothing here is stood in for between the page and the machine: the page's commands go to the real hub, which
// orders the real node, which runs the script.

import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync, chmodSync } from "node:fs";
import { connect, createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
export const HUB = resolve(here, "../../../target/release/pill-hub");
export const STAND_IN = resolve(here, "../../../target/release/examples/stand_in_node");
export const PILL_NODE = resolve(here, "../../../target/release/pill-node");
const J = JSON.stringify;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** What builds the three, from pill/ (pill-node is a workspace of its own), into the target folder looked in above. */
const BUILD = ["-p pill-hub", "--manifest-path crates/node/Cargo.toml --bin pill-node --target-dir target", "-p pill-sync --example stand_in_node"].map((args) => `env -u CARGO_TARGET_DIR cargo build --release ${args}`).join(" && ");

/** `open()` with the hub settings `env` given to the demo it starts (`PILL_DEMO_HUB_ENV`), or none of them for `null`. */
export async function withHubEnv(env, open) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  if (env) process.env.PILL_DEMO_HUB_ENV = J(env);
  else delete process.env.PILL_DEMO_HUB_ENV;
  try {
    return await open();
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}

/** Why the live tests cannot run here, or "". */
export const missing = (env = process.env, exists = existsSync) => (!env.CHROME ? "CHROME is not set" : ![HUB, STAND_IN, PILL_NODE].every((p) => exists(p)) ? `no release pill-hub, pill-node and stand-in node (from pill/: ${BUILD})` : "");

export const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    try {
      return JSON.parse(String(e.stdout || "{}") || "{}");
    } catch {
      return { ok: false, error: String(e.stderr || e.message).slice(0, 300) };
    }
  }
};
export const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
export const createdId = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? null;

const freePort = () =>
  new Promise((res) => {
    const s = createServer();
    s.listen(0, "127.0.0.1", () => {
      const { port } = s.address();
      s.close(() => res(port));
    });
  });

/**
 * A WhatsApp pairing QR as `wacli --qr-format text` prints it, made up: `seed` picks which. v0.28.0 prints WhatsApp's
 * universal link to Linked devices around the payload (`https://wa.me/settings/linked_devices#2@<ref>,…,<n>`); `bare`,
 * the payload alone, as earlier ones did.
 */
export function qrLink(seed) {
  return `https://wa.me/settings/linked_devices#${qrPayload(seed)},9`;
}

/** A WhatsApp pairing QR's payload alone (`2@<ref>,<noise key>,<identity key>,<adv secret>`), made up. */
function qrPayload(seed) {
  let x = seed * 7919 + 17;
  const A = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const b64 = (n) => {
    let out = "";
    for (let i = 0; i < n; i++) out += A[(x = (x * 1103515245 + 12345) % 2147483648) % 64];
    return out;
  };
  return `2@${b64(64)},${b64(43)}=,${b64(43)}=,${b64(43)}=`;
}

/** The stand-in programs, writing into `dir` (an absolute path the scripts are given in their own words). */
function programs(dir) {
  const q = (s) => `'${s.replaceAll("'", "'\\''")}'`;
  const gh = `#!/bin/sh
D=${q(dir)}
case " $* " in
  *" auth "*)
    echo $$ > "$D/gh.pid"
    sleep 600 &
    echo $! > "$D/gh-child.pid"
    printf '! First copy your one-time code: \\033[1;33mE2E7-C0DE\\033[0m\\n'
    printf 'Open https://github.com/login/device to enter it. It expires in 15 minutes.\\n'
    printf 'Press Enter to open github.com in your browser... '
    while [ ! -f "$D/approve" ]; do
      # decline: turned down on its page, as gh and cf end: exit 1, its exit code all the machine has to say.
      if [ -f "$D/decline" ]; then rm -f "$D/decline"; kill "$(cat "$D/gh-child.pid")" 2>/dev/null; exit 1; fi
      sleep 0.2
    done
    rm -f "$D/approve"
    kill "$(cat "$D/gh-child.pid")" 2>/dev/null
    touch "$D/gh-authed"
    printf '\\n✓ Authentication complete.\\n'
    exit 0;;
  *" api "*)
    # api-401: GitHub answers a finished sign-in's check with 401 all the same (#45188), as gh api says it.
    if [ -f "$D/api-401" ]; then echo '{"message":"Bad credentials","documentation_url":"https://docs.github.com/rest","status":"401"}'; echo 'gh: Bad credentials (HTTP 401)' >&2; exit 1; fi
    if [ -f "$D/gh-authed" ]; then echo '{"login":"octo-e2e"}'; exit 0; fi
    echo 'HTTP 401: Bad credentials' >&2
    exit 1;;
esac
exit 2
`;
  const wacli = `#!/bin/sh
D=${q(dir)}
# The profile's own words (its folder, its store) may come first: read them all.
case " $* " in
  *" --json "*)
    # As wacli v0.28.0 answers: exit 0 either way, the sign-in said in its JSON (the manifest's test_json_match).
    if [ -f "$D/wacli-authed" ]; then echo '{"success":true,"data":{"authenticated":true},"error":null}'; exit 0; fi
    echo '{"success":true,"data":{"authenticated":false},"error":null}'
    exit 0;;
  *" auth "*)
    echo $$ > "$D/wacli.pid"
    sleep "$(cat "$D/qr-first" 2>/dev/null || echo 0)"
    echo ${q(qrLink(1))}
    sleep "$(cat "$D/qr-refresh" 2>/dev/null || echo 2)"
    echo ${q(qrLink(2))}
    while [ ! -f "$D/approve-qr" ]; do sleep 0.2; done
    rm -f "$D/approve-qr"
    touch "$D/wacli-authed"
    exit 0;;
esac
exit 2
`;
  // glab (Wave 2C): its device flow as glab v1.138.0 prints it on stderr (internal/oauth2/device.go): the code first,
  // with no dash, then the page, then a wait; `glab auth status` passes once a sign-in finished.
  const glab = `#!/bin/sh
D=${q(dir)}
case " $* " in
  *" login "*)
    echo $$ > "$D/glab.pid"
    printf 'First copy your one-time code: 0A44L90H\\n' >&2
    printf 'Then open this URL on any device to authorize: https://gitlab.com/oauth/device\\n' >&2
    printf 'Failed to copy one-time code to clipboard\\n' >&2
    printf 'Waiting for authorization...\\n' >&2
    while [ ! -f "$D/approve-glab" ]; do sleep 0.2; done
    rm -f "$D/approve-glab"
    touch "$D/glab-authed"
    exit 0;;
  *" status "*|*" api "*)
    if [ -f "$D/glab-authed" ]; then echo 'Logged in to gitlab.com as e2e'; exit 0; fi
    echo 'You are not logged into any GitLab hosts. Run glab auth login to authenticate.' >&2
    exit 1;;
esac
exit 2
`;
  return { gh, wacli, glab };
}

/** The node's own folder for `plugin`'s pinned release, as its manifest names them (`installs/<id>/<version>`). */
function installedAt(data, plugin) {
  const m = JSON.parse(readFileSync(resolve(here, `../../../plugins/integrations/${plugin}/pill-plugin.json`), "utf8"));
  if (m.install?.strategy !== "github_release" || !m.install.version) throw new Error(`${plugin}: the stand-in seeds a github_release install only: ${J(m.install)}`);
  return join(data, "integrations", "installs", m.id, m.install.version);
}

/** Whether process `pid` still runs (a zombie does not). */
export function alive(pid) {
  if (!pid) return false;
  try {
    const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
    return !/\)\s+Z/.test(stat);
  } catch {
    try {
      process.kill(pid, 0);
      return process.platform === "darwin";
    } catch {
      return false;
    }
  }
}

/** The process id a stand-in wrote to `name`, or 0. */
export const pidOf = (dir, name) => {
  try {
    return Number(readFileSync(join(dir, name), "utf8").trim()) || 0;
  } catch {
    return 0;
  }
};

/** A relay on this machine to the hub's address for nodes (`host:port`, or `ws://` before it). */
async function relayTo(addr) {
  const at = /^(?:ws:\/\/)?([^:/]+):(\d+)\/?$/.exec(addr);
  if (!at) throw new Error(`relay: the hub's nodes are not on a plain TCP address: ${addr}`);
  const open = new Set();
  let down = false;
  const server = createServer((from) => {
    if (down) return from.destroy();
    const to = connect(Number(at[2]), at[1]);
    for (const [a, b] of [[from, to], [to, from]]) {
      open.add(a);
      a.on("error", () => b.destroy());
      a.on("close", () => (open.delete(a), b.destroy()));
      a.pipe(b);
    }
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const cut = () => ((down = true), [...open].forEach((s) => s.destroy()));
  return { url: `ws://127.0.0.1:${server.address().port}`, cut, mend: () => (down = false), close: () => (cut(), server.close()) };
}

/**
 * How long one call of the hub's CLI may take (`hubCall`'s in browser.mjs), and how long a node has to come once it is
 * started. The second leaves out `pair`, and is looked at between calls: one under way then may run on for its own time.
 */
const STATUS_MS = 20_000;
const START_MS = 90_000;

const tailOf = (text, most) => String(text ?? "").trim().slice(-most);

/** The end of the node's own log (`engine/logs/zeron-node.log`), kept from before its first line on stdout; "" with none. */
const nodeLog = (data, most = 3000) => {
  try {
    return tailOf(readFileSync(join(data, "engine", "logs", "zeron-node.log"), "utf8"), most);
  } catch {
    return "";
  }
};

/** What a process that still runs is doing, as Linux says it: `S (sleeping), 14 threads, in futex_do_wait`; "" elsewhere. */
const doing = (pid) => {
  try {
    const status = readFileSync(`/proc/${pid}/status`, "utf8");
    const of = (name) => new RegExp(`^${name}:\\s*(.+)$`, "m").exec(status)?.[1] ?? "?";
    let at = "";
    try {
      at = readFileSync(`/proc/${pid}/wchan`, "utf8").trim();
    } catch {}
    return `${of("State")}, ${of("Threads")} threads${at && at !== "0" ? `, in ${at}` : ""}`;
  } catch {
    return "";
  }
};

/**
 * Pairs and starts a real `pill-node` named "Live studio" (or `name`) with the demo's hub (`app.hub`), its stand-in
 * programs in place, and waits until the hub has it on its line. `{ id, dir, data, home, stop() }`. `env`: more variables for
 * the node; `prepare(marks)`: what else it finds, given the folder the stand-ins write in, answering the folders to
 * look for programs in before the PATH's. `relay`: its line goes through a relay of this process, which `cut()` breaks
 * (and refuses anew) and `mend()` lets through again, the node running all along.
 *
 * A start that fails stops the node and its relay and removes its folder (not what the node had started itself, which may
 * outlive a SIGKILL), and says all there is to go on: how the node ended (its code or its signal) or what it is doing,
 * the hub's last answer, and the end of its output and own log. A cleanup that fails is said on stderr beside it.
 * `bins`, `startMs`, `statusMs`: a stand-in hub and node and shorter waits, for live-node-start.test.mjs.
 */
export async function liveNode(app, { name: called = "Live studio", env: more = {}, prepare = () => [], relay = false, bins = {}, startMs = START_MS, statusMs = STATUS_MS } = {}) {
  const { hub: hubBin = HUB, node: nodeBin = PILL_NODE } = bins;
  const dir = mkdtempSync(join(tmpdir(), "pill-live-node-"));
  let line = null;
  let proc = null;
  // How it ended: `{ code, signal }` (a signal's end has no code), or `{ error }` when it never started. Null: it runs.
  let ended = null;
  const stop = async () => {
    line?.close();
    if (proc && !ended) {
      proc.kill("SIGCONT");
      proc.kill("SIGTERM");
      for (let i = 0; i < 50 && !ended; i++) await sleep(100);
      if (!ended) proc.kill("SIGKILL");
      for (let i = 0; i < 20 && !ended; i++) await sleep(100);
    }
    // Retried: what the node had started may still be writing there as it goes.
    rmSync(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  };
  try {
    return await start();
  } catch (e) {
    // Never in place of why it failed.
    await stop().catch((left) => console.error(`liveNode: a failed start was not all cleaned up (${dir}): ${left?.message ?? left}`));
    throw e;
  }

  async function start() {
    const marks = join(dir, "marks");
    mkdirSync(marks, { recursive: true });
    const data = join(dir, "node");
    const bin = join(data, "integrations", "bin");
    mkdirSync(bin, { recursive: true });
    const { gh, wacli, glab } = programs(marks);
    for (const [name, text, plugin] of [
      ["gh", gh, "github"],
      ["wacli", wacli, "wacli"],
      ["glab", glab, "gitlab"],
    ]) {
      writeFileSync(join(bin, name), text);
      chmodSync(join(bin, name), 0o755);
      // Also where the node keeps its manifest's pinned release (`installs/<plugin id>/<version>/<program>`): a sheet's
      // install (a first link sends one) finds it there and links it, as it would a release it had fetched before, so the
      // real program is never downloaded over the stand-in.
      const at = installedAt(data, plugin);
      mkdirSync(at, { recursive: true, mode: 0o700 });
      writeFileSync(join(at, name), text);
      chmodSync(join(at, name), 0o755);
    }
    const paired = JSON.parse(execFileSync(hubBin, ["pair", called, "--data", app.hub], { timeout: statusMs, killSignal: "SIGKILL" }).toString());
    if (!paired.ok || !paired.node || !paired.key) throw new Error(`pair: ${J(paired)}`);
    const addr = readFileSync(join(app.hub, "nodes.addr"), "utf8").trim();
    const home = join(dir, "home");
    mkdirSync(home, { recursive: true });
    line = relay ? await relayTo(addr) : null;
    const env = {
      PATH: [...prepare(marks), process.env.PATH ?? "/usr/bin:/bin"].join(":"),
      HOME: home,
      LANG: "C.UTF-8",
      PILL_HUB: line ? line.url : /^(ws|wss|unix):/.test(addr) ? addr : `ws://${addr}`,
      PILL_NODE_ID: paired.node,
      PILL_NODE_KEY: paired.key,
      PILL_NODE_DATA: data,
      PILL_ENGINE_PORT: String(await freePort()),
      RUST_LOG: process.env.RUST_LOG ?? "info",
      ...more,
    };
    const since = Date.now();
    proc = spawn(nodeBin, ["run"], { env, stdio: ["pipe", "pipe", "pipe"] });
    // First: with no file left to open (EMFILE), it has no streams, and its error is still to come.
    proc.on("error", (e) => {
      // Also a signal that could not be sent, to one that runs: only one with no process never started.
      if (proc.pid === undefined) ended = { error: e };
    });
    proc.on("exit", (code, signal) => (ended = { code, signal }));
    let log = "";
    proc.stdout?.on("data", (d) => (log = (log + d).slice(-20_000)));
    proc.stderr?.on("data", (d) => (log = (log + d).slice(-20_000)));
    // The hub's last answer, or why it gave none: a hub that will not say is not a node that never came.
    let status = "never asked";
    const online = () => {
      try {
        const said = JSON.parse(execFileSync(hubBin, ["get", "status", "{}", "--data", app.hub], { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"], timeout: statusMs, killSignal: "SIGKILL" }));
        const connected = said.result?.connected ?? said.connected;
        status = connected ? `connected ${J(connected)}` : `answered ${J(said).slice(0, 300)}`;
        return J(connected ?? []).includes(paired.node);
      } catch (e) {
        const why = e.code === "ETIMEDOUT" ? `no answer in ${statusMs} ms` : e.status != null ? `exit ${e.status}` : e.signal ? `ended by ${e.signal}` : e.message;
        status = `failed: ${[why, tailOf(e.stderr, 300)].filter(Boolean).join(": ").replace(/\s+/g, " ")}`;
        return false;
      }
    };
    // The first line holds the facts, for a caller that keeps only so much of it; what the node said comes under it.
    const failed = (what) => {
      const facts = [`node ${paired.node}`, `pid ${proc.pid ?? "none"}`, !ended && doing(proc.pid), `after ${((Date.now() - since) / 1000).toFixed(1)}s`, `PILL_HUB ${env.PILL_HUB}`, `hub status ${status}`];
      const own = nodeLog(data);
      return new Error([`${what} (${facts.filter(Boolean).join("; ")})`, log.trim() ? `its output:\n${tailOf(log, 3000)}` : "its output: nothing", own ? `its log:\n${own}` : "its log: none"].join("\n"));
    };
    const dead = () => (ended.error ? failed(`pill-node did not start: ${ended.error.message}`) : failed(`pill-node stopped (${ended.signal ?? `exit ${ended.code}`})`));
    for (;;) {
      if (online()) break;
      // A turn of the loop first: the call above held up this process's own word of the node's end.
      await sleep(200);
      if (ended) throw dead();
      if (Date.now() - since > startMs) throw failed("pill-node never came on the hub's line");
    }
    return {
      id: paired.node,
      dir: marks,
      data,
      // The person's own home there, where their CLIs keep their files.
      home,
      log: () => log,
      approve: (file = "approve") => writeFileSync(join(marks, file), "yes"),
      cut: () => line?.cut(),
      mend: () => line?.mend(),
      /** Held still, its line up and nothing answered; let go again. */
      hold: () => proc.kill("SIGSTOP"),
      free: () => proc.kill("SIGCONT"),
      stop,
    };
  }
}

/**
 * GitHub and WhatsApp connected on the live node, each with one profile its check has just found signed out (the
 * real node ran the stand-in's check), so its page offers "Sign in again": `{ github, wacli }`, their profile ids.
 */
export function seedSignedOut(hub, node) {
  const made = {};
  for (const [integration, name, slug] of [
    ["github", "Work", "work"],
    ["wacli", "Phone", "phone"],
  ]) {
    const c = cmd(hub, "integration.connect", { integration_id: integration, default_node: node });
    if (c?.ok === false) throw new Error(`connect ${integration}: ${J(c)}`);
    const add = (more) => cmd(hub, "integration.profile_add", { integration_id: integration, name, slug, account_label: integration === "github" ? "octo-e2e" : "+1 555 0100", ...more });
    let p = add({});
    // A tool each machine keeps its own profiles of is told the machine.
    if (!createdId(p)) p = add({ node });
    const id = createdId(p);
    if (!id) throw new Error(`profile ${integration}: ${J(p)}`);
    const tested = cmd(hub, "integration.profile_test", { integration_id: integration, profile_id: id });
    if (tested?.ok === false && !/did not pass|401|authenticated|check/i.test(J(tested))) throw new Error(`test ${integration}: ${J(tested)}`);
    made[integration] = id;
  }
  return made;
}

/** Keeps every integration command the page sends (`__osSent`), and lets each go on to the hub as it is. */
export const SPY = `(() => {
  const sent = (globalThis.__osSent = []);
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    postMessage(m, ...rest) {
      try {
        if (m && m.op === "cmd" && typeof m.name === "string" && m.name.startsWith("integration.")) sent.push({ name: m.name, args: JSON.parse(JSON.stringify(m.args ?? {})), at: Date.now() });
      } catch {}
      return super.postMessage(m, ...rest);
    }
  };
})();`;
