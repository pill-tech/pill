#!/usr/bin/env node
// Checks the live hosted surfaces (pill.link, dl.pillusercontent.com, app.pill.link, secrets.pill.link) from outside, and
// optionally what Cloudflare says of them: the runbook is wiki `ops/pill-link-ops`. Read-only: GET and HEAD, `cf … list`,
// and one GraphQL query or two `cf sql query`.
//
//   node pill/scripts/pill-link-ops-probe.mjs [--json] [--cf] [--no-check-release]
//        [--timeout-ms 10000] [--deadline-ms 25000] [--cf-profile main] [--origin <surface>=<url>]...
//   node pill/scripts/pill-link-ops-probe.mjs --gate --state-file <path> [--cooldown-minutes 360] [the above]
//
//   --check-release  reads the stable release's version and commit from releases.pill.dev (on unless --no-check-release)
//   --cf             also checks the Pages deployments, the relay Worker's logging and its usage: with CLOUDFLARE_API_TOKEN
//                    and CLOUDFLARE_ACCOUNT_ID over Cloudflare's API, else by the `cf` CLI. `cf` is asked too for what the
//                    API does not list, but not for usage. So a host needs `cf` signed in, or a token that may read Account
//                    Analytics, Pages and Workers Scripts. `cf` reads the usage of CLOUDFLARE_ACCOUNT_ID, or without it of
//                    the one account it lists. Usage that may not be read is listed under `skipped`, and
//                    told by --gate if it stays so
//   --origin         where a surface is reached instead: relay, downloads, app, secrets, releases or cloudflare (the tests).
//                    What it must answer stays production's
//
// Severities are the runbook's: P0 a surface down, a broken redirect, a CSP or security header lost, downloads isolation
// breached, request logging on; P1 the app behind the stable release, a failed deployment, usage or errors high; P2 drift.
//
// When every host asked fails as it does on a machine that is offline or whose TLS is intercepted (a captive portal, a
// proxy), that is one P2, `probe.host-network:local-tls-or-offline`, and every other check is skipped. One answer from any
// host, or one failure of another kind such as a timeout, and each failure is told as what it is.
//
// Exit, without --gate: 0 all well, 2 any P0, 1 only P1 or P2, 64 a wrong argument.
//
// --gate is for a routine's gate in `output` mode, where any exit but 0 is a broken gate, not a finding: it exits 0 with
// nothing on stdout when there is nothing to say, 0 with one JSON object when there is, and 1 only when it could not do its
// job and has nothing to tell; an alert whose state could not be read or kept says so in `state_error`. A P0 is told on its
// first run, a P1 or P2 on its second in a row. What was told is not told again until the cooldown has passed or it got
// worse; its end is told once. A finding whose check could not run is kept as it was: not seen is not recovered.
// A check skipped on three runs in a row is itself a P2, `<check>:skipped`, over once the check runs, whatever it finds. Not
// so a skip marked `expected`: another check tells of its cause, or what it needs was not asked for.
// --deadline-ms bounds the whole run, under the 30 s a gate has by default. --timeout-ms is the most one try waits.
//
// Each host's checks run one behind another on a connection they share, the hosts side by side: a burst of handshakes from
// one machine can itself time out, which is no outage. A slow host's checks stop taking turns while there is still time for
// two whole tries.
//
// The probe id is a well-formed hub id nobody has, and is only ever asked for by HEAD: the relay counts no pairing visit for
// a HEAD, and no route asked for it wakes a Durable Object. The probe token makes a well-formed download link of it.

import { execFile } from "node:child_process";
import { mkdirSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { parseArgs } from "node:util";
import { runDirectly } from "../client/app/tools/run-directly.mjs";

export const PROBE_ID = "a".repeat(32);
export const PROBE_TOKEN = "0".repeat(16);
export const ORIGINS = {
  relay: "https://pill.link",
  downloads: "https://dl.pillusercontent.com",
  app: "https://app.pill.link",
  secrets: "https://secrets.pill.link",
  releases: "https://releases.pill.dev",
  cloudflare: "https://api.cloudflare.com",
};
const WORKER = "pill-link";
const RETRY_AFTER_MS = 500;
/** How long `fetch` is given to take an answered connection back: asked again at once, it opens another. */
const SETTLE_MS = 5;
const BODY_MOST = 4 * 1024 * 1024;
const HSTS_LEAST = 31_536_000;
const DAY_MS = 86_400_000;
/** The account's Cloudflare usage alerts, a month. Told at this share of one, going by the last day. */
export const BUDGETS = { worker_requests: 10e9, do_requests: 20e9, do_gb_seconds: 300e6 };
const BUDGET_SHARE = 0.7;
/** An error rate is told from this share of requests on, and never on fewer errors than this. */
const ERROR_SHARE = 0.01;
const ERRORS_LEAST = 100;

/** What `fetch` fails with when the trouble may be this machine's own network. One host failing so proves nothing: see `hostNetwork`. */
const LOCAL_ERRORS = new Set([
  "DEPTH_ZERO_SELF_SIGNED_CERT",
  "SELF_SIGNED_CERT_IN_CHAIN",
  "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
  "UNABLE_TO_GET_ISSUER_CERT_LOCALLY",
  "ERR_TLS_CERT_ALTNAME_INVALID",
  "ENOTFOUND",
  "EAI_AGAIN",
  "ENETUNREACH",
  "EHOSTUNREACH",
  "ECONNREFUSED",
  "ERR_NETWORK",
]);
/** Fewer hosts than this failing alike may be one outage. */
const LOCAL_HOSTS_LEAST = 3;

const RANK = { P0: 3, P1: 2, P2: 1 };
const worse = (a, b) => (RANK[a] ?? 0) > (RANK[b] ?? 0);
const worst = (list) => list.reduce((top, a) => (worse(a.severity, top) ? a.severity : top), null);

/** Bounded, on one line, and free of anything shaped like an address or a token: what is printed goes to a log and a model. */
export function clean(text, most = 200) {
  const said = String(text)
    .replace(/[\p{Cc}\s]+/gu, " ")
    .replace(/[^\s@"'<>]+@[^\s@"'<>]+/g, "[email]")
    .replace(/#\S*/g, "#[fragment]")
    .replace(/\b(bearer\s+|token\s*[:=]\s*)\S+/gi, "$1[secret]")
    .replace(/[A-Za-z0-9_-]{32,}/g, (run) => (run === PROBE_ID || LOCAL_ERRORS.has(run) ? run : "[opaque]"))
    .trim();
  return said.length > most ? `${said.slice(0, most)}…` : said;
}

// ---------------------------------------------------------------- checks

/**
 * One check's outcome. `anomalies` are what is wrong, each under a code that stays the same from run to run. `partial`: it
 * failed before all of it was looked at, so what it does not mention is not known to be well.
 */
class Check {
  constructor(surface, name) {
    Object.assign(this, { id: `${surface}.${name}`, surface, name, latency_ms: null, detail: "", anomalies: [], partial: false, skipped: null, expected: false });
  }
  fail(severity, code, detail) {
    this.anomalies.push({ severity, code, detail: clean(detail) });
  }
  /** `expected`: nothing goes dark by it, as another check tells of its cause or what it needs was not asked for. */
  skip(reason, { expected = false } = {}) {
    Object.assign(this, { skipped: clean(reason), expected });
    return this;
  }
  get status() {
    return this.skipped ? "skip" : this.anomalies.length ? "fail" : "pass";
  }
}

const pause = (ms) => new Promise((done) => setTimeout(done, ms));

const why = (e) => {
  if (e?.name === "TimeoutError" || e?.name === "AbortError") return "timed out";
  const cause = e?.cause ?? e;
  return cause?.code ?? cause?.message ?? "failed";
};

async function readBody(res) {
  const parts = [];
  let size = 0;
  for await (const part of res.body ?? []) {
    size += part.length;
    if (size > BODY_MOST) throw new Error(`the body is over ${BODY_MOST} bytes`);
    parts.push(part);
  }
  return Buffer.concat(parts).toString("utf8");
}

/** Asks once, and once more if it did not answer or answered 5xx, so one dropped connection is not an outage. Each try is kept in `ctx.tries`. */
async function ask(ctx, url, init = {}) {
  const host = new URL(url).hostname;
  for (let last = false; ; last = true) {
    const started = performance.now();
    const signal = AbortSignal.any([AbortSignal.timeout(ctx.timeoutMs), ctx.deadline]);
    let answer;
    try {
      const res = await fetch(url, { redirect: "manual", ...init, headers: { "User-Agent": "pill-link-ops-probe", ...init.headers }, signal });
      ctx.tries.push({ host, error: null });
      const text = init.method === "HEAD" ? "" : await readBody(res);
      answer = { status: res.status, headers: res.headers, text, ms: Math.round(performance.now() - started) };
      await pause(SETTLE_MS);
      if (res.status < 500) return answer;
    } catch (e) {
      answer = { error: why(e), ms: Math.round(performance.now() - started) };
      ctx.tries.push({ host, error: answer.error });
    }
    if (last || ctx.deadline.aborted) return answer;
    await pause(RETRY_AFTER_MS);
  }
}

/**
 * Runs one host's checks one behind another, so that they share a connection. Once the time left is only what one check may
 * take with both its tries, every check left is started, the one before it answered or not: none is called down for having
 * waited its turn.
 */
async function oneByOne(ctx, checks) {
  const longest = 2 * ctx.timeoutMs + RETRY_AFTER_MS;
  const over = new Promise((done) => setTimeout(done, Math.max(0, ctx.endsAt - performance.now() - longest)).unref());
  const started = [];
  for (const check of checks) {
    started.push(check());
    await Promise.race([started.at(-1), over]);
  }
  return Promise.all(started);
}

/**
 * Asks for `path` and looks at the answer. `severity` is what a wrong status is, `down` what no answer or a 5xx is.
 * `verify(check, answer)` runs only on the status asked for.
 */
async function probe(ctx, surface, name, path, { method = "GET", status = 200, severity = "P0", down = "P0" }, verify) {
  const check = new Check(surface, name);
  const answer = await ask(ctx, ctx.origins[surface] + path, { method });
  check.latency_ms = answer.ms;
  if (answer.error) {
    check.partial = true;
    check.fail(down, "unreachable", `${method} ${path}: ${answer.error}`);
  } else if (answer.status !== status) {
    check.partial = true;
    const seen = answer.status >= 500 ? down : answer.status === 429 ? "P1" : severity;
    check.fail(seen, "status", `${method} ${path}: ${answer.status}, not ${status}`);
  } else {
    check.detail = `${status}`;
    await verify?.(check, answer);
  }
  return check;
}

function json(check, answer, severity) {
  try {
    return JSON.parse(answer.text);
  } catch {
    check.partial = true;
    check.fail(severity, "json", "the body is not JSON");
    return undefined;
  }
}

// --------------------------------------------------------------- headers

const has = (value) => (got) => got.toLowerCase().includes(value);
const is = (value) => (got) => got.trim().toLowerCase() === value;
const HEADERS = {
  "cache-control": has("no-store"),
  "strict-transport-security": (got) => Number(/max-age="?(\d+)/i.exec(got)?.[1] ?? 0) >= HSTS_LEAST,
  "x-content-type-options": is("nosniff"),
};
const NO_STORE = { "cache-control": HEADERS["cache-control"] };
const TRANSPORT = { "strict-transport-security": HEADERS["strict-transport-security"], "x-content-type-options": HEADERS["x-content-type-options"] };

/** Every header of `wanted` there and as wanted, else an anomaly for each. */
function headers(check, answer, severity, wanted) {
  for (const [name, ok] of Object.entries(wanted)) {
    const got = answer.headers.get(name);
    if (got === null) check.fail(severity, `header:${name}`, `${name} is missing`);
    else if (!ok(got)) check.fail(severity, `header:${name}`, `${name} is ${JSON.stringify(got)}`);
  }
}

/** The policies of a Content-Security-Policy header (several are joined by commas), each its directives; the first of a name counts. */
export function parseCsp(header) {
  return header.split(",").map((policy) => {
    const directives = new Map();
    for (const part of policy.split(";")) {
      const [name, ...values] = part.trim().split(/\s+/);
      if (name && !directives.has(name.toLowerCase())) directives.set(name.toLowerCase(), values);
    }
    return directives;
  });
}

const only = (value) => (values) => values.length === 1 && values[0].toLowerCase() === value;
const NONE = only("'none'");
const SELF = only("'self'");
const hashes = (values) => values.length > 0 && values.every((v) => /^'sha256-[A-Za-z0-9+/]+=*'$/.test(v));
/** These sources and no other, in any order. */
const exactly = (...sources) => (values) => values.length === sources.length && sources.every((source) => values.some((v) => v.toLowerCase() === source));
/** What a browser goes by instead of script-src, for `<script>` and for inline handlers: no page here has either. */
const SCRIPT_OVERRIDES = ["script-src-elem", "script-src-attr"];

/** Each directive as wanted in at least one policy: all of them are enforced, so one is enough. */
function csp(check, answer, wanted) {
  const header = answer.headers.get("content-security-policy");
  if (header === null) return check.fail("P0", "csp", "content-security-policy is missing");
  const policies = parseCsp(header);
  const overrides = (name, p) => (name === "script-src" ? SCRIPT_OVERRIDES.filter((other) => p.has(other)) : []);
  const wrong = Object.entries(wanted).filter(([name, ok]) => !policies.some((p) => p.has(name) && ok(p.get(name)) && !overrides(name, p).length));
  if (wrong.length) {
    const one = (p, name) => [p.get(name)?.join(" ") ?? "(missing)", ...overrides(name, p).map((other) => `with ${other} ${p.get(other).join(" ")}`)].join(" ");
    const said = wrong.map(([name]) => `${name} ${policies.map((p) => one(p, name)).join(" , ")}`);
    check.fail("P0", "csp", `weakened: ${said.join("; ")}`);
  }
}

// -------------------------------------------------------------- surfaces
//
// Each surface's checks, for `oneByOne`. HEADs come last, as `fetch` closes the connection after one.

const LOCKED = { "default-src": NONE, "base-uri": NONE, "form-action": NONE, "frame-ancestors": NONE };

function relayChecks(ctx) {
  const at = (...args) => () => probe(ctx, "relay", ...args);
  return [
    at("healthz", "/healthz", {}, (c, a) => {
      const body = json(c, a, "P0");
      if (body !== undefined && (body?.ok !== true || body.protocol !== 1)) c.fail("P0", "body", "not ok:true, protocol:1");
      headers(c, a, "P2", { ...HEADERS, "x-frame-options": is("deny") });
    }),
    at("apple-app-site-association", "/.well-known/apple-app-site-association", { severity: "P1" }, (c, a) => {
      const body = json(c, a, "P1");
      const details = body?.applinks?.details;
      if (body !== undefined && !(Array.isArray(details) && details.length)) c.fail("P1", "body", "no applinks.details");
    }),
    at("assetlinks", "/.well-known/assetlinks.json", { severity: "P1" }, (c, a) => {
      const body = json(c, a, "P1");
      const named = (link) => !!link?.target?.package_name && Array.isArray(link.target.sha256_cert_fingerprints) && link.target.sha256_cert_fingerprints.length > 0;
      if (body !== undefined && !(Array.isArray(body) && body.length && body.every(named))) c.fail("P1", "body", "no target with a package_name and sha256_cert_fingerprints");
    }),
    // Refused for its id before an upgrade is looked for: the route is there and no Durable Object is.
    at("hub-connect", "/v1/hub/connect/invalid-id", { status: 400 }),
    at("pair-redirect", `/pair/${PROBE_ID}`, { method: "HEAD", status: 303 }, (c, a) => {
      location(c, a, `${ORIGINS.app}?relay=${encodeURIComponent(ORIGINS.relay)}&hub=${PROBE_ID}`);
      csp(c, a, LOCKED);
      headers(c, a, "P2", NO_STORE);
    }),
    at("secret-redirect", `/secret/${PROBE_ID}`, { method: "HEAD", status: 303 }, (c, a) => {
      location(c, a, `${ORIGINS.secrets}/${PROBE_ID}?relay=${encodeURIComponent(ORIGINS.relay)}`);
      csp(c, a, LOCKED);
      headers(c, a, "P2", { ...NO_STORE, "referrer-policy": is("no-referrer"), "x-robots-tag": has("noindex") });
    }),
    // Downloads are the downloads host's alone: here a link is neither served nor sent on.
    at("downloads-isolated", `/d/${PROBE_ID}/${PROBE_TOKEN}`, { method: "HEAD", status: 404 }, (c, a) => {
      const got = a.headers.get("location");
      if (got !== null) c.fail("P0", "location", `Location is ${got}`);
    }),
  ];
}

function location(check, answer, start) {
  const got = answer.headers.get("location");
  if (!got?.startsWith(start)) check.fail("P0", "location", got === null ? "no Location" : `Location is ${got}`);
}

function downloadsChecks(ctx) {
  const at = (...args) => () => probe(ctx, "downloads", ...args);
  return [
    at("healthz", "/healthz", {}, (c, a) => {
      const body = json(c, a, "P0");
      if (body !== undefined && body?.ok !== true) c.fail("P0", "body", "not ok:true");
      headers(c, a, "P2", { ...HEADERS, "x-frame-options": is("deny") });
    }),
    at("isolation-root", "/", { status: 404 }),
    at("isolation-pair", `/pair/${PROBE_ID}`, { method: "HEAD", status: 404 }),
  ];
}

/** The first hashed module script of a built page, as a URL on the page's own origin; null if it names none. */
export function entryScript(html, page) {
  for (const [tag] of html.replace(/<!--[\s\S]*?-->/g, "").matchAll(/<script\b[^>]*>/gi)) {
    if (!/\btype\s*=\s*["']?module\b/i.test(tag)) continue;
    const src = /\bsrc\s*=\s*["']?([^"'\s>]+)/i.exec(tag)?.[1];
    if (!src || !/^(\.?\/)?assets\/[\w.-]+-[\w-]{6,}\.js$/.test(src)) continue;
    return new URL(src, page);
  }
  return null;
}

/**
 * A Pages site's `/`, and the script its page starts, whose absence is a deploy that went out in part. The script waits for
 * the page whenever it is started, so the page is to be asked for first.
 */
function pageChecks(ctx, surface, verify, asset) {
  let script = null;
  let page;
  const root = () =>
    (page = probe(ctx, surface, "root", "/", {}, (c, a) => {
      headers(c, a, "P0", { "content-type": has("text/html") });
      verify(c, a);
      script = entryScript(a.text, `${ctx.origins[surface]}/`);
      if (!script) c.fail("P0", "entry-script", "the page names no hashed module script in assets/");
    }));
  const entry = async () => {
    await page;
    if (!script) return new Check(surface, "entry-script").skip("the page named no script to ask for", { expected: true });
    return probe(ctx, surface, "entry-script", script.pathname, { method: "HEAD" }, (c, a) => {
      // Pages answers a path it does not have with the page itself, 200.
      headers(c, a, "P0", { "content-type": has("javascript") });
      headers(c, a, "P2", asset);
    });
  };
  return { root, entry };
}

function appChecks(ctx) {
  const script = (name) => () =>
    probe(ctx, "app", name, `/${name}`, { severity: "P1" }, (c, a) => {
      headers(c, a, "P1", { "content-type": has("javascript"), ...NO_STORE });
    });
  const { root, entry } = pageChecks(
    ctx,
    "app",
    (c, a) => {
      headers(c, a, "P0", { ...TRANSPORT, "permissions-policy": (got) => got.trim() !== "" });
      headers(c, a, "P1", NO_STORE);
      csp(c, a, { "default-src": SELF, "script-src": exactly("'self'", "'wasm-unsafe-eval'"), "object-src": NONE, "base-uri": NONE });
    },
    { "cache-control": has("immutable") },
  );
  return [
    root,
    () =>
      probe(ctx, "app", "oauth-callback", "/oauth/callback", {}, (c, a) => {
        headers(c, a, "P0", { "connection-allowlist": is("()") });
        headers(c, a, "P1", NO_STORE);
        csp(c, a, { "default-src": NONE, "script-src": hashes, "frame-ancestors": NONE });
      }),
    script("boot-guard.js"),
    script("pill-stream-sw.js"),
    entry,
  ];
}

function secretsChecks(ctx) {
  const { root, entry } = pageChecks(
    ctx,
    "secrets",
    (c, a) => {
      headers(c, a, "P0", { ...TRANSPORT, "x-frame-options": is("deny"), "cross-origin-opener-policy": is("same-origin") });
      headers(c, a, "P1", NO_STORE);
      headers(c, a, "P2", { "x-robots-tag": has("noindex") });
      csp(c, a, { ...LOCKED, "script-src": SELF, "worker-src": NONE });
    },
    {},
  );
  return [root, entry];
}

// --------------------------------------------------- release, Cloudflare

const COMMIT = /^[0-9a-f]{40}$/;

/** The stable release as its manifest names it: `{version, commit}`, or null with the check saying why. */
async function releaseCheck(ctx) {
  let release = null;
  const check = await probe(ctx, "releases", "stable", "/channels/stable.json", { severity: "P1", down: "P1" }, (c, a) => {
    const body = json(c, a, "P1");
    if (body === undefined) return;
    if (body?.channel !== "stable" || typeof body.version !== "string" || !COMMIT.test(body.commit)) return c.fail("P1", "body", "names no stable version and commit");
    release = { version: clean(body.version, 40), commit: body.commit };
    c.detail = `v${release.version} ${release.commit.slice(0, 9)}`;
  });
  return { check, release };
}

/** The `cf` CLI, by argv: never a shell. Without the token, which it would use before the profile it is told to. */
const runCf = (args, { timeout, signal }) =>
  new Promise((done, failed) => {
    const { CLOUDFLARE_API_TOKEN, CF_API_TOKEN, ...env } = process.env;
    execFile("cf", args, { env, timeout, signal, maxBuffer: 32 * 1024 * 1024 }, (error, stdout, stderr) => {
      if (!error) return done(stdout);
      if (error.code === "ENOENT") return failed(new Error("no `cf` CLI on PATH"));
      failed(new Error(error.killed || error.name === "AbortError" ? "cf timed out" : `cf exited ${error.code}: ${stderr}`));
    });
  });

/**
 * Whether `cf` failed by what Cloudflare answered, which has a status: `{"error":{"kind":"api","status":403,…}}`, or as text
 * `APIError`, the status next or at the start of a later line. Getting no answer has none.
 */
function cfAnswered(message) {
  const said = /\{"error":.*\}/.exec(message)?.[0];
  if (!said) return /\bAPIError\b(?:\s+|[^]*?\n\W*)[1-5]\d\d\b/.test(message);
  try {
    return Number.isInteger(JSON.parse(said).error?.status);
  } catch {
    return false;
  }
}

/**
 * Runs `cf` calls one behind another: `cf` renews its sign-in with no lock and a refresh token that works once, so calls at
 * the same moment can end it. None starts once the run is out of time.
 */
function oneAtATime(deadline) {
  let last = Promise.resolve();
  return (call) => {
    const turn = last.then(() => {
      if (deadline.aborted) throw new Error("cf not run: out of time");
      return call();
    });
    last = turn.catch(() => {});
    return turn;
  };
}

/** Runs `call`, adding how long it ran to `clock.ms`: null while nothing asked on that clock has run. */
async function timed(clock, call) {
  const started = performance.now();
  try {
    return await call();
  } finally {
    clock.ms = (clock.ms ?? 0) + performance.now() - started;
  }
}

/**
 * Lists from Cloudflare: over its API with a token and account, and by the CLI without them or where the API lists nothing.
 * Each call's time goes on the `clock` it is given, without its wait for a turn.
 */
function cloudflare(ctx) {
  const { token, account } = ctx;
  const inTurn = oneAtATime(ctx.deadline);
  const byApi = async (path) => {
    const answer = await ask(ctx, `${ctx.origins.cloudflare}/client/v4/accounts/${encodeURIComponent(account)}${path}`, { headers: { Authorization: `Bearer ${token}` } });
    if (answer.error || answer.status !== 200) throw new Error(`Cloudflare's API: ${answer.error ?? answer.status}`);
    const { result } = JSON.parse(answer.text);
    if (!Array.isArray(result) || !result.length) throw new Error("Cloudflare's API lists nothing");
    return result;
  };
  const byCli = async (args, clock) => {
    const answered = () => ctx.tries.push({ host: new URL(ctx.origins.cloudflare).hostname, error: null });
    let said;
    try {
      said = await inTurn(() => timed(clock, () => ctx.runCf(["--profile", ctx.cfProfile, ...args], { timeout: ctx.timeoutMs, signal: ctx.deadline })));
    } catch (e) {
      if (cfAnswered(e.message)) answered();
      throw e;
    }
    const answer = JSON.parse(said);
    answered();
    return answer;
  };
  const list = async (path, args, clock) => {
    if (!token || !account) return byCli(args, clock);
    let refused;
    try {
      return await timed(clock, () => byApi(path));
    } catch (e) {
      refused = e;
    }
    try {
      return await byCli(args, clock);
    } catch (e) {
      throw new Error(`${refused.message}; ${e.message}`);
    }
  };
  return {
    byCli,
    deployments: (project, clock) =>
      list(`/pages/projects/${project}/deployments?env=production&per_page=25`, ["pages", "deployments", "list", "--project-name", project, "--env", "production", "--per-page", "25"], clock),
    workers: (page, clock) =>
      list(`/workers/workers?per_page=100&page=${page}&order_by=name&order=asc`, ["workers", "list", "--per-page", "100", "--page", `${page}`, "--order-by", "name", "--order", "asc"], clock),
  };
}

const roundMs = ({ ms }) => (ms === null ? null : Math.round(ms));

/**
 * Runs `look(check, clock)`; what it throws is Cloudflare not answering, which `access` tells once for all of them. The
 * check's latency is what its `clock` ran, one that checks share where they share the answer.
 */
async function asked(name, refused, look, clock = { ms: null }) {
  const check = new Check("cloudflare", name);
  try {
    await look(check, clock);
  } catch (e) {
    const reason = e instanceof SyntaxError ? "Cloudflare's answer is not JSON" : e.message;
    refused.push(`${name}: ${reason}`);
    check.anomalies = [];
    check.skip(reason, { expected: true });
  }
  check.latency_ms = roundMs(clock);
  return check;
}

function newestFirst(list, what) {
  if (!Array.isArray(list) || !list.length) throw new Error(`Cloudflare lists no ${what}`);
  return [...list].sort((a, b) => String(b.created_on).localeCompare(String(a.created_on)));
}

function deployed(check, list) {
  const { latest_stage: stage, short_id: id } = list[0];
  if (stage?.status !== "success") check.fail("P1", "deploy", `the newest production deployment ${id} is at ${stage?.name} ${stage?.status}`);
}

async function cloudflareChecks(ctx, released) {
  const from = cloudflare(ctx);
  const refused = [];
  // Asked first, as `cf` runs one call at a time: the one P0 here is not to wait behind lists that hang.
  const relay = asked("relay-worker", refused, async (c, clock) => {
    let worker;
    for (let page = 1; !worker && page <= 20; page++) {
      const list = await from.workers(page, clock);
      if (!Array.isArray(list) || (page === 1 && !list.length)) throw new Error("Cloudflare lists no Workers");
      worker = list.find((w) => w.name === WORKER);
      if (list.length < 100) break;
    }
    if (!worker) {
      c.partial = true;
      return c.fail("P0", "missing", `no Worker is named ${WORKER}`);
    }
    logging(c, worker);
  });
  const appClock = { ms: null };
  const app = from.deployments("pill-app", appClock);
  const checks = await Promise.all([
    asked("pill-app-deploy", refused, async (c) => {
      deployed(c, newestFirst(await app, "pill-app deployments"));
    }, appClock),
    asked("pill-app-release", refused, async (c) => {
      const release = await released;
      if (!release) return c.skip("the stable release is not known", { expected: true });
      const list = newestFirst(await app, "pill-app deployments");
      // The one the domain is on, which after a rollback is not the newest.
      const live = list.find((d) => d.aliases?.includes(ORIGINS.app));
      if (!live) throw new Error("no deployment listed is the one app.pill.link is on");
      const commit = live.deployment_trigger?.metadata?.commit_hash;
      c.detail = `v${release.version} ${release.commit.slice(0, 9)}`;
      if (commit !== release.commit) c.fail("P1", "drift", `app.pill.link is at ${String(commit).slice(0, 9)}, stable v${release.version} is ${release.commit.slice(0, 9)}`);
    }, appClock),
    asked("pill-secrets-deploy", refused, async (c, clock) => {
      deployed(c, newestFirst(await from.deployments("pill-secrets", clock), "pill-secrets deployments"));
    }),
    relay,
    usageCheck(ctx, from),
  ]);
  const access = new Check("cloudflare", "access");
  if (refused.length) access.fail("P2", "unavailable", refused.join("; "));
  // Nothing at all read of Cloudflare: `access` tells of the usage too.
  if (checks.every((c) => c.skipped)) checks.at(-1).expected = true;
  return [access, ...checks];
}

/** The relay keeps no record of a request: not in Workers Logs, not in traces, not sent on. */
function logging(check, worker) {
  const o = worker.observability;
  const on = [
    o?.enabled === true && "observability",
    o?.logs?.enabled === true && "observability.logs",
    o?.traces?.enabled === true && "observability.traces",
    worker.logpush === true && "logpush",
    worker.tail_consumers?.length > 0 && "tail_consumers",
  ].filter(Boolean);
  if (on.length) check.fail("P0", "logging", `request logging is on: ${on.join(", ")}`);
  else if (o?.enabled !== false) {
    // Not said is not off: logging told before is not over.
    check.partial = true;
    check.fail("P1", "logging-unknown", "Cloudflare does not say observability is off");
  } else check.detail = "observability off";
}

// The budgets are the account's, so those sums are too; the errors are the relay's own. `duration` is GB-s.
const USAGE_QUERY = `query PillLinkOps($account: string, $from: string, $to: string, $script: string) {
  viewer { accounts(filter: {accountTag: $account}) {
    workers: workersInvocationsAdaptive(limit: 1000, filter: {datetime_geq: $from, datetime_leq: $to}) { sum { requests } }
    objects: durableObjectsInvocationsAdaptiveGroups(limit: 1000, filter: {datetime_geq: $from, datetime_leq: $to}) { sum { requests } }
    periods: durableObjectsPeriodicGroups(limit: 1000, filter: {datetime_geq: $from, datetime_leq: $to}) { sum { duration } }
    relayWorker: workersInvocationsAdaptive(limit: 1000, filter: {scriptName: $script, datetime_geq: $from, datetime_leq: $to}) { sum { requests errors } }
    relayObjects: durableObjectsInvocationsAdaptiveGroups(limit: 1000, filter: {scriptName: $script, datetime_geq: $from, datetime_leq: $to}) { sum { requests errors } }
  } }
}`;

// The same by `cf sql query`, which counts by outcome: a client that hangs up is one too, and no error.
const USAGE_SQL = {
  worker: "SELECT scriptName, status, sum(sampleInterval) AS requests FROM events.workersInvocations GROUP BY scriptName, status ORDER BY requests DESC LIMIT 100 FORMAT JSON",
  do: "SELECT scriptName, status, sum(sampleInterval) AS requests, sum(wallTimeUs * sampleInterval) / 1000000.0 AS wall_s FROM events.durableObjectsInvocations GROUP BY scriptName, status ORDER BY requests DESC LIMIT 100 FORMAT JSON",
};
// Cloudflare's pages do not agree on what going over a limit is called here, so each name they give counts.
const FAILED = {
  worker: ["scriptThrewException", "exceededResources", "exceededCpu", "exceededMemory", "internalError", "scriptNotFound"],
  do: ["scriptThrewException", "exceededResources", "exceededCpu", "exceededMemory", "internalError"],
};
/** What a Durable Object is billed for, whatever it uses: 128 MB. Its wall time by this is about its GB-s. */
const DO_GB = 0.125;

async function usageCheck(ctx, from) {
  const check = new Check("cloudflare", "usage");
  await (ctx.token && ctx.account ? usageByApi(ctx, check) : usageByCli(ctx, check, from));
  if (check.usage) judge(check);
  return check;
}

/** The account whose usage `cf` is to read: the one named, else the only one it lists. Of several, none is guessed. */
async function usageAccount(ctx, from, clock) {
  if (ctx.account) return ctx.account;
  let listed;
  try {
    listed = await from.byCli(["accounts", "list"], clock);
  } catch (e) {
    throw new Error(`cf could not list accounts: ${e instanceof SyntaxError ? "its answer is not JSON" : e.message}`);
  }
  if (!Array.isArray(listed) || listed.some((one) => typeof one?.id !== "string" || !one.id)) throw new Error("cf listed accounts in an unexpected shape");
  if (listed.length > 1) throw new Error("cf lists more than one account, and CLOUDFLARE_ACCOUNT_ID names none");
  if (!listed.length) throw new Error("cf lists no account");
  return listed[0].id;
}

async function usageByCli(ctx, check, from) {
  const between = ["--time-since", new Date(ctx.now - DAY_MS).toISOString(), "--time-until", new Date(ctx.now).toISOString()];
  const clock = { ms: null };
  let account;
  const query = async (kind) => {
    // `cf` 1.0.0-rc.6 answers 422 without the account. 1.4.0 can do without, calls the flag deprecated, and still takes it.
    const answer = await from.byCli(["sql", "query", USAGE_SQL[kind], "--scope-account", account, ...between], clock);
    // This probe asks the relay itself, so a day with nothing in it was not read.
    if (!Array.isArray(answer?.data) || !answer.data.length) throw new Error("cf sql query answered no rows");
    return answer;
  };
  try {
    account = await usageAccount(ctx, from, clock);
    const answers = await Promise.all([query("worker"), query("do")]);
    // Cut off at the limit: what is missing is not known to be well.
    check.partial = answers.some((answer) => Number(answer.rows_before_limit_at_least) > answer.data.length);
    const [workers, objects] = answers.map((answer) => answer.data);
    // A 64-bit count comes as a string.
    const sum = (rows, field) => rows.reduce((total, row) => total + (Number(row?.[field]) || 0), 0);
    const relay = (rows) => rows.filter((row) => row?.scriptName === WORKER);
    const failed = (rows, kind) => relay(rows).filter((row) => FAILED[kind].includes(row.status));
    check.usage = {
      worker_requests: sum(workers, "requests"),
      do_requests: sum(objects, "requests"),
      do_gb_seconds: Math.round(sum(objects, "wall_s") * DO_GB),
      relay_worker_requests: sum(relay(workers), "requests"),
      relay_worker_errors: sum(failed(workers, "worker"), "requests"),
      relay_do_requests: sum(relay(objects), "requests"),
      relay_do_errors: sum(failed(objects, "do"), "requests"),
    };
  } catch (e) {
    const reason = e instanceof SyntaxError ? "cf's answer is not JSON" : e.message;
    // cf may say the account back, and which one it is is not for a log.
    check.skip(`usage could not be read: ${account ? reason.replaceAll(account, "[account]") : reason}`);
  }
  check.latency_ms = roundMs(clock);
}

async function usageByApi(ctx, check) {
  const variables = { account: ctx.account, from: new Date(ctx.now - DAY_MS).toISOString(), to: new Date(ctx.now).toISOString(), script: WORKER };
  const answer = await ask(ctx, `${ctx.origins.cloudflare}/client/v4/graphql`, {
    method: "POST",
    headers: { Authorization: `Bearer ${ctx.token}`, "Content-Type": "application/json" },
    body: JSON.stringify({ query: USAGE_QUERY, variables }),
  });
  check.latency_ms = answer.ms;
  let body;
  try {
    body = JSON.parse(answer.text);
  } catch {
    // Said below, by its status.
  }
  const errors = Array.isArray(body?.errors) ? body.errors : [];
  // A token that may deploy but not read analytics is no fault of Cloudflare's; that usage stays unread is for the gate to tell.
  if ([401, 403].includes(answer.status) || errors.some((e) => e?.extensions?.code === "authz" || /not authorized|authentication/i.test(e?.message))) {
    check.skip("the token may not read analytics");
    return;
  }
  const account = body?.data?.viewer?.accounts?.[0];
  if (errors.length || !account) {
    check.partial = true;
    check.fail("P2", "query", `usage could not be read: ${errors[0]?.message ?? answer.error ?? `HTTP ${answer.status}`}`);
    return;
  }
  const sum = (groups, field) => (groups ?? []).reduce((total, g) => total + (Number(g?.sum?.[field]) || 0), 0);
  check.usage = {
    worker_requests: sum(account.workers, "requests"),
    do_requests: sum(account.objects, "requests"),
    do_gb_seconds: Math.round(sum(account.periods, "duration")),
    relay_worker_requests: sum(account.relayWorker, "requests"),
    relay_worker_errors: sum(account.relayWorker, "errors"),
    relay_do_requests: sum(account.relayObjects, "requests"),
    relay_do_errors: sum(account.relayObjects, "errors"),
  };
}

/** The account's usage against its budgets, and the relay's own errors. */
function judge(check) {
  for (const [name, budget] of Object.entries(BUDGETS)) {
    const share = (check.usage[name] * 30) / budget;
    if (share >= BUDGET_SHARE) check.fail("P1", `budget:${name}`, `${name} is headed for ${Math.round(share * 100)}% of its monthly alert`);
  }
  for (const kind of ["worker", "do"]) {
    const failed = check.usage[`relay_${kind}_errors`];
    const share = failed / Math.max(1, check.usage[`relay_${kind}_requests`]);
    if (failed >= ERRORS_LEAST && share >= ERROR_SHARE) check.fail("P1", `errors:${kind}`, `${failed} relay ${kind} errors in a day (${(share * 100).toFixed(1)}%)`);
  }
  check.detail = `${check.usage.worker_requests} worker, ${check.usage.do_requests} DO requests, ${check.usage.do_gb_seconds} GB-s in a day`;
}

// --------------------------------------------------------- this machine

/**
 * Whether it was this machine's network that failed and not what it asked: no try at any host was answered, and each failed
 * with one of `LOCAL_ERRORS`. Then no check saw its surface, so each is skipped and this one alone says why. It is in every
 * report, as `gate` ends a finding only when its check looked again.
 */
function hostNetwork(ctx, checks) {
  const check = new Check("probe", "host-network");
  const hosts = new Set(ctx.tries.map((t) => t.host)).size;
  const answered = new Set(ctx.tries.filter((t) => t.error === null).map((t) => t.host)).size;
  check.detail = `${answered} of ${hosts} hosts answered`;
  if (answered) return check;
  // Either way each surface tells its own failure.
  if (!ctx.tries.every((t) => LOCAL_ERRORS.has(t.error))) return check.skip("no host answered, and not by local errors alone", { expected: true });
  if (hosts < LOCAL_HOSTS_LEAST) return check.skip(`no host answered, but only ${hosts} asked: under ${LOCAL_HOSTS_LEAST} may be one outage`, { expected: true });
  const errors = [...new Set(ctx.tries.map((t) => t.error))].sort().join(", ");
  check.fail("P2", "local-tls-or-offline", `none of ${hosts} hosts answered (${errors}): this machine is offline or its TLS is intercepted`);
  for (const blind of checks) {
    blind.anomalies = [];
    blind.partial = true;
    blind.skip(blind.skipped ?? `not looked at: this machine's network (${errors})`, { expected: true });
  }
  return check;
}

// ---------------------------------------------------------------- report

/** Runs every check asked for. */
export async function run({ origins = {}, timeoutMs = 10_000, deadlineMs = 25_000, release = true, cf = false, cfProfile = "main", env = process.env, runCf: cli = runCf, now = Date.now() } = {}) {
  const ctx = {
    origins: { ...ORIGINS, ...origins },
    timeoutMs,
    deadline: AbortSignal.timeout(deadlineMs),
    endsAt: performance.now() + deadlineMs,
    cfProfile,
    runCf: cli,
    token: env.CLOUDFLARE_API_TOKEN,
    account: env.CLOUDFLARE_ACCOUNT_ID,
    now,
    tries: [],
  };
  const stable = release ? releaseCheck(ctx) : Promise.resolve({ check: null, release: null });
  const checks = (
    await Promise.all([
      ...[relayChecks, downloadsChecks, appChecks, secretsChecks].map((surface) => oneByOne(ctx, surface(ctx))),
      stable.then((s) => s.check),
      cf ? cloudflareChecks(ctx, stable.then((s) => s.release)) : [],
    ])
  )
    .flat(2)
    .filter(Boolean);
  return report([...checks, hostNetwork(ctx, checks)], now);
}

function report(checks, now) {
  const anomalies = checks
    .flatMap((c) => c.anomalies.map((a) => ({ id: `${c.id}:${a.code}`, severity: a.severity, surface: c.surface, check: c.id, detail: a.detail })))
    .sort((a, b) => RANK[b.severity] - RANK[a.severity] || a.id.localeCompare(b.id));
  const skipped = checks.filter((c) => c.skipped).map((c) => ({ check: c.id, reason: c.skipped, ...(c.expected && { expected: true }) }));
  const passed = checks.filter((c) => c.status === "pass").length;
  const failed = checks.filter((c) => c.status === "fail").length;
  return {
    checked_at: new Date(now).toISOString(),
    ok: anomalies.length === 0,
    highest_severity: worst(anomalies),
    summary: `${passed} passed, ${failed} failed, ${skipped.length} skipped`,
    checks: checks.map((c) => ({ id: c.id, surface: c.surface, status: c.status, latency_ms: c.latency_ms, detail: c.detail, ...(c.partial && { partial: true }), ...(c.usage && { usage: c.usage }) })),
    anomalies,
    skipped,
  };
}

export const exitFor = (r) => (r.ok ? 0 : r.highest_severity === "P0" ? 2 : 1);

export function table(r) {
  const rows = r.checks.map((c) => {
    const found = r.anomalies.filter((a) => a.check === c.id);
    const said = found.map((a) => a.detail).join("; ") || r.skipped.find((s) => s.check === c.id)?.reason || c.detail;
    return [worst(found) ?? c.status, c.latency_ms === null ? "-" : `${c.latency_ms}`, c.id, said];
  });
  const lines = [["STATUS", "MS", "CHECK", "DETAIL"], ...rows];
  const wide = [0, 1, 2].map((i) => Math.max(...lines.map((l) => l[i].length)));
  const drawn = lines.map((l) => `${l[0].padEnd(wide[0])}  ${l[1].padStart(wide[1])}  ${l[2].padEnd(wide[2])}  ${l[3]}`.trimEnd());
  return [...drawn, "", `${r.ok ? "OK" : r.highest_severity}  ${r.summary}  ${r.checked_at}`].join("\n");
}

// ------------------------------------------------------------------ gate

const STATE_VERSION = 1;
const freshState = () => ({ version: STATE_VERSION, findings: {} });
/** A check skipped on this many runs in a row, and nothing telling why, has gone dark. */
const SKIPS_MOST = 3;
const SKIPPED = ":skipped";
const strikesFor = (id, severity) => (id.endsWith(SKIPPED) ? SKIPS_MOST : severity === "P0" ? 1 : 2);

/**
 * What a run has to say given what was said before: `{state, alert}`, `alert` null for nothing. A finding is kept in `state`
 * by its id until its check looks again and does not find it.
 */
export function gate(before, r, { now, cooldownMs }) {
  const was = before.findings;
  const findings = {};
  const dark = r.skipped.filter((s) => !s.expected).map((s) => ({ id: s.check + SKIPPED, severity: "P2", detail: `skipped: ${s.reason}` }));
  const all = [...r.anomalies, ...dark];
  for (const a of all) {
    const old = was[a.id];
    findings[a.id] = { ...old, severity: a.severity, detail: a.detail, strikes: (old?.strikes ?? 0) + 1, first_seen: old?.first_seen ?? r.checked_at };
  }
  const recovered = [];
  const ran = new Set(r.checks.filter((c) => c.status !== "skip").map((c) => c.id));
  const looked = new Set(r.checks.filter((c) => ran.has(c.id) && !c.partial).map((c) => c.id));
  for (const [id, old] of Object.entries(was)) {
    if (findings[id]) continue;
    // One that looked at only part is still no longer skipped.
    if (!(id.endsWith(SKIPPED) ? ran : looked).has(id.slice(0, id.indexOf(":")))) findings[id] = old;
    else if (old.alerted_at) recovered.push({ id, severity: old.alerted_severity, first_seen: old.first_seen });
  }

  const seen = all.map((a) => a.id);
  const due = seen.filter((id) => findings[id].alerted_at || findings[id].strikes >= strikesFor(id, findings[id].severity));
  const news = due.filter((id) => {
    const f = findings[id];
    return !f.alerted_at || worse(f.severity, f.alerted_severity) || now - Date.parse(f.alerted_at) >= cooldownMs;
  });
  const state = { version: STATE_VERSION, findings };
  if (!news.length && !recovered.length) return { state, alert: null };

  const told = due.map((id) => ({ id, severity: findings[id].severity, detail: findings[id].detail, strikes: findings[id].strikes, first_seen: findings[id].first_seen }));
  // All of them are in this alert, so all of them start their cooldown again.
  if (news.length) for (const id of due) Object.assign(findings[id], { alerted_at: r.checked_at, alerted_severity: findings[id].severity });
  return {
    state,
    alert: {
      kind: news.length ? "alert" : "recovered",
      checked_at: r.checked_at,
      highest_severity: worst(told),
      fingerprint: told.map((f) => `${f.severity} ${f.id}`).sort().join(" | "),
      new: news,
      anomalies: told,
      recovered,
      pending: seen.filter((id) => !due.includes(id)),
      skipped: r.skipped,
      runbook: "wiki: ops/pill-link-ops",
    },
  };
}

/** The state kept at `path`; a file that is not there or does not read starts afresh, so at worst something is told twice. */
export function loadState(path, warn = () => {}) {
  let text;
  try {
    text = readFileSync(path, "utf8");
  } catch (e) {
    if (e.code === "ENOENT") return freshState();
    throw e;
  }
  try {
    const state = JSON.parse(text);
    const findings = state?.findings;
    if (state?.version === STATE_VERSION && findings && typeof findings === "object" && Object.values(findings).every((f) => f?.severity in RANK && Number.isInteger(f.strikes))) return state;
  } catch {
    // Said below.
  }
  warn(`${path} does not read as this gate's state: starting afresh`);
  return freshState();
}

export function saveState(path, state) {
  mkdirSync(dirname(path), { recursive: true });
  const next = `${path}.${process.pid}.tmp`;
  try {
    writeFileSync(next, `${JSON.stringify(state, null, 2)}\n`, { mode: 0o600 });
    renameSync(next, path);
  } catch (e) {
    rmSync(next, { force: true });
    throw e;
  }
}

// ------------------------------------------------------------------- CLI

class Usage extends Error {}

function options(argv) {
  let values;
  try {
    ({ values } = parseArgs({
      args: argv,
      allowNegative: true,
      options: {
        json: { type: "boolean" },
        gate: { type: "boolean" },
        "state-file": { type: "string" },
        "cooldown-minutes": { type: "string", default: "360" },
        "check-release": { type: "boolean", default: true },
        cf: { type: "boolean", default: false },
        "cf-profile": { type: "string", default: "main" },
        "timeout-ms": { type: "string", default: "10000" },
        "deadline-ms": { type: "string", default: "25000" },
        origin: { type: "string", multiple: true, default: [] },
      },
    }));
  } catch (e) {
    throw new Usage(e.message);
  }
  const whole = (name, least) => {
    const n = Number(values[name]);
    if (!/^\d+$/.test(values[name]) || n < least || n > 2 ** 31 - 1) throw new Usage(`--${name} takes a whole number from ${least}`);
    return n;
  };
  const origins = {};
  for (const given of values.origin) {
    const [, surface, url] = /^(\w+)=(.+)$/.exec(given) ?? [];
    if (!Object.hasOwn(ORIGINS, surface ?? "") || !URL.canParse(url)) throw new Usage(`--origin takes <surface>=<url>, a surface of ${Object.keys(ORIGINS).join(", ")}`);
    const { origin, protocol, hostname } = new URL(url);
    if (protocol !== "https:" && !["127.0.0.1", "localhost", "[::1]"].includes(hostname)) throw new Usage("--origin takes an https: address, or a loopback one");
    origins[surface] = origin;
  }
  if (values.gate && !values["state-file"]) throw new Usage("--gate needs --state-file <path>");
  if (values["state-file"] && !values.gate) throw new Usage("--state-file is for --gate");
  return {
    json: values.json,
    gate: values.gate,
    stateFile: values["state-file"] && resolve(values["state-file"]),
    cooldownMs: whole("cooldown-minutes", 0) * 60_000,
    run: { origins, release: values["check-release"], cf: values.cf, cfProfile: values["cf-profile"], timeoutMs: whole("timeout-ms", 1), deadlineMs: whole("deadline-ms", 1) },
  };
}

const say = (text) => new Promise((done, failed) => process.stdout.write(`${text}\n`, (e) => (e ? failed(e) : done())));
const warn = (text) => console.error(`pill-link-ops-probe: ${text}`);

export async function main(argv) {
  let o;
  try {
    o = options(argv);
  } catch (e) {
    if (!(e instanceof Usage)) throw e;
    warn(e.message);
    return 64;
  }
  if (!o.gate) {
    const r = await run(o.run);
    await say(o.json ? JSON.stringify(r, null, 2) : table(r));
    return exitFor(r);
  }
  // A routine reads no alert from a gate that exits 1, so a state that fails is told with the alert there is, or else by the exit.
  let stateError = null;
  const failed = (e) => (stateError ??= clean(e.message));
  try {
    let before = freshState();
    try {
      before = loadState(o.stateFile, warn);
    } catch (e) {
      failed(e);
    }
    const now = Date.now();
    const { state, alert } = gate(before, await run({ ...o.run, now }), { now, cooldownMs: o.cooldownMs });
    try {
      saveState(o.stateFile, state);
    } catch (e) {
      failed(e);
    }
    if (alert) await say(JSON.stringify({ ...alert, ...(stateError && { state_error: stateError }) }));
    if (stateError) warn(stateError);
    return stateError && !alert ? 1 : 0;
  } catch (e) {
    warn(clean(e.message));
    return 1;
  }
}

if (runDirectly(import.meta.url)) process.exitCode = await main(process.argv.slice(2));
