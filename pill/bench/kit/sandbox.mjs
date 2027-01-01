// A bench world's own sandbox provider: where its read-only Contact's turns
// run. A contact that is not trusted runs only in an Isolated VM or in a
// sandbox of a provider that keeps its sandboxes isolated
// (`record/src/reduce/assistant.rs` `may_run_at`), never directly on a
// machine, and a bench world has no cloud account to make one with.
//
// So each world gets a copy of the sandbox provider suite's mock plugin
// (pill/e2e/sandbox-provider-suite/mock): it speaks the whole plugin
// protocol, so the hub makes the Contact's sandbox, puts a pill-node in it
// and dials it just as it does a real provider's. Its sandboxes are folders
// on this machine with a HOME of their own: they stand in for isolation and
// are NOT a security boundary. Every word a bench Contact says is the
// bench's own; never offer this provider outside a throwaway bench world.
//
// The hub dials a thread's sandbox at an `https://` address alone, so the
// mock serves TLS with a certificate made for this world, and only this
// world's hub trusts it (SSL_CERT_FILE: the system's roots and that one CA,
// whose key is deleted once it has signed).
//
// Linux alone: the pill-node put in a sandbox is a Linux one, which a folder
// on a Mac cannot run. There, the Contact takes the machine's Isolated VM
// when it has one (kit/seed.mjs `pinContactIsolated`).

import { spawnSync } from "node:child_process";
import { chmodSync, copyFileSync, existsSync, mkdirSync, statSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { makeTestTls } from "../../e2e/sandbox-provider-suite/lib/testtls.mjs";

const here = dirname(fileURLToPath(import.meta.url));

/** The provider's program, as the hub's record keeps it: the same path in a golden world and in every world restored from it. */
export const SANDBOX_PLUGIN = join(here, "sandbox-plugin.sh");

/** The mock plugin each world gets its own copy of (it keeps its state beside itself). */
export const SANDBOX_MOCK = join(here, "..", "..", "e2e", "sandbox-provider-suite", "mock", "pill-sandbox-mock.mjs");

/** The most a pill-node put into a sandbox may weigh (`hub/src/sandbox_bin.rs` MAX_BIN_BYTES). */
export const SANDBOX_NODE_MOST = 256 * 1024 * 1024;

const mib = (bytes) => `${Math.ceil(bytes / 1024 / 1024)} MiB`;

/**
 * `{ bin, why }`: `node`, or a stripped copy at `out` when it is too big for a
 * sandbox (it carries its symbols). A debug build stays too big without them:
 * `bin` is then null and `why` says so.
 */
export function sandboxNode(node, out, { most = SANDBOX_NODE_MOST, run = spawnSync } = {}) {
  const size = statSync(node).size;
  if (size <= most) return { bin: node, why: null };
  const none = (but) => ({ bin: null, why: `the pill-node is ${mib(size)}, past the hub's ${mib(most)} for a sandbox, and ${but}: use a release build, or \`cargo build --profile quick\`` });
  const r = run("strip", ["-o", out, node], { encoding: "utf8" });
  if (r.error?.code === "ENOENT") return none("there is no strip on PATH to make it smaller");
  if (r.status !== 0 || !existsSync(out)) return none(`strip failed (${String(r.stderr || r.error?.message || `exit ${r.status}`).trim().slice(0, 200)})`);
  const stripped = statSync(out).size;
  return stripped <= most ? { bin: out, why: null } : none(`still ${mib(stripped)} stripped`);
}

const quoted = (s) => `'${String(s).replaceAll("'", "'\\''")}'`;

/**
 * Sets up a world's sandbox provider under `root` (its folder; `tmp` is its
 * TMPDIR) for its `node` binary. Answers `{ plugin, env, why }`: the program
 * to add to the hub and the variables its hub is started with, or `plugin`
 * null, no variables and `why` this world can have none.
 */
export function prepareSandbox({ root, tmp = join(root, "tmp"), node, platform = process.platform, tls = makeTestTls, most = SANDBOX_NODE_MOST }) {
  const none = (why) => ({ plugin: null, env: {}, why });
  if (platform !== "linux") return none(`a bench sandbox runs a Linux pill-node, and this machine is ${platform}`);
  // A short name: the sockets a sandbox's harness opens live under it, and a socket's path may be 107 bytes at most.
  const dir = join(root, "sbx");
  mkdirSync(join(dir, "mock-state"), { recursive: true, mode: 0o700 });
  mkdirSync(tmp, { recursive: true });
  const { bin, why } = sandboxNode(node, join(dir, "pill-node"), { most });
  if (!bin) return none(why);
  let made;
  try {
    made = tls(join(dir, "tls"), { quiet: true });
  } catch (err) {
    if (err?.noOpenssl) return none("no openssl on PATH to make the sandbox's certificate with");
    // Every world is set up here, most with no Contact to run: a gap for the one that has, never the end of the others.
    return none(`the sandbox's certificate was not made (${String(err?.message ?? err).replace(/\s+/g, " ").trim().slice(0, 200)})`);
  }
  // SSL_CERT_FILE replaces the system's roots: without them in the bundle, the hub could dial nothing else.
  if (!made.system) return none(made.note);
  const mock = join(dir, "mock.mjs");
  copyFileSync(SANDBOX_MOCK, mock);
  chmodSync(mock, 0o755);
  writeFileSync(join(dir, "mock-state", "faults.json"), JSON.stringify({ endpoint_tls: { cert: made.cert, key: made.key }, no_warm_bases: true, no_gpus: true }));
  const program = join(tmp, "bench-sandbox");
  writeFileSync(program, `#!/bin/sh\nexec ${quoted(process.execPath)} ${quoted(mock)} "$@"\n`);
  chmodSync(program, 0o755);
  return {
    plugin: SANDBOX_PLUGIN,
    env: {
      SSL_CERT_FILE: made.bundle,
      PILL_HUB_SANDBOX_NODE_BIN: bin,
      PILL_HUB_SANDBOX_WARM_BASES: "0",
      // A folder no one can make: each sandbox keeps its workspace in its own HOME, never one they all share on this machine.
      PILL_HUB_SANDBOX_WORKSPACE: "/proc/pill-e2e-no-workspace",
    },
    why: null,
  };
}
