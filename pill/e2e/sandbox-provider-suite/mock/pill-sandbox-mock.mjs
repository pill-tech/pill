#!/usr/bin/env node
// pill-sandbox-mock: a faithful, zero-cost local Pill Sandbox Plugin (API 1,
// with the v1.1 thread-sandbox commands and the v1.2 additions:
// `endpoint.headers` and `describe.resources`). Used by the sandbox-provider
// suite to prove the harness itself end to end, with no account and no spend.
//
// Each "sandbox" is a folder beside this program (`mock-state/boxes/<id>`):
// `work/` is the work folder `exec` runs in and `sync` copies back, `home/`
// its HOME, and its `pkill` and `pgrep` reach its own processes alone, as they
// do where a sandbox is a machine of its own. Its private `endpoint` is a
// small token-checking edge proxy on 127.0.0.1 (a loopback http:// URL, which a
// hub takes from tests alone), so the closed-inbound and WebSocket checks dial
// something real.
//
// The hub clears the environment of every call (PATH, HOME, TMPDIR, LANG and
// the secret alone), so everything this program needs is found beside it:
// the state, and `mock-state/faults.json`, the fault-injection knobs a test
// writes (see FAULTS below). Never reads a secret from disk.

import { spawn, spawnSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { chmodSync, cpSync, existsSync, lstatSync, mkdirSync, readFileSync, readdirSync, readlinkSync, renameSync, rmSync, statSync, writeFileSync, appendFileSync } from "node:fs";
import { createConnection, createServer } from "node:net";
import { createServer as createTlsServer } from "node:tls";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SELF = fileURLToPath(import.meta.url);
const HERE = dirname(process.argv[1] ? resolve(process.argv[1]) : SELF);
const STATE = join(HERE, "mock-state");
const BOXES = join(STATE, "boxes");
const WARM = join(STATE, "warm");

/**
 * Fault-injection knobs, read from mock-state/faults.json on every call:
 *   slow_describe_ms     describe sleeps this long first (the hub gives it 2 s)
 *   leak_secret          "stdout" | "stderr" | "error": prints the credential back
 *   plain_error          errors as a bare stack trace on stderr, no JSON
 *   undeclared_ok        answers an undeclared command with exit 0 (a conformance bug)
 *   unknown_exit_2       answers a made-up command with exit 2 unknown_command (as the Rust SDK does)
 *   create_fail          { code, times? }: create fails with that code (times: only the first n)
 *   rate_limit_creates   the first n creates fail with rate_limited (HTTP 429)
 *   capacity             at most this many running sandboxes, then capacity_exhausted
 *   snapshot_expired     true, or a list of sandbox ids: resume fails with snapshot_expired
 *   destroy_fail         true: destroy fails and keeps the sandbox (a billable orphan)
 *   destroy_fail_times   destroy fails only the first n times
 *   list_page_size       items per `list` / `warm list` page (default 3)
 *   no_warm_bases        warm_bases undeclared: every `warm` command exits 3
 *   no_gpus              describe.resources.gpus empty
 *   gpu_payment_required a create with a listed --gpu fails payment_required (a Free plan with no GPU)
 *   endpoint_auth        "both" (default: `?_token=` and the v1.2 header), "url" or "headers"
 *   endpoint_not_private endpoint fails not_private unless --public
 *   endpoint_url_stderr  writes the private URL to stderr too (a spec violation)
 *   isolation_broken     --isolated sandboxes still get the account's environment
 *   isolation_ignored    describe drops `isolated` from `create`
 *   slow_create_ms       create makes the sandbox, then takes this long to answer (a slow provider)
 *   trailing_log         prints a log line after its JSON answer (the hub reads the last line alone)
 *   list_fail            every `list` / `warm list` fails (unavailable)
 *   list_fail_times      only the first n `list` calls fail
 *   no_owning_thread     owning_thread undeclared, and list items carry no thread or name
 *   endpoint_tls         { cert, key }: a private endpoint is served over TLS with this certificate
 *                        (an `https://127.0.0.1:<port>/` URL, as a hub takes outside tests), not plain http
 *   box_skel             a folder copied into every new sandbox's HOME: what a provider's base image
 *                        brings (category 3's scripted harness stand-in at ~/.local/bin)
 *   twin_conformance     a create for thread pill-conformance also makes a second one (another
 *                        engineer's `plugin test --live` on the same account, made after any baseline)
 */
function faults() {
  try {
    return JSON.parse(readFileSync(join(STATE, "faults.json"), "utf8"));
  } catch {
    return {};
  }
}

const F = faults();
const CRED = process.env.PILL_SANDBOX_CREDENTIAL || process.env.MOCK_SANDBOX_TOKEN || "";

function log(cmd, args) {
  try {
    mkdirSync(STATE, { recursive: true });
    // Never the credential, never an endpoint token: the command and its options alone.
    appendFileSync(join(STATE, "calls.log"), `${JSON.stringify({ at: Date.now(), cmd, args: args.filter((a) => !a.includes(CRED || "\u0000never")) })}\n`);
  } catch {}
}

function answer(obj) {
  let text = JSON.stringify(obj);
  if (F.leak_secret === "stdout" && CRED) text = JSON.stringify({ ...obj, debug: `using key ${CRED}` });
  if (F.leak_secret === "stderr" && CRED) process.stderr.write(`debug: auth with ${CRED}\n`);
  process.stdout.write(`${text}\n`);
  if (F.trailing_log) process.stdout.write("mock: done\n");
  process.exit(0);
}

function fail(code, message = code, exit = 1) {
  if (F.plain_error) {
    process.stderr.write(`Error: ${message}\n    at mock (${SELF}:1:1)\n`);
    process.exit(exit);
  }
  const msg = F.leak_secret === "error" && CRED ? `${message} (key ${CRED})` : message;
  process.stdout.write(`${JSON.stringify({ error: { code, message: msg } })}\n`);
  process.exit(exit);
}

const unsupported = () => (F.undeclared_ok ? answer({ ok: true }) : fail("unsupported", "not declared by this provider", 3));
const needKey = () => {
  if (!CRED) fail("unauthorized", "no key: PILL_SANDBOX_CREDENTIAL is not set");
};

const RESOURCES = () => ({
  sizes: [
    { name: "small", vcpu: 2, ram_gb: 4 },
    { name: "default", vcpu: 4, ram_gb: 8 },
    { name: "large", vcpu: 8, ram_gb: 16 },
  ],
  default_vcpu: 4,
  default_ram_gb: 8,
  max_vcpu: 8,
  max_ram_gb: 16,
  gpus: F.no_gpus ? [] : ["T4", "A100"],
});

function describe() {
  if (F.slow_describe_ms) spawnSync("sleep", [String(F.slow_describe_ms / 1000)]);
  const create = ["project", "ttl", "from", "inbound", ...(F.isolation_ignored ? [] : ["isolated"]), "size", "vcpu", "ram_gb", "gpu"];
  answer({
    api: 1,
    name: "Mock Cloud",
    secrets: ["MOCK_SANDBOX_TOKEN"],
    setup_url: "https://mock-cloud.example.com/keys",
    create,
    fields: {
      active_count: true,
      live_sandboxes: true,
      owning_thread: !F.no_owning_thread,
      image: true,
      age: true,
      resources: true,
      stop_action: true,
      warm_bases: !F.no_warm_bases,
    },
    capabilities: { endpoint: true, resume: true, closed_inbound: "private-only" },
    resources: RESOURCES(),
    tier: { id: "free", label: "Mock Free", source: "config", available: ["live_sandboxes", "warm_bases"], unavailable: [{ feature: "gpu_h100", label: "H100 GPUs", reason: "Requires the Mock Team plan" }] },
  });
}

// ------------------------------------------------------------------ args

// What no sandbox id holds, plain spaces aside: controls, white space, blanks and whatever joins, turns round or hides
// text. The set the hub and the sandbox SDK hold an id to (`pill_proto::places::sandbox_id_takes`, the SDK's `id_takes`).
const ID_REFUSED =
  /(?! )[\p{Cc}\p{White_Space}\u00AD\u034F\u061C\u115F\u1160\u17B4\u17B5\u180B-\u180F\u200B-\u200F\u202A-\u202E\u2060-\u206F\u2800\u3164\uFE00-\uFE0F\uFEFF\uFFA0\uFFF0-\uFFFB\u{1BCA0}-\u{1BCA3}\u{1D173}-\u{1D17A}\u{E0000}-\u{E0FFF}]/u;

/** Why `id` is no sandbox's, or null. `destroy` alone (`letGo`) takes one kept from before ids were held to what shows, as the hub still asks for it. */
function idRefused(id, letGo) {
  if (!id) return "name the sandbox after `--`";
  if (id.startsWith("-")) return "a sandbox's id does not start with `-`";
  if (letGo ? /[\0\n\r]/.test(id) : ID_REFUSED.test(id)) return "a sandbox's id holds no line break, control or invisible character";
  return null;
}

/** Options before `--`, and the id and rest after it. Ids are checked as the spec has them (`idRefused`). */
function parse(argv, { letGo = false } = {}) {
  const opts = {};
  const flags = new Set();
  const at = argv.indexOf("--");
  const before = at >= 0 ? argv.slice(0, at) : argv;
  let after = at >= 0 ? argv.slice(at + 1) : [];
  const take = (list) => {
    const rest = [];
    for (let i = 0; i < list.length; i++) {
      const a = list[i];
      if (a === "--isolated" || a === "--public") flags.add(a.slice(2));
      else if (a.startsWith("--")) opts[a.slice(2)] = list[++i];
      else rest.push(a);
    }
    return rest;
  };
  take(before);
  let id = null;
  if (at >= 0) {
    id = after[0] ?? null;
    after = after.slice(1);
    const why = idRefused(id, letGo);
    if (why) fail("invalid_input", why, 2);
  }
  return { opts, flags, id, after };
}

// ------------------------------------------------------------------ boxes

const boxDir = (id) => join(BOXES, id);
const metaOf = (id) => {
  if (!/^[A-Za-z0-9._-]+$/.test(id)) return null;
  try {
    return JSON.parse(readFileSync(join(boxDir(id), "meta.json"), "utf8"));
  } catch {
    return null;
  }
};
const saveMeta = (m) => {
  const tmp = join(boxDir(m.id), `meta.json.${process.pid}`);
  writeFileSync(tmp, JSON.stringify(m));
  renameSync(tmp, join(boxDir(m.id), "meta.json"));
};
const allBoxes = () => {
  if (!existsSync(BOXES)) return [];
  return readdirSync(BOXES)
    .map(metaOf)
    .filter(Boolean)
    .sort((a, b) => a.created_at - b.created_at || a.id.localeCompare(b.id));
};
const mustBox = (id) => metaOf(id) ?? fail("not_found", `no sandbox ${id}`);

function bytesUnder(dir) {
  let n = 0;
  const walk = (d) => {
    for (const e of readdirSync(d, { withFileTypes: true })) {
      const p = join(d, e.name);
      if (e.isDirectory()) walk(p);
      else if (e.isFile()) n += statSync(p).size;
    }
  };
  if (existsSync(dir)) walk(dir);
  return n;
}

/** Ends every process that runs in the box (by its working folder) and its edge proxies. */
function endProcesses(m) {
  for (const p of Object.values(m.proxies ?? {})) {
    try {
      process.kill(p.pid, "SIGKILL");
    } catch {}
  }
  m.proxies = {};
  if (process.platform !== "linux") return;
  const root = boxDir(m.id);
  for (const pid of readdirSync("/proc").filter((d) => /^\d+$/.test(d))) {
    if (Number(pid) === process.pid) continue;
    let cwd = "";
    try {
      cwd = readlinkSync(`/proc/${pid}/cwd`);
    } catch {
      continue;
    }
    if (cwd === root || cwd.startsWith(`${root}/`)) {
      try {
        process.kill(Number(pid), "SIGKILL");
      } catch {}
    }
  }
}

/**
 * `pkill` and `pgrep` for the box, first on its PATH: the machine's own, held to processes started in this box (by the
 * `MOCK_SANDBOX_ID` they began with). Every box shares one machine, and the hub starts a sandbox's server by ending any
 * `pill-node sandbox-server` it finds: unheld, one box starting would end every other's, another hub's too.
 */
function ownProcessTools(id) {
  if (process.platform !== "linux") return;
  const pgrep = (process.env.PATH || "/usr/local/bin:/usr/bin:/bin").split(":").map((d) => join(d, "pgrep")).find((f) => existsSync(f));
  if (!pgrep) return;
  const d = join(boxDir(id), "sbin");
  mkdirSync(d, { recursive: true });
  // The script's own shells are left out by their command line, which a pattern may match (`pkill -f`).
  const mine = `for p in $("${pgrep}" "$@"); do
  cmp -s "/proc/$p/cmdline" "/proc/$$/cmdline" && continue
  tr '\\0' '\\n' < "/proc/$p/environ" 2>/dev/null | grep -qx "MOCK_SANDBOX_ID=${id}" || continue`;
  const tools = {
    pgrep: `#!/bin/sh\nfound=1\n${mine}\n  echo "$p"; found=0\ndone 2>/dev/null\nexit $found\n`,
    pkill: `#!/bin/sh\nsig=-TERM\ncase "\${1:-}" in -[0-9]*|-[A-Z][A-Z]*) sig="$1"; shift ;; esac\nfound=1\n${mine}\n  kill "$sig" "$p" && found=0\ndone 2>/dev/null\nexit $found\n`,
  };
  for (const [name, text] of Object.entries(tools)) {
    writeFileSync(join(d, name), text);
    chmodSync(join(d, name), 0o755);
  }
}

function accountSecret() {
  return `acct-${createHash("sha256").update(`mock-account:${CRED}`).digest("hex").slice(0, 24)}`;
}

function boxEnv(m) {
  const env = {
    PATH: `${join(boxDir(m.id), "sbin")}:${process.env.PATH ?? "/usr/local/bin:/usr/bin:/bin"}`,
    HOME: join(boxDir(m.id), "home"),
    LANG: process.env.LANG ?? "C.UTF-8",
    TMPDIR: process.env.TMPDIR ?? "/tmp",
    MOCK_SANDBOX_ID: m.id,
  };
  if (!m.isolated || F.isolation_broken) env.MOCK_ACCOUNT_API_KEY = m.account_key ?? accountSecret();
  return env;
}

function create(p) {
  needKey();
  const { opts, flags } = p;
  // A strict parser, as pill-sandbox-sdk's: an option it does not know is refused, never ignored.
  const known = ["image", "thread", "project", "ttl", "from", "inbound", "size", "vcpu", "ram_gb", "gpu"];
  const unknown = Object.keys(opts).filter((k) => !known.includes(k));
  if (unknown.length) fail("invalid_input", `create takes no --${unknown[0]}`, 2);
  if (!opts.image) fail("invalid_input", "create needs --image", 2);
  if (!opts.thread) fail("invalid_input", "create needs --thread", 2);
  if (opts.inbound !== undefined && !["open", "private-only"].includes(opts.inbound)) fail("invalid_input", `unknown inbound mode ${opts.inbound}`, 2);
  const res = RESOURCES();
  if (opts.size !== undefined && !res.sizes.some((s) => s.name === opts.size)) fail("invalid_input", `no size ${opts.size}`, 2);
  if (opts.vcpu !== undefined && !(Number(opts.vcpu) >= 1 && Number(opts.vcpu) <= res.max_vcpu)) fail("invalid_input", `vcpu ${opts.vcpu} is past ${res.max_vcpu}`, 2);
  if (opts.ram_gb !== undefined && !(Number(opts.ram_gb) >= 1 && Number(opts.ram_gb) <= res.max_ram_gb)) fail("invalid_input", `ram_gb ${opts.ram_gb} is past ${res.max_ram_gb}`, 2);
  if (opts.gpu !== undefined && !res.gpus.includes(opts.gpu)) fail("invalid_input", `no GPU ${opts.gpu} here`, 2);
  if (opts.gpu !== undefined && F.gpu_payment_required) fail("payment_required", "403 template_not_allowed: this plan has no GPU template");
  const counter = (name) => {
    const f = join(STATE, `${name}.count`);
    const n = existsSync(f) ? Number(readFileSync(f, "utf8")) || 0 : 0;
    writeFileSync(f, String(n + 1));
    return n;
  };
  if (F.rate_limit_creates && counter("rate") < F.rate_limit_creates) fail("rate_limited", "429 Too Many Requests: slow down");
  if (F.create_fail) {
    const times = F.create_fail.times;
    if (times === undefined || counter("create_fail") < times) fail(F.create_fail.code ?? "create_failed", F.create_fail.message ?? "the provider would not make a sandbox");
  }
  if (F.capacity !== undefined && allBoxes().filter((b) => b.state !== "stopped").length >= F.capacity) fail("capacity_exhausted", "no room for another sandbox now");
  let base = null;
  if (opts.from !== undefined) {
    base = warmFind(opts.from);
    if (!base || base.state !== "ready") fail("not_found", `no warm base ${opts.from}`);
  }
  const id = `mock-${randomBytes(6).toString("hex")}`;
  const d = boxDir(id);
  mkdirSync(join(d, "work"), { recursive: true });
  mkdirSync(join(d, "home"), { recursive: true });
  ownProcessTools(id);
  const sized = res.sizes.find((s) => s.name === (opts.size ?? (res.sizes.some((s) => s.name === opts.image) ? opts.image : "default")));
  const m = {
    id,
    name: opts.thread ?? null,
    thread: opts.thread ?? null,
    project: opts.project ?? null,
    image: base ? `warm:${base.name}` : opts.image,
    from: base?.name ?? null,
    inbound: opts.inbound ?? "open",
    isolated: flags.has("isolated") && !F.isolation_ignored,
    vcpu: Number(opts.vcpu ?? sized?.vcpu ?? res.default_vcpu),
    mem_gb: Number(opts.ram_gb ?? sized?.ram_gb ?? res.default_ram_gb),
    gpu: opts.gpu ?? null,
    ttl: opts.ttl ? Number(opts.ttl) : null,
    created_at: Date.now(),
    state: "running",
    token: randomBytes(16).toString("hex"),
    header_token: randomBytes(16).toString("hex"),
    proxies: {},
    account_key: accountSecret(),
  };
  if (base) {
    cpSync(join(WARM, base.dir, "work"), join(d, "work"), { recursive: true, verbatimSymlinks: true, preserveTimestamps: true });
    if (m.isolated) rmSync(join(d, "home", ".mock"), { recursive: true, force: true });
  }
  if (F.box_skel && existsSync(F.box_skel)) cpSync(F.box_skel, join(d, "home"), { recursive: true, verbatimSymlinks: true });
  if (!m.isolated || F.isolation_broken) {
    // What a provider account leaves in a sandbox it trusts: a credential file in HOME.
    mkdirSync(join(d, "home", ".mock"), { recursive: true });
    writeFileSync(join(d, "home", ".mock", "credentials"), `api_key = ${m.account_key}\n`, { mode: 0o600 });
  }
  saveMeta(m);
  if (F.twin_conformance && m.thread === "pill-conformance") {
    const twin = { ...m, id: `mock-${randomBytes(6).toString("hex")}`, created_at: Date.now(), proxies: {} };
    mkdirSync(join(boxDir(twin.id), "work"), { recursive: true });
    mkdirSync(join(boxDir(twin.id), "home"), { recursive: true });
    ownProcessTools(twin.id);
    saveMeta(twin);
    appendFileSync(join(STATE, "twins"), `${twin.id}\n`);
  }
  if (F.slow_create_ms) spawnSync("sleep", [String(F.slow_create_ms / 1000)]);
  answer({ id, state: "starting", ...(base ? {} : { image: sized?.name ?? opts.image }) });
}

function status({ id }) {
  needKey();
  const m = mustBox(id);
  answer({ id, state: m.state });
}

function exec({ id, after }) {
  needKey();
  const m = mustBox(id);
  if (m.state !== "running") fail("not_running", `sandbox ${id} is ${m.state}`);
  if (!after.length) fail("invalid_input", "exec needs a command", 2);
  // stdin, stdout and stderr are this process's own: passed through byte for byte.
  const child = spawn(after[0], after.slice(1), { cwd: join(boxDir(id), "work"), env: boxEnv(m), stdio: "inherit" });
  child.on("error", (e) => {
    process.stderr.write(`${after[0]}: ${e.message}\n`);
    process.exit(127);
  });
  child.on("exit", (code, signal) => process.exit(code ?? (signal ? 128 + 9 : 1)));
}

function sync({ id, opts }) {
  needKey();
  const m = mustBox(id);
  if (!opts.to) fail("invalid_input", "sync needs --to", 2);
  mkdirSync(opts.to, { recursive: true });
  const src = join(boxDir(m.id), "work");
  cpSync(src, opts.to, { recursive: true, verbatimSymlinks: true, preserveTimestamps: true, force: true });
  // cpSync keeps file modes; folders' modes are set as they were.
  const fixDirs = (s, t) => {
    for (const e of readdirSync(s, { withFileTypes: true })) {
      if (e.isDirectory()) fixDirs(join(s, e.name), join(t, e.name));
    }
    try {
      spawnSync("chmod", [(lstatSync(s).mode & 0o7777).toString(8), t]);
    } catch {}
  };
  fixDirs(src, opts.to);
  answer({ bytes: bytesUnder(src) });
}

function destroy({ id }) {
  needKey();
  const m = metaOf(id);
  if (m) {
    const f = join(STATE, "destroy_fail.count");
    const n = existsSync(f) ? Number(readFileSync(f, "utf8")) || 0 : 0;
    if (F.destroy_fail || (F.destroy_fail_times && n < F.destroy_fail_times)) {
      writeFileSync(f, String(n + 1));
      fail("unavailable", `the provider could not destroy ${id} now`);
    }
    endProcesses(m);
    rmSync(boxDir(id), { recursive: true, force: true });
  }
  answer({ id, state: "destroyed" });
}

function page(items, cursor) {
  const size = Math.max(1, Number(F.list_page_size ?? 3));
  const start = cursor ? Number(cursor) : 0;
  if (!Number.isInteger(start) || start < 0) fail("invalid_input", "bad cursor", 2);
  const slice = items.slice(start, start + size);
  return { slice, next: start + size < items.length ? String(start + size) : null };
}

function listFails() {
  if (F.list_fail) return true;
  if (!F.list_fail_times) return false;
  const f = join(STATE, "list_fail.count");
  const n = existsSync(f) ? Number(readFileSync(f, "utf8")) || 0 : 0;
  writeFileSync(f, String(n + 1));
  return n < F.list_fail_times;
}

function list({ opts }) {
  needKey();
  if (listFails()) fail("unavailable", "the provider's list is down");
  const now = Date.now();
  const { slice, next } = page(allBoxes(), opts.cursor);
  answer({
    sandboxes: slice.map((m) => ({
      id: m.id,
      ...(F.no_owning_thread ? {} : { name: m.name, thread: m.thread, project: m.project }),
      image: m.image,
      up_s: Math.round((now - m.created_at) / 1000),
      cpu: 0,
      vcpu: m.vcpu,
      ram_gb: 0.1,
      mem_gb: m.mem_gb,
      state: m.state,
    })),
    next,
  });
}

function count() {
  needKey();
  answer({ active: allBoxes().filter((b) => b.state === "running").length });
}

function stop({ id }, how) {
  needKey();
  const m = mustBox(id);
  endProcesses(m);
  m.state = "stopped";
  m.stopped_by = how;
  saveMeta(m);
  answer({ id, state: "stopped" });
}

function resume({ id }) {
  needKey();
  const m = mustBox(id);
  const expired = F.snapshot_expired === true || (Array.isArray(F.snapshot_expired) && F.snapshot_expired.includes(id));
  if (expired && m.state === "stopped") fail("snapshot_expired", "the provider let this sandbox's snapshot go");
  if (m.state === "running") answer({ id, state: "running" });
  m.state = "running";
  saveMeta(m);
  answer({ id, state: "running" });
}

// ------------------------------------------------------------------ warm bases

const warmDirName = (name) => createHash("sha256").update(name).digest("hex").slice(0, 16);
function warmAll() {
  if (!existsSync(WARM)) return [];
  return readdirSync(WARM)
    .map((d) => {
      try {
        return JSON.parse(readFileSync(join(WARM, d, "meta.json"), "utf8"));
      } catch {
        return null;
      }
    })
    .filter(Boolean)
    .sort((a, b) => a.name.localeCompare(b.name));
}
const warmFind = (key) => warmAll().find((b) => b.name === key || b.id === key) ?? null;

function warm(p) {
  needKey();
  if (F.no_warm_bases) unsupported();
  const verb = p.after0;
  if (verb === "list") {
    if (F.list_fail) fail("unavailable", "the provider's warm list is down");
    const { slice, next } = page(warmAll(), p.opts.cursor);
    answer({ bases: slice.map(({ name, id, gb, saved_at, state }) => ({ name, id, gb, saved_at, state })), next });
  }
  if (verb === "save") {
    const name = p.opts.name;
    if (!name || !/^[a-z0-9][a-z0-9-]{0,62}$/.test(name)) fail("invalid_input", "a base name is 1 to 63 lowercase letters, digits or dashes", 2);
    const m = mustBox(p.id);
    const dir = warmDirName(name);
    const tmp = join(WARM, `${dir}.saving.${process.pid}`);
    mkdirSync(join(tmp, "work"), { recursive: true });
    cpSync(join(boxDir(m.id), "work"), join(tmp, "work"), { recursive: true, verbatimSymlinks: true, preserveTimestamps: true });
    const base = { name, id: `wb_${randomBytes(6).toString("hex")}`, gb: Math.round((bytesUnder(join(tmp, "work")) / 1e9) * 1000) / 1000, saved_at: Date.now(), state: "ready", dir, from: m.id };
    writeFileSync(join(tmp, "meta.json"), JSON.stringify(base));
    rmSync(join(WARM, dir), { recursive: true, force: true });
    renameSync(tmp, join(WARM, dir));
    answer({ name: base.name, id: base.id, gb: base.gb, saved_at: base.saved_at });
  }
  if (verb === "delete") {
    const key = p.opts.name ?? p.opts.id;
    if (!key) fail("invalid_input", "warm delete needs --name or --id", 2);
    const base = warmFind(key);
    if (!base) fail("not_found", `no warm base ${key}`);
    rmSync(join(WARM, base.dir), { recursive: true, force: true });
    answer({ name: base.name, deleted: true });
  }
  unsupported();
}

// ------------------------------------------------------------------ endpoint

function endpoint(p) {
  needKey();
  // Its options may come before `--` or after the id.
  const extra = parse(p.after.length ? ["--placeholder-x", "x", ...p.after] : []);
  const port = Number(p.opts.port ?? extra.opts.port);
  const pub = p.flags.has("public") || extra.flags.has("public");
  if (!Number.isInteger(port) || port < 1 || port > 65535) fail("invalid_input", "--port is 1 to 65535", 2);
  const m = mustBox(p.id);
  if (m.state !== "running") fail("not_running", `sandbox ${m.id} is ${m.state}`);
  if (pub && m.inbound === "private-only") fail("inbound_closed", "this sandbox takes no connection from outside");
  if (!pub && F.endpoint_not_private) fail("not_private", "the provider would not say the URL is private");
  const mode = pub ? "public" : (F.endpoint_auth ?? "both");
  const tls = !pub && F.endpoint_tls?.cert && F.endpoint_tls?.key ? F.endpoint_tls : null;
  const key = `${port}:${mode}${tls ? ":tls" : ""}`;
  let proxy = m.proxies?.[key];
  const alive = (pid) => {
    try {
      process.kill(pid, 0);
      return true;
    } catch {
      return false;
    }
  };
  if (!proxy || !alive(proxy.pid)) {
    const portFile = join(boxDir(m.id), `proxy-${port}-${mode}${tls ? "-tls" : ""}.port`);
    rmSync(portFile, { force: true });
    const child = spawn(process.execPath, [SELF, "__proxy", m.id, String(port), mode, portFile, ...(tls ? [tls.cert, tls.key] : [])], { detached: true, stdio: "ignore", env: { PATH: process.env.PATH ?? "" } });
    child.unref();
    const end = Date.now() + 5000;
    while (!existsSync(portFile) && Date.now() < end) spawnSync("sleep", ["0.05"]);
    if (!existsSync(portFile)) fail("unavailable", "the edge proxy did not start");
    proxy = { pid: child.pid, port: Number(readFileSync(portFile, "utf8")) };
    m.proxies = { ...(m.proxies ?? {}), [key]: proxy };
    saveMeta(m);
  }
  const base = `${tls ? "https" : "http"}://127.0.0.1:${proxy.port}/`;
  if (pub) answer({ url: base, port, public: true });
  const url = mode === "headers" ? base : `${base}?_token=${m.token}`;
  if (F.endpoint_url_stderr) process.stderr.write(`endpoint ready at ${url}\n`);
  answer({ url, port, public: false, ...(mode === "url" ? {} : { headers: { "X-Mock-Edge-Key": m.header_token } }) });
}

/** The edge proxy: checks the key, then pipes bytes to 127.0.0.1:<port> (HTTP and WebSocket alike). */
function proxyMain(id, port, mode, portFile, certFile, keyFile) {
  const live = new Set();
  // The edge down for as long as this file is there: nothing gets through, so a link dropped stays away.
  const downFile = join(boxDir(id), "edge-down");
  const onConnection = (sock) => {
    if (existsSync(downFile)) return void sock.destroy();
    live.add(sock);
    sock.on("close", () => live.delete(sock));
    sock.on("error", () => {});
    let head = Buffer.alloc(0);
    const onData = (d) => {
      head = Buffer.concat([head, d]);
      const at = head.indexOf("\r\n\r\n");
      if (at < 0) {
        if (head.length > 65536) sock.destroy();
        return;
      }
      sock.off("data", onData);
      sock.pause();
      const text = head.subarray(0, at).toString("latin1");
      const [reqLine, ...lines] = text.split("\r\n");
      const target = reqLine.split(" ")[1] ?? "/";
      const headers = Object.fromEntries(lines.map((l) => [l.slice(0, l.indexOf(":")).trim().toLowerCase(), l.slice(l.indexOf(":") + 1).trim()]));
      const m = metaOf(id);
      let ok = !!m && m.state === "running";
      if (ok && mode !== "public") {
        const q = new URL(target, "http://x").searchParams.get("_token");
        if (mode === "both" || mode === "url") ok &&= q === m.token;
        if (mode === "both" || mode === "headers") ok &&= headers["x-mock-edge-key"] === m.header_token;
      }
      if (!ok) {
        sock.end("HTTP/1.1 403 Forbidden\r\nContent-Length: 9\r\nConnection: close\r\n\r\nForbidden");
        return;
      }
      const up = createConnection({ host: "127.0.0.1", port: Number(port) }, () => {
        up.write(head);
        sock.pipe(up);
        up.pipe(sock);
        sock.resume();
      });
      live.add(up);
      up.on("close", () => {
        live.delete(up);
        sock.destroy();
      });
      up.on("error", () => sock.end("HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"));
      sock.on("close", () => up.destroy());
    };
    sock.on("data", onData);
  };
  // TLS (endpoint_tls): the same edge, its bytes inside a TLS session, as a real provider's edge serves.
  const server = certFile ? createTlsServer({ cert: readFileSync(certFile), key: readFileSync(keyFile) }, onConnection) : createServer(onConnection);
  server.on("tlsClientError", () => {});
  server.listen(0, "127.0.0.1", () => writeFileSync(portFile, String(server.address().port)));
  // Gone with its sandbox; every connection dropped when a drop is asked (the WS-drop fault).
  const dropFile = join(boxDir(id), "drop-connections");
  setInterval(() => {
    const m = metaOf(id);
    if (!m || m.state !== "running") process.exit(0);
    if (existsSync(dropFile)) {
      for (const s of live) s.destroy();
      try {
        rmSync(dropFile, { force: true });
      } catch {}
    }
  }, 100);
}

// ------------------------------------------------------------------ main

const argv = process.argv.slice(2);
const cmd = argv[0];
if (cmd === "__proxy") {
  proxyMain(argv[1], argv[2], argv[3], argv[4], argv[5], argv[6]);
} else {
  log(cmd ?? "", argv.slice(1));
  try {
    switch (cmd) {
      case "describe":
        describe();
        break;
      case "create":
        create(parse(argv.slice(1)));
        break;
      case "status":
        status(parse(argv.slice(1)));
        break;
      case "exec":
        exec(parse(argv.slice(1)));
        break;
      case "sync":
        sync(parse(argv.slice(1)));
        break;
      case "destroy":
        destroy(parse(argv.slice(1), { letGo: true }));
        break;
      case "count":
        count();
        break;
      case "list":
        list(parse(argv.slice(1)));
        break;
      case "stop":
        stop(parse(argv.slice(1)), "stop");
        break;
      case "kill":
        stop(parse(argv.slice(1)), "kill");
        break;
      case "resume":
        resume(parse(argv.slice(1)));
        break;
      case "endpoint":
        endpoint(parse(argv.slice(1)));
        break;
      case "warm": {
        const p = parse(argv.slice(2));
        p.after0 = argv[1];
        warm(p);
        break;
      }
      default:
        if (F.unknown_exit_2) fail("unknown_command", `\`${String(argv[0]).slice(0, 80)}\` is not a command of this plugin`, 2);
        else unsupported();
    }
  } catch (e) {
    fail("internal", String(e?.message ?? e).slice(0, 300));
  }
}
