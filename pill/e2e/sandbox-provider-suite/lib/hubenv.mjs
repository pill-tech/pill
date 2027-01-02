// The isolated ephemeral test hub: `pill-hub init` + `run` on the run's own
// hub-data (a fresh SQLite record and a fresh keys.db master key), every
// listener on a free 127.0.0.1 port, and the hub's own bundled local
// pill-node (PILL_HUB_LOCAL_NODE) as the thread's machine. Reuses
// pill/e2e/lib/hub.mjs (startHub) unchanged; every address it reads is
// checked loopback by the guard before use.
//
// A provider is registered as a member would: its key into the hub's store
// on standard input (`pill-hub secret`, never a command line), then
// `sandbox_provider.add` (kind custom, the plugin's path, the secret's name).

import { spawnSync } from "node:child_process";
import { existsSync, mkdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { locateBinaries, madeId, startHub, waitTranscript, entriesAfter, kindOf, lastSeqOf } from "../../lib/hub.mjs";
import { sleep } from "../../lib/proc.mjs";
import { assertLoopbackHub } from "./guard.mjs";

export { locateBinaries };

/** What the build has: the hub-level checks need pill-hub, and pill-node for jobs and threads. */
export function hubBuild(binDir) {
  const bins = locateBinaries(binDir ?? undefined);
  return { bins, hub: !!bins.hub, node: !!bins.node };
}

/**
 * Boots the test hub on the run's folder. `again` restarts it on the same
 * data (hub restart re-attach). Returns the lib/hub.mjs handle plus helpers.
 */
export async function bootHub(run, bins, { secrets, data = run.hubData, env = {} } = {}) {
  const sandboxLike = { env: (extra) => run.env(extra), hubData: data };
  const sandboxNode = bins.node ? sandboxNodeBin(run, bins.node) : null;
  const extraEnv = {
    PILL_HUB_HARNESSES: "off",
    PILL_HUB_SANDBOX_BESIDE: "off",
    // The hub's own warm bases (made in the background, under names of its own) are not what the suite tests,
    // and one saved at a live provider would bill with no prefix for the sweep to find it by: off.
    PILL_HUB_SANDBOX_WARM_BASES: "0",
    ...(sandboxNode?.path ? { PILL_HUB_SANDBOX_NODE_BIN: sandboxNode.path } : {}),
    // Category 3's (lib/cat3harness.mjs): the run's test CA beside the system's roots (SSL_CERT_FILE), git
    // trusting it on PATH, and the mock's thread workspaces kept in each sandbox's own HOME.
    ...env,
  };
  const hub = await startHub(sandboxLike, { bins, data, bundledNode: !!bins.node, workspace: "pill-e2e-sandbox-suite", owner: "E2E Owner", extraEnv });
  assertLoopbackHub(hub.clientsAddr);
  assertLoopbackHub(hub.nodesAddr);
  const h = decorate(hub, run, bins, secrets);
  h.sandboxNode = sandboxNode;
  h.extraEnv = env;
  return h;
}

/** The most a pill-node the hub puts into a sandbox may weigh (sandbox_bin.rs MAX_BIN_BYTES). */
export const SANDBOX_NODE_MOST = 256 * 1024 * 1024;

/**
 * The pill-node the hub puts into a thread's sandbox: the build's own when
 * it is under the hub's 256 MiB limit, else a stripped copy in the run
 * folder. That is enough for a build with debug info, not for one built at
 * opt-level 0 (~287 MiB stripped): `verify.sh build` makes one that fits.
 * `path` null, with `why`, when no copy under the limit can be made.
 */
export function sandboxNodeBin(run, node) {
  const size = statSync(node).size;
  if (size <= SANDBOX_NODE_MOST) return { path: node, bytes: size, stripped: false };
  const dir = join(run.root, "bin");
  mkdirSync(dir, { recursive: true });
  const out = join(dir, "pill-node");
  const r = spawnSync("strip", ["-o", out, node], { encoding: "utf8" });
  if (r.status === 0 && existsSync(out) && statSync(out).size <= SANDBOX_NODE_MOST) return { path: out, bytes: statSync(out).size, stripped: true };
  return { path: null, bytes: size, why: `pill-node is ${Math.round(size / 1048576)} MiB, past the hub's 256 MiB for a sandbox, and ${r.error ? "no strip is installed" : "stripping it did not bring it under"}: 'verify.sh build' makes one that fits, as does a release build` };
}

function decorate(hub, run, bins, secrets) {
  const threads = new Set();
  const jobs = new Set();
  const h = {
    raw: hub,
    data: hub.data,
    bins,
    threads,
    jobs,
    get clientsAddr() {
      return assertLoopbackHub(hub.clientsAddr);
    },
    cmd: (...a) => hub.cmd(...a),
    get: (...a) => hub.get(...a),
    read: (...a) => hub.read(...a),
    rows: (...a) => hub.rows(...a),
    cli: (...a) => hub.cli(...a),
    async stop() {
      return hub.stop();
    },
    /**
     * Stops the hub and boots it again on the same data. `whileDown` runs
     * between the two, with no hub up: what the restarted hub must find
     * changed (a provider fault cleared, say) that the running one must not.
     * One that throws leaves the hub stopped (nothing is booted again).
     */
    async restart({ whileDown } = {}) {
      await hub.stop();
      if (whileDown) await whileDown();
      const again = await bootHub(run, bins, { secrets, data: hub.data, env: h.extraEnv });
      for (const t of threads) again.threads.add(t);
      for (const j of jobs) again.jobs.add(j);
      return again;
    },
    /** The command names and each one's argument fields, from the hub's registry. */
    async registry() {
      const out = await hub.cli(["get", "commands"]);
      const list = out.ok ? (out.result ?? []) : [];
      const map = new Map();
      // Each command's whole schema too (nested properties, `$defs`): a field a top-level list cannot show.
      map.schemas = new Map();
      for (const c of Array.isArray(list) ? list : []) {
        if (!c?.name) continue;
        map.set(c.name, Object.keys(c?.args?.properties ?? {}));
        map.schemas.set(c.name, c?.args ?? {});
      }
      return map;
    },
    /** Whether the local node is connected. */
    async nodeOnline(ms = 90_000) {
      const end = Date.now() + ms;
      while (Date.now() < end) {
        const nodes = await hub.get("nodes");
        const list = nodes?.result?.nodes ?? [];
        const on = list.find((n) => n.connected);
        if (on) return on;
        await sleep(500);
      }
      throw new Error("the hub's local pill-node never connected");
    },
    /** Keeps a secret in the hub's store (stdin) and registers the plugin as a custom provider. */
    async addProvider({ program, name, credential, heavy = false }) {
      const secretName = `sandbox:${name.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`;
      if (credential) {
        secrets.add(credential);
        const s = await hub.secret(secretName, credential);
        if (!s.ok) throw new Error(`pill-hub secret: ${JSON.stringify(s).slice(0, 300)}`);
      }
      const add = await hub.cmd("sandbox_provider.add", { kind: "custom", plugin: program, name, ...(credential ? { credential: secretName } : {}), use_for_heavy_jobs: heavy });
      if (!add.ok) throw new Error(`sandbox_provider.add ${name}: ${JSON.stringify(add).slice(0, 400)}`);
      const p = await h.provider(name);
      if (!p) throw new Error(`the hub does not list provider ${name} after adding it`);
      return p;
    },
    async provider(name) {
      const ws = (await hub.rows("workspace"))[0];
      return (ws?.sandbox_providers ?? []).find((p) => p.name === name) ?? null;
    },
    async providers() {
      const ws = (await hub.rows("workspace"))[0];
      return ws?.sandbox_providers ?? [];
    },
    /** A project and a thread on the mock harness that ran one turn on the local node (so its jobs have a machine). */
    async threadWithMachine(title, { prefix }) {
      if (!h._seeded) {
        const ha = await hub.cmd("harness.add", { name: "mock", version: "1" });
        if (!ha.ok && !/exist|already/i.test(JSON.stringify(ha))) throw new Error(`harness.add: ${JSON.stringify(ha).slice(0, 300)}`);
        const pr = await hub.cmd("project.create", { name: `${prefix} project` });
        h._project = madeId(pr);
        if (!h._project) throw new Error(`project.create: ${JSON.stringify(pr).slice(0, 300)}`);
        const roles = await hub.rows("role");
        const hive = roles.find((r) => r?.scope?.project === h._project && r?.project_role === "hive");
        if (hive) await hub.cmd("role.update", { role: hive.id, harness: "mock", asks_first: "nothing" });
        h._seeded = true;
      }
      const t = await hub.cmd("thread.create", { project: h._project, title: `${prefix} ${title}`, harness: "mock" });
      const thread = madeId(t);
      if (!thread) throw new Error(`thread.create: ${JSON.stringify(t).slice(0, 300)}`);
      threads.add(thread);
      return { project: h._project, thread };
    },
    /** Sends a message and waits for the turn's own pieces. */
    async turn(thread, text, ms = 120_000) {
      const before = await lastSeqOf(hub, thread);
      const sent = await hub.cmd("thread.send", { thread, text });
      if (!sent.ok) throw new Error(`thread.send: ${JSON.stringify(sent).slice(0, 300)}`);
      const t0 = Date.now();
      const got = await waitTranscript(hub, thread, (entries) => entriesAfter(entries, before).some((e) => kindOf(e) !== "message"), ms, { after: before });
      return { ms: Date.now() - t0, entries: got.entries.length };
    },
    async jobStart(args) {
      const out = await hub.cmd("job.start", args);
      const id = madeId(out);
      if (id) jobs.add(id);
      return { out, id };
    },
    /** Stops every job the run started that still runs (the hub destroys its sandbox), and waits for each to end. */
    async drainJobs(ms = 120_000) {
      const end = Date.now() + ms;
      const open = [];
      for (const id of jobs) {
        const row = await h.job(id).catch(() => null);
        if (row && ["queued", "running", "starting", "asked"].includes(row.state)) {
          await hub.cmd("job.stop", { job: id }).catch(() => null);
          open.push(id);
        }
      }
      const left = [];
      for (const id of open) {
        try {
          await h.jobEnd(id, Math.max(1_000, end - Date.now()));
        } catch {
          left.push(id);
        }
      }
      return { stopped: open.length, left };
    },
    /**
     * The sandbox ids the hub made for the run, read before it stops: each
     * job's output ("made <id> on <provider>"), and each run thread's
     * sandbox as the member's `sandboxes.list` (live) shows it. That list
     * merges in the threads' sandboxes the hub keeps (sandbox_threads.db),
     * even at a provider that lists nothing itself. A run thread that went
     * to a sandbox (`sandbox_status` / `turn_in_sandbox` on its row) whose
     * sandbox shows nowhere is `unaccounted`: the sweep cannot rule it out.
     */
    async madeSandboxes({ provider } = {}) {
      const ids = new Set();
      const errors = [];
      for (const id of jobs) {
        const text = await h.jobOutput(id).catch(() => "");
        for (const m of text.matchAll(/\bmade (\S+) on \S/g)) ids.add(m[1]);
      }
      const threadBox = new Map();
      if (provider) {
        for (const t of threads) {
          for (let page = 1; page <= 50; page++) {
            const r = await hub.read("sandboxes.list", { provider, list: "live", q: t, page, per_page: 50 });
            if (!r?.ok) {
              errors.push(`sandboxes.list: ${JSON.stringify(r?.error ?? r).slice(0, 200)}`);
              break;
            }
            const res = r.result ?? {};
            for (const it of res.items ?? []) if (it?.thread === t && typeof it.id === "string") threadBox.set(t, it.id);
            if (!res.pages || page >= res.pages) break;
          }
        }
      }
      for (const id of threadBox.values()) ids.add(id);
      const rows = await hub.rows("thread").catch(() => []);
      const unaccounted = [];
      for (const t of threads) {
        const row = rows.find((r) => r.id === t);
        const wentToSandbox = !!(row && (row.sandbox_status || row.turn_in_sandbox || String(row.target ?? "").startsWith("sandbox:")));
        if (wentToSandbox && !threadBox.has(t) && String(row?.target ?? "").includes(provider ?? "\u0000")) unaccounted.push(t);
      }
      return { ids: [...ids], unaccounted, errors };
    },
    async job(id) {
      return (await hub.rows("job")).find((r) => r.id === id) ?? null;
    },
    /** Waits until a job is no longer queued or running. */
    async jobEnd(id, ms = 300_000) {
      const end = Date.now() + ms;
      let row = null;
      while (Date.now() < end) {
        row = await h.job(id);
        if (row && !["queued", "running", "starting", "asked"].includes(row.state)) return row;
        await sleep(500);
      }
      throw new Error(`job ${id} did not end in ${ms} ms (last: ${row?.state})`);
    },
    async jobOutput(id) {
      const r = await hub.read("job.output", { job: id });
      return (r?.result?.chunks ?? []).map((c) => c.text ?? "").join("");
    },
    /** The one-time device pairing the UI hook hands to a browser: a file only, never printed. */
    async pairDevice(dir) {
      const d = await hub.device("E2E UI QA browser");
      if (!d.ok || !d.token) throw new Error(`pill-hub device: ${JSON.stringify({ ok: d.ok, error: d.error })}`);
      secrets.add(d.token);
      mkdirSync(dir, { recursive: true });
      return d;
    },
  };
  return h;
}

/**
 * The SP-0b gates as the hub's registry shows them: a provider's max job
 * size and its Allow GPUs switch, and a job's own size / vCPU / RAM / GPU.
 *
 * `sandbox_provider.update`'s schema shows the Linux ceilings (`max_size`,
 * `max_vcpu`, `max_ram_gb`): a thread may propose them, always the owner's
 * to approve in Inbox. `allow_gpu`, `max_gpu` and `allow_macos` stay out of
 * it (`#[schemars(skip)]`): the member's alone, in Settings → Places, though
 * his own command line still takes them. An older SP-0b hub keeps the Linux
 * ones out too. So `job.start` is read as well, for those hubs and for
 * `allowGpu`: one whose `sandbox` takes `size` (or `vcpu`) and `gpu` is
 * SP-0b's, and so has the member's ceilings beside it. Either sign is
 * enough; neither is a hub from before SP-0b.
 */
export function sp0bGates(registry) {
  const upd = registry.get("sandbox_provider.update") ?? [];
  const job = jobSandboxFields(registry.schemas?.get?.("job.start"));
  const sized = job.has("size") || job.has("vcpu") || job.has("ram_gb");
  const gpu = job.has("gpu");
  const maxSize = upd.includes("max_size") || upd.includes("max_vcpu") || sized;
  const allowGpu = upd.includes("allow_gpu") || gpu;
  return { maxSize, allowGpu, present: maxSize || allowGpu, via: upd.some((f) => ["max_size", "max_vcpu", "allow_gpu"].includes(f)) ? "update_schema" : sized || gpu ? "job_start_schema" : null };
}

/**
 * The fields a `job.start`'s `sandbox` takes, from its schema: inline, or
 * through a `$ref` into `$defs` / `definitions`, under `anyOf` / `oneOf` /
 * `allOf` (an optional field is `anyOf: [{$ref}, {type: null}]`).
 */
export function jobSandboxFields(schema) {
  const out = new Set();
  if (!schema || typeof schema !== "object") return out;
  const defs = { ...(schema.definitions ?? {}), ...(schema.$defs ?? {}) };
  const seen = new Set();
  const walk = (node, depth = 0) => {
    if (!node || typeof node !== "object" || depth > 8) return;
    if (typeof node.$ref === "string") {
      const name = node.$ref.split("/").pop();
      if (seen.has(name)) return;
      seen.add(name);
      return walk(defs[name], depth + 1);
    }
    for (const k of Object.keys(node.properties ?? {})) out.add(k);
    for (const key of ["anyOf", "oneOf", "allOf"]) for (const n of node[key] ?? []) walk(n, depth + 1);
  };
  walk(schema.properties?.sandbox);
  return out;
}

export const hubDataExists = (run) => existsSync(join(run.hubData, "owner"));
