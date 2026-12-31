// The connect matrix's own probes beside the hub's: synthetic values for a
// profile's fields and secrets (never real ones), a run of an installed
// program's `--version` under a throwaway HOME with stdin closed, a hosted
// MCP server's reachability and OAuth discovery over plain HTTPS, and the
// root cause an install's or a check's error says.

import { randomBytes } from "node:crypto";
import { existsSync, readFileSync, realpathSync, statSync } from "node:fs";
import { dirname, isAbsolute, join } from "node:path";
import { fileURLToPath } from "node:url";
import { runCommand } from "../proc.mjs";

const ALNUM = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const rand = (n) => Array.from(randomBytes(n), (b) => ALNUM[b % ALNUM.length]).join("");

const matches = (pattern, value) => {
  if (!pattern) return true;
  try {
    return new RegExp(pattern).test(value);
  } catch {
    return true;
  }
};

/** The literal text a pattern starts with (`^lin_api_[A-Za-z0-9]+$` → `lin_api_`), or "". */
export function literalPrefix(pattern) {
  if (!pattern) return "";
  let p = pattern.startsWith("^") ? pattern.slice(1) : pattern;
  let out = "";
  for (let i = 0; i < p.length; i++) {
    const c = p[i];
    if (c === "\\" && i + 1 < p.length && /[-_.\/:@]/.test(p[i + 1])) {
      out += p[++i];
      continue;
    }
    if (/[\[\](){}|*+?.^$\\]/.test(c)) break;
    out += c;
  }
  // A quantifier after the last literal makes it optional: drop it.
  if (/^[*?{]/.test(p.slice(out.length))) out = out.slice(0, -1);
  return out;
}

/** Made-up values in the shape a pattern or placeholder asks: its literal prefix and runs of each character class. */
function shaped(pattern, placeholder) {
  const tries = [];
  const prefix = literalPrefix(pattern);
  const up = (n) => rand(n).toUpperCase();
  const low = (n) => rand(n).toLowerCase();
  const dig = (n) => Array.from(randomBytes(n), (b) => String(b % 10)).join("");
  for (const n of [40, 32, 24, 16, 64, 12, 8]) tries.push(prefix + rand(n), prefix + up(n), prefix + low(n), prefix + dig(n));
  // Dotted numbers (Slack's client id `^[0-9]+\.[0-9]+$`) and a UUID (Microsoft Sentinel's tenant ID).
  tries.push(`${dig(12)}.${dig(12)}`, `${low(8)}-${low(4)}-4${low(3)}-a${low(3)}-${low(12)}`.replace(/[g-z]/g, "a"));
  if (placeholder) {
    const ph = String(placeholder);
    for (const f of [rand, up, low, dig]) tries.push(ph.replace(/\.\.\.|…/g, f(32)).replace(/[xX]{4,}/g, (m) => f(m.length)).replace(/0{4,}/g, (m) => dig(m.length)));
  }
  return tries;
}

/** A synthetic secret: the shape its pattern or placeholder asks, the content made up. `{ value, matched }`. */
export function fakeSecret(secret) {
  const tries = [...shaped(secret.pattern, secret.placeholder), `pillauditfake${rand(24)}`, rand(32).toLowerCase(), `${rand(8)}-${rand(4)}-${rand(4)}-${rand(4)}-${rand(12)}`.toLowerCase(), String(Math.floor(Math.random() * 1e9))];
  const hit = tries.find((v) => matches(secret.pattern, v));
  return { value: hit ?? `pillauditfake${rand(24)}`, matched: !!hit };
}

/** A synthetic field value by its kind, its own default first: `{ value, matched }`, or null for an optional field with none. */
export function fakeField(field) {
  if (!field.required && field.default == null) return null;
  const byType = { url: "https://audit.pill.invalid", host: "audit.pill.invalid", email: "audit@example.invalid", number: "1", text: "audit" };
  const named = [/region/i.test(field.name) ? "us-east-1" : null, /url|server|address/i.test(field.name) ? "https://audit.pill.invalid" : null, /host|domain/i.test(field.name) ? "audit.pill.invalid" : null, /mail/i.test(field.name) ? "audit@example.invalid" : null, /(^|_)id$|account|project/i.test(field.name) ? "123456789012" : null];
  const tries = [field.default, ...(field.options ?? []), byType[field.type], ...named, field.placeholder, ...shaped(field.pattern, field.placeholder), "audit", "audit-0001"].filter((v) => typeof v === "string" && v.length);
  const hit = tries.find((v) => matches(field.pattern, v) && !/^e\.g\.|^your |\s{2,}/i.test(v));
  return { value: hit ?? tries[0] ?? "audit", matched: !!hit };
}

// ------------------------------------------------------------ program run

/** What a failed program run says, as a root cause. */
export function execRootCause(text, code) {
  const t = String(text);
  if (/cannot execute binary file|Exec format error/i.test(t)) return "wrong_arch";
  if (/GLIBC_[\d.]+' not found|GLIBCXX_|version `GLIBC/i.test(t)) return "glibc_too_old";
  if (/error while loading shared libraries|Library not loaded|cannot open shared object/i.test(t)) return "missing_shared_lib";
  if (/bad interpreter|env: .*: No such file or directory|^\/usr\/bin\/env:/im.test(t)) return "broken_shebang";
  if (/ModuleNotFoundError|Cannot find module|ERR_MODULE_NOT_FOUND|No module named/i.test(t)) return "module_not_found";
  if (/ENOENT|No such file or directory/i.test(t) && code === -1) return "not_found";
  if (/Permission denied|EACCES/i.test(t)) return "permission_denied";
  if (/Traceback \(most recent call last\)|panicked at|Segmentation fault|SIGSEGV|core dumped|Unhandled|TypeError:|ReferenceError:/.test(t)) return "crash";
  return code === 0 ? "ok" : "nonzero_exit";
}

/** The node's integrations source, which names Pill's own helpers it looks for beside itself. */
const NODE_SOURCE = fileURLToPath(new URL("../../../crates/node/src/integrations.rs", import.meta.url));

/**
 * Pill's own helper programs shipped beside `pill-node` (the node's `BUILT_IN_HELPERS`): the only ones it looks for
 * there. Read from the node's source, so a new helper needs no change here; throws where the list cannot be read.
 */
export function builtInHelpers(source = readFileSync(NODE_SOURCE, "utf8")) {
  const body = /pub const BUILT_IN_HELPERS: &\[&str\] = &\[([^\]]*)\];/.exec(source)?.[1];
  if (body == null) throw new Error("no BUILT_IN_HELPERS in crates/node/src/integrations.rs");
  return new Set([...body.replace(/\/\/.*/g, "").matchAll(/"([^"]+)"/g)].map((m) => m[1]));
}

/** The node's connections source, which names the folders it looks in after its PATH. */
const CONNECTIONS_SOURCE = fileURLToPath(new URL("../../../crates/node/src/connections.rs", import.meta.url));

/** The folders the node looks in after its PATH (its `MORE_BIN`; `~/` is its home), read from its source as the helpers are. */
export function moreBin(source = readFileSync(CONNECTIONS_SOURCE, "utf8")) {
  const body = /const MORE_BIN: \[&str; \d+\] = \[([^\]]*)\];/.exec(source)?.[1];
  if (body == null) throw new Error("no MORE_BIN in crates/node/src/connections.rs");
  return [...body.replace(/\/\/.*/g, "").matchAll(/"([^"]+)"/g)].map((m) => m[1]);
}

/**
 * The PATH a node started with `env` looks programs up on and gives them (its `path_with_more`): its own, then each
 * of `more` not on it yet. Its home is its `real_home`: PILL_NODE_REAL_HOME, else HOME; without one, no `~/` folder.
 */
export function nodePath(env, more = moreBin()) {
  const home = env.PILL_NODE_REAL_HOME || env.HOME;
  const dirs = String(env.PATH ?? "").split(":");
  for (const dir of more) {
    if (dir.startsWith("~/") && !home) continue;
    const at = dir.startsWith("~/") ? join(home, dir.slice(2)) : dir;
    if (!dirs.includes(at)) dirs.push(at);
  }
  return dirs.join(":");
}

/** Whether `path` is a file the node would run (its `setup::runnable`): a regular file, links followed, with an execute bit. */
export function runnable(path) {
  try {
    const s = statSync(path);
    return s.isFile() && (s.mode & 0o111) !== 0;
  } catch {
    return false;
  }
}

/** `program` in the first of `dirs` that holds a runnable one, or null: a folder or a file nobody may run hides nothing after it. */
export const firstRunnable = (program, dirs) => dirs.map((dir) => join(dir, program)).find(runnable) ?? null;

/** The folder the `pill-node` in `binDir` really is in, links followed (the node's `sidecar_dir`); null without one. */
export function sidecarDir(binDir) {
  try {
    return dirname(realpathSync(join(binDir, "pill-node")));
  } catch {
    return null;
  }
}

/**
 * How long a program's `--version` may take: headroom for a full sweep on a busy build sandbox, a hang still caught
 * well inside a minute.
 */
export const VERSION_TIMEOUT_MS = 45_000;
/**
 * The same for a program uv installed. uv compiles none of its Python: a module is compiled by the first run that
 * loads it, which is this one for a built-in with no connection test to run it sooner (mlflow, prowler). Prowler's
 * took 18.5 s on idle CPUs (5.5 s the second time), 49 s in a full gate on a slow disk and 79 s with six busy loops a
 * CPU. A hang is still an `exec_hang`, only later.
 */
export const UV_VERSION_TIMEOUT_MS = 180_000;
/** How long `m`'s program may take to say its version. */
export const versionTimeoutOf = (m) => (m.strategy === "uv" ? UV_VERSION_TIMEOUT_MS : VERSION_TIMEOUT_MS);

/** What a program is asked, in order, until one answers. */
const VERSION_ARGS = [["--version"], ["version"], ["--help"], ["-h"]];
/**
 * The programs asked something else, and why. Prowler's `--version` alone asks GitHub for its newest tag, with no
 * switch to turn that off (its AUDIT.md), and Pill refuses it in every call; its `--help` loads the same modules and
 * asks nobody.
 */
const VERSION_ARGS_OF = { prowler: [["--help"], ["-h"]] };

/**
 * Runs an installed program's version (then help) under a throwaway home with
 * stdin closed: `{ found, ok, args, code, ms, cause, out }`. The first
 * runnable one where the node looks, in its order: its own
 * `integrations/bin`, the folder the `pill-node` in `binDir` is in for one of
 * Pill's own `helpers`, then the absolute folders of its PATH with `more` after
 * it (`nodePath`; `env` is the node's), which the program is run with too.
 * `found` false when it is in none of them.
 */
export async function versionProbe({ program, nodeData, binDir = null, helpers = builtInHelpers(), more = moreBin(), env, home, timeoutMs = VERSION_TIMEOUT_MS }) {
  if (!program) return { found: false, ok: false, cause: "no_program_named" };
  const linked = join(nodeData, "integrations", "bin", program);
  const beside = binDir && helpers.has(program) ? sidecarDir(binDir) : null;
  const PATH = nodePath(env, more);
  const onPath = PATH.split(":").filter(isAbsolute);
  // None runnable, yet the node's own install is there: it is run all the same, so a broken install keeps its P1 (permission_denied).
  const path = firstRunnable(program, [dirname(linked), ...(beside ? [beside] : []), ...onPath]) ?? (existsSync(linked) ? linked : null);
  if (!path) return { found: false, ok: false, cause: "not_linked", where: linked };
  // A program the node starts through an interpreter (`java -jar ./x.jar`): never run on its own here.
  if (/\.(jar|py|js|mjs|cjs|rb|pl)$/i.test(program)) return { found: true, linked: path === linked, path, ok: true, cause: "interpreted", skipped: true };
  const runEnv = { ...env, PATH, HOME: home, NO_COLOR: "1", CI: "1", TERM: "dumb", DO_NOT_TRACK: "1" };
  let last = null;
  for (const args of Object.hasOwn(VERSION_ARGS_OF, program) ? VERSION_ARGS_OF[program] : VERSION_ARGS) {
    const t0 = Date.now();
    // stdin is /dev/null (closed for reading): a prompt sees end of input at once, and a program that exits first never breaks a pipe.
    const r = await runCommand(path, args, { env: runEnv, timeoutMs });
    const out = `${r.stdout}\n${r.stderr}`.trim();
    const cause = r.timedOut ? "hang" : execRootCause(out, r.code);
    last = { found: true, linked: path === linked, path, args, code: r.code, ms: Date.now() - t0, cause, ok: false, out: out.slice(0, 400) };
    if (r.timedOut) return last;
    if (["wrong_arch", "glibc_too_old", "missing_shared_lib", "broken_shebang", "module_not_found", "crash", "not_found", "permission_denied"].includes(cause)) return last;
    // Ran and said something: a CLI that exits non-zero on an unknown flag still executes on this OS.
    if (r.code === 0 || out.length > 0) return { ...last, ok: true, cause: r.code === 0 ? "ok" : "ran_nonzero" };
  }
  return last;
}

// ------------------------------------------------------------ hosted MCP

async function fetchTimed(url, init = {}, timeoutMs = 15_000) {
  const t0 = Date.now();
  const ctl = new AbortController();
  const t = setTimeout(() => ctl.abort(), timeoutMs);
  try {
    const r = await fetch(url, { redirect: "manual", ...init, signal: ctl.signal, headers: { "user-agent": "pill-integration-audit/1", ...(init.headers ?? {}) } });
    const text = await r.text().catch(() => "");
    return { status: r.status, ms: Date.now() - t0, location: r.headers.get("location"), www: r.headers.get("www-authenticate"), type: r.headers.get("content-type"), body: text.slice(0, 256 * 1024) };
  } catch (e) {
    const c = e?.cause ?? {};
    return { status: 0, ms: Date.now() - t0, error: e?.name === "AbortError" ? "timeout" : String(c.code ?? c.message ?? e?.message ?? e).slice(0, 200) };
  } finally {
    clearTimeout(t);
  }
}

const jsonOf = (s) => {
  try {
    return JSON.parse(s);
  } catch {
    return null;
  }
};

/**
 * A hosted MCP server's reachability and sign-in discovery, unsigned:
 * `initialize` over Streamable HTTP (a 401 with `WWW-Authenticate` naming
 * `resource_metadata` is the healthy answer for an OAuth server), RFC 9728
 * protected-resource metadata (path-suffixed, then root), and RFC 8414
 * authorization-server metadata. `{ verdict, cause, ... }`.
 */
export async function remoteMcpProbe(url, { oauth = true, timeoutMs = 15_000 } = {}) {
  const u = new URL(url);
  const init = {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json, text/event-stream", "mcp-protocol-version": "2025-06-18" },
    body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "pill-integration-audit", version: "1" } } }),
  };
  const initialize = await fetchTimed(url, init, timeoutMs);
  const out = { url, initialize: { status: initialize.status, ms: initialize.ms, error: initialize.error, location: initialize.location, www: initialize.www, type: initialize.type } };
  const rm = /resource_metadata="([^"]+)"/.exec(initialize.www ?? "")?.[1];
  const prmUrls = [rm, `${u.origin}/.well-known/oauth-protected-resource${u.pathname === "/" ? "" : u.pathname}`, `${u.origin}/.well-known/oauth-protected-resource`].filter(Boolean);
  let prm = null;
  if (oauth) {
    for (const p of [...new Set(prmUrls)]) {
      const r = await fetchTimed(p, {}, timeoutMs);
      const j = r.status === 200 ? jsonOf(r.body) : null;
      if (j) {
        prm = { url: p, status: r.status, authorization_servers: j.authorization_servers ?? [], resource: j.resource ?? null };
        break;
      }
      prm ??= { url: p, status: r.status, error: r.error };
    }
    out.protected_resource = prm;
    const as = prm?.authorization_servers?.[0] ?? u.origin;
    const asu = new URL(as);
    const asUrls = [`${asu.origin}/.well-known/oauth-authorization-server${asu.pathname === "/" ? "" : asu.pathname}`, `${asu.origin}/.well-known/openid-configuration${asu.pathname === "/" ? "" : asu.pathname}`, `${asu.origin}/.well-known/oauth-authorization-server`];
    for (const a of [...new Set(asUrls)]) {
      const r = await fetchTimed(a, {}, timeoutMs);
      const j = r.status === 200 ? jsonOf(r.body) : null;
      if (j) {
        out.authorization_server = { url: a, status: r.status, issuer: j.issuer ?? null, registration_endpoint: !!j.registration_endpoint, pkce_s256: (j.code_challenge_methods_supported ?? []).includes("S256"), authorization_endpoint: !!j.authorization_endpoint, token_endpoint: !!j.token_endpoint };
        break;
      }
      out.authorization_server ??= { url: a, status: r.status, error: r.error };
    }
  }
  const s = initialize.status;
  const discovery = !oauth || (out.authorization_server?.status === 200 && out.authorization_server?.authorization_endpoint && out.authorization_server?.token_endpoint);
  if (s === 0) out.cause = initialize.error === "timeout" ? "timeout" : /ENOTFOUND|EAI_AGAIN/.test(initialize.error ?? "") ? "dns" : /CERT|SSL|TLS/i.test(initialize.error ?? "") ? "tls" : "connect_error";
  else if (s >= 300 && s < 400) out.cause = "redirect";
  else if (s === 404 || s === 410) out.cause = "not_found";
  else if (s >= 500) out.cause = "server_error";
  else if (s === 401 || s === 403) out.cause = oauth ? (discovery ? (rm ? "ok_oauth" : "ok_oauth_no_resource_metadata") : "oauth_discovery_broken") : "ok_auth_required";
  else if (s === 200 || s === 202) out.cause = oauth ? "open_without_auth" : "ok_open";
  else if (s === 405 || s === 406 || s === 415 || s === 400) out.cause = "handshake_refused";
  else out.cause = `http_${s}`;
  out.verdict = /^ok/.test(out.cause) ? "pass" : ["dns", "timeout", "connect_error", "tls", "not_found", "server_error"].includes(out.cause) ? "fail" : "warn";
  return out;
}

// ------------------------------------------------------------ root causes

/** The hub's words for a machine it gave up waiting on (its files.rs `MACHINE_DID_NOT_ANSWER`). */
export const HUB_GAVE_UP = "the machine did not answer";

/** The root cause an install's error says. */
export function installRootCause(error) {
  const t = String(error ?? "");
  if (!t) return "unknown";
  if (t.includes(HUB_GAVE_UP)) return "timeout";
  if (/ETARGET|No matching version|notarget/i.test(t)) return "npm_etarget";
  if (/E404|404 Not Found|status 404|HTTP 404|\b404\b/i.test(t)) return "asset_404";
  if (/sha-?256|checksum|digest/i.test(t) && /mismatch|differ|does not match|expected/i.test(t)) return "sha_mismatch";
  if (/\.npmrc|npm config/i.test(t)) return "npmrc";
  if (/^(npm|uv|cargo|brew) is not on this machine/i.test(t)) return "toolchain_missing";
  // A script's interpreter the machine lacks (the node's prereqs.rs `missing_interpreter`: WP-CLI's PHP).
  if (/ needs \S+ installed on this machine: install /i.test(t)) return "system_binary_absent";
  if (/ is not on this machine(: install it|\. It comes with Pill)/i.test(t)) return "system_binary_absent";
  if (/`(npm|uv|cargo|brew)` is not on|(npm|uv|cargo|brew)[^.]{0,40}not (found|on (this|the) (node|machine)'?s? PATH)|no (npm|uv|cargo|brew|homebrew)/i.test(t)) return "toolchain_missing";
  if (/not on (this|the) (machine|node)'?s? PATH|install it (yourself|first)|system binary|is not installed on/i.test(t)) return "system_binary_absent";
  if (/no (download|release|artifact|asset) for|platform|architecture|arch\b|not offered for|unsupported (os|system|platform)|does not run on/i.test(t)) return "platform_unsupported";
  if (/reserved|env.*not allowed/i.test(t)) return "env_reserved";
  if (/postinstall|install script|lifecycle/i.test(t)) return "install_script";
  if (/unsatisfiable|no version of|resolution|could not find a version/i.test(t)) return "resolver";
  if (/timed? ?out|timeout/i.test(t)) return "timeout";
  if (/not found after|no program .* linked|binary .* missing|did not link|not in the archive|archive holds no/i.test(t)) return "binary_missing_after_install";
  if (/ENOTFOUND|EAI_AGAIN|network|connection|TLS|certificate/i.test(t)) return "network";
  return "other";
}

/** Text a member would read that leaks internals: a Rust/JSON shape, a stack, an internal id. */
export function errorJargon(text) {
  const t = String(text ?? "");
  const hits = [];
  if (/the machine answered something else|IntegrationResult|Rejected::|serde|invalid type:|missing field `/.test(t)) hits.push("internal type names");
  if (/\{"|"\w+":/.test(t)) hits.push("raw JSON");
  if (/\bat [\w.]+ \(|Traceback|panicked at|stack backtrace/.test(t)) hits.push("stack trace");
  if (/\b(itm|nod|thr|prf|ipr|con)_[0-9A-Z]{20,}/.test(t)) hits.push("raw ids");
  if (/\bexit (code|status) -?\d+\b|\bSIG[A-Z]+\b/.test(t) && t.length < 60) hits.push("bare exit status");
  if (/[┌└│─✗✓]/.test(t)) hits.push("terminal box/glyph characters");
  if (/^its test (failed|tool)|^its server exited/.test(t)) hits.push("raw program output");
  if (/\b(INFO|DEBUG|WARN(ING)?|ERROR):|\[(I|W|E) \d{4}-\d\d-\d\d/.test(t)) hits.push("log lines");
  if (t.length > 400) hits.push("over 400 characters");
  return hits;
}
