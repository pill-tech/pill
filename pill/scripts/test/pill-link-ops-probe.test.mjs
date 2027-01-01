// The live-operations probe (pill/scripts/pill-link-ops-probe.mjs) against stand-ins on loopback for every host it asks,
// each answering as production did on 2026-12-27 but for what a test breaks. Nothing here leaves the machine.
//
//   node --test pill/scripts/test/pill-link-ops-probe.test.mjs

import { after, before, beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmodSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { delimiter, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { BUDGETS, ORIGINS, PROBE_ID, PROBE_TOKEN, clean, entryScript, exitFor, gate, loadState, parseCsp, run, saveState, table } from "../pill-link-ops-probe.mjs";

const TOOL = resolve(import.meta.dirname, "../pill-link-ops-probe.mjs");
const COMMIT = "c".repeat(40);
const OLD_COMMIT = "d".repeat(40);
const TOKEN = "test-token-never-printed";
const NOW = Date.parse("2026-12-27T15:00:00Z");
const MINUTE = 60_000;
const HOUR = 60 * MINUTE;

const HSTS = "max-age=31536000; includeSubDomains";
const BASE = { "strict-transport-security": HSTS, "referrer-policy": "no-referrer", "x-content-type-options": "nosniff" };
const RELAY = { ...BASE, "x-frame-options": "DENY" };
const LOCKED = "default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const APP_CSP = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'";
const CALLBACK_CSP = "default-src 'none'; script-src 'sha256-vUmR7wlSgw0yTNA4FQNdgXAUn0+QH0rBaDxNnjny3r4='; frame-ancestors 'none'; base-uri 'none'";
const SECRETS_CSP = "default-src 'none'; script-src 'self'; worker-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const STORE = "no-store, no-cache, must-revalidate";
const APP = { ...BASE, "cache-control": STORE, "permissions-policy": "camera=()", "content-security-policy": APP_CSP };
const JS = "application/javascript";
const HTML = "text/html; charset=utf-8";
const JSON_TYPE = { "content-type": "application/json" };

const page = (script) => `<!doctype html><!-- <script type="module" src="/assets/old-AAAAAAAA.js"></script> --><script src="/boot-guard.js"></script><script type="module" crossorigin src="${script}"></script>`;
const deployment = (commit, more = {}) => ({
  short_id: "175f6b82",
  created_on: "2026-12-27T14:36:56Z",
  latest_stage: { name: "deploy", status: "success" },
  deployment_trigger: { metadata: { commit_hash: commit } },
  aliases: ["https://app.pill.link"],
  ...more,
});
const relayWorker = (more = {}) => ({ name: "pill-link", observability: { enabled: false, logs: { enabled: false }, traces: { enabled: false } }, logpush: false, tail_consumers: [], ...more });
const usage = (more = {}) => {
  const one = (sum) => [{ sum }];
  return { workers: one({ requests: 1000 }), objects: one({ requests: 2000 }), periods: one({ duration: 30 }), relayWorker: one({ requests: 900, errors: 1 }), relayObjects: one({ requests: 1900, errors: 0 }), ...more };
};

const DOWNLOAD = `HEAD /d/${PROBE_ID}/${PROBE_TOKEN}`;

/** What each host answers, `<METHOD> <path>` to `{status, headers, body}`. */
function production() {
  const ok = (headers, body = "") => ({ status: 200, headers, body });
  const missing = { status: 404, headers: RELAY, body: "not found\n" };
  return {
    relay: {
      "GET /healthz": ok({ ...RELAY, ...JSON_TYPE, "cache-control": "no-store" }, '{"ok":true,"protocol":1,"version":"0.1.0"}'),
      "GET /.well-known/apple-app-site-association": ok({ ...RELAY, ...JSON_TYPE }, '{"applinks":{"apps":[],"details":[{"appID":"TEAM.dev.pill.app"}]}}'),
      "GET /.well-known/assetlinks.json": ok({ ...RELAY, ...JSON_TYPE }, '[{"target":{"package_name":"dev.pill.app","sha256_cert_fingerprints":["99:C3"]}}]'),
      [`HEAD /pair/${PROBE_ID}`]: { status: 303, headers: { ...RELAY, "cache-control": "no-store", "content-security-policy": LOCKED, location: `https://app.pill.link?relay=https%3A%2F%2Fpill.link&hub=${PROBE_ID}` } },
      [`HEAD /secret/${PROBE_ID}`]: { status: 303, headers: { ...RELAY, "cache-control": "no-store", "content-security-policy": LOCKED, "x-robots-tag": "noindex, nofollow", location: `https://secrets.pill.link/${PROBE_ID}?relay=https%3A%2F%2Fpill.link` } },
      [DOWNLOAD]: missing,
      "GET /v1/hub/connect/invalid-id": { status: 400, headers: RELAY, body: "bad hub id" },
    },
    downloads: {
      "GET /healthz": ok({ ...RELAY, ...JSON_TYPE, "cache-control": "no-store" }, '{"ok":true}'),
      [`HEAD /pair/${PROBE_ID}`]: missing,
      "GET /": missing,
    },
    app: {
      "GET /": ok({ ...APP, "content-type": HTML }, page("./assets/index-BRy9KcaM.js")),
      "HEAD /assets/index-BRy9KcaM.js": ok({ "content-type": JS, "cache-control": "public, max-age=31536000, immutable" }),
      "GET /oauth/callback": ok({ ...APP, "content-type": HTML, "connection-allowlist": "()", "content-security-policy": CALLBACK_CSP }),
      "GET /boot-guard.js": ok({ ...APP, "content-type": JS }),
      "GET /pill-stream-sw.js": ok({ ...APP, "content-type": JS }),
    },
    secrets: {
      "GET /": ok({ ...RELAY, "content-type": HTML, "cache-control": STORE, "x-robots-tag": "noindex", "cross-origin-opener-policy": "same-origin", "content-security-policy": SECRETS_CSP }, page("/assets/index-C94xh8F4.js")),
      "HEAD /assets/index-C94xh8F4.js": ok({ "content-type": JS }),
    },
    releases: { "GET /channels/stable.json": ok(JSON_TYPE, JSON.stringify({ channel: "stable", version: "1.0.2", commit: COMMIT })) },
    cloudflare: {
      "GET /client/v4/accounts/acct/pages/projects/pill-app/deployments": ok(JSON_TYPE, JSON.stringify({ result: [deployment(COMMIT)] })),
      "GET /client/v4/accounts/acct/pages/projects/pill-secrets/deployments": ok(JSON_TYPE, JSON.stringify({ result: [deployment(OLD_COMMIT)] })),
      "GET /client/v4/accounts/acct/workers/workers": ok(JSON_TYPE, JSON.stringify({ result: [relayWorker()] })),
      "POST /client/v4/graphql": ok(JSON_TYPE, JSON.stringify({ data: { viewer: { accounts: [usage()] } } })),
    },
  };
}

let hosts;
let asked;
const origins = {};
const servers = [];

before(async () => {
  for (const name of Object.keys(ORIGINS)) {
    const server = createServer(async (req, res) => {
      // A cloud sandbox's port detector asks every new listener for `/`, as localhost. That is not the probe asking.
      if (!req.headers.host?.startsWith("127.0.0.1:")) return res.end();
      const path = req.url.split("?")[0];
      asked.push({ host: name, method: req.method, path, url: req.url, headers: req.headers, socket: req.socket });
      const found = hosts[name][`${req.method} ${path}`];
      const answer = (typeof found === "function" ? await found(req) : found) ?? { status: 404, headers: {}, body: "nothing here" };
      if (answer.hangUp) return req.socket.destroy();
      if (answer.silent) return;
      res.writeHead(answer.status, answer.headers);
      res.end(req.method === "HEAD" ? undefined : answer.body);
    });
    await new Promise((up) => server.listen(0, "127.0.0.1", up));
    servers.push(server);
    origins[name] = `http://127.0.0.1:${server.address().port}`;
  }
});
after(() => {
  for (const server of servers) {
    server.closeAllConnections();
    server.close();
  }
});
beforeEach(() => {
  hosts = production();
  asked = [];
});

const TOKENS = { CLOUDFLARE_API_TOKEN: TOKEN, CLOUDFLARE_ACCOUNT_ID: "acct" };
const probe = (more = {}) => run({ origins, env: {}, now: NOW, ...more });
const noCf = async () => {
  throw new Error("no `cf` CLI on PATH");
};
const probeCf = (more = {}) => probe({ cf: true, env: TOKENS, runCf: noCf, ...more });
const found = (r) => r.anomalies.map((a) => `${a.severity} ${a.id}`);
/** Changes one answer's headers; null takes one away. */
const header = (host, key, name, value) => {
  if (value === null) delete hosts[host][key].headers[name];
  else hosts[host][key].headers = { ...hosts[host][key].headers, [name]: value };
};
const result = (key, value) => (hosts.cloudflare[`GET /client/v4/accounts/acct/${key}`].body = JSON.stringify({ result: value }));
const analytics = (body, status = 200) => (hosts.cloudflare["POST /client/v4/graphql"] = { status, headers: JSON_TYPE, body: JSON.stringify(body) });

// ------------------------------------------------------------- synthetic

test("every surface well: ok, nothing found, exit 0", async () => {
  const r = await probe();
  assert.deepEqual(r.anomalies, []);
  assert.equal(r.ok, true);
  assert.equal(r.highest_severity, null);
  assert.equal(exitFor(r), 0);
  assert.equal(r.checked_at, "2026-12-27T15:00:00.000Z");
  assert.equal(r.checks.length, 19);
  assert.ok(r.checks.every((c) => c.status === "pass" && Number.isInteger(c.latency_ms) === (c.surface !== "probe")));
  assert.equal(r.checks.at(-1).id, "probe.host-network");
  assert.deepEqual(new Set(r.checks.map((c) => c.surface)), new Set(["relay", "downloads", "app", "secrets", "releases", "probe"]));
  assert.match(table(r), /^STATUS +MS +CHECK +DETAIL\npass +\d+ +relay\.healthz +200\n[\s\S]*\nOK {2}19 passed, 0 failed, 0 skipped/);
});

test("only reads, and asks for the probe id by HEAD alone, so no visit is counted and no Durable Object woken", async () => {
  await probeCf();
  assert.ok(asked.every((a) => ["GET", "HEAD"].includes(a.method) || a.path === "/client/v4/graphql"));
  const ids = asked.filter((a) => a.path.includes(PROBE_ID));
  assert.equal(ids.length, 4);
  assert.ok(ids.every((a) => a.method === "HEAD"));
  assert.match(PROBE_ID, /^[a-z2-7]{32}$/);
  assert.match(PROBE_TOKEN, /^[A-Za-z0-9_-]{16,128}$/);
  assert.ok(asked.every((a) => !a.headers.upgrade));
});

test("the Cloudflare token goes to Cloudflare alone, and is in no report", async () => {
  const r = await probeCf();
  assert.ok(asked.filter((a) => a.headers.authorization).every((a) => a.host === "cloudflare"));
  assert.ok(asked.filter((a) => a.host === "cloudflare").every((a) => a.headers.authorization === `Bearer ${TOKEN}`));
  assert.ok(!JSON.stringify(r).includes(TOKEN));
});

const BROKEN = [
  ["relay down", () => (hosts.relay["GET /healthz"] = { status: 503, headers: {} }), ["P0 relay.healthz:status"]],
  ["relay hangs up", () => (hosts.relay["GET /healthz"] = { hangUp: true }), ["P0 relay.healthz:unreachable"]],
  ["relay healthz not ok", () => (hosts.relay["GET /healthz"].body = '{"ok":true,"protocol":2}'), ["P0 relay.healthz:body"]],
  ["relay healthz null", () => (hosts.relay["GET /healthz"].body = "null"), ["P0 relay.healthz:body"]],
  ["relay healthz not JSON", () => (hosts.relay["GET /healthz"].body = "<html>"), ["P0 relay.healthz:json"]],
  ["relay header drift", () => header("relay", "GET /healthz", "x-frame-options", "SAMEORIGIN"), ["P2 relay.healthz:header:x-frame-options"]],
  ["relay HSTS cut short", () => header("relay", "GET /healthz", "strict-transport-security", "max-age=0"), ["P2 relay.healthz:header:strict-transport-security"]],
  ["apple association empty", () => (hosts.relay["GET /.well-known/apple-app-site-association"].body = '{"applinks":{"details":[]}}'), ["P1 relay.apple-app-site-association:body"]],
  ["assetlinks without a fingerprint", () => (hosts.relay["GET /.well-known/assetlinks.json"].body = '[{"target":{"package_name":"x","sha256_cert_fingerprints":[]}}]'), ["P1 relay.assetlinks:body"]],
  ["assetlinks gone", () => delete hosts.relay["GET /.well-known/assetlinks.json"], ["P1 relay.assetlinks:status"]],
  ["pair redirects elsewhere", () => header("relay", `HEAD /pair/${PROBE_ID}`, "location", "https://evil.example/"), ["P0 relay.pair-redirect:location"]],
  ["pair redirects nowhere", () => header("relay", `HEAD /pair/${PROBE_ID}`, "location", null), ["P0 relay.pair-redirect:location"]],
  ["pair answers a page", () => (hosts.relay[`HEAD /pair/${PROBE_ID}`].status = 200), ["P0 relay.pair-redirect:status"]],
  ["pair without a CSP", () => header("relay", `HEAD /pair/${PROBE_ID}`, "content-security-policy", null), ["P0 relay.pair-redirect:csp"]],
  ["pair rate limited", () => (hosts.relay[`HEAD /pair/${PROBE_ID}`].status = 429), ["P1 relay.pair-redirect:status"]],
  ["secret redirect broken", () => header("relay", `HEAD /secret/${PROBE_ID}`, "location", `https://app.pill.link/secret/${PROBE_ID}`), ["P0 relay.secret-redirect:location"]],
  ["secret redirect indexed", () => header("relay", `HEAD /secret/${PROBE_ID}`, "x-robots-tag", null), ["P2 relay.secret-redirect:header:x-robots-tag"]],
  ["relay sends downloads on", () => (hosts.relay[DOWNLOAD] = { status: 307, headers: { location: `https://dl.pillusercontent.com/d/${PROBE_ID}/${PROBE_TOKEN}` } }), ["P0 relay.downloads-isolated:status"]],
  ["relay serves downloads", () => (hosts.relay[DOWNLOAD] = { status: 200, headers: {} }), ["P0 relay.downloads-isolated:status"]],
  ["relay refuses a download but names a location", () => (hosts.relay[DOWNLOAD] = { status: 404, headers: { ...RELAY, location: `https://dl.pillusercontent.com/d/${PROBE_ID}/${PROBE_TOKEN}` } }), ["P0 relay.downloads-isolated:location"]],
  ["hub connect gone", () => delete hosts.relay["GET /v1/hub/connect/invalid-id"], ["P0 relay.hub-connect:status"]],
  ["downloads host pairs", () => (hosts.downloads[`HEAD /pair/${PROBE_ID}`] = { status: 303, headers: { location: "https://app.pill.link" } }), ["P0 downloads.isolation-pair:status"]],
  ["downloads host has a page", () => (hosts.downloads["GET /"] = { status: 200, headers: {} }), ["P0 downloads.isolation-root:status"]],
  ["app without a CSP", () => header("app", "GET /", "content-security-policy", null), ["P0 app.root:csp"]],
  ["app CSP weakened", () => header("app", "GET /", "content-security-policy", APP_CSP.replace("default-src 'self'", "default-src 'self' https:")), ["P0 app.root:csp"]],
  ["app scripts let loose", () => header("app", "GET /", "content-security-policy", APP_CSP.replace("'wasm-unsafe-eval'", "'unsafe-inline'")), ["P0 app.root:csp"]],
  ["app scripts from another host", () => header("app", "GET /", "content-security-policy", APP_CSP.replace("'wasm-unsafe-eval'", "'wasm-unsafe-eval' https://evil.example")), ["P0 app.root:csp"]],
  ["app scripts from any host", () => header("app", "GET /", "content-security-policy", APP_CSP.replace("'wasm-unsafe-eval'", "'wasm-unsafe-eval' https://*")), ["P0 app.root:csp"]],
  ["app scripts by another directive", () => header("app", "GET /", "content-security-policy", `${APP_CSP}; script-src-elem *`), ["P0 app.root:csp"]],
  ["app without HSTS", () => header("app", "GET /", "strict-transport-security", null), ["P0 app.root:header:strict-transport-security"]],
  ["app page cached", () => header("app", "GET /", "cache-control", "public, max-age=600"), ["P1 app.root:header:cache-control"]],
  ["app deployed in part", () => delete hosts.app["HEAD /assets/index-BRy9KcaM.js"], ["P0 app.entry-script:status"]],
  ["app script answered by the page", () => header("app", "HEAD /assets/index-BRy9KcaM.js", "content-type", HTML), ["P0 app.entry-script:header:content-type"]],
  ["app script not immutable", () => header("app", "HEAD /assets/index-BRy9KcaM.js", "cache-control", "no-cache"), ["P2 app.entry-script:header:cache-control"]],
  ["app page starts nothing", () => (hosts.app["GET /"].body = "<html></html>"), ["P0 app.root:entry-script"]],
  ["callback may connect", () => header("app", "GET /oauth/callback", "connection-allowlist", null), ["P0 app.oauth-callback:header:connection-allowlist"]],
  ["callback scripts not pinned", () => header("app", "GET /oauth/callback", "content-security-policy", CALLBACK_CSP.replace("script-src ", "script-src 'self' ")), ["P0 app.oauth-callback:csp"]],
  ["callback scripts by another directive", () => header("app", "GET /oauth/callback", "content-security-policy", `${CALLBACK_CSP}; script-src-elem *`), ["P0 app.oauth-callback:csp"]],
  ["boot guard answered by the page", () => header("app", "GET /boot-guard.js", "content-type", HTML), ["P1 app.boot-guard.js:header:content-type"]],
  ["stream worker gone", () => delete hosts.app["GET /pill-stream-sw.js"], ["P1 app.pill-stream-sw.js:status"]],
  ["secrets framed", () => header("secrets", "GET /", "x-frame-options", null), ["P0 secrets.root:header:x-frame-options"]],
  ["secrets CSP lets workers in", () => header("secrets", "GET /", "content-security-policy", SECRETS_CSP.replace("worker-src 'none'", "worker-src 'self'")), ["P0 secrets.root:csp"]],
  ["secrets scripts from another host", () => header("secrets", "GET /", "content-security-policy", SECRETS_CSP.replace("script-src 'self'", "script-src 'self' *.evil.example")), ["P0 secrets.root:csp"]],
  ["secrets handlers by another directive", () => header("secrets", "GET /", "content-security-policy", `${SECRETS_CSP}; script-src-attr 'unsafe-inline'`), ["P0 secrets.root:csp"]],
  ["secrets script gone", () => delete hosts.secrets["HEAD /assets/index-C94xh8F4.js"], ["P0 secrets.entry-script:status"]],
  ["release manifest down", () => (hosts.releases["GET /channels/stable.json"] = { status: 500, headers: {} }), ["P1 releases.stable:status"]],
  ["release manifest names no commit", () => (hosts.releases["GET /channels/stable.json"].body = '{"channel":"stable","version":"1.0.2"}'), ["P1 releases.stable:body"]],
];
for (const [name, breaks, wanted] of BROKEN) {
  test(`found: ${name}`, async () => {
    breaks();
    const r = await probe();
    assert.deepEqual(found(r), wanted);
    assert.equal(r.ok, false);
    assert.equal(r.highest_severity, wanted[0].slice(0, 2));
    assert.equal(exitFor(r), wanted[0].startsWith("P0") ? 2 : 1);
    assert.match(table(r), new RegExp(`^${wanted[0].slice(0, 2)} `, "m"));
  });
}

test("one dropped connection or one 5xx is asked again, not told", async () => {
  const well = hosts.relay["GET /healthz"];
  for (const first of [{ hangUp: true }, { status: 502, headers: {} }]) {
    let times = 0;
    hosts.relay["GET /healthz"] = () => (times++ ? well : first);
    assert.deepEqual(found(await probe()), []);
    assert.equal(times, 2);
  }
});

test("a surface that never answers is told within the timeouts, and the deadline bounds the run", async () => {
  hosts.app["GET /"] = { silent: true };
  let r = await probe({ timeoutMs: 100 });
  assert.deepEqual(found(r), ["P0 app.root:unreachable"]);
  assert.match(r.anomalies[0].detail, /timed out/);
  assert.deepEqual(r.skipped.map((s) => s.check), ["app.entry-script"]);

  const started = performance.now();
  r = await probe({ timeoutMs: 60_000, deadlineMs: 300 });
  assert.deepEqual(found(r), ["P0 app.root:unreachable"]);
  assert.ok(performance.now() - started < 5000);
});

test("a host is asked one thing at a time on a connection its checks share, and the hosts side by side", async () => {
  const open = {};
  const most = {};
  let hostsAtOnce = 0;
  for (const [host, answers] of Object.entries(hosts)) {
    for (const [key, answer] of Object.entries(answers)) {
      answers[key] = async () => {
        open[host] = (open[host] ?? 0) + 1;
        most[host] = Math.max(most[host] ?? 0, open[host]);
        hostsAtOnce = Math.max(hostsAtOnce, Object.values(open).filter(Boolean).length);
        await sleep(30);
        open[host]--;
        return answer;
      };
    }
  }
  // Connections other tests left open would be taken up again.
  for (const server of servers) server.closeAllConnections();
  await sleep(50);
  assert.deepEqual(found(await probe()), []);
  assert.deepEqual(most, { relay: 1, downloads: 1, app: 1, secrets: 1, releases: 1 });
  assert.ok(hostsAtOnce > 1);
  const connections = Object.fromEntries(Object.keys(most).map((host) => [host, new Set(asked.filter((a) => a.host === host).map((a) => a.socket)).size]));
  // `fetch` closes one after each HEAD, and the relay is asked three.
  assert.deepEqual(connections, { relay: 3, downloads: 1, app: 1, secrets: 1, releases: 1 });
});

test("handshakes slower than half the timeout are waited for, and nothing is called down", async () => {
  // Each connection's first answer comes only once the connection is this old, which is what its handshake would take.
  const HANDSHAKE = 700;
  const opened = new WeakMap();
  for (const answers of Object.values(hosts)) {
    for (const [key, answer] of Object.entries(answers)) {
      answers[key] = async ({ socket }) => {
        if (!opened.has(socket)) opened.set(socket, performance.now());
        await sleep(Math.max(0, opened.get(socket) + HANDSHAKE - performance.now()));
        return answer;
      };
    }
  }
  for (const server of servers) server.closeAllConnections();
  await sleep(50);
  assert.deepEqual(found(await probe({ timeoutMs: 1000, deadlineMs: 3000 })), []);
  assert.equal(asked.length, 18);
});

test("a host too slow for its checks to take turns within the deadline has the rest asked at once, none called down unasked", async () => {
  for (const [key, answer] of Object.entries(hosts.relay)) {
    hosts.relay[key] = async () => {
      await sleep(300);
      return answer;
    };
  }
  // Seven in turn would take 2100.
  assert.deepEqual(found(await probe({ timeoutMs: 500, deadlineMs: 1900 })), []);
});

test("after a slow check, one that is down is called down alone, not those behind it", async () => {
  for (const [key, answer] of Object.entries(hosts.relay)) {
    hosts.relay[key] = async () => {
      await sleep(400);
      return answer;
    };
  }
  const well = production().relay["GET /healthz"];
  let times = 0;
  hosts.relay["GET /healthz"] = async () => {
    if (!times++) return { silent: true };
    await sleep(700);
    return well;
  };
  hosts.relay["GET /.well-known/apple-app-site-association"] = { silent: true };
  assert.deepEqual(found(await probe({ timeoutMs: 1000, deadlineMs: 4000 })), ["P0 relay.apple-app-site-association:unreachable"]);
  assert.equal(times, 2);
});

test("a page's script has the time its page left it, however slow the host's other checks", async () => {
  hosts.app["GET /oauth/callback"] = { silent: true };
  const well = hosts.app["GET /"];
  let times = 0;
  hosts.app["GET /"] = async () => {
    if (!times++) return { silent: true };
    await sleep(700);
    return well;
  };
  const script = hosts.app["HEAD /assets/index-BRy9KcaM.js"];
  hosts.app["HEAD /assets/index-BRy9KcaM.js"] = async () => {
    await sleep(400);
    return script;
  };
  // The page has its answer 2200 in. Asked for only once turns are over, 1000 in, it would have left the script nothing.
  assert.deepEqual(found(await probe({ timeoutMs: 1000, deadlineMs: 3500 })), ["P0 app.oauth-callback:unreachable"]);
});

test("a host that is down has every check called down within the deadline", async () => {
  for (const key of Object.keys(hosts.relay)) hosts.relay[key] = { silent: true };
  const started = performance.now();
  const r = await probe({ timeoutMs: 200, deadlineMs: 1500 });
  assert.ok(performance.now() - started < 3000);
  assert.deepEqual(
    found(r).sort(),
    ["healthz", "apple-app-site-association", "assetlinks", "pair-redirect", "secret-redirect", "downloads-isolated", "hub-connect"].map((name) => `P0 relay.${name}:unreachable`).sort(),
  );
  assert.equal(new Set(asked.filter((a) => a.host === "relay").map((a) => a.path)).size, 7);
});

test("--no-check-release leaves the manifest alone", async () => {
  const r = await probe({ release: false });
  assert.equal(r.ok, true);
  assert.ok(asked.every((a) => a.host !== "releases"));
});

// --------------------------------------------------------- this machine

const HOST_NETWORK = "probe.host-network:local-tls-or-offline";
const LOCAL_ERRORS = ["DEPTH_ZERO_SELF_SIGNED_CERT", "SELF_SIGNED_CERT_IN_CHAIN", "UNABLE_TO_VERIFY_LEAF_SIGNATURE", "UNABLE_TO_GET_ISSUER_CERT_LOCALLY", "ERR_TLS_CERT_ALTNAME_INVALID", "ENOTFOUND", "EAI_AGAIN", "ENETUNREACH", "EHOSTUNREACH", "ECONNREFUSED", "ERR_NETWORK"];
const CF_FETCH_FAILED = async () => {
  throw new Error("cf exited 1: fetch failed");
};

/**
 * A run at production's own addresses, as the loopback ones are all one host. `fails(surface, nth try at it)` names the error
 * `fetch` gives, or nothing, and then the stand-in answers; it may take its time, within the try's own. The wait before a second try is left out.
 */
async function named(fails, more = {}) {
  const { fetch: real, setTimeout: wait } = globalThis;
  const tries = {};
  globalThis.setTimeout = (then, ms, ...args) => wait(then, ms === 500 ? 0 : ms, ...args);
  globalThis.fetch = async (url, init) => {
    const [surface, origin] = Object.entries(ORIGINS).find(([, at]) => new URL(url).origin === at);
    const code = await fails(surface, (tries[surface] = (tries[surface] ?? 0) + 1));
    init.signal.throwIfAborted();
    if (code) throw Object.assign(new TypeError("fetch failed"), { cause: Object.assign(new Error(code), { code }) });
    return real(String(url).replace(origin, origins[surface]), init);
  };
  try {
    return await run({ env: {}, now: NOW, ...more });
  } finally {
    Object.assign(globalThis, { fetch: real, setTimeout: wait });
  }
}

/** The gate over such runs, five minutes apart. */
function gatedRuns() {
  let state = { version: 1, findings: {} };
  let at = NOW;
  return async (fails, more) => {
    const r = await named(fails, { now: at, ...more });
    const said = gate(structuredClone(state), r, { now: at, cooldownMs: 6 * HOUR });
    state = JSON.parse(JSON.stringify(said.state));
    at += 5 * MINUTE;
    return said.alert;
  };
}

test("every host failing by this machine's own network is one P2, and no surface is called down", async () => {
  for (const code of LOCAL_ERRORS) {
    const r = await named(() => code);
    assert.deepEqual(found(r), [`P2 ${HOST_NETWORK}`], code);
    assert.equal(r.anomalies[0].detail, `none of 5 hosts answered (${code}): this machine is offline or its TLS is intercepted`);
    assert.equal(exitFor(r), 1);
    const others = r.checks.filter((c) => c.id !== "probe.host-network");
    assert.ok(others.length >= 16 && others.every((c) => c.status === "skip" && c.partial), code);
  }
  assert.deepEqual(asked, []);
});

test("a local error that takes most of the timeout to come is still that error, and the one P2", async () => {
  const late = async () => {
    await sleep(700);
    return "ENOTFOUND";
  };
  assert.deepEqual(found(await named(late, { timeoutMs: 1000, deadlineMs: 3000 })), [`P2 ${HOST_NETWORK}`]);
});

test("different local errors at different hosts are the same one P2, naming each", async () => {
  const r = await named((surface) => (surface === "relay" ? "ENOTFOUND" : "ECONNREFUSED"));
  assert.deepEqual(found(r), [`P2 ${HOST_NETWORK}`]);
  assert.match(r.anomalies[0].detail, /\(ECONNREFUSED, ENOTFOUND\)/);
});

test("Cloudflare failing with every host adds nothing to the one P2, by cf or by its API", async () => {
  for (const more of [{ runCf: CF_FETCH_FAILED }, { runCf: noCf, env: TOKENS }]) {
    assert.deepEqual(found(await named(() => "DEPTH_ZERO_SELF_SIGNED_CERT", { cf: true, ...more })), [`P2 ${HOST_NETWORK}`]);
  }
});

test("one host answering, whichever and whatever it says, leaves every other failure as it is", async () => {
  for (const up of ["relay", "downloads", "app", "secrets", "releases"]) {
    const r = await named((surface) => (surface === up ? null : "DEPTH_ZERO_SELF_SIGNED_CERT"));
    assert.equal(r.highest_severity, "P0", up);
    assert.ok(!found(r).includes(`P2 ${HOST_NETWORK}`), up);
    assert.equal(r.checks.at(-1).detail, "1 of 5 hosts answered");
  }
  hosts.releases["GET /channels/stable.json"] = { status: 503, headers: {} };
  assert.equal((await named((surface) => (surface === "releases" ? null : "ENOTFOUND"))).highest_severity, "P0");
});

test("a single answer among the tries is enough: the network was there", async () => {
  hosts.releases["GET /channels/stable.json"] = { status: 503, headers: {} };
  const r = await named((surface, nth) => (surface === "releases" && nth === 1 ? null : "ENOTFOUND"));
  assert.ok(found(r).includes("P0 relay.healthz:unreachable"));
  assert.ok(!found(r).includes(`P2 ${HOST_NETWORK}`));
});

test("Cloudflare answering while every surface fails is an outage, not this machine", async () => {
  for (const more of [{ runCf: cfWith() }, { runCf: noCf, env: TOKENS }]) {
    const r = await named((surface) => (surface === "cloudflare" ? null : "ECONNREFUSED"), { cf: true, ...more });
    assert.ok(found(r).includes("P0 relay.healthz:unreachable"));
    assert.ok(!found(r).includes(`P2 ${HOST_NETWORK}`));
  }
});

/** How `cf` 1.4.0 says it: as JSON, and as text. A refusal has a status; getting no answer has none. */
const cfError = (error) => `cf exited 1: \n${JSON.stringify({ error })}\n`;
const CF_REFUSED = [
  cfError({ kind: "api", message: "Authentication error", status: 403, errors: [{ code: 10000, message: "Authentication error" }], messages: [] }),
  cfError({ kind: "api", message: "Cloudflare API request failed", status: 503, errors: [], messages: [] }),
  cfError({ status: 429, errors: [], messages: [], kind: "api", message: "Cloudflare API rate limit reached" }),
  'cf exited 1: APIError 403 "Authentication error"',
  "cf exited 1: APIError\n  [10000] Authentication error\n  403 Forbidden · HTTP /accounts/x/workers\n",
];
const CF_NO_ANSWER = [
  cfError({ kind: "transport", message: "getaddrinfo ENOTFOUND api.cloudflare.com" }),
  cfError({ kind: "api", message: "Cloudflare API request failed", errors: [], messages: [] }),
  cfError({ kind: "command", message: "gave up after 403 ms" }),
  "cf exited 1: APIError\n  fetch failed after 500 ms\n  Envelope Error\n",
  "cf timed out",
];

test("Cloudflare refusing by cf is an answer: with every surface gone it is an outage, told on its first run", async () => {
  for (const message of CF_REFUSED) {
    const more = { cf: true, runCf: () => Promise.reject(new Error(message)) };
    const r = await named(() => "ENOTFOUND", more);
    assert.ok(found(r).includes("P0 relay.healthz:unreachable"), message);
    assert.ok(found(r).includes("P2 cloudflare.access:unavailable"), message);
    assert.ok(!found(r).includes(`P2 ${HOST_NETWORK}`), message);
    assert.equal(r.checks.at(-1).detail, "1 of 6 hosts answered");
    assert.equal((await gatedRuns()(() => "ENOTFOUND", more)).highest_severity, "P0", message);
  }
});

test("cf failing with no answer from Cloudflare is not one, whatever number it names", async () => {
  for (const message of CF_NO_ANSWER) {
    assert.deepEqual(found(await named(() => "ENOTFOUND", { cf: true, runCf: () => Promise.reject(new Error(message)) })), [`P2 ${HOST_NETWORK}`], message);
  }
});

test("no host answering is skipped with why: too few asked, or not by local errors alone", async () => {
  const reason = async (origins, code) => {
    const r = await named(() => code, { origins });
    assert.equal(r.highest_severity, "P0");
    return r.skipped.find((s) => s.check === "probe.host-network");
  };
  const all = (at) => Object.fromEntries(Object.keys(ORIGINS).map((name) => [name, at(name)]));
  const one = all(() => ORIGINS.relay);
  const two = all((name) => (name === "app" ? ORIGINS.app : ORIGINS.relay));
  const few = (n) => ({ check: "probe.host-network", reason: `no host answered, but only ${n} asked: under 3 may be one outage`, expected: true });
  assert.deepEqual(await reason(one, "ENOTFOUND"), few(1));
  assert.deepEqual(await reason(two, "ENOTFOUND"), few(2));
  for (const origins of [one, {}]) assert.equal((await reason(origins, "ECONNRESET")).reason, "no host answered, and not by local errors alone");
});

test("a failure of another kind, or too few hosts, is told as it was", async () => {
  for (const code of ["ECONNRESET", "CERT_HAS_EXPIRED", "UND_ERR_CONNECT_TIMEOUT"]) {
    const r = await named((surface) => (surface === "secrets" ? code : "ENOTFOUND"));
    assert.ok(found(r).includes("P0 relay.healthz:unreachable"), code);
    assert.ok(!found(r).includes(`P2 ${HOST_NETWORK}`), code);
  }
  const closed = Object.fromEntries(Object.keys(ORIGINS).map((name) => [name, "https://pill.link"]));
  assert.equal((await named(() => "ENOTFOUND", { origins: closed })).highest_severity, "P0");
});

test("gate: this machine's network is quiet on its first run, told as one P2 on its second, and its end once", async () => {
  for (const code of ["DEPTH_ZERO_SELF_SIGNED_CERT", "ENOTFOUND"]) {
    const step = gatedRuns();
    const cf = { cf: true, runCf: CF_FETCH_FAILED };
    assert.equal(await step(() => code, cf), null);
    const alert = await step(() => code, cf);
    assert.deepEqual([alert.kind, alert.highest_severity, alert.new, alert.pending], ["alert", "P2", [HOST_NETWORK], []]);
    assert.equal(alert.anomalies.length, 1);
    assert.equal(await step(() => code, cf), null);
    const over = await step(() => null);
    assert.deepEqual([over.kind, over.recovered.map((f) => f.id)], ["recovered", [HOST_NETWORK]]);
    assert.equal(await step(() => null), null);
  }
});

test("gate: a blip of this machine's network that is over by the next run is never told", async () => {
  const step = gatedRuns();
  for (const code of ["DEPTH_ZERO_SELF_SIGNED_CERT", null, "ENOTFOUND", null]) assert.equal(await step(() => code), null);
});

test("gate: one host's TLS failing while the others answer is a P0 on its first run", async () => {
  const alert = await gatedRuns()((surface) => (surface === "relay" ? "DEPTH_ZERO_SELF_SIGNED_CERT" : null));
  assert.equal(alert.highest_severity, "P0");
  assert.ok(alert.new.includes("relay.healthz:unreachable"));
  assert.ok(alert.anomalies.every((a) => a.id.startsWith("relay.")));
});

test("gate: what was told stays open through a blip of this machine's network, and ends only when seen well", async () => {
  const step = gatedRuns();
  header("app", "GET /", "content-security-policy", null);
  const relayDown = (surface) => (surface === "relay" ? "ECONNREFUSED" : null);
  const first = await step(relayDown);
  assert.ok(first.new.includes("app.root:csp") && first.new.includes("relay.healthz:unreachable"));
  assert.equal(await step(() => "DEPTH_ZERO_SELF_SIGNED_CERT"), null);
  // Still there after it: known already, so nothing new to say.
  assert.equal(await step(relayDown), null);
  assert.equal(await step(() => "ENOTFOUND"), null);
  hosts = production();
  const over = await step(() => null);
  assert.equal(over.kind, "recovered");
  assert.deepEqual(over.recovered.map((f) => f.id).sort(), first.new.toSorted());
});

test("gate: hosts failing by more than local errors do not end what was told of this machine's network", async () => {
  const step = gatedRuns();
  await step(() => "ENOTFOUND");
  assert.equal((await step(() => "ENOTFOUND")).highest_severity, "P2");
  const outage = await step(() => "ECONNRESET");
  assert.equal(outage.highest_severity, "P0");
  assert.deepEqual(outage.recovered, []);
});

// ------------------------------------------------------------ Cloudflare

test("Cloudflare well: release aligned, logging off, usage read", async () => {
  const r = await probeCf();
  assert.deepEqual(r.anomalies, []);
  assert.deepEqual(r.skipped, []);
  assert.deepEqual(r.checks.find((c) => c.id === "cloudflare.usage").usage, {
    worker_requests: 1000, do_requests: 2000, do_gb_seconds: 30, relay_worker_requests: 900, relay_worker_errors: 1, relay_do_requests: 1900, relay_do_errors: 0,
  });
});

test("the app behind the stable release is P1", async () => {
  result("pages/projects/pill-app/deployments", [deployment(OLD_COMMIT)]);
  const r = await probeCf();
  assert.deepEqual(found(r), ["P1 cloudflare.pill-app-release:drift"]);
  assert.equal(r.anomalies[0].detail, "app.pill.link is at ddddddddd, stable v1.0.2 is ccccccccc");
});

test("a rolled-back app is judged by the deployment its domain is on, not the newest", async () => {
  result("pages/projects/pill-app/deployments", [deployment(COMMIT, { aliases: null }), deployment(OLD_COMMIT, { created_on: "2026-12-27T08:00:00Z" })]);
  assert.deepEqual(found(await probeCf()), ["P1 cloudflare.pill-app-release:drift"]);
});

test("no deployment listed holds the app's domain: alignment is not known, and that is told", async () => {
  result("pages/projects/pill-app/deployments", [deployment(COMMIT, { aliases: null })]);
  const r = await probeCf();
  assert.deepEqual(found(r), ["P2 cloudflare.access:unavailable"]);
  assert.deepEqual(r.skipped, [{ check: "cloudflare.pill-app-release", reason: "no deployment listed is the one app.pill.link is on", expected: true }]);
});

test("a failed newest deployment of either project is P1, in whatever order they are listed", async () => {
  const failed = { created_on: "2026-12-27T15:00:00Z", aliases: null, latest_stage: { name: "deploy", status: "failure" } };
  result("pages/projects/pill-app/deployments", [deployment(COMMIT), deployment(COMMIT, failed)]);
  result("pages/projects/pill-secrets/deployments", [deployment(COMMIT, failed), deployment(COMMIT)]);
  assert.deepEqual(found(await probeCf()), ["P1 cloudflare.pill-app-deploy:deploy", "P1 cloudflare.pill-secrets-deploy:deploy"]);
});

test("the release not known: alignment is skipped, not guessed", async () => {
  hosts.releases["GET /channels/stable.json"] = { status: 404, headers: {} };
  const r = await probeCf();
  assert.deepEqual(found(r), ["P1 releases.stable:status"]);
  assert.deepEqual(r.skipped, [{ check: "cloudflare.pill-app-release", reason: "the stable release is not known", expected: true }]);
});

for (const [name, worker, wanted] of [
  ["observability on", { observability: { enabled: true } }, "P0 cloudflare.relay-worker:logging"],
  ["logs alone on", { observability: { enabled: false, logs: { enabled: true } } }, "P0 cloudflare.relay-worker:logging"],
  ["logpush on", { logpush: true }, "P0 cloudflare.relay-worker:logging"],
  ["a tail consumer", { tail_consumers: [{ service: "x" }] }, "P0 cloudflare.relay-worker:logging"],
  ["observability not said", { observability: undefined }, "P1 cloudflare.relay-worker:logging-unknown"],
  ["the Worker gone", { name: "another" }, "P0 cloudflare.relay-worker:missing"],
]) {
  test(`the relay Worker: ${name}`, async () => {
    result("workers/workers", [relayWorker(worker)]);
    assert.deepEqual(found(await probeCf()), [wanted]);
  });
}

test("the relay Worker is found past the first page", async () => {
  const pages = [Array.from({ length: 100 }, (_, i) => ({ name: `w${i}` })), [relayWorker({ observability: { enabled: true } })]];
  hosts.cloudflare["GET /client/v4/accounts/acct/workers/workers"] = () => ({ status: 200, headers: JSON_TYPE, body: JSON.stringify({ result: pages.shift() }) });
  assert.deepEqual(found(await probeCf()), ["P0 cloudflare.relay-worker:logging"]);
});

/** The API refusing every list to a token that may read analytics alone, or listing nothing. */
const refuseLists = (answer) => {
  for (const key of Object.keys(hosts.cloudflare)) if (key.startsWith("GET ")) hosts.cloudflare[key] = answer;
};
const REFUSED = { status: 403, headers: JSON_TYPE, body: '{"success":false,"result":null}' };

test("a token for analytics alone: the lists come from cf, and usage from the token", async () => {
  for (const answer of [REFUSED, { status: 200, headers: JSON_TYPE, body: '{"result":[]}' }]) {
    refuseLists(answer);
    const calls = [];
    const runCf = async (args) => {
      calls.push(args);
      return JSON.stringify(args.includes("workers") ? [relayWorker({ observability: { enabled: true } })] : [deployment(OLD_COMMIT)]);
    };
    const r = await probeCf({ runCf });
    assert.deepEqual(found(r), ["P0 cloudflare.relay-worker:logging", "P1 cloudflare.pill-app-release:drift"]);
    assert.deepEqual(r.skipped, []);
    assert.equal(calls.length, 3);
  }
});

test("neither the API nor cf listing: one P2 that says why of both", async () => {
  refuseLists(REFUSED);
  const r = await probeCf();
  assert.deepEqual(found(r), ["P2 cloudflare.access:unavailable"]);
  assert.match(r.anomalies[0].detail, /Cloudflare's API: 403; no `cf` CLI on PATH/);
  assert.equal(r.skipped.length, 4);
});

test("usage: each budget headed past 70% of its alert, and a high error rate, are P1", async () => {
  const day = (budget, share) => (budget * share) / 30;
  analytics({ data: { viewer: { accounts: [usage({ workers: [{ sum: { requests: day(BUDGETS.worker_requests, 0.71) } }], objects: [{ sum: { requests: day(BUDGETS.do_requests, 0.69) } }], periods: [{ sum: { duration: day(BUDGETS.do_gb_seconds, 0.4) } }, { sum: { duration: day(BUDGETS.do_gb_seconds, 0.4) } }], relayWorker: [{ sum: { requests: 10_000, errors: 100 } }], relayObjects: [{ sum: { requests: 10, errors: 9 } }] })] } } });
  assert.deepEqual(found(await probeCf()), ["P1 cloudflare.usage:budget:do_gb_seconds", "P1 cloudflare.usage:budget:worker_requests", "P1 cloudflare.usage:errors:worker"]);
});

test("usage without a token that may read it is skipped; a query that fails otherwise is told", async () => {
  for (const [body, status] of [[{}, 403], [{ data: null, errors: [{ message: "no", extensions: { code: "authz" } }] }, 200]]) {
    analytics(body, status);
    const r = await probeCf();
    assert.deepEqual(found(r), []);
    assert.deepEqual(r.skipped, [{ check: "cloudflare.usage", reason: "the token may not read analytics" }]);
  }
  analytics({ data: null, errors: [{ message: 'unknown field "duration"' }] });
  assert.deepEqual(found(await probeCf()), ["P2 cloudflare.usage:query"]);
});

// --------------------------------------------------- usage by the cf CLI

const row = (scriptName, status, requests, wall_s) => ({ scriptName, status, requests: `${requests}`, ...(wall_s !== undefined && { wall_s }) });
const SQL_WELL = {
  workersInvocations: [row("other", "success", 5000), row("pill-link", "success", 1300), row("pill-link", "clientDisconnected", 370), row("pill-link", "scriptThrewException", 1)],
  durableObjectsInvocations: [row("pill-link", "success", 500_000, 9000.5), row("other", "success", 19_000, 500_000), row("pill-link", "responseStreamDisconnected", 140, 100_000), row("pill-link", "internalError", 4, 0.06)],
};
const ACCOUNT = "0123456789abcdef".repeat(2);
const UNSCOPED = 'cf exited 1: APIError 422 "Input was invalid: query must specify an account; provide scope.accountTag"';
/**
 * A `cf` that lists all well and answers `sql query` with these rows, or by a function of its arguments. As the real one
 * does, it refuses a query that names no account. `accounts` is what it lists, or a function that answers for it.
 */
const cfWith = (sql = {}, calls = [], accounts = [{ id: ACCOUNT, name: "Pill" }]) => async (args, bounds) => {
  if (args.includes("accounts")) {
    calls.push({ args, bounds });
    return typeof accounts === "function" ? accounts() : JSON.stringify(accounts);
  }
  if (args.includes("sql") && !args[args.indexOf("--scope-account") + 1]?.match(/^(acct|[0-9a-f]{32})$/)) throw new Error(UNSCOPED);
  if (!args.includes("sql")) return JSON.stringify(args.includes("workers") ? [relayWorker()] : [deployment(COMMIT)]);
  calls.push({ args, bounds });
  if (typeof sql === "function") return sql(args);
  const data = Object.entries({ ...SQL_WELL, ...sql }).find(([dataset]) => args.some((a) => a.includes(`events.${dataset} `)))[1];
  return JSON.stringify({ meta: [], data, rows: data.length, rows_before_limit_at_least: data.length });
};
const probeSql = (sql, more = {}) => probe({ cf: true, runCf: cfWith(sql), ...more });
const usageOf = (r) => r.checks.find((c) => c.id === "cloudflare.usage");

test("usage with no token is read by cf sql query, over the last day, as the profile named", async () => {
  const calls = [];
  const r = await probe({ cf: true, cfProfile: "ops", timeoutMs: 4321, runCf: cfWith({}, calls) });
  assert.deepEqual([found(r), r.skipped], [[], []]);
  assert.deepEqual(usageOf(r).usage, {
    worker_requests: 6671, do_requests: 519_144, do_gb_seconds: 76_125, relay_worker_requests: 1671, relay_worker_errors: 1, relay_do_requests: 500_144, relay_do_errors: 4,
  });
  assert.equal(usageOf(r).partial, undefined);
  // The account is listed once, and before either query.
  assert.deepEqual(calls.map(({ args }) => args[2]), ["accounts", "sql", "sql"]);
  assert.deepEqual(calls[0].args, ["--profile", "ops", "accounts", "list"]);
  for (const { args, bounds } of calls) {
    assert.equal(bounds.timeout, 4321);
    assert.ok(bounds.signal instanceof AbortSignal);
    if (args[2] === "accounts") continue;
    assert.deepEqual(args.slice(0, 4), ["--profile", "ops", "sql", "query"]);
    assert.match(args[4], /^SELECT .* LIMIT 100 FORMAT JSON$/);
    assert.deepEqual(args.slice(5), ["--scope-account", ACCOUNT, "--time-since", "2026-12-26T15:00:00.000Z", "--time-until", "2026-12-27T15:00:00.000Z"]);
  }
  assert.ok(!JSON.stringify(r).includes(ACCOUNT));
  assert.ok(asked.every((a) => a.host !== "cloudflare"));
});

test("usage is asked of cf only without both a token and an account", async () => {
  const calls = [];
  await probeCf({ runCf: cfWith({}, calls) });
  assert.equal(calls.length, 0);
  // An account named is the one read, and none is listed.
  for (const [env, kinds, account] of [
    [{ CLOUDFLARE_API_TOKEN: TOKEN }, ["accounts", "sql", "sql"], ACCOUNT],
    [{ CLOUDFLARE_ACCOUNT_ID: "acct" }, ["sql", "sql"], "acct"],
  ]) {
    calls.length = 0;
    assert.ok(usageOf(await probe({ cf: true, env, runCf: cfWith({}, calls) })).usage);
    assert.deepEqual(calls.map(({ args }) => args[2]), kinds);
    for (const { args } of calls.slice(-2)) assert.equal(args[args.indexOf("--scope-account") + 1], account);
  }
});

test("usage by cf with no one account to read is skipped with why, and no query is sent", async () => {
  const other = "fedcba9876543210".repeat(2);
  for (const [accounts, reason] of [
    [[], /: cf lists no account$/],
    [() => "null", /: cf listed accounts in an unexpected shape$/],
    [[{ name: "Pill" }], /: cf listed accounts in an unexpected shape$/],
    ...[{ result: [{ id: ACCOUNT }] }, { success: false, errors: [] }, "x", 7, [null], [{ id: 7 }], [{ id: "" }], [{ id: ACCOUNT }, { name: "Pill" }]].map((odd) => [() => JSON.stringify(odd), /: cf listed accounts in an unexpected shape$/]),
    [[{ id: ACCOUNT }, { id: other }], /: cf lists more than one account, and CLOUDFLARE_ACCOUNT_ID names none$/],
    [() => "not json", /: cf could not list accounts: its answer is not JSON$/],
    [() => Promise.reject(new Error("cf timed out")), /: cf could not list accounts: cf timed out$/],
    [() => Promise.reject(new Error(`cf exited 1: 403 on /accounts/${ACCOUNT} for someone@example.com`)), /: cf could not list accounts: cf exited 1: 403 on \/accounts\/\[opaque\] for \[email\]$/],
  ]) {
    const calls = [];
    const r = await probe({ cf: true, runCf: cfWith({}, calls, accounts) });
    assert.deepEqual(found(r), []);
    assert.deepEqual(r.skipped.map((s) => s.check), ["cloudflare.usage"]);
    assert.match(r.skipped[0].reason, reason);
    assert.deepEqual(calls.map(({ args }) => args[2]), ["accounts"]);
    for (const id of [ACCOUNT, other]) assert.ok(!JSON.stringify(r).includes(id));
  }
});

test("usage by cf: an account cf says back is not told, however it is named", async () => {
  const refuse = (args) => Promise.reject(new Error(`cf exited 1: no access to ${args[args.indexOf("--scope-account") + 1]}`));
  for (const env of [{}, { CLOUDFLARE_ACCOUNT_ID: "acct" }]) {
    const r = await probe({ cf: true, env, runCf: cfWith(refuse) });
    assert.deepEqual(r.skipped, [{ check: "cloudflare.usage", reason: "usage could not be read: cf exited 1: no access to [account]" }]);
  }
});

test("usage by cf: each budget headed past 70% of its alert is P1", async () => {
  const day = (budget, share) => Math.round((budget * share) / 30);
  const r = await probeSql({
    workersInvocations: [row("other", "success", day(BUDGETS.worker_requests, 0.4)), row("pill-link", "success", day(BUDGETS.worker_requests, 0.31))],
    durableObjectsInvocations: [row("other", "success", day(BUDGETS.do_requests, 0.69), day(BUDGETS.do_gb_seconds, 0.71) * 8)],
  });
  assert.deepEqual(found(r), ["P1 cloudflare.usage:budget:do_gb_seconds", "P1 cloudflare.usage:budget:worker_requests"]);
});

test("usage by cf: the relay's failures are told by kind, from 1% and 100 on", async () => {
  const well = [row("pill-link", "success", 9_900, 1)];
  for (const status of ["scriptThrewException", "exceededResources", "exceededCpu", "exceededMemory", "internalError"]) {
    const failing = [...well, row("pill-link", status, 100, 1)];
    assert.deepEqual(found(await probeSql({ workersInvocations: failing })), ["P1 cloudflare.usage:errors:worker"], status);
    assert.deepEqual(found(await probeSql({ durableObjectsInvocations: failing })), ["P1 cloudflare.usage:errors:do"], status);
  }
  const split = [row("pill-link", "success", 9_900), row("pill-link", "exceededCpu", 60), row("pill-link", "scriptNotFound", 40)];
  assert.deepEqual(found(await probeSql({ workersInvocations: split })), ["P1 cloudflare.usage:errors:worker"]);
  for (const few of [[row("pill-link", "success", 10), row("pill-link", "internalError", 99, 1)], [row("pill-link", "success", 99_000), row("pill-link", "internalError", 100, 1)]]) {
    assert.deepEqual(found(await probeSql({ workersInvocations: few, durableObjectsInvocations: few })), []);
  }
});

test("usage by cf: a client that hangs up is no error, nor is another Worker's failure the relay's", async () => {
  const rows = [row("pill-link", "success", 1000, 1), row("pill-link", "clientDisconnected", 5000, 1), row("pill-link", "responseStreamDisconnected", 5000, 1), row("other", "scriptThrewException", 5000, 1)];
  const r = await probeSql({ workersInvocations: rows, durableObjectsInvocations: rows });
  assert.deepEqual(found(r), []);
  assert.deepEqual([usageOf(r).usage.relay_worker_errors, usageOf(r).usage.relay_do_errors], [0, 0]);
});

test("usage by cf: rows cut off at the limit are not all of them, so nothing told before is over", async () => {
  const r = await probeSql((args) => JSON.stringify({ data: args[4].includes("workersInvocations") ? SQL_WELL.workersInvocations : SQL_WELL.durableObjectsInvocations, rows_before_limit_at_least: 101 }));
  assert.equal(usageOf(r).partial, true);
  assert.ok(usageOf(r).usage);
});

test("usage by cf that cannot be read is skipped with why, beside the checks that can", async () => {
  const refuse = (message) => () => Promise.reject(new Error(message));
  for (const [sql, reason] of [
    [refuse('cf exited 1: {"error":{"kind":"api","message":"not authorized for someone@example.com","status":403}}'), /^usage could not be read: cf exited 1: .*not authorized for \[email\]/],
    [refuse("cf timed out"), /^usage could not be read: cf timed out$/],
    [() => "not json", /^usage could not be read: cf's answer is not JSON$/],
    [() => "null", /answered no rows$/],
    [() => '{"success":false,"errors":[]}', /answered no rows$/],
    // One of the two alone is not usage read.
    [(args) => (args[4].includes("durableObjects") ? Promise.reject(new Error("cf exited 1: no")) : JSON.stringify({ data: SQL_WELL.workersInvocations, rows_before_limit_at_least: 101 })), /cf exited 1: no$/],
  ]) {
    const r = await probeSql(sql);
    assert.deepEqual(found(r), []);
    assert.deepEqual(r.skipped.map((s) => s.check), ["cloudflare.usage"]);
    assert.match(r.skipped[0].reason, reason);
    assert.deepEqual([usageOf(r).status, usageOf(r).usage, usageOf(r).partial], ["skip", undefined, undefined]);
  }
});

test("usage by cf: an answer with no rows is not usage read, so it neither alerts nor ends what was told", async () => {
  const failing = [row("pill-link", "success", 1000, 1), row("pill-link", "internalError", 1000, 1)];
  let state = { version: 1, findings: {} };
  const step = async (sql) => {
    const r = await probeSql(sql);
    const said = gate(state, r, { now: NOW, cooldownMs: 6 * HOUR });
    state = said.state;
    return { r, alert: said.alert };
  };
  await step({ durableObjectsInvocations: failing });
  assert.equal((await step({ durableObjectsInvocations: failing })).alert.kind, "alert");
  for (const sql of [{ durableObjectsInvocations: [] }, { workersInvocations: [] }, { workersInvocations: [], durableObjectsInvocations: [] }]) {
    const told = structuredClone(state);
    const { r, alert } = await step(sql);
    // Each on its own: a third such run in a row is told, as the gate's tests have it.
    state = told;
    assert.deepEqual([found(r), alert], [[], null]);
    assert.deepEqual(r.skipped, [{ check: "cloudflare.usage", reason: "usage could not be read: cf sql query answered no rows" }]);
  }
  assert.equal((await step({})).alert.kind, "recovered");
});

// ------------------------------------------------------ cf, one at a time

/** `runCf`, taking a moment over each call, and the most calls it ever had at once. */
function counted(runCf) {
  const seen = { calls: 0, most: 0 };
  let now = 0;
  seen.runCf = async (...call) => {
    seen.calls++;
    seen.most = Math.max(seen.most, ++now);
    try {
      await sleep(5);
      return await runCf(...call);
    } finally {
      now--;
    }
  };
  return seen;
}

test("cf is never run twice at once, whether its calls answer or fail", async () => {
  let seen = counted(cfWith());
  let r = await probe({ cf: true, runCf: seen.runCf });
  assert.deepEqual([found(r), r.skipped], [[], []]);
  assert.deepEqual([seen.calls, seen.most], [6, 1]);

  // Each call after one that failed is still made.
  seen = counted(async () => { throw new Error("cf exited 1"); });
  r = await probe({ cf: true, runCf: seen.runCf });
  assert.deepEqual(found(r), ["P2 cloudflare.access:unavailable"]);
  assert.deepEqual([seen.calls, seen.most], [4, 1]);

  // Nor where cf is asked for what the API refused.
  refuseLists(REFUSED);
  seen = counted(cfWith());
  assert.deepEqual(found(await probeCf({ runCf: seen.runCf })), []);
  assert.deepEqual([seen.calls, seen.most], [3, 1]);
});

const latencies = (r) => Object.fromEntries(r.checks.filter((c) => c.surface === "cloudflare").map((c) => [c.id.split(".")[1], c.latency_ms]));

test("cf is asked for the relay Worker first, so its P0 is told though every Pages list hangs to the deadline", async () => {
  const calls = [];
  const well = cfWith();
  await probe({ cf: true, runCf: (args, bounds) => (calls.push(args.slice(2, 4).join(" ")), well(args, bounds)) });
  assert.deepEqual(calls, ["workers list", "pages deployments", "pages deployments", "accounts list", "sql query", "sql query"]);

  const hangs = (args, { signal }) =>
    args.includes("workers")
      ? JSON.stringify([relayWorker({ observability: { enabled: true } })])
      : new Promise((_, failed) => signal.addEventListener("abort", () => failed(new Error("cf timed out"))));
  const r = await probe({ cf: true, runCf: async (...call) => hangs(...call), timeoutMs: 60_000, deadlineMs: 1000 });
  assert.deepEqual(found(r), ["P0 cloudflare.relay-worker:logging", "P2 cloudflare.access:unavailable"]);
});

test("latency by cf is how long a check's own calls ran, not their wait for a turn", async () => {
  // The first call is the slow one, and every other waits for it.
  const SLOW = 600;
  const well = cfWith();
  const slowFirst = async (args, bounds) => {
    await sleep(args.includes("workers") ? SLOW : 20);
    return well(args, bounds);
  };
  const { access, ...ms } = latencies(await probe({ cf: true, runCf: slowFirst }));
  assert.equal(access, null);
  assert.ok(ms["relay-worker"] >= SLOW - 5, JSON.stringify(ms));
  for (const name of ["pill-app-deploy", "pill-app-release", "pill-secrets-deploy", "usage"]) assert.ok(ms[name] >= 15 && ms[name] < SLOW - 100, JSON.stringify(ms));
  assert.equal(ms["pill-app-release"], ms["pill-app-deploy"]);
  // Usage is three calls, all its own.
  assert.ok(ms.usage >= 55, JSON.stringify(ms));

  // A call that fails ran too.
  const failed = latencies(await probe({ cf: true, runCf: async () => { await sleep(20); throw new Error("cf exited 1"); } }));
  for (const name of Object.keys(ms)) assert.ok(failed[name] >= 15, JSON.stringify(failed));
});

test("Cloudflare's API is still asked everything at once", async () => {
  // No answer is given until all four are asked for.
  let waiting = 0;
  let open;
  const all = new Promise((done) => (open = done));
  for (const [key, answer] of Object.entries(hosts.cloudflare)) {
    hosts.cloudflare[key] = async () => {
      if (++waiting === 4) open();
      await all;
      return answer;
    };
  }
  const r = await probeCf({ timeoutMs: 5000 });
  assert.deepEqual([found(r), r.skipped], [[], []]);
  assert.equal(waiting, 4);
});

test("the deadline ends the cf call under way, and none behind it is started", async () => {
  let calls = 0;
  const hangs = (args, { signal }) => {
    calls++;
    return new Promise((_, failed) => signal.addEventListener("abort", () => failed(new Error("cf timed out"))));
  };
  const started = performance.now();
  const r = await probe({ cf: true, runCf: hangs, timeoutMs: 60_000, deadlineMs: 1000 });
  assert.ok(performance.now() - started < 5000);
  assert.equal(calls, 1);
  assert.deepEqual(found(r), ["P2 cloudflare.access:unavailable"]);
  assert.match(r.anomalies[0].detail, /relay-worker: cf timed out/);
  assert.match(r.anomalies[0].detail, /pill-app-deploy: cf not run: out of time/);
  // What never ran took no time, rather than the time it waited.
  const ms = latencies(r);
  assert.ok(ms["relay-worker"] >= 900);
  assert.deepEqual([ms["pill-app-deploy"], ms["pill-secrets-deploy"], ms.usage], [null, null, null]);
  assert.match(r.skipped.find((s) => s.check === "cloudflare.usage").reason, /cf not run: out of time/);
});

test("Cloudflare not answering is one P2 and the checks skipped, never a crash", async () => {
  const r = await probe({ cf: true, runCf: async () => { throw new Error("cf exited 1: not signed in as someone@example.com"); } });
  assert.deepEqual(found(r), ["P2 cloudflare.access:unavailable"]);
  assert.equal(r.skipped.length, 5);
  assert.ok(!JSON.stringify(r).includes("someone@example.com"));
  assert.deepEqual(found(await probe({ cf: true, runCf: async () => "not json" })), ["P2 cloudflare.access:unavailable"]);
  assert.deepEqual(found(await probe({ cf: true, runCf: async () => "[]" })), ["P2 cloudflare.access:unavailable"]);
});

// ----------------------------------------------------------------- parts

test("clean leaves words alone and takes out addresses, tokens, long ids and link fragments", () => {
  assert.equal(clean("the token may not read analytics"), "the token may not read analytics");
  assert.equal(clean(`a\n\tb ${PROBE_ID}`), `a b ${PROBE_ID}`);
  assert.equal(clean(DOWNLOAD), DOWNLOAD);
  assert.equal(clean("Bearer abc.def me@example.com token=xyz"), "Bearer [secret] [email] token=[secret]");
  assert.equal(clean(`/accounts/${"0123456789abcdef".repeat(2)}/x https://app.pill.link/#k=1&t=2`), "/accounts/[opaque]/x https://app.pill.link/#[fragment]");
  assert.equal(clean("GET /: UNABLE_TO_GET_ISSUER_CERT_LOCALLY"), "GET /: UNABLE_TO_GET_ISSUER_CERT_LOCALLY");
  assert.equal(clean("é ".repeat(300)).length, 201);
});

test("a policy's first directive of a name counts, and any one of several policies is enough", () => {
  assert.deepEqual(parseCsp("default-src 'none'; default-src *")[0].get("default-src"), ["'none'"]);
  assert.equal(parseCsp("default-src 'none', script-src 'self'").length, 2);
});

test("the entry script is a hashed module script on the page's own origin, not one in a comment", () => {
  const at = (src) => entryScript(page(src), "https://app.pill.link/")?.href ?? null;
  assert.equal(at("./assets/index-BRy9KcaM.js"), "https://app.pill.link/assets/index-BRy9KcaM.js");
  for (const other of ["https://evil.example/assets/index-BRy9KcaM.js", "//evil.example/assets/index-BRy9KcaM.js", "/assets/../index-BRy9KcaM.js", "/assets/index.js"]) assert.equal(at(other), null, other);
});

// ------------------------------------------------------------------ gate

/** A gate over made-up runs: `step(minutes, anomalies, others)` is what it says then. `others`: a check's id to how it went. */
function gated(cooldownMs = 6 * HOUR) {
  let state = { version: 1, findings: {} };
  return (minutes, anomalies = [], others = {}) => {
    const now = NOW + minutes * MINUTE;
    const ids = new Set(["relay.healthz", "app.root", ...anomalies.map(([, id]) => id.split(":")[0])]);
    const r = {
      checked_at: new Date(now).toISOString(),
      checks: [...ids].map((id) => ({ id, status: "pass", ...others[id] })),
      anomalies: anomalies.map(([severity, id]) => ({ severity, id, detail: "x" })),
      skipped: [],
    };
    const next = gate(structuredClone(state), r, { now, cooldownMs });
    state = JSON.parse(JSON.stringify(next.state));
    return next.alert;
  };
}

test("gate: nothing wrong says nothing", () => {
  const step = gated();
  assert.equal(step(0), null);
  assert.equal(step(5), null);
});

test("gate: a P0 is told at once, a P1 or P2 on its second run in a row", () => {
  assert.equal(gated()(0, [["P0", "relay.healthz:status"]]).kind, "alert");
  for (const severity of ["P1", "P2"]) {
    const step = gated();
    const bad = [[severity, "app.root:header"]];
    assert.equal(step(0, bad), null);
    const alert = step(5, bad);
    assert.equal(alert.highest_severity, severity);
    assert.deepEqual(alert.new, ["app.root:header"]);
    assert.equal(alert.anomalies[0].strikes, 2);
    assert.equal(alert.anomalies[0].first_seen, "2026-12-27T15:00:00.000Z");
    assert.equal(alert.fingerprint, `${severity} app.root:header`);
  }
});

test("gate: a blip that clears before its second run is never told, nor its end", () => {
  const step = gated();
  const bad = [["P1", "app.root:header"]];
  assert.equal(step(0, bad), null);
  assert.equal(step(5), null);
  assert.equal(step(10, bad), null);
  assert.equal(step(15), null);
});

test("gate: what was told is quiet until the cooldown has passed, then told again", () => {
  const step = gated();
  const bad = [["P0", "relay.healthz:status"]];
  assert.ok(step(0, bad));
  assert.equal(step(5, bad), null);
  assert.equal(step(359, bad), null);
  assert.ok(step(360, bad));
  assert.equal(step(365, bad), null);
});

test("gate: getting worse, or something new, is told within the cooldown; getting better is not", () => {
  const step = gated();
  assert.equal(step(0, [["P1", "app.root:status"]]), null);
  assert.ok(step(5, [["P1", "app.root:status"]]));
  const worsened = step(10, [["P0", "app.root:status"]]);
  assert.deepEqual([worsened.new, worsened.highest_severity], [["app.root:status"], "P0"]);
  assert.equal(step(15, [["P1", "app.root:status"]]), null);
  const both = step(20, [["P0", "relay.healthz:status"], ["P1", "app.root:status"]]);
  assert.deepEqual(both.new, ["relay.healthz:status"]);
  assert.equal(both.anomalies.length, 2);
});

test("gate: a P1 on its first run beside a P0 is named as pending", () => {
  const alert = gated()(0, [["P0", "relay.healthz:status"], ["P1", "app.root:header"]]);
  assert.deepEqual(alert.anomalies.map((a) => a.id), ["relay.healthz:status"]);
  assert.deepEqual(alert.pending, ["app.root:header"]);
});

test("gate: the end of what was told is told once, and it starts over after", () => {
  const step = gated();
  assert.ok(step(0, [["P0", "relay.healthz:status"]]));
  const over = step(5);
  assert.equal(over.kind, "recovered");
  assert.deepEqual(over.anomalies, []);
  assert.deepEqual(over.recovered, [{ id: "relay.healthz:status", severity: "P0", first_seen: "2026-12-27T15:00:00.000Z" }]);
  assert.equal(step(10), null);
  assert.equal(step(15, [["P0", "relay.healthz:status"]]).kind, "alert");
});

test("gate: a check that could not look is not a recovery", () => {
  for (const blind of [{ status: "skip" }, { status: "fail", partial: true }]) {
    const step = gated();
    assert.ok(step(0, [["P0", "app.root:csp"]]));
    assert.equal(step(5, [], { "app.root": blind }), null);
    assert.equal(step(10, [["P0", "app.root:csp"]]), null);
    assert.equal(step(15).kind, "recovered");
  }
});

test("gate: a run that finds the surface down keeps the header it can no longer see", async () => {
  header("app", "GET /", "content-security-policy", null);
  const state = gate({ version: 1, findings: {} }, await probe(), { now: NOW, cooldownMs: HOUR }).state;
  hosts.app["GET /"] = { status: 503, headers: {} };
  const { alert } = gate(state, await probe(), { now: NOW, cooldownMs: HOUR });
  assert.deepEqual(alert.new, ["app.root:status"]);
  assert.deepEqual(alert.recovered, []);
});

test("gate: logging that Cloudflare no longer speaks of is not logging turned off", async () => {
  const states = [{ version: 1, findings: {} }];
  const step = async (observability) => {
    result("workers/workers", [relayWorker({ observability })]);
    const { state, alert } = gate(states.at(-1), await probeCf(), { now: NOW, cooldownMs: HOUR });
    states.push(state);
    return alert;
  };
  assert.deepEqual((await step({ enabled: true })).new, ["cloudflare.relay-worker:logging"]);
  assert.equal(await step(undefined), null);
  assert.deepEqual((await step({ enabled: false })).recovered.map((f) => f.id), ["cloudflare.relay-worker:logging"]);
});

const DARK = "cloudflare.usage:skipped";
/** The gate over real runs with `--cf`, five minutes apart: `step(cf, more)`. */
function gatedCf() {
  let state = { version: 1, findings: {} };
  let at = NOW;
  return async (runCf, more = {}) => {
    const r = await probe({ cf: true, runCf, now: at, ...more });
    const said = gate(structuredClone(state), r, { now: at, cooldownMs: 6 * HOUR });
    state = JSON.parse(JSON.stringify(said.state));
    at += 5 * MINUTE;
    return said.alert;
  };
}
const noRows = cfWith({ workersInvocations: [] });

test("gate: a check skipped on three runs in a row is one P2, quiet for the cooldown, and its end is told once", async () => {
  const step = gatedCf();
  assert.equal(await step(noRows), null);
  assert.equal(await step(noRows), null);
  const alert = await step(noRows);
  assert.deepEqual([alert.kind, alert.highest_severity, alert.new], ["alert", "P2", [DARK]]);
  assert.deepEqual(alert.anomalies, [{ id: DARK, severity: "P2", detail: "skipped: usage could not be read: cf sql query answered no rows", strikes: 3, first_seen: "2026-12-27T15:00:00.000Z" }]);
  assert.equal(await step(noRows), null);
  const over = await step(cfWith());
  assert.deepEqual([over.kind, over.recovered.map((f) => f.id)], ["recovered", [DARK]]);
  for (const cf of [cfWith(), noRows, noRows]) assert.equal(await step(cf), null);
  assert.deepEqual((await step(noRows)).new, [DARK]);
});

test("gate: skipped runs that are not in a row are never told, however the run between them went", async () => {
  const failing = [row("pill-link", "success", 1000, 1), row("pill-link", "internalError", 1000, 1)];
  const cutOff = cfWith((args) => JSON.stringify({ data: args[4].includes("workersInvocations") ? SQL_WELL.workersInvocations : SQL_WELL.durableObjectsInvocations, rows_before_limit_at_least: 101 }));
  for (const between of [cfWith(), cfWith({ workersInvocations: failing }), cutOff]) {
    const step = gatedCf();
    for (const cf of [noRows, noRows, between, noRows, noRows]) assert.equal(await step(cf), null);
  }
});

test("gate: usage a token may not read is told too, once it stays unread", async () => {
  analytics({}, 403);
  const step = gatedCf();
  for (let n = 0; n < 2; n++) assert.equal(await step(noCf, { env: TOKENS }), null);
  assert.match((await step(noCf, { env: TOKENS })).anomalies[0].detail, /the token may not read analytics$/);
});

test("gate: a skip that another check tells the cause of is not told beside it", async () => {
  const dark = (alert) => (alert ? [...alert.new, ...alert.pending] : []).filter((id) => id.endsWith(":skipped"));
  // Cloudflare refusing all, the release not known, and a page that is down, so its script is not asked for.
  const refuse = async () => {
    throw new Error("cf exited 1: no");
  };
  const lists = async (args) => (args.includes("sql") || args.includes("accounts") ? cfWith()(args) : refuse());
  hosts.releases["GET /channels/stable.json"] = { status: 503, headers: {} };
  hosts.app["GET /"] = { status: 503, headers: {} };
  const step = gatedCf();
  const seen = [];
  for (let n = 0; n < 5; n++) {
    const alert = await step(lists);
    assert.deepEqual(dark(alert), []);
    seen.push(...(alert?.new ?? []));
  }
  assert.deepEqual(seen.toSorted(), ["app.root:status", "cloudflare.access:unavailable", "releases.stable:status"]);
  // `cf` signed out: usage goes with the rest, and that is one finding. Usage alone still unread after it is another.
  hosts = production();
  const out = gatedCf();
  const told = [];
  for (let n = 0; n < 5; n++) told.push(...((await out(refuse))?.new ?? []));
  assert.deepEqual(told, ["cloudflare.access:unavailable"]);
  for (let n = 0; n < 3; n++) told.push(...((await out(noRows))?.new ?? []));
  assert.deepEqual(told, ["cloudflare.access:unavailable", DARK]);
});

test("gate: a skip that is well, or of what was not asked for, is never told", async () => {
  // No --cf: nothing of Cloudflare's is there to be skipped. No release asked for: there is none to compare with.
  for (const more of [{ cf: false }, { release: false }]) {
    const step = gatedCf();
    for (let n = 0; n < 5; n++) assert.equal(await step(cfWith(), more), null);
  }
  // This machine's own check, where no host answered but not by its network: the surfaces are told, and not it.
  const step = gatedRuns();
  const seen = [];
  for (let n = 0; n < 5; n++) {
    const alert = await step(() => "ECONNRESET");
    seen.push(...(alert ? [...alert.new, ...alert.pending] : []));
  }
  assert.ok(seen.includes("relay.healthz:unreachable"));
  assert.deepEqual(seen.filter((id) => id.endsWith(":skipped") || id.startsWith("probe.")), []);
});

test("gate: runs blind by this machine's network neither count as skipped nor end the count", async () => {
  const step = gatedRuns();
  const cf = (runCf) => ({ cf: true, runCf });
  assert.equal(await step(() => null, cf(noRows)), null);
  assert.equal(await step(() => null, cf(noRows)), null);
  assert.equal(await step(() => "ENOTFOUND", cf(CF_FETCH_FAILED)), null);
  assert.deepEqual((await step(() => "ENOTFOUND", cf(CF_FETCH_FAILED))).new, [HOST_NETWORK]);
  const alert = await step(() => null, cf(noRows));
  assert.deepEqual([alert.new, alert.anomalies[0].strikes, alert.recovered.map((f) => f.id)], [[DARK], 3, [HOST_NETWORK]]);
});

test("gate: an alert is never read as a skip by the routine", () => {
  const alert = gated()(0, [["P0", "relay.healthz:status"]]);
  assert.ok(!("skip" in alert) && !("trigger" in alert));
});

test("state: kept whole, read back, and started afresh when it does not read", () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-link-ops-"));
  try {
    const path = join(dir, "deep", "state.json");
    assert.deepEqual(loadState(path), { version: 1, findings: {} });
    const state = { version: 1, findings: { "app.root:csp": { severity: "P0", strikes: 1 } } };
    saveState(path, state);
    assert.deepEqual(loadState(path), state);
    assert.deepEqual(readdirSync(join(dir, "deep")), ["state.json"]);
    // What went dark is a finding like any other, so a state kept before there was such a thing still reads, and the reverse.
    const dark = { version: 1, findings: { [DARK]: { severity: "P2", strikes: 2 } } };
    saveState(path, dark);
    assert.deepEqual(loadState(path), dark);
    for (const bad of ["", "{", "null", '{"version":2,"findings":{}}', '{"version":1,"findings":{"a":{}}}']) {
      writeFileSync(path, bad);
      const said = [];
      assert.deepEqual(loadState(path, (w) => said.push(w)), { version: 1, findings: {} });
      assert.equal(said.length, 1);
    }
  } finally {
    rmSync(dir, { recursive: true });
  }
});

// ------------------------------------------------------------------- CLI

const cli = (args, env = {}) =>
  new Promise((done) => {
    const at = Object.entries(origins).flatMap(([name, url]) => ["--origin", `${name}=${url}`]);
    const child = spawn(process.execPath, [TOOL, ...at, ...args], { env: { PATH: process.env.PATH, ...env } });
    const out = { stdout: "", stderr: "" };
    for (const name of ["stdout", "stderr"]) child[name].setEncoding("utf8").on("data", (text) => (out[name] += text));
    child.on("close", (code) => done({ code, ...out }));
  });

test("CLI: the table and --json, exit 0, 1 or 2 by what is found", async () => {
  let r = await cli([]);
  assert.deepEqual([r.code, r.stderr], [0, ""]);
  assert.match(r.stdout, /^STATUS/);
  header("relay", "GET /healthz", "x-frame-options", null);
  r = await cli(["--json"]);
  assert.equal(r.code, 1);
  const report = JSON.parse(r.stdout);
  assert.deepEqual(Object.keys(report), ["checked_at", "ok", "highest_severity", "summary", "checks", "anomalies", "skipped"]);
  assert.equal(report.highest_severity, "P2");
  hosts.downloads["GET /"].status = 200;
  assert.equal((await cli(["--json"])).code, 2);
});

test("CLI --gate: silent when well, one JSON line and exit 0 when not, silent again, then the end", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-link-ops-"));
  try {
    const args = ["--gate", "--state-file", join(dir, "state.json")];
    assert.deepEqual(await cli(args), { code: 0, stdout: "", stderr: "" });
    const well = hosts.downloads["GET /"];
    hosts.downloads["GET /"] = { status: 200, headers: {} };
    const told = await cli(args);
    assert.equal(told.code, 0);
    assert.equal(told.stdout.trim().split("\n").length, 1);
    assert.equal(JSON.parse(told.stdout).highest_severity, "P0");
    assert.deepEqual(await cli(args), { code: 0, stdout: "", stderr: "" });
    assert.equal((await cli([...args, "--cooldown-minutes", "0"])).stdout === "", false);
    hosts.downloads["GET /"] = well;
    assert.equal(JSON.parse((await cli(args)).stdout).kind, "recovered");
    assert.deepEqual(await cli(args), { code: 0, stdout: "", stderr: "" });
  } finally {
    rmSync(dir, { recursive: true });
  }
});

test("CLI --gate: a state that cannot be read or kept is told in the alert with exit 0, and fails the gate only with no alert", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-link-ops-"));
  try {
    // Under a link to nowhere: no state yet, and nowhere to put one.
    symlinkSync(join(dir, "nowhere", "at-all"), join(dir, "link"));
    // A folder where the state file goes: it reads as an error, not as no state yet.
    const paths = [join(dir, "link", "state.json"), dir];
    for (const path of paths) {
      const quiet = await cli(["--gate", "--state-file", path]);
      assert.deepEqual([quiet.code, quiet.stdout], [1, ""]);
      assert.notEqual(quiet.stderr, "");
    }
    hosts.downloads["GET /"].status = 200;
    for (const path of paths) {
      const told = await cli(["--gate", "--state-file", path]);
      assert.equal(told.code, 0);
      const alert = JSON.parse(told.stdout);
      assert.equal(alert.highest_severity, "P0");
      assert.match(alert.state_error, /^E[A-Z]+/);
    }
  } finally {
    rmSync(dir, { recursive: true });
  }
});

test("CLI --cf: the cf CLI is run by argv, as the profile named and without the token, with every argument whole", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-link-ops-"));
  try {
    const stub = join(dir, "cf");
    const log = join(dir, "argv");
    writeFileSync(stub, `#!${process.execPath}
const { appendFileSync } = require("node:fs");
const args = process.argv.slice(2);
appendFileSync(${JSON.stringify(log)}, JSON.stringify(args) + "\\n");
if (process.env.CLOUDFLARE_API_TOKEN || process.env.CF_API_TOKEN) throw new Error("the token outranks --profile");
if (process.env.CLOUDFLARE_ACCOUNT_ID !== "acct") throw new Error("no account");
const list = args.includes("workers") ? ${JSON.stringify([relayWorker()])} : ${JSON.stringify([deployment(COMMIT)])};
console.log(JSON.stringify(list));
`);
    chmodSync(stub, 0o755);
    const profile = "main; touch pwned $(id)";
    refuseLists(REFUSED);
    const r = await cli(["--cf", "--json", "--cf-profile", profile], { PATH: `${dir}${delimiter}${process.env.PATH}`, ...TOKENS, CF_API_TOKEN: TOKEN });
    assert.equal(r.code, 0, r.stdout);
    assert.deepEqual(JSON.parse(r.stdout).skipped, []);
    const calls = readFileSync(log, "utf8").trim().split("\n").map((l) => JSON.parse(l));
    assert.equal(calls.length, 3);
    assert.ok(calls.every((c) => c[0] === "--profile" && c[1] === profile && c.includes("list")));
    assert.ok(!existsSync("pwned"));
  } finally {
    rmSync(dir, { recursive: true });
  }
});

test("CLI --cf with no token: usage comes from cf sql query, the query one whole argument", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-link-ops-"));
  try {
    const log = join(dir, "argv");
    writeFileSync(join(dir, "cf"), `#!${process.execPath}
const args = process.argv.slice(2);
const { appendFileSync, rmSync, writeFileSync } = require("node:fs");
const running = ${JSON.stringify(join(dir, "running"))};
writeFileSync(running, "", { flag: "wx" }); // Fails while another cf runs.
process.on("exit", () => rmSync(running));
appendFileSync(${JSON.stringify(log)}, JSON.stringify(args) + "\\n");
if (args.includes("sql") && !args.includes("--scope-account")) throw new Error("422: query must specify an account");
const list = args.includes("accounts") ? ${JSON.stringify([{ id: ACCOUNT }])} : args.includes("workers") ? ${JSON.stringify([relayWorker()])} : ${JSON.stringify([deployment(COMMIT)])};
console.log(JSON.stringify(args.includes("sql") ? { data: ${JSON.stringify([row("pill-link", "success", 8, 2)])} } : list));
`);
    chmodSync(join(dir, "cf"), 0o755);
    const r = await cli(["--cf", "--json"], { PATH: `${dir}${delimiter}${process.env.PATH}` });
    assert.equal(r.code, 0, r.stdout);
    const report = JSON.parse(r.stdout);
    assert.deepEqual(report.skipped, []);
    assert.equal(usageOf(report).detail, "8 worker, 8 DO requests, 0 GB-s in a day");
    const calls = readFileSync(log, "utf8").trim().split("\n").map((l) => JSON.parse(l)).filter((c) => c.includes("sql"));
    assert.equal(calls.length, 2);
    assert.ok(calls.every((c) => c.length === 11 && c[4].startsWith("SELECT ") && c[4].endsWith(" FORMAT JSON") && c[5] === "--scope-account" && c[6] === ACCOUNT));
    assert.ok(!r.stdout.includes(ACCOUNT));
  } finally {
    rmSync(dir, { recursive: true });
  }
});

test("CLI: a wrong argument is 64, and nothing is asked", async () => {
  for (const args of [["--gate"], ["--state-file", "x"], ["--nope"], ["--timeout-ms", "0"], ["--timeout-ms", "1e3"], ["--origin", "relay=http://pill.link"], ["--origin", "other=https://pill.link"], ["--origin", "relay"]]) {
    const r = await cli(args);
    assert.deepEqual([r.code, r.stdout], [64, ""], args.join(" "));
    assert.notEqual(r.stderr, "");
  }
  assert.deepEqual(asked, []);
});
