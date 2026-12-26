// A real cloud thread sandbox beside the demo's stand-ins, for the Terminal's browser tests and pictures: the demo's real
// hub makes it through the sandbox-provider suite's mock plugin (`e2e/sandbox-provider-suite/mock`, no account and no
// spend), puts the built `pill-node` in it, starts its real `sandbox-server` and dials it over the mock's TLS edge as it
// does any provider's. So the link, its `node_id` and `terminal_pty` in `sandboxes.list`, and the PTY are all real; only
// the provider is stood in for.
//
// The hub dials a sandbox at `https://` alone: the run's own test CA (`lib/testtls.mjs`) signs the edge's certificate, and
// the demo's hub alone trusts it (SSL_CERT_FILE, given to the demo as it starts: `withSandboxHub`).
//
// Every mock sandbox is on this machine, and each one's server takes the same port: one live one at a time. A second,
// for a list of several, is a row the hub keeps of a thread's sandbox (`keptAway`) whose link was never dialled: as after
// a hub starts again, it runs and nothing is connected.

import { execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { HUB, cmd, createdId, rows, sleep, withHubEnv } from "./integrations-live-node.mjs";
import { NO_WORKSPACE } from "../../../e2e/sandbox-provider-suite/lib/cat3harness.mjs";
import { makeTestTls } from "../../../e2e/sandbox-provider-suite/lib/testtls.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const MOCK = resolve(here, "../../../e2e/sandbox-provider-suite/mock/pill-sandbox-mock.mjs");
const KEY = "mock-key-for-the-terminal-tests";
const J = JSON.stringify;

/** The hub's list of a provider's sandboxes, as its owner reads it. */
export const listed = (hub, provider) => {
  const out = JSON.parse(execFileSync(HUB, ["read", "sandboxes.list", J({ ...(provider ? { provider } : {}), list: "live", per_page: 50 }), "--data", hub]).toString());
  if (out.ok === false) throw new Error(`sandboxes.list: ${J(out)}`);
  return (out.result ?? out).items ?? [];
};

/** `open()` (the app) on a demo hub that offers the Terminal and trusts this run's edge: `{ app, tls, dir }`. */
export async function withSandboxHub(open) {
  const dir = mkdtempSync(join(tmpdir(), "pill-live-sbx-"));
  const tls = makeTestTls(join(dir, "tls"), { quiet: true });
  const had = process.env.SSL_CERT_FILE;
  process.env.SSL_CERT_FILE = tls.bundle;
  try {
    // A sandbox's folder is in its own HOME, never a `/workspace` every one of them would share; no warm base is made.
    const app = await withHubEnv({ PILL_HUB_FEATURES: "terminal", PILL_HUB_SANDBOX_WORKSPACE: NO_WORKSPACE, PILL_HUB_SANDBOX_WARM_BASES: "0" }, open);
    return { app, tls, dir };
  } catch (e) {
    rmSync(dir, { recursive: true, force: true });
    throw e;
  } finally {
    if (had === undefined) delete process.env.SSL_CERT_FILE;
    else process.env.SSL_CERT_FILE = had;
  }
}

/**
 * The mock provider added as `name`, and a thread titled `title` in `project` whose turn made its sandbox: resolves once
 * the hub lists it with a terminal. `{ provider, thread, node, sandbox, drop(), back(), dial(), stop() }`: `drop` cuts its
 * link and keeps the provider's edge down (the sandbox runs on; the hub dials one with a terminal open again and again),
 * `back` lets the hub's own next try through, `dial` has the thread's next turn dial it too.
 */
export async function liveSandbox({ app, tls, dir }, { name = "Mock Cloud", title = "Build the landing page", project = null } = {}) {
  const at = join(dir, "plugin");
  mkdirSync(join(at, "mock-state"), { recursive: true });
  const program = join(at, "pill-sandbox-mock");
  copyFileSync(MOCK, program);
  chmodSync(program, 0o755);
  writeFileSync(join(at, "mock-state", "faults.json"), J({ endpoint_tls: { cert: tls.cert, key: tls.key }, no_warm_bases: true }));
  execFileSync(HUB, ["secret", "sandbox:mock", "--data", app.hub], { input: `${KEY}\n`, stdio: ["pipe", "ignore", "pipe"] });
  const added = cmd(app.hub, "sandbox_provider.add", { kind: "custom", plugin: program, name, credential: "sandbox:mock" });
  if (added?.ok === false) throw new Error(`sandbox_provider.add: ${J(added)}`);
  const provider = (rows(app.hub, "workspace")[0].sandbox_providers ?? []).find((p) => p.name === name);
  // The turn itself is nothing here: the hub makes the sandbox and dials it before the harness is looked for.
  cmd(app.hub, "harness.add", { name: "mock", version: "1", settings: { "env.PILL_E2E_GATEWAY": "{address}/v1" } });
  const thread = createdId(cmd(app.hub, "thread.create", { ...(project ? { project } : {}), title, harness: "mock" }));
  if (!thread) throw new Error("thread.create gave no thread");
  const target = cmd(app.hub, "thread.set_target", { thread, target: `sandbox:${provider.id}` });
  if (target?.ok === false) throw new Error(`thread.set_target: ${J(target)}`);
  const item = () => listed(app.hub, provider.id).find((s) => s.thread === thread);
  const until = async (ok, what, ms = 180_000) => {
    let last;
    for (const end = Date.now() + ms; Date.now() < end; await sleep(500)) if (ok((last = item()))) return last;
    const row = rows(app.hub, "thread").find((t) => t.id === thread);
    throw new Error(`${what}: the hub lists ${J(last ?? null)}; the thread's last turn ${J(row?.last_turn ?? null)}, sandbox ${J(row?.sandbox_status ?? null)}`);
  };
  // Its edge, once it is made (`edge-down`, read by the mock's proxy).
  let down = null;
  const up = (what) => until((s) => s?.state === "running" && s.terminal_pty === true, what);
  const dial = async () => {
    if (down) rmSync(down, { force: true });
    const sent = cmd(app.hub, "thread.send", { thread, text: "Say hello." });
    if (sent?.ok === false) throw new Error(`thread.send: ${J(sent)}`);
    return up("its sandbox never took a terminal");
  };
  const made = await dial();
  const box = join(at, "mock-state", "boxes", made.id);
  down = join(box, "edge-down");
  return {
    provider: provider.id,
    thread,
    node: made.node_id,
    sandbox: made.id,
    home: join(box, "home"),
    dial,
    async back() {
      rmSync(down, { force: true });
      return up("the hub never dialled it again for its open terminal");
    },
    async drop() {
      writeFileSync(down, "");
      writeFileSync(join(box, "drop-connections"), "");
      return until((s) => s?.state === "running" && s.terminal_pty === false, "its link never dropped", 60_000);
    },
    async stop() {
      // Its processes (the server, its shells, the edge) end with it.
      const boxes = join(at, "mock-state", "boxes");
      for (const id of existsSync(boxes) ? readdirSync(boxes) : []) {
        try {
          execFileSync(process.execPath, [program, "destroy", "--", id], { env: { PATH: process.env.PATH, PILL_SANDBOX_CREDENTIAL: KEY }, stdio: "ignore", timeout: 20_000 });
        } catch {}
      }
    },
  };
}

/** A thread's sandbox the hub keeps and is not connected to (as after it started again): listed as running, with no terminal. */
export function keptAway(hub, { provider, title, project = null, sandbox = "sb-kept-away", link = `nod_01JD00000000000000000000${String(10 + (Date.now() % 80))}` }) {
  const thread = createdId(cmd(hub, "thread.create", { ...(project ? { project } : {}), title, harness: "mock" }));
  if (!thread) throw new Error("thread.create gave no thread");
  const db = new DatabaseSync(join(hub, "sandbox_threads.db"));
  db.exec("PRAGMA busy_timeout = 5000");
  const now = Date.now();
  db.prepare("INSERT OR REPLACE INTO thread_sandboxes (thread_id, provider_id, sandbox_id, link_id, state, isolated, inbound, last_active_at, created_at, secret_key, closed, fresh) VALUES (?, ?, ?, ?, 'running', 1, 'default', ?, ?, ?, 0, 0)").run(thread, provider, sandbox, link, now - 240_000, now - 3_600_000, `sandbox_thread:${thread}`);
  db.close();
  return { thread, node: link, sandbox };
}

/** The mock's own word on its sandboxes' servers, for a failure. */
export const serverLog = (live) => {
  try {
    return readFileSync(join(live.home, ".pill", "sandbox-server.log"), "utf8").slice(-1500);
  } catch {
    return "";
  }
};
