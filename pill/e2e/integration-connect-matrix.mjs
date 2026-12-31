#!/usr/bin/env node
// The built-in integration connect matrix: every built-in integration tried
// against a real, isolated, ephemeral `pill-hub` and a real `pill-node` paired
// with it — throwaway data folders and HOME, no release check, never the
// owner's hub, machines or secrets. For each manifest the OS runs it drives
// the hub's own commands, in the order Settings sends them:
//
//   integration.install → integration.connect → integration.profile_add →
//   integration.profile_secret_set (synthetic values) → integration.profile_test
//
// then reads the profile's row (`auth_state`, the client's "Connected"), runs
// the installed program's `--version` under a throwaway HOME with stdin
// closed, and for a hosted MCP server probes `initialize` and its OAuth
// discovery over HTTPS. A manifest the OS does not run is checked for a clean
// refusal. Every step has its own timeout, so one hung download or prompt is a
// finding, never a hung run. Findings are classified P1 / P2 / Minor
// (lib/integration-matrix/verdict.mjs); `--gate` exits non-zero on a P1 (a
// harness crash on a manifest, an unreadable profile row and a synthetic secret
// echoed back included), an install failure or a phantom Connected, so a
// release can block on it. `error_copy_jargon` (an error that leaks a raw
// reason) is a P2: in the report, never a gate breach.
//
//   node e2e/integration-connect-matrix.mjs --tier 1 --os linux \
//     --concurrency 6 --json out/matrix.json --markdown out/matrix.md [--gate]
//
// Flags: --tier 1|all (1: install + unsigned/synthetic probes; all: also the
// background health cycle), --os linux|macos, --only a,b, --skip a,b,
// --concurrency N, --install-timeout S, --test-timeout S, --health-ms MS,
// --bin-dir DIR, --json PATH, --markdown PATH, --gate, --keep, --static-only.
//
// Build first (on a cloud sandbox, never a laptop), into pill/target/release, where this looks:
//   cd pill && unset CARGO_TARGET_DIR && \
//     cargo build --release -p pill-hub --bin pill-hub -p pill-plugin --bin pill-dropbox-sign --bin pill-quickbooks --bin pill-zoho-cliq && \
//     cargo build --release --manifest-path crates/node/Cargo.toml --bin pill-node --bin pill-printenv --target-dir target
// (or scripts/integration-matrix-boat.sh, which builds them all and runs this)

import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync, readFileSync, existsSync } from "node:fs";
import { arch, platform } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { locateBinaries, missingBinariesHint, startHub, waitNodeOnline, PILL_ROOT } from "./lib/hub.mjs";
import { createSandbox } from "./lib/sandbox.mjs";
import { runCommand, sleep, startProcess } from "./lib/proc.mjs";
import { DEFAULT_TRACK, heldBack, loadCatalog, planFor, staticAudit, tally, trackOf, INTERACTIVE_FLOWS } from "./lib/integration-matrix/catalog.mjs";
import { VERSION_TIMEOUT_MS, builtInHelpers, fakeField, fakeSecret, remoteMcpProbe, versionProbe, versionTimeoutOf } from "./lib/integration-matrix/probes.mjs";
import { diskCheck, diskLine } from "./lib/integration-matrix/disk.mjs";
import { gateBreaches, needsSignIn, noteLine, secretEchoes, verdict } from "./lib/integration-matrix/verdict.mjs";
import { renderMarkdown } from "./lib/integration-matrix/render.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const CATALOG_DIR = join(PILL_ROOT, "plugins", "integrations");

/** The owner's connected built-ins (Wave 1A brief): called out on their own. */
export const OWNER_CONNECTED = ["uber", "zoho-cliq", "imessage", "google-places", "linear", "github", "emails", "browser-use-cloud", "run-cloud", "exa", "apple-notes", "wacli", "apple-reminders", "apple-calendar", "forgejo", "dia", "inbody", "perplexity", "better-stack", "agent-browser", "cloudflare", "aws"];

// ------------------------------------------------------------------ flags

/**
 * An install's timeout, with headroom for a full sweep (6 at a time on a busy build sandbox) and still short of a
 * hang. A program's `--version` timeout is probes.mjs's versionTimeoutOf.
 */
export const INSTALL_TIMEOUT_S = 600;
/**
 * The same for a release too large for a machine's usual caps (`large_install`: Lean's 608 MB toolchain, about a
 * minute alone and many times that in a full gate on a slow disk). Past the 17 min 15 s the hub itself waits for a
 * machine's install, so what fails it is Pill's own answer, never this harness giving up on an install Pill would
 * still finish. Either way out of time, the hub's or this one's, is an `install_timeout`.
 */
export const LARGE_INSTALL_TIMEOUT_S = 18 * 60;
export { VERSION_TIMEOUT_MS };

export function parseArgs(argv) {
  const o = { tier: "1", os: platform() === "darwin" ? "macos" : "linux", only: null, track: DEFAULT_TRACK, skip: [], concurrency: 6, installTimeout: INSTALL_TIMEOUT_S, largeInstallTimeout: LARGE_INSTALL_TIMEOUT_S, testTimeout: 150, healthMs: null, binDir: null, json: null, markdown: null, gate: false, keep: false, staticOnly: false };
  const list = (v) => String(v).split(",").map((s) => s.trim()).filter(Boolean);
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const [flag, inline] = a.includes("=") ? [a.slice(0, a.indexOf("=")), a.slice(a.indexOf("=") + 1)] : [a, null];
    const val = () => inline ?? argv[++i];
    switch (flag) {
      case "--tier": o.tier = val(); break;
      case "--os": o.os = val(); break;
      case "--only": o.only = list(val()); break;
      case "--track": o.track = val(); break;
      case "--skip": o.skip = list(val()); break;
      case "--concurrency": o.concurrency = Math.max(1, Math.min(16, Number(val()) || 6)); break;
      case "--install-timeout": o.installTimeout = o.largeInstallTimeout = Number(val()); break;
      case "--test-timeout": o.testTimeout = Number(val()); break;
      case "--health-ms": o.healthMs = Number(val()); break;
      case "--bin-dir": o.binDir = val(); break;
      case "--json": o.json = val(); break;
      case "--markdown": o.markdown = val(); break;
      case "--gate": o.gate = true; break;
      case "--keep": o.keep = true; break;
      case "--static-only": o.staticOnly = true; break;
      case "-h": case "--help": o.help = true; break;
      default: throw new Error(`unknown flag ${a}`);
    }
  }
  if (!["1", "all"].includes(o.tier)) throw new Error("--tier is 1 or all");
  if (!["linux", "macos"].includes(o.os)) throw new Error("--os is linux or macos");
  if (o.tier === "all" && o.healthMs == null) o.healthMs = 20_000;
  return o;
}

// ------------------------------------------------------------------ helpers

/** The answer's `output`, wherever the CLI's JSON keeps it. */
const outputOf = (j) => j?.result?.output ?? j?.output ?? null;
const errorOf = (j) => {
  const e = j?.error ?? j?.result?.error ?? outputOf(j)?.error;
  return typeof e === "string" ? e : e ? JSON.stringify(e) : null;
};
const rowId = (j) => outputOf(j)?.row?.id ?? j?.result?.row?.id ?? null;

/** How long `m`'s install may take, in seconds: `--install-timeout`, where given, for every one. */
export const installTimeoutOf = (m, opts) => (m.large_install ? opts.largeInstallTimeout : opts.installTimeout);

/** Runs a worker over `items`, `n` at a time. */
async function pool(items, n, work) {
  let next = 0;
  await Promise.all(Array.from({ length: Math.min(n, items.length) }, async () => {
    while (next < items.length) {
      const i = next++;
      await work(items[i], i);
    }
  }));
}

const version = (cmd, args = ["--version"]) => {
  try {
    return execFileSync(cmd, args, { stdio: ["ignore", "pipe", "ignore"], timeout: 10_000 }).toString().trim().split("\n")[0].slice(0, 60);
  } catch {
    return null;
  }
};

/** The single hub command: `pill-hub cmd` with its own timeout. `{ ok, json, error, ms, timedOut }`. */
function hubCaller(hub) {
  return async (name, args, timeoutS = 60) => {
    const t0 = Date.now();
    const r = await runCommand(hub.bins.hub, ["cmd", name, JSON.stringify(args), "--data", hub.data], { env: hub.env, timeoutMs: timeoutS * 1000 });
    const ms = Date.now() - t0;
    if (r.timedOut) return { ok: false, timedOut: true, ms, error: `no answer in ${timeoutS} s` };
    const line = String(r.stdout).trim().split("\n").filter(Boolean).pop() ?? "";
    let json = null;
    try {
      json = JSON.parse(line);
    } catch {}
    if (!json) return { ok: false, ms, error: (r.stderr || r.stdout || `exit ${r.code}`).trim().slice(-600) };
    const out = outputOf(json);
    const ok = json.ok !== false && out?.ok !== false;
    return { ok, ms, json, out, error: ok ? null : errorOf(json) };
  };
}

/** Pairs and starts a real `pill-node` with the hub: its own data folder and HOME, the run's toolchains on PATH. */
async function startNode(hub, sandbox, { name = "Audit node" } = {}) {
  if (!hub.bins.node) throw new Error("no pill-node build beside pill-hub");
  const paired = await hub.pair(name);
  if (!paired.ok || !paired.node || !paired.key) throw new Error(`pair: ${JSON.stringify(paired)}`);
  const addr = hub.nodesAddr;
  const env = sandbox.env({
    PILL_HUB: /^(ws|wss|unix):/.test(addr) ? addr : `ws://${addr}`,
    PILL_NODE_ID: paired.node,
    PILL_NODE_KEY: paired.key,
    PILL_NODE_DATA: sandbox.nodeData,
    PILL_ENGINE_PORT: "0",
    PILL_MACOS_COALITION_POOL: "0",
    PILL_OS_PERMISSIONS_PROBE: "0",
    RUST_LOG: process.env.RUST_LOG ?? "info",
  });
  const proc = startProcess(hub.bins.node, ["run"], { env });
  await waitNodeOnline(hub, paired.node, 90_000);
  return { id: paired.node, env, proc, stop: () => proc.stop(10_000) };
}

/**
 * The hub's profile rows, or why they could not be read: `{ rows }` or `{ error }`. Never an empty list for a failed
 * read (a check that reads nothing would pass every phantom-Connected rule).
 */
export async function readProfiles(hub) {
  try {
    const out = await hub.get("rows", { kind: "integration_profile" });
    if (!out?.ok || !Array.isArray(out.result)) return { error: `get rows integration_profile: ${String(out?.error ?? JSON.stringify(out)).slice(0, 300)}` };
    return { rows: out.result.map((r) => r?.row ?? r) };
  } catch (e) {
    return { error: `get rows integration_profile: ${String(e?.message ?? e).slice(0, 300)}` };
  }
}

/** A profile's state as the client reads it, from rows read; `{ unreadable, error }` when it cannot be. */
export function stateOf(read, id) {
  if (read.error) return { unreadable: true, error: read.error };
  const p = read.rows.find((x) => x?.id === id);
  if (!p) return { unreadable: true, error: `no integration_profile row ${id}` };
  return { auth_state: p.auth_state ?? null, auth_reason: p.auth_reason ?? null, last_tested_at: p.last_tested_at ?? null, last_health_error: p.last_health_error ?? null, failures: p.health_consecutive_failures ?? 0 };
}

/** How long a row just written may take to read back: the waits between reads while it is missing. */
export const READ_BACK_WAITS_MS = [250, 500, 1000, 2000];

/**
 * A profile's row, read again: its state as the client reads it. A row not there yet (the hub's read after its own
 * write) is read again, for at most READ_BACK_WAITS_MS in all; `reads` says how many it took when more than one. A
 * failed read is not retried, and a row still missing after the last is `{ unreadable }`.
 */
export async function profileState(hub, id, waits = READ_BACK_WAITS_MS) {
  let st = stateOf(await readProfiles(hub), id);
  let reads = 1;
  for (const ms of waits) {
    if (!st.unreadable || !/^no integration_profile row /.test(st.error ?? "")) break;
    await new Promise((r) => setTimeout(r, ms));
    st = stateOf(await readProfiles(hub), id);
    reads++;
  }
  return reads > 1 ? { ...st, reads } : st;
}

// ------------------------------------------------------------------ one manifest

/** Every step of one manifest this OS runs. `ctx.probe` stands in for `versionProbe` in the tests. */
export async function tryOne(ctx, m, acc = { steps: {}, repro: [], synthetic: [] }) {
  const { call, hub, node, sandbox, opts, probe = versionProbe } = ctx;
  const t0 = Date.now();
  const steps = acc.steps;
  const local = m.mode !== "remote_mcp";
  const short = (r) => ({ ok: r.ok, ms: r.ms, ...(r.timedOut ? { timedOut: true } : {}), ...(r.error ? { error: r.error } : {}) });
  const repro = acc.repro;
  const cmdLine = (name, args) => `pill-hub cmd ${name} '${JSON.stringify(args)}'`;

  // 1. Install, on the node (a hosted server has nothing to install).
  if (local) {
    const a = { integration_id: m.id, node_id: node.id };
    repro.push(cmdLine("integration.install", a));
    const r = await call("integration.install", a, installTimeoutOf(m, opts));
    steps.install = { ...short(r), installed: r.out?.installed ?? false, version: r.out?.version ?? null };
  }
  // 2. Connect (Settings' order: after the install).
  const connectArgs = { integration_id: m.id, ...(local ? { default_node: node.id } : {}), ...(m.provider ? { way: m.provider } : {}) };
  repro.push(cmdLine("integration.connect", connectArgs));
  const c = await call("integration.connect", connectArgs, 60);
  steps.connect = { ...short(c), id: rowId(c.json) };
  // 3. A profile, with synthetic fields.
  const fields = {};
  const fieldFakes = [];
  for (const f of m.fields) {
    const v = fakeField(f);
    if (v) {
      fields[f.name] = v.value;
      fieldFakes.push({ name: f.name, matched: v.matched });
    }
  }
  const base = { integration_id: m.id, name: "Audit", slug: "audit", account_label: "audit@example.invalid", ...(m.provider ? { provider: m.provider } : {}), ...(Object.keys(fields).length ? { fields } : {}) };
  let p = await call("integration.profile_add", base, 60);
  let pArgs = base;
  if (!p.ok && !p.timedOut && local) {
    pArgs = { ...base, node: node.id };
    const again = await call("integration.profile_add", pArgs, 60);
    if (again.ok) p = again;
  }
  repro.push(cmdLine("integration.profile_add", pArgs));
  const profile = rowId(p.json);
  steps.profile_add = { ...short(p), id: profile, fields: fieldFakes, state: profile ? await profileState(hub, profile) : null };
  // 4. Synthetic secrets, where the way in keeps any.
  // A hosted server's own-client secret (Slack's, HubSpot's) goes with its OAuth start, never to a machine.
  if (profile && m.secrets.length && m.flow !== "remote_mcp_oauth") {
    const secrets = {};
    const matched = [];
    for (const s of m.secrets.filter((s) => !s.optional)) {
      const f = fakeSecret(s);
      secrets[s.name] = f.value;
      acc.synthetic.push(f.value);
      matched.push(f.matched);
    }
    if (Object.keys(secrets).length) {
      repro.push(cmdLine("integration.profile_secret_set", { integration_id: m.id, profile_id: profile, secrets: Object.fromEntries(Object.keys(secrets).map((k) => [k, "<synthetic>"])) }));
      const s = await call("integration.profile_secret_set", { integration_id: m.id, profile_id: profile, secrets }, 60);
      steps.secrets = { ...short(s), keys: Object.keys(secrets), matched: matched.every(Boolean) };
    }
  }
  // 5. The host's check (the hub's own for a hosted server).
  if (profile) {
    const a = { integration_id: m.id, profile_id: profile };
    repro.push(cmdLine("integration.profile_test", a));
    const t = await call("integration.profile_test", a, opts.testTimeout);
    steps.test = { ...short(t), ok: t.timedOut ? false : (t.out?.ok ?? t.ok), summary: t.out?.summary ?? null, error: t.out?.error ?? t.error ?? null };
    steps.after_test = await profileState(hub, profile);
  }
  // 6. The program itself, run as a member's machine would: --version, stdin closed, throwaway HOME.
  // Run even after a refused install of a program Pill does not ship (Homebrew's, the system's): is it there anyway?
  if (local && m.program && (steps.install?.ok || ["brew_fallback", "system_binary"].includes(m.strategy))) {
    const home = mkdtempSync(join(sandbox.tmp, `v-${m.id}-`));
    steps.version = await probe({ program: m.program, nodeData: sandbox.nodeData, binDir: hub.bins.dir, env: node.env, home, timeoutMs: versionTimeoutOf(m) });
  }
  // 7. A hosted server's reachability and sign-in discovery.
  if (!local && m.remote_resolved.length) {
    const probeOne = (r) => (r.url ? remoteMcpProbe(r.url, { oauth: m.flow === "remote_mcp_oauth" }).then((x) => ({ ...x, ...(r.templated ? { template: r.template } : {}) })) : Promise.resolve({ url: r.template, template: r.template, cause: "templated_unresolved", verdict: "skip" }));
    steps.remote = await probeOne(m.remote_resolved[0]);
    if (m.remote_resolved.length > 1) steps.remote_more = await Promise.all(m.remote_resolved.slice(1).map(probeOne));
  }
  return { steps, profile, repro: repro.join(" && "), ms: Date.now() - t0 };
}

async function tryUnsupported(ctx, m, acc = { steps: {}, repro: [], synthetic: [] }) {
  const { call, node, opts } = ctx;
  const t0 = Date.now();
  const steps = acc.steps;
  const a = { integration_id: m.id, node_id: node.id };
  acc.repro.push(`pill-hub cmd integration.install '${JSON.stringify(a)}'`);
  const r = await call("integration.install", a, Math.min(opts.installTimeout, 120));
  steps.install = { ok: r.ok, ms: r.ms, installed: r.out?.installed ?? false, error: r.out?.error ?? r.error ?? null, ...(r.timedOut ? { timedOut: true } : {}) };
  const c = await call("integration.connect", { integration_id: m.id, default_node: node.id }, 60);
  steps.connect = { ok: c.ok, ms: c.ms, error: c.error, id: rowId(c.json) };
  return { steps, repro: `pill-hub cmd integration.install '${JSON.stringify(a)}'`, ms: Date.now() - t0 };
}

/** Manifests a live sign-in (Tier 3) should cover, and what each needs. */
export function tier3Candidates(catalog, results) {
  const byId = new Map(results.map((r) => [r.id, r]));
  return catalog
    .filter((m) => needsSignIn(m))
    .map((m) => {
      const r = byId.get(m.id);
      const owner = OWNER_CONNECTED.includes(m.id);
      const why = [owner ? "owner-connected" : null, r?.findings?.some((f) => f.severity === "P1" && !f.systemic) ? "P1 in Tier 1" : null, !m.has_test && m.mode !== "remote_mcp" ? "no test_args (only a live sign-in proves it)" : null, INTERACTIVE_FLOWS.has(m.flow) ? `interactive (${m.flow})` : null].filter(Boolean);
      const needs = m.flow === "api_key_guided" ? `${m.secrets.map((s) => s.name).join(", ") || "key"}${m.fields.length ? ` + ${m.fields.map((f) => f.name).join(", ")}` : ""}` : m.flow === "remote_mcp_oauth" ? "account to sign in (OAuth)" : m.flow === "qr_code" ? "a phone number to link" : m.flow === "device_code" ? "account (device code approval)" : `account (${m.flow})`;
      return { id: m.id, flow: m.flow, owner, why: why.join("; ") || "credentialed", needs, priority: (owner ? 0 : 2) + (why.includes("P1 in Tier 1") ? 0 : 1) };
    })
    .sort((a, b) => a.priority - b.priority || a.id.localeCompare(b.id));
}

// ------------------------------------------------------------------ main

export async function main(argv = process.argv.slice(2)) {
  const opts = parseArgs(argv);
  if (opts.help) {
    console.log(readFileSync(fileURLToPath(import.meta.url), "utf8").split("\n").filter((l) => l.startsWith("//")).map((l) => l.slice(3)).join("\n"));
    return 0;
  }
  const started = new Date();
  const full = loadCatalog(CATALOG_DIR, trackOf(opts.track).features);
  const unknown = (opts.only ?? []).filter((id) => !full.some((m) => m.id === id));
  // A typo in --only is an empty plan that passes: refused, as Tier 2 does.
  if (unknown.length) throw new Error(`--only: no such built-in: ${unknown.join(", ")}`);
  // The built-ins the hub holds back have no way in to try: it refuses to connect them.
  const held = heldBack(trackOf(opts.track).features);
  const asked = (opts.only ?? []).filter((id) => held.has(id));
  if (asked.length) throw new Error(`--only: held back, not offered to connect: ${asked.join(", ")}`);
  const catalog = full.filter((m) => !opts.skip.includes(m.id) && !held.has(m.id));
  const plan = planFor(catalog, { os: opts.os, only: opts.only });
  const staticNotes = (opts.only ? catalog.filter((m) => opts.only.includes(m.id)) : catalog).map((m) => ({ id: m.id, notes: staticAudit(m) }));
  const environment = {
    platform: platform(),
    arch: arch(),
    os_release: existsSync("/etc/os-release") ? (/PRETTY_NAME="([^"]+)"/.exec(readFileSync("/etc/os-release", "utf8"))?.[1] ?? null) : null,
    commit:
      process.env.PILL_MATRIX_COMMIT ||
      (() => {
        try {
          return execFileSync("git", ["rev-parse", "--short=12", "HEAD"], { cwd: PILL_ROOT, stdio: ["ignore", "pipe", "ignore"] }).toString().trim();
        } catch {
          return null;
        }
      })(),
    node_js: process.version,
    toolchains: { npm: version("npm"), uv: version("uv"), cargo: version("cargo"), brew: version("brew"), python3: version("python3"), git: version("git") },
    catalog_manifests: catalog.length,
    catalog_held_back: [...held],
    catalog_by_strategy: tally(catalog, "strategy"),
    catalog_by_mode: tally(catalog, "mode"),
    catalog_by_os: tally(catalog, (m) => m.os.join("+")),
  };
  console.error(`[matrix] ${catalog.length} manifests · ${plan.eligible.length} run on ${opts.os} · ${plan.other.length} not · concurrency ${opts.concurrency}`);
  const results = [];
  const synthetic = new Map();
  let sandbox = null;
  let hub = null;
  let node = null;
  let gate = null;
  try {
    if (!opts.staticOnly) {
      const bins = locateBinaries(opts.binDir ?? undefined);
      const hint = missingBinariesHint(bins, { helpers: builtInHelpers(), realNode: true });
      if (hint) throw new Error(hint);
      sandbox = createSandbox({ keep: opts.keep });
      // Before the hub and its installs share the disk.
      environment.disk = await diskCheck(sandbox.tmp);
      console.error(`[matrix] ${diskLine(environment.disk)}`);
      hub = await startHub(sandbox, { bins, extraEnv: { ...trackOf(opts.track).env, ...(opts.healthMs ? { PILL_INTEGRATION_HEALTH_CHECK_MS: String(opts.healthMs) } : {}) } });
      node = await startNode(hub, sandbox);
      const cat = await hub.read("integration.catalog", {});
      environment.hub_catalog_entries = cat?.result?.entries?.length ?? cat?.entries?.length ?? null;
      environment.node_capabilities = cat?.result?.node_capabilities?.[node.id] ?? null;
      const call = hubCaller(hub);
      const ctx = { call, hub, node, sandbox, opts };
      const work = [...plan.eligible.map((m) => ({ m, unsupported: false })), ...plan.other.map((m) => ({ m, unsupported: true }))];
      // Hosted servers cost nothing to install: run them beside the installs, never queued behind a slow download.
      work.sort((a, b) => Number(a.m.mode === "remote_mcp") - Number(b.m.mode === "remote_mcp"));
      let done = 0;
      await pool(work, opts.concurrency, async ({ m, unsupported }) => {
        let r;
        const acc = { steps: {}, repro: [], synthetic: [] };
        const t0 = Date.now();
        try {
          r = unsupported ? await tryUnsupported(ctx, m, acc) : await tryOne(ctx, m, acc);
        } catch (e) {
          // A throw is the harness's crash on this manifest: a P1 (verdict), with the steps that ran before it.
          r = { steps: acc.steps, error: String(e?.stack ?? e).slice(0, 600), repro: acc.repro.join(" && "), ms: Date.now() - t0 };
        }
        // The synthetic secrets stay in memory, never in the report: only where they came back.
        synthetic.set(m.id, acc.synthetic);
        const rec = { id: m.id, name: m.name, mode: m.mode, strategy: m.strategy, flow: m.flow, os_support: m.os, has_test: m.has_test, unsupported, ...r };
        results.push(rec);
        done++;
        const s = rec.steps;
        console.error(`[matrix] ${String(done).padStart(3)}/${work.length} ${m.id.padEnd(28)} ${unsupported ? "unsupported-os" : `${s.install ? (s.install.ok ? "inst:ok" : s.install.timedOut ? "inst:TIMEOUT" : "inst:FAIL") : "hosted"} ${s.test ? (s.test.ok ? "test:pass" : s.test.timedOut ? "test:HANG" : "test:fail") : "test:-"} state:${s.after_test?.auth_state ?? "-"}`} ${rec.ms}ms`);
      });
      // A background health cycle (`--tier all`): what the hub decides with nobody pressing Test.
      if (opts.healthMs) {
        const wait = Math.min(opts.healthMs * 2 + 15_000, 180_000);
        console.error(`[matrix] waiting ${Math.round(wait / 1000)} s for a background health cycle`);
        await sleep(wait);
        const read = await readProfiles(hub);
        for (const r of results) if (r.profile) r.steps.after_health = stateOf(read, r.profile);
      }
      environment.node_log_tail = `${node.proc?.stderr ?? ""}${node.proc?.stdout ?? ""}`.slice(-4000) || null;
    }
  } finally {
    await node?.stop?.().catch(() => {});
    await hub?.stop?.().catch(() => {});
    // A cleanup that fails (macOS: a program the sweep installed still writing
    // into the throwaway folder) is a note in the report, never a lost report.
    try {
      sandbox?.cleanup();
    } catch (e) {
      environment.cleanup_error = String(e?.message ?? e).slice(0, 300);
      console.error(`[matrix] cleanup: ${environment.cleanup_error}`);
    }
  }
  const byId = new Map(catalog.map((m) => [m.id, m]));
  for (const r of results) {
    const where = secretEchoes(synthetic.get(r.id), { steps: r.steps, error: r.error });
    if (where.length) r.steps.secret_echo = where;
  }
  for (const r of results) Object.assign(r, verdict(byId.get(r.id), r, { os: opts.os }));
  if (opts.staticOnly) for (const m of plan.eligible) results.push({ id: m.id, name: m.name, mode: m.mode, strategy: m.strategy, flow: m.flow, status: "static_only", findings: [], steps: {} });
  results.sort((a, b) => a.id.localeCompare(b.id));
  const sevTotals = {};
  for (const sev of ["P1", "P2", "Minor"]) {
    const fs = results.flatMap((r) => r.findings.filter((f) => f.severity === sev));
    sevTotals[sev] = { findings: fs.length, manifests: results.filter((r) => r.findings.some((f) => f.severity === sev)).length };
  }
  if (opts.gate) gate = { breaches: gateBreaches(results) };
  const report = {
    version: 1,
    kind: "integration-connect-matrix",
    run_id: `icm-${started.toISOString().replace(/[:.]/g, "-")}`,
    started_at: started.toISOString(),
    ms: Date.now() - started.getTime(),
    tier: opts.tier,
    os: opts.os,
    concurrency: opts.concurrency,
    environment,
    totals: { eligible: plan.eligible.length, other_os: plan.other.length, by_status: tally(results, "status"), by_severity: sevTotals },
    gate,
    owner_connected: OWNER_CONNECTED,
    results,
    static: staticNotes,
    tier3: tier3Candidates(catalog, results),
  };
  const write = (path, text) => {
    mkdirSync(dirname(resolve(path)), { recursive: true });
    writeFileSync(path, text);
    console.error(`[matrix] wrote ${path}`);
  };
  if (opts.json) write(opts.json, JSON.stringify(report, null, 2));
  if (opts.markdown) write(opts.markdown, renderMarkdown(report));
  // Each with why: the report itself may not outlive a sandbox whose job failed. Above the totals, which stay the tail.
  for (const b of gate?.breaches ?? []) console.error(`[matrix] breach ${b.id}:${b.kind}: ${noteLine(b.note)}`);
  // Said again here: the release gate shows only this log's last lines.
  if (environment.disk) console.error(`[matrix] ${diskLine(environment.disk)}`);
  console.error(`[matrix] ${JSON.stringify(report.totals)}`);
  if (gate?.breaches.length) {
    console.error(`[matrix] GATE FAIL: ${gate.breaches.length} breach(es); first: ${gate.breaches.slice(0, 5).map((b) => `${b.id}:${b.kind}`).join(", ")}`);
    return 1;
  }
  return 0;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().then(
    (code) => process.exit(code),
    (e) => {
      console.error(`[matrix] ${e?.stack ?? e}`);
      process.exit(2);
    },
  );
}
