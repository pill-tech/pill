// Unit tests: arguments, the safety guard, secret redaction and the scorecard.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, truncateSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { parseArgs, parseScenarios } from "../lib/args.mjs";
import { assertLoopbackHub, assertSafeDataDir } from "../lib/guard.mjs";
import { createScorecard, markdown, skip } from "../lib/scorecard.mjs";
import { createSecretBox, readCredential } from "../lib/secrets.mjs";
import { CAPABILITY_FLAGS, checkCapabilities, CREATE_OPTIONS } from "../categories/cat1-conformance.mjs";
import { passesOn } from "../categories/cat7-chaos.mjs";
import { shQuote, startLine, lookLine } from "../lib/jobproto.mjs";

test("a secret never goes on the command line", () => {
  for (const flag of ["--credential", "--token=abc", "--key", "--secret", "--api-key", "--password=x"]) {
    assert.throws(() => parseArgs([flag, "sk-live-123"]), (e) => /never goes on the command line/.test(e.message) && !e.message.includes("sk-live-123"), flag);
  }
  assert.throws(() => parseArgs(["--credential-env", "sk-live-abc/def"]), /NAME of an environment variable/);
  assert.throws(() => parseArgs(["--credential-env", "has space"]), /NAME/);
  assert.equal(parseArgs(["--credential-env", "E2B_TEST_KEY"]).credentialEnv, "E2B_TEST_KEY");
});

test("--live needs a plugin and a credential variable; modes", () => {
  assert.throws(() => parseArgs(["--live"]), /--plugin/);
  assert.throws(() => parseArgs(["--live", "--plugin", "/x"]), /--credential-env/);
  assert.throws(() => parseArgs(["--live", "--self-test", "--plugin", "/x", "--credential-env", "K"]), /pick one/);
  const live = parseArgs(["--live", "--plugin", "/x/pill-sandbox-e2b", "--credential-env", "K", "--provider-id", "e2b.dev"]);
  assert.equal(live.live, true);
  assert.equal(parseArgs(["--plugin", "/x"]).staticOnly, true);
  assert.equal(parseArgs([]).live, false);
  assert.throws(() => parseArgs(["--burst", "50"]), /1 to 20/);
  assert.throws(() => parseArgs(["--hub", "maybe"]), /auto, off or required/);
  assert.throws(() => parseArgs(["--bogus"]), /unknown option/);
});

test("scenarios by number or key", () => {
  assert.deepEqual(parseScenarios("all"), [1, 2, 3, 4, 5, 6, 7, 8]);
  assert.deepEqual(parseScenarios("security,1,warm-bases"), [1, 5, 6]);
  assert.throws(() => parseScenarios("9"), /unknown scenario/);
});

test("the guard refuses any data folder that is not a fresh temp folder", () => {
  const home = homedir();
  for (const bad of [home, join(home, ".pill"), join(home, ".pill/hub"), join(home, ".local/share/pill"), "/", "/etc", "/usr/local", tmpdir()]) {
    assert.throws(() => assertSafeDataDir(bad), /refusing/, bad);
  }
  const nonEmpty = mkdtempSync(join(tmpdir(), "not-a-run-"));
  writeFileSync(join(nonEmpty, "file"), "x");
  assert.throws(() => assertSafeDataDir(nonEmpty), /not empty/);
  rmSync(nonEmpty, { recursive: true, force: true });
  const ok = mkdtempSync(join(tmpdir(), "pill-spsuite-test-"));
  assert.ok(assertSafeDataDir(ok));
  mkdirSync(join(ok, "x"));
  assert.ok(assertSafeDataDir(ok), "a pill-spsuite folder may hold things");
  assert.throws(() => assertSafeDataDir(ok, { env: { PILL_HUB_DATA: ok } }), /live Pill data/);
  rmSync(ok, { recursive: true, force: true });
});

test("the guard refuses a live production hub or any non-loopback hub", () => {
  for (const bad of ["https://hub.tail", "wss://hub.tail:443/ws", "https://app.pill.link", "releases.pill.dev:443", "100.101.102.103:7400", "my-server.tail1234.ts.net:7400", "10.0.0.5:7400", "0.0.0.0:7400"]) {
    assert.throws(() => assertLoopbackHub(bad), /refusing/, bad);
  }
  assert.throws(() => assertLoopbackHub("https://hub.tail"), /live production hub/);
  for (const ok of ["127.0.0.1:41234", "ws://127.0.0.1:5000/ws", "[::1]:7000", "localhost:9"]) assert.ok(assertLoopbackHub(ok), ok);
});

test("redaction: as is, any case, percent-encoded, base64, and _token= values", () => {
  const box = createSecretBox();
  const secret = "sk_Live+abc/123=XyZ";
  assert.equal(box.add("abc"), false, "too short to take");
  box.add(secret);
  const text = `a ${secret} b ${secret.toUpperCase()} c ${encodeURIComponent(secret)} d ${Buffer.from(secret).toString("base64")} e https://x.example/?_token=zzz123&y=1`;
  const r = box.redact(text);
  assert.ok(!r.includes(secret) && !r.toLowerCase().includes(secret.toLowerCase()));
  assert.ok(!r.includes(encodeURIComponent(secret)));
  assert.ok(!r.includes(Buffer.from(secret).toString("base64").replace(/=+$/, "")));
  assert.ok(r.includes("_token=[redacted]&y=1"));
  assert.ok(box.leaks(`x${secret}x`));
  assert.ok(!box.leaks("nothing here"));
  assert.ok(!JSON.stringify(box).includes(secret), "the box shows no value");
});

test("an endpoint's key is redacted everywhere but is no leak on stdout", () => {
  const box = createSecretBox();
  box.addEndpoint({ url: "https://sb.example/?_token=tok-1234567890", headers: { "X-Edge": "hdr-abcdef123" } });
  assert.equal(box.leaks("https://sb.example/?_token=tok-1234567890"), false);
  assert.equal(box.leaksAny("err: tok-1234567890"), true);
  assert.equal(box.leaksAny("hdr-abcdef123"), true);
  assert.ok(!box.redact("x hdr-abcdef123 tok-1234567890").includes("123"));
});

test("the credential is read from the named variable only, and shows no value", () => {
  const c = readCredential("MY_KEY", { MY_KEY: "secret-value-1" });
  assert.equal(c.value(), "secret-value-1");
  assert.ok(!JSON.stringify(c).includes("secret-value-1"));
  assert.equal(readCredential("MISSING", {}).present, false);
  assert.throws(() => readCredential("sk-123/x", {}), /NAME/);
});

test("the scorecard: skips carry a reason, redaction, markdown", async () => {
  const box = createSecretBox();
  box.add("supersecret-value");
  const card = createScorecard({ runId: "abcd1234", mode: "mock", plugin: { program: "/x", stats: { leaks: [], calls: 3 }, described: { name: "X" } }, secrets: box });
  const cat = card.category(1);
  await cat.check("a", () => "fine supersecret-value");
  await cat.check("b", () => skip("not_declared", "no"));
  await cat.check("c", () => {
    throw new Error("broke");
  });
  card.sweep.push({ plugin: "x", ok: true, sandboxes: { found: [], destroyed: [], remaining: [] }, warm: { found: [], deleted: [], remaining: [] }, errors: [] });
  const r = card.result();
  assert.equal(r.categories[0].status, "fail");
  assert.equal(r.overallPass, false);
  assert.ok(!JSON.stringify(r).includes("supersecret-value"));
  assert.equal(r.categories[0].checks[1].reason, "not_declared");
  assert.match(markdown(r), /Protocol conformance/);
  const noSweep = createScorecard({ runId: "abcd1234", mode: "mock", plugin: null, secrets: box });
  await noSweep.category(1).check("a", () => "ok");
  assert.equal(noSweep.result().overallPass, false, "no sweep, no pass");
});

test("failover order rule: these codes end the tries, any other passes on", () => {
  for (const c of ["invalid_input", "bad_args", "unsupported", "not_found", " NOT_FOUND "]) assert.equal(passesOn(c), false, c);
  for (const c of ["capacity_exhausted", "rate_limited", "unauthorized", "http_502", "weird_new_code", null]) assert.equal(passesOn(c), true, String(c));
});

test("the create options conformance knows are the hub's own", () => {
  const src = readFile(new URL("../../../crates/hub/src/sandboxes.rs", import.meta.url), "utf8");
  const list = /^pub const CREATE_OPTIONS: \[&str; \d+\] = \[([^\]]*)\];/m.exec(src);
  assert.ok(list, "CREATE_OPTIONS is in crates/hub/src/sandboxes.rs");
  assert.deepEqual([...CREATE_OPTIONS].sort(), [...list[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]).sort());
});

test("the capability flags conformance checks are the hub's own", () => {
  const src = readFile(new URL("../../../crates/hub/src/sandboxes.rs", import.meta.url), "utf8");
  const body = /^pub fn described\([\s\S]*?^}/m.exec(src);
  assert.ok(body, "described is in crates/hub/src/sandboxes.rs");
  assert.deepEqual([...CAPABILITY_FLAGS].sort(), [...body[0].matchAll(/\bflag\("([^"]+)"\)/g)].map((m) => m[1]).sort());
});

test("conformance refuses the capabilities a hub refuses", () => {
  checkCapabilities({}, ["ttl"]);
  checkCapabilities({ teleport: "yes" }, []);
  checkCapabilities(Object.fromEntries(CAPABILITY_FLAGS.map((k) => [k, true])), ["endpoint_port"]);
  for (const k of CAPABILITY_FLAGS) for (const wrong of ["yes", 1, {}, []]) assert.throws(() => checkCapabilities({ endpoint: true, [k]: wrong }, []), { message: `capabilities.${k} is true or false` }, k);
  for (const wrong of ["endpoint", ["endpoint"], true]) assert.throws(() => checkCapabilities(wrong, []), /`capabilities` is an object/);
  for (const caps of [{}, { endpoint: false }, { resume: true, daemon: true }]) assert.throws(() => checkCapabilities(caps, ["ttl", "endpoint_port"]), /`endpoint_port` in create needs capabilities\.endpoint/);
  assert.throws(() => checkCapabilities({ closed_inbound: "closed" }, []), /needs `inbound` in create/);
  checkCapabilities({ closed_inbound: "closed" }, ["inbound"]);
});

test("the hub's job lines, ported: quoting and shape", () => {
  assert.equal(shQuote("it's"), "'it'\\''s'");
  const s = startLine("/tmp/pill-job-x", "echo hi", "/tmp/pill-job-x.b64");
  assert.match(s, /setsid sh -c "\$run" pill-job/);
  assert.match(s, /echo '\{"started":true\}'/);
  assert.match(lookLine("/tmp/pill-job-x", 10, 0, 1024), /tail -c \+11/);
});

// ---------------------------------------------------------------- Step 4 (Review 1 fixes)
import { readFileSync as readFile } from "node:fs";
import { dirname as dirOf, resolve as resolvePath } from "node:path";
import { fileURLToPath as toPath } from "node:url";
import { EXPECTED_SKIP_REASONS, EXPECTED_SKIPS } from "../lib/scorecard.mjs";
import { hubWithin, lastJson } from "../lib/plugin.mjs";
import { urlAt } from "../lib/probe.mjs";
import { createRunEnv } from "../lib/runenv.mjs";
import { assertSafeOutDir } from "../lib/guard.mjs";

const suiteDir = resolvePath(dirOf(toPath(import.meta.url)), "..");

test("--strict: every expected skip reason is expected, and only those", () => {
  // Pinned here so a reason added to or dropped from the scorecard is a deliberate change of this list too.
  const listed = ["not_declared", "not_supported_by_provider", "opt_in", "live_not_forceable", "pending_sp0b", "needs_live_harness", "scripted_harness_mock_only", "hub_plugin_test_secret_env_gap", "static_only", "mock_endpoint_not_https"];
  assert.deepEqual([...EXPECTED_SKIP_REASONS].sort(), [...listed].sort());
  for (const r of listed) assert.ok(EXPECTED_SKIPS.test(r), r);
  for (const r of ["hub_off", "needs_hub_build", "hub_boot_failed", "sandbox_has_no_git", "not_declared_x"]) assert.ok(!EXPECTED_SKIPS.test(r), r);
});

test("the hub's parse: the last non-empty stdout line alone", () => {
  assert.deepEqual(lastJson('{"a":1}\n'), { a: 1 });
  assert.deepEqual(lastJson('log\n{"a":1}\n\n'), { a: 1 });
  assert.equal(lastJson('{"a":1}\nmock: done\n'), null, "an earlier JSON line counts for nothing");
  assert.equal(lastJson("[1,2]"), null);
  assert.equal(lastJson(""), null);
});

test("the hub's deadlines: 30 s for reads, stop, kill, destroy and endpoint", () => {
  for (const a of [["status"], ["stop"], ["kill"], ["destroy"], ["endpoint"], ["count"], ["list"], ["warm", "list"], ["warm", "delete"]]) assert.equal(hubWithin(a), 30_000, a.join(" "));
  assert.ok(hubWithin(["create"]) >= 180_000);
  assert.ok(hubWithin(["resume"]) >= 120_000 && hubWithin(["resume"]) < 130_000);
  assert.ok(hubWithin(["warm", "save"]) >= 600_000);
});

test("urlAt refuses a user@ authority, as the hub's ws_url_of", () => {
  assert.throws(() => urlAt("https://user@evil.example/?_token=x", "/ws"), /user/);
  assert.throws(() => urlAt("https://u:p@evil.example/", "/healthz"), /user/);
  assert.equal(urlAt("https://sb.example:8443/some?_token=abc", "/ws"), "https://sb.example:8443/ws?_token=abc");
});

test("base64 at every alignment, \\u-escaped JSON, 4-character secrets", () => {
  const box = createSecretBox();
  const key = "sk_test_9f8e7d6c5b4a";
  box.add(key);
  for (const pre of ["", "a", "ab", "api:", "user:"]) {
    const t = `Authorization: Basic ${Buffer.from(pre + key).toString("base64")}`;
    assert.ok(box.leaks(t), `prefix ${JSON.stringify(pre)}`);
    assert.ok(!box.redact(t).includes(Buffer.from(key).toString("base64").slice(4, 16)));
  }
  const escaped = [...key].map((c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, "0")}`).join("");
  assert.ok(box.leaks(`{"debug":"${escaped}"}`));
  assert.equal(box.add("abc"), false);
  assert.equal(box.add("wxyz"), true, "4 characters: the hub hides them too");
});

test("--self-test with --plugin is refused", () => {
  assert.throws(() => parseArgs(["--self-test", "--plugin", "/x/pill-sandbox-y"]), /bundled mock/);
});

test("the credential's variable reaches no child of the run (the plugin gets the key itself)", () => {
  process.env.PILL_SUITE_UNIT_TEST_KEY = "unit-test-secret-value";
  process.env.E2B_UNIT_TEST_KEY = "another-secret-value";
  try {
    const run = createRunEnv({ runId: "unit1234", credentialEnv: "E2B_UNIT_TEST_KEY" });
    try {
      const e = run.env();
      assert.equal(e.E2B_UNIT_TEST_KEY, undefined, "the named variable is stripped");
      assert.equal(e.PILL_SUITE_UNIT_TEST_KEY, undefined, "PILL_* is scrubbed as before");
      assert.equal(run.env({ X: "1" }).X, "1");
    } finally {
      run.cleanup({ force: true });
    }
  } finally {
    delete process.env.PILL_SUITE_UNIT_TEST_KEY;
    delete process.env.E2B_UNIT_TEST_KEY;
  }
});

test("--out is refused inside live Pill data or a harness home", () => {
  assert.throws(() => assertSafeOutDir(join(homedir(), ".pill", "reports")), /refusing/);
  assert.throws(() => assertSafeOutDir("/tmp/x", { env: { PILL_HUB_DATA: "/tmp/x/hub" } }), /live Pill data/);
  assert.ok(assertSafeOutDir(join(tmpdir(), "pill-spsuite-out-unit")));
});

test("an aborted run never shows a cut-short category as a pass", async () => {
  const box = createSecretBox();
  const card = createScorecard({ runId: "abcd1234", mode: "mock", plugin: { program: "/x", stats: { leaks: [], calls: 1 } }, secrets: box });
  const done = card.category(1);
  await done.check("a", () => "fine");
  done.completed = true;
  const cut = card.category(2);
  await cut.check("b", () => "fine so far");
  card.aborted = "SIGINT";
  card.sweep.push({ plugin: "x", ok: true, sandboxes: { found: [], destroyed: [], remaining: [] }, warm: { found: [], deleted: [], remaining: [] }, unverified: [], errors: [] });
  const r = card.result();
  assert.equal(r.categories[0].status, "pass");
  assert.equal(r.categories[1].status, "aborted");
  assert.equal(r.overallPass, false);
});

// ---------------------------------------------------------------- Step 4b (Review 2 fixes)
import { secretParam } from "../lib/secrets.mjs";
import { createLedger, sweep } from "../lib/sweep.mjs";

test("RN-3: an endpoint's ordinary query params are no secrets; its key is", () => {
  const box = createSecretBox();
  box.addEndpoint({ url: "https://sb.example/?port=8080&public=false&token=tok_secret99&region=us-east-1" });
  assert.equal(box.leaksAny("listening on 8080, public=false, us-east-1"), false);
  assert.equal(box.redact("port 8080 public false"), "port 8080 public false");
  assert.ok(box.leaksAny("tok_secret99"));
  assert.ok(!box.redact("x tok_secret99 y").includes("tok_secret99"));
  assert.equal(secretParam("port", "8080"), false);
  assert.equal(secretParam("public", "false"), false);
  assert.equal(secretParam("_token", "abcd1234"), true);
  assert.equal(secretParam("X-Amz-Signature", "abc123def456"), true);
  assert.equal(secretParam("opaque", "a8f3k2m9q7z1x4"), true, "a long opaque value is kept");
  assert.equal(secretParam("count", "123456789012345"), false, "a long plain number is not");
});

/** A stand-in plugin for the sweep: a list, destroy and status over an in-memory set. */
function fakePlugin(items, { fields = { live_sandboxes: true, owning_thread: true } } = {}) {
  const live = new Map(items.map((i) => [i.id, i]));
  const destroyed = [];
  return {
    label: "fake",
    destroyed,
    live,
    fields: () => fields,
    async follow() {
      return { items: [...live.values()], pages: 1 };
    },
    errorCode: (r) => r?.json?.error?.code ?? null,
    async call(args) {
      const id = args[args.indexOf("--") + 1];
      if (args[0] === "destroy") {
        live.delete(id);
        destroyed.push(id);
        return { code: 0, json: { id, state: "destroyed" } };
      }
      if (args[0] === "status") return live.has(id) ? { code: 0, json: { id, state: "running" } } : { code: 1, json: { error: { code: "not_found" } } };
      return { code: 3, json: { error: { code: "unsupported" } } };
    },
  };
}

test("P2-A: with ids printed by plugin test --live, only those pill-conformance sandboxes are the run's", async () => {
  const p = fakePlugin([
    { id: "old-1", thread: "pill-conformance" },
    { id: "mine-0", thread: "pill-conformance" },
    { id: "theirs-2", thread: "pill-conformance" },
  ]);
  const s = await sweep({ plugin: p, prefix: "pill-e2e-unit0001", ledger: createLedger(), baseline: new Set(["old-1"]), conformance: { ran: true, ids: ["mine-0"] } });
  assert.deepEqual(p.destroyed, ["mine-0"]);
  assert.ok(p.live.has("theirs-2") && p.live.has("old-1"));
  assert.equal(s.ok, true);
  // Printed nothing (its create failed first): new since the baseline is taken instead.
  const q = fakePlugin([{ id: "old-1", thread: "pill-conformance" }, { id: "new-3", thread: "pill-conformance" }]);
  await sweep({ plugin: q, prefix: "pill-e2e-unit0002", ledger: createLedger(), baseline: new Set(["old-1"]), conformance: { ran: true, ids: [] } });
  assert.deepEqual(q.destroyed, ["new-3"]);
});

test("P2-B: a test-hub thread's sandbox no list can show is unverified, never a silent ok", async () => {
  const p = fakePlugin([{ id: "box-x", thread: "thr_X" }], { fields: {} });
  const ledger = createLedger();
  ledger.onUnaccounted(["--thread", "thr_X"], "is a test-hub thread's, and its sandbox showed in neither list");
  const s = await sweep({ plugin: p, prefix: "pill-e2e-unit0003", ledger, threads: ["thr_X"], hubSandboxes: [] });
  assert.equal(s.ok, false);
  assert.ok(s.unverified.some((u) => u.includes("thr_X")), JSON.stringify(s.unverified));
  // Once the hub's own list gave its id, it is destroyed and the sweep is clean.
  const q = fakePlugin([{ id: "box-y", thread: "thr_Y" }], { fields: {} });
  const t = await sweep({ plugin: q, prefix: "pill-e2e-unit0004", ledger: createLedger(), threads: ["thr_Y"], hubSandboxes: ["box-y"] });
  assert.deepEqual(q.destroyed, ["box-y"]);
  assert.equal(t.ok, true);
});

test("--deadline-s and --sweep-only arguments", () => {
  assert.equal(parseArgs(["--deadline-s", "120"]).deadlineS, 120);
  assert.throws(() => parseArgs(["--deadline-s", "0"]), /whole seconds/);
  assert.throws(() => parseArgs(["--sweep-only"]), /--run-id/);
  assert.throws(() => parseArgs(["--sweep-only", "--run-id", "abcd1234", "--plugin", "/x", "--credential-env", "K", "--live"]), /drop/);
  const o = parseArgs(["--sweep-only", "--run-id", "abcd1234", "--plugin", "/x/pill-sandbox-y", "--credential-env", "K"]);
  assert.equal(o.sweepOnly, true);
  assert.notEqual(o.staticOnly, true);
});

// ---------------------------------------------------------------- the pill-node a sandbox is given

test("sandboxNodeBin: a pill-node at the hub's limit goes as it is; one past it that strip cannot help says what makes one that fits", async () => {
  const { SANDBOX_NODE_MOST, sandboxNodeBin } = await import("../lib/hubenv.mjs");
  const root = mkdtempSync(join(tmpdir(), "pill-node-size-"));
  const node = join(root, "pill-node");
  try {
    // Sparse, and no program: strip makes nothing of it.
    writeFileSync(node, "");
    truncateSync(node, SANDBOX_NODE_MOST);
    assert.deepEqual(sandboxNodeBin({ root }, node), { path: node, bytes: SANDBOX_NODE_MOST, stripped: false });
    truncateSync(node, SANDBOX_NODE_MOST + 1);
    const past = sandboxNodeBin({ root }, node);
    assert.deepEqual([past.path, past.bytes], [null, SANDBOX_NODE_MOST + 1]);
    assert.match(past.why, /past the hub's 256 MiB.*verify\.sh build/);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

// ---------------------------------------------------------------- SP-0c-FU: sp0bGates and category 3's harness

test("sp0bGates: an SP-0b hub whose update schema skips the sizing fields is still seen by job.start's sandbox", async () => {
  const { sp0bGates, jobSandboxFields } = await import("../lib/hubenv.mjs");
  const reg = (update, jobStart) => {
    const m = new Map([["sandbox_provider.update", update]]);
    m.schemas = new Map(jobStart ? [["job.start", jobStart]] : []);
    return m;
  };
  // SP-0b as shipped: #[schemars(skip)] on the five sizing fields, the job's own size/gpu through a $ref.
  const sp0b = {
    type: "object",
    properties: { thread: { type: "string" }, command: { type: "string" }, sandbox: { anyOf: [{ $ref: "#/definitions/JobSandbox" }, { type: "null" }] } },
    definitions: { JobSandbox: { type: "object", properties: { provider: {}, folder: {}, size: {}, vcpu: {}, ram_gb: {}, gpu: {} } } },
  };
  const g = sp0bGates(reg(["provider", "name", "daily_minutes"], sp0b));
  assert.deepEqual([g.maxSize, g.allowGpu, g.present, g.via], [true, true, true, "job_start_schema"]);
  // schemars 1.x spells it $defs.
  const defs = { properties: { sandbox: { $ref: "#/$defs/S" } }, $defs: { S: { allOf: [{ properties: { gpu: {} } }] } } };
  assert.deepEqual([...jobSandboxFields(defs)], ["gpu"]);
  assert.deepEqual(sp0bGates(reg([], defs)), { maxSize: false, allowGpu: true, present: true, via: "job_start_schema" });
  // A hub that still lists the fields on update (before the schemars skip).
  assert.equal(sp0bGates(reg(["max_size", "allow_gpu"], null)).via, "update_schema");
  // Before SP-0b: neither sign.
  const old = { properties: { sandbox: { $ref: "#/definitions/J" } }, definitions: { J: { properties: { provider: {}, folder: {}, keep: {} } } } };
  assert.deepEqual(sp0bGates(reg(["provider", "name"], old)), { maxSize: false, allowGpu: false, present: false, via: null });
  assert.equal(sp0bGates(new Map()).present, false, "no registry at all is no SP-0b");
  // A self-referencing schema ends.
  assert.deepEqual([...jobSandboxFields({ properties: { sandbox: { $ref: "#/definitions/L" } }, definitions: { L: { $ref: "#/definitions/L" } } })], []);
});

test("--cat3-harness: scripted with the bundled mock and off with a plugin unless asked; live needs its harness", () => {
  assert.equal(parseArgs([]).cat3Harness, "scripted");
  assert.equal(parseArgs(["--self-test"]).cat3Harness, "scripted");
  assert.equal(parseArgs(["--plugin", "/x"]).cat3Harness, "off");
  assert.equal(parseArgs(["--live", "--plugin", "/x", "--credential-env", "K"]).cat3Harness, "off");
  assert.equal(parseArgs(["--live", "--plugin", "/x", "--credential-env", "K", "--cat3-harness", "scripted"]).cat3Harness, "scripted");
  assert.equal(parseArgs(["--cat3-harness", "off"]).cat3Harness, "off");
  assert.throws(() => parseArgs(["--cat3-harness", "fake"]), /scripted, live, off/);
  assert.throws(() => parseArgs(["--cat3-harness", "live"]), /--cat3-live-harness/);
  assert.throws(() => parseArgs(["--cat3-live-harness", "claude-code"]), /goes with --cat3-harness live/);
  assert.throws(() => parseArgs(["--cat3-harness", "live", "--cat3-live-harness", "rm -rf"]), /harness name/);
  const live = parseArgs(["--cat3-harness", "live", "--cat3-live-harness", "claude-code"]);
  assert.deepEqual([live.cat3Harness, live.cat3LiveHarness], ["live", "claude-code"]);
});

test("the scripted agent names key-like variables (never values) and the files a key could be in", async () => {
  const { credentialNames, credentialFiles } = await import("../harness/scripted-acp.mjs");
  const env = { PATH: "/bin", HOME: "/h", GITHUB_TOKEN: "ghp_x", E2B_API_KEY: "e", MOCK_ACCOUNT_API_KEY: "a", PILL_TOOLS_KEY: "own", AWS_SECRET_ACCESS_KEY: "s", LANG: "C" };
  assert.deepEqual(credentialNames(env), ["AWS_SECRET_ACCESS_KEY", "E2B_API_KEY", "GITHUB_TOKEN", "MOCK_ACCOUNT_API_KEY"]);
  const home = mkdtempSync(join(tmpdir(), "pill-spsuite-unit-home-"));
  try {
    assert.deepEqual(credentialFiles(home).filter((f) => !f.startsWith("git config")), []);
    mkdirSync(join(home, ".mock"), { recursive: true });
    writeFileSync(join(home, ".mock", "credentials"), "api_key = x\n");
    writeFileSync(join(home, ".git-credentials"), "https://u:p@example.invalid\n");
    assert.deepEqual(credentialFiles(home).filter((f) => !f.startsWith("git config")), [".git-credentials", ".mock/credentials"]);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("the sandbox base's HOME holds the scripted agent as ~/.local/bin/devin, run by this node", async () => {
  const { writeBoxSkel, SCRIPTED_ACP } = await import("../lib/cat3harness.mjs");
  const { readFileSync, statSync } = await import("node:fs");
  const dir = mkdtempSync(join(tmpdir(), "pill-spsuite-unit-skel-"));
  try {
    const p = writeBoxSkel(dir, { node: "/opt/no'de/bin/node" });
    assert.equal(p, join(dir, ".local", "bin", "devin"));
    assert.ok(statSync(p).mode & 0o100, "executable");
    const text = readFileSync(p, "utf8");
    assert.ok(text.startsWith("#!/bin/sh\n"));
    assert.ok(text.includes(`exec '/opt/no'\\''de/bin/node' '${SCRIPTED_ACP}' "$@"`), text);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the scripted agent over ACP: a held turn cancelled by a steer, the steer acknowledged, an MCP round trip", { timeout: 60_000 }, async () => {
  const { spawn } = await import("node:child_process");
  const { SCRIPTED_ACP } = await import("../lib/cat3harness.mjs");
  const { createInterface } = await import("node:readline");
  const dir = mkdtempSync(join(tmpdir(), "pill-spsuite-unit-acp-"));
  // A stand-in Pill tool server: lists two tools, and board_read answers with a nonce.
  const server = join(dir, "tools.mjs");
  writeFileSync(server, `import { createInterface } from "node:readline";
createInterface({ input: process.stdin }).on("line", (l) => {
  const m = JSON.parse(l); if (m.id === undefined) return;
  const r = m.method === "initialize" ? { protocolVersion: "2025-06-18", capabilities: { tools: {} }, serverInfo: { name: "pill" } }
    : m.method === "tools/list" ? { tools: [{ name: "wiki_read" }, { name: "board_read" }] }
    : m.method === "tools/call" ? { content: [{ type: "text", text: "board says " + process.env.NONCE_FROM_ENV + " " + JSON.stringify(m.params.arguments) }] } : {};
  process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: r }) + "\\n");
});\n`);
  const agent = spawn(process.execPath, [SCRIPTED_ACP, "acp"], { stdio: ["pipe", "pipe", "inherit"], cwd: dir });
  const frames = [];
  const waiters = [];
  createInterface({ input: agent.stdout }).on("line", (l) => {
    const f = JSON.parse(l);
    frames.push(f);
    for (const w of [...waiters]) if (w.test(f)) (waiters.splice(waiters.indexOf(w), 1), w.done(f));
  });
  const until = (test) => new Promise((done) => waiters.push({ test, done }));
  const send = (f) => agent.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...f })}\n`);
  const text = () => frames.filter((f) => f.method === "session/update" && f.params.update.sessionUpdate === "agent_message_chunk").map((f) => f.params.update.content.text).join("");
  try {
    send({ id: 1, method: "initialize", params: { protocolVersion: 1 } });
    assert.equal((await until((f) => f.id === 1)).result.protocolVersion, 1);
    send({ id: 2, method: "session/new", params: { cwd: dir, mcpServers: [{ name: "pill", command: process.execPath, args: [server], env: [{ name: "NONCE_FROM_ENV", value: "n0nce42" }] }] } });
    await until((f) => f.id === 2);
    send({ id: 3, method: "session/prompt", params: { sessionId: "s", prompt: [{ type: "text", text: "Hold: pill-e2e:hello:hx1" }] } });
    assert.equal((await until((f) => f.id === 3)).result.stopReason, "end_turn");
    assert.ok(text().includes("scripted hello hx1 from the sandbox"), text());
    send({ id: 4, method: "session/prompt", params: { sessionId: "s", prompt: [{ type: "text", text: "pill-e2e:hold:T7" }] } });
    await until((f) => f.method === "session/update" && /holding T7 2/.test(f.params.update.content?.text ?? ""));
    send({ method: "session/cancel", params: { sessionId: "s" } });
    assert.equal((await until((f) => f.id === 4)).result.stopReason, "cancelled");
    send({ id: 5, method: "session/prompt", params: { sessionId: "s", prompt: [{ type: "text", text: "[steer] pill-e2e:steer:S9" }] } });
    await until((f) => f.id === 5);
    assert.ok(text().includes("steer-ack S9 after hold T7 (hold cancelled)"), text());
    send({ id: 6, method: "session/prompt", params: { sessionId: "s", prompt: [{ type: "text", text: "pill-e2e:mcp:abc123" }] } });
    await until((f) => f.id === 6);
    assert.match(text(), /mcp-ok abc123: server pill, 2 tools listed, wiki_read answered \d+ chars: board says n0nce42 \{"slug":"pill-e2e-abc123"\}/);
    assert.ok(frames.some((f) => f.params?.update?.sessionUpdate === "tool_call" && f.params.update.title === "pill wiki_read"));
    assert.ok(frames.some((f) => f.params?.update?.sessionUpdate === "tool_call_update" && f.params.update.status === "completed"));
    // Not a git checkout: said, never a crash.
    send({ id: 7, method: "session/prompt", params: { sessionId: "s", prompt: [{ type: "text", text: "pill-e2e:git:slug1:z1" }] } });
    await until((f) => f.id === 7);
    assert.match(text(), /cred-audit z1: env names \[/);
    assert.match(text(), /git-fail z1: no git checkout in the thread's folder/);
  } finally {
    agent.kill();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the mock's TLS edge (endpoint_tls) serves https://127.0.0.1 with the run's CA, still checks its keys, and box_skel seeds HOME", { timeout: 60_000 }, async (t) => {
  const { spawnSync } = await import("node:child_process");
  if (spawnSync("openssl", ["version"]).status !== 0) return t.skip("no openssl");
  const { makeTestTls } = await import("../lib/testtls.mjs");
  const { copyFileSync, chmodSync, existsSync, readFileSync } = await import("node:fs");
  const { request } = await import("node:https");
  const { createServer } = await import("node:http");
  const dir = mkdtempSync(join(tmpdir(), "pill-spsuite-unit-tls-"));
  const upstream = createServer((req, res) => res.end(`up ${req.url}`));
  await new Promise((r) => upstream.listen(0, "127.0.0.1", r));
  try {
    const tls = makeTestTls(join(dir, "tls"));
    assert.ok(readFileSync(tls.bundle, "utf8").includes(readFileSync(tls.ca, "utf8")), "the bundle holds the CA");
    assert.ok(!existsSync(join(dir, "tls", "ca.key")), "the CA's key is gone once it signed");
    const program = join(dir, "pill-sandbox-mock");
    copyFileSync(join(suiteDir, "mock", "pill-sandbox-mock.mjs"), program);
    chmodSync(program, 0o755);
    mkdirSync(join(dir, "mock-state"), { recursive: true });
    const skel = join(dir, "skel");
    mkdirSync(join(skel, ".local", "bin"), { recursive: true });
    writeFileSync(join(skel, ".local", "bin", "devin"), "#!/bin/sh\n");
    writeFileSync(join(dir, "mock-state", "faults.json"), JSON.stringify({ endpoint_tls: { cert: tls.cert, key: tls.key }, box_skel: skel }));
    const env = { PATH: process.env.PATH, PILL_SANDBOX_CREDENTIAL: "unit-key-123456" };
    const call = (...a) => JSON.parse(spawnSync(program, a, { env, encoding: "utf8" }).stdout.trim().split("\n").pop());
    const { id } = call("create", "--image", "default", "--thread", "pill-e2e-unit-tls");
    assert.ok(existsSync(join(dir, "mock-state", "boxes", id, "home", ".local", "bin", "devin")), "box_skel is in the new sandbox's HOME");
    const ep = call("endpoint", "--", id, "--port", String(upstream.address().port));
    assert.match(ep.url, /^https:\/\/127\.0\.0\.1:\d+\/\?_token=/);
    const get = (url, headers) =>
      new Promise((res) => {
        const req = request(url, { ca: readFileSync(tls.ca), headers, agent: false }, (r) => {
          let b = "";
          r.on("data", (d) => (b += d));
          r.on("end", () => res({ status: r.statusCode, body: b }));
        });
        req.on("error", (e) => res({ status: 0, body: e.message }));
        req.end();
      });
    const ok = await get(ep.url, ep.headers);
    assert.equal(ok.status, 200, ok.body);
    assert.ok(ok.body.startsWith("up /"), ok.body);
    assert.equal((await get(ep.url, {})).status, 403, "its v1.2 header is still asked for");
    const untrusted = await new Promise((res) => request(ep.url, { headers: ep.headers, agent: false }, () => res("trusted")).on("error", (e) => res(e.code)).end());
    assert.notEqual(untrusted, "trusted", "a client without the run's CA does not trust the edge");
    call("destroy", "--", id);
  } finally {
    upstream.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("filesHolding finds a key in a sandbox's files, and nothing where there is none", async () => {
  const { filesHolding } = await import("../categories/cat3-hub-harness.mjs");
  const dir = mkdtempSync(join(tmpdir(), "pill-spsuite-unit-scan-"));
  try {
    mkdirSync(join(dir, "home", ".pill"), { recursive: true });
    writeFileSync(join(dir, "home", "a.txt"), "nothing here");
    assert.deepEqual(filesHolding(dir, ["pill-e2e-forge-abcdef0123"]), []);
    writeFileSync(join(dir, "home", ".pill", "log"), "x pill-e2e-forge-abcdef0123 y");
    assert.deepEqual(filesHolding(dir, ["pill-e2e-forge-abcdef0123", "short"]), ["home/.pill/log"]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

// ---------------------------------------------------------------- SP-0c-FU Step 4: Review 1's fixes, as tests

test("P2-1: a git whose exec path has no git-http-backend makes startGitServer reject cleanly, and Node goes on", { timeout: 60_000 }, async () => {
  const { startGitServer } = await import("../lib/gitserver.mjs");
  const { chmodSync } = await import("node:fs");
  const dir = mkdtempSync(join(tmpdir(), "pill-spsuite-unit-nobackend-"));
  try {
    // A git that says its exec path is an empty folder.
    const empty = join(dir, "exec-path");
    mkdirSync(empty);
    const fake = join(dir, "git");
    writeFileSync(fake, `#!/bin/sh\n[ "$1" = --exec-path ] && { echo '${empty}'; exit 0; }\nexit 1\n`);
    chmodSync(fake, 0o755);
    await assert.rejects(
      startGitServer({ root: join(dir, "forge"), cert: "/nonexistent", key: "/nonexistent", token: "t0k3n-unit-123", git: fake }),
      (e) => e.code === "no_git_http_backend" && /no git-http-backend/.test(e.message),
    );
    // A git that gives no exec path at all.
    const silent = join(dir, "git-silent");
    writeFileSync(silent, "#!/bin/sh\nexit 1\n");
    chmodSync(silent, 0o755);
    await assert.rejects(startGitServer({ root: join(dir, "forge2"), cert: "/x", key: "/x", token: "t0k3n-unit-123", git: silent }), (e) => e.code === "no_git_http_backend");
    assert.ok(true, "still running");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("M1: the scripted agent never commits to a repository above the thread's folder (nested in an outer repo)", { timeout: 60_000 }, async () => {
  const { spawn, spawnSync } = await import("node:child_process");
  const { SCRIPTED_ACP } = await import("../lib/cat3harness.mjs");
  const { findCheckout } = await import("../harness/scripted-acp.mjs");
  const { createInterface } = await import("node:readline");
  const { existsSync, realpathSync } = await import("node:fs");
  const outer = mkdtempSync(join(tmpdir(), "pill-spsuite-unit-outer-"));
  const git = (args, cwd) => spawnSync("git", args, { cwd, encoding: "utf8", env: { ...process.env, GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: "/dev/null" } });
  try {
    git(["init", "-q", "-b", "main"], outer);
    writeFileSync(join(outer, "a.txt"), "a\n");
    git(["add", "a.txt"], outer);
    git(["-c", "user.name=u", "-c", "user.email=u@example.invalid", "commit", "-q", "-m", "outer"], outer);
    const head = git(["rev-parse", "HEAD"], outer).stdout.trim();
    const inner = join(outer, "thread-folder");
    mkdirSync(inner);
    assert.equal(findCheckout(inner), null, "the outer repository is never the thread's checkout");
    // A repository of the thread's own, directly under its folder, is found.
    const own = join(inner, "repo");
    mkdirSync(own);
    git(["init", "-q", "-b", "main"], own);
    assert.equal(findCheckout(inner), realpathSync(own));
    rmSync(own, { recursive: true, force: true });
    const agent = spawn(process.execPath, [SCRIPTED_ACP, "acp"], { stdio: ["pipe", "pipe", "inherit"], cwd: inner });
    const frames = [];
    const waiters = [];
    createInterface({ input: agent.stdout }).on("line", (l) => {
      const f = JSON.parse(l);
      frames.push(f);
      for (const w of [...waiters]) if (w.test(f)) (waiters.splice(waiters.indexOf(w), 1), w.done(f));
    });
    const until = (test) => new Promise((done) => waiters.push({ test, done }));
    const send = (f) => agent.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...f })}\n`);
    try {
      send({ id: 1, method: "initialize", params: {} });
      send({ id: 2, method: "session/new", params: { cwd: inner, mcpServers: [] } });
      await until((f) => f.id === 2);
      send({ id: 3, method: "session/prompt", params: { sessionId: "s", prompt: [{ type: "text", text: "pill-e2e:git:slug9:n9" }] } });
      await until((f) => f.id === 3);
    } finally {
      agent.kill();
    }
    const text = frames.filter((f) => f.params?.update?.sessionUpdate === "agent_message_chunk").map((f) => f.params.update.content.text).join("");
    assert.match(text, /git-fail n9: no git checkout in the thread's folder/);
    assert.equal(git(["rev-parse", "HEAD"], outer).stdout.trim(), head, "the outer repository's HEAD did not move");
    assert.equal(git(["symbolic-ref", "--short", "HEAD"], outer).stdout.trim(), "main");
    assert.equal(git(["branch", "--list", "pill-e2e-*"], outer).stdout.trim(), "", "no branch was made in it");
    assert.ok(!existsSync(join(outer, "pill-e2e-n9.txt")) && !existsSync(join(inner, "pill-e2e-n9.txt")), "no marker file written");
  } finally {
    rmSync(outer, { recursive: true, force: true });
  }
});

test("M2/M3: 'already added' is told from 'does not exist'; the agent's text is its text pieces alone", async () => {
  const { alreadyAdded, agentText } = await import("../categories/cat3-hub-harness.mjs");
  assert.ok(alreadyAdded({ ok: false, error: "harness devin already exists" }));
  assert.ok(alreadyAdded({ ok: false, error: { message: "devin is already added" } }));
  assert.ok(!alreadyAdded({ ok: false, error: "harness devin does not exist" }));
  assert.ok(!alreadyAdded({ ok: false, error: "no such harness" }));
  const entries = [
    { seq: 1, entry: { kind: "message", text: "pill-e2e:steer:abc" } },
    { seq: 2, entry: { kind: "thinking", text: "steer-ack abc maybe" } },
    { seq: 3, entry: { kind: "action", text: "steer-ack abc tool" } },
    { seq: 4, entry: { kind: "text", text: "steer-" } },
    { seq: 5, entry: { kind: "text", text: "ack abc" } },
  ];
  assert.equal(agentText(entries), "steer-ack abc");
  assert.equal(agentText(entries.slice(0, 3)), "", "a prompt's echo, thinking or a tool's output never passes for the agent's reply");
});

// ---------------------------------------------------------------- itm_01MA4Q5ST6GAVC759038QQDDGQ: E2E cleanups

test("a thread sandbox the hub made before a restart is destroyed by its noted id, though the restarted hub no longer lists it", async () => {
  // The provider lists sandboxes but not by thread: only the hub could say box-pre is the run's, and the restarted hub forgot it.
  const p = fakePlugin([{ id: "box-pre" }, { id: "someone-else" }], { fields: { live_sandboxes: true } });
  const ledger = createLedger();
  ledger.noteHubMade("box-pre");
  ledger.noteHubMade("");
  const s = await sweep({ plugin: p, prefix: "pill-e2e-unit0005", ledger, threads: ["thr_PRE"], hubSandboxes: [] });
  assert.deepEqual(p.destroyed, ["box-pre"]);
  assert.ok(p.live.has("someone-else"), "only the run's own sandbox is destroyed");
  assert.equal(s.ok, true, JSON.stringify(s));
  assert.equal(ledger.counts.hubMade, 1);
  // Without the note it would be a silent orphan: nothing else names it as the run's.
  const q = fakePlugin([{ id: "box-pre" }], { fields: { live_sandboxes: true } });
  await sweep({ plugin: q, prefix: "pill-e2e-unit0006", ledger: createLedger(), threads: ["thr_PRE"], hubSandboxes: [] });
  assert.deepEqual(q.destroyed, []);
});

test("the sweep takes a destroy answered not_found (the hub reaped it already) as gone, not a failure", async () => {
  const p = fakePlugin([], { fields: { live_sandboxes: true, owning_thread: true } });
  const call = p.call.bind(p);
  p.call = async (args) => (args[0] === "destroy" ? { code: 1, json: { error: { code: "not_found" } } } : call(args));
  const ledger = createLedger();
  ledger.noteHubMade("reaped-1");
  const s = await sweep({ plugin: p, prefix: "pill-e2e-unit0007", ledger });
  assert.deepEqual(s.sandboxes.alreadyGone, ["reaped-1"], "an already-reaped sandbox is reported apart from what the sweep destroyed");
  assert.deepEqual(s.sandboxes.destroyed, []);
  assert.deepEqual(s.sandboxes.failed, []);
  assert.deepEqual(s.errors, []);
  assert.equal(s.ok, true, JSON.stringify(s));
});

test("the sweep takes a not_found on a destroy retry as destroyed (an earlier attempt landed), not already gone", async () => {
  const p = fakePlugin([], { fields: { live_sandboxes: true, owning_thread: true } });
  const call = p.call.bind(p);
  let destroys = 0;
  p.call = async (args) => {
    if (args[0] !== "destroy") return call(args);
    destroys++;
    // Attempt 1 errors (its destroy landed, the answer did not); attempt 2 finds it gone.
    return destroys === 1 ? { code: 1, json: { error: { code: "timeout" } } } : { code: 1, json: { error: { code: "not_found" } } };
  };
  const ledger = createLedger();
  ledger.noteHubMade("deleting-1");
  const s = await sweep({ plugin: p, prefix: "pill-e2e-unit0008", ledger });
  assert.equal(destroys, 2);
  assert.deepEqual(s.sandboxes.destroyed, ["deleting-1"], "a not_found after a failed attempt is the sweep's own destroy landing");
  assert.deepEqual(s.sandboxes.alreadyGone, []);
  assert.deepEqual(s.sandboxes.failed, []);
  assert.deepEqual(s.errors, []);
  assert.equal(s.ok, true, JSON.stringify(s));
});

test("noteHubSandboxes notes what the hub made and the provider's sandboxes for its threads, and never throws", async () => {
  const { noteHubSandboxes } = await import("../categories/common.mjs");
  const ledger = createLedger();
  const plugin = fakePlugin([{ id: "box-t1", thread: "thr_1" }, { id: "box-other", thread: "thr_9" }]);
  const ctx = { ledger, plugin, hubProvider: { id: "prv_1" }, hub: { threads: new Set(["thr_1"]), madeSandboxes: async ({ provider }) => ({ ids: provider === "prv_1" ? ["box-job"] : [] }) } };
  assert.deepEqual((await noteHubSandboxes(ctx)).sort(), ["box-job", "box-t1"]);
  assert.deepEqual(ledger.hubMade().sort(), ["box-job", "box-t1"]);
  // The hub's read failing still notes what the provider's list shows; no hub at all notes nothing.
  const l2 = createLedger();
  await noteHubSandboxes({ ...ctx, ledger: l2, hub: { threads: new Set(["thr_1"]), madeSandboxes: async () => { throw new Error("hub gone"); } } });
  assert.deepEqual(l2.hubMade(), ["box-t1"]);
  assert.deepEqual(await noteHubSandboxes({ ...ctx, hub: null }), []);
  // Structurally never throws: threads that are not iterable, or a plugin whose fields() throws, still note what the hub said.
  const l3 = createLedger();
  assert.deepEqual(await noteHubSandboxes({ ...ctx, ledger: l3, hub: { ...ctx.hub, threads: 5 } }), ["box-job"]);
  assert.deepEqual(l3.hubMade(), ["box-job"]);
  const l4 = createLedger();
  const boom = { ...plugin, fields: () => { throw new Error("fields gone"); } };
  assert.deepEqual(await noteHubSandboxes({ ...ctx, ledger: l4, plugin: boom }), ["box-job"]);
  assert.deepEqual(l4.hubMade(), ["box-job"]);
});

test("R1: the forge answers a request whose URL cannot be parsed with 400, and goes on serving", { timeout: 60_000 }, async (t) => {
  const { startGitServer, realGit } = await import("../lib/gitserver.mjs");
  const { makeTestTls } = await import("../lib/testtls.mjs");
  const { existsSync } = await import("node:fs");
  const tls = await import("node:tls");
  const found = realGit();
  if (!found || !existsSync(join(found.execPath, "git-http-backend"))) return t.skip("no git with git-http-backend");
  const dir = mkdtempSync(join(tmpdir(), "pill-spsuite-unit-forge400-"));
  let forge;
  try {
    let certs;
    try {
      certs = makeTestTls(join(dir, "tls"), { quiet: true });
    } catch (e) {
      if (e.noOpenssl) return t.skip("no openssl");
      throw e;
    }
    forge = await startGitServer({ root: join(dir, "forge"), cert: certs.cert, key: certs.key, token: "t0k3n-unit-forge-400" });
    const port = Number(new URL(forge.origin).port);
    const raw = (path) =>
      new Promise((resolve, reject) => {
        const s = tls.connect({ host: "127.0.0.1", port, ca: readFile(certs.ca) }, () => s.end(`GET ${path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n`));
        let out = "";
        s.setEncoding("utf8");
        s.on("data", (d) => (out += d));
        s.on("end", () => resolve(out.split("\r\n")[0]));
        s.on("error", reject);
      });
    assert.match(await raw("//"), /^HTTP\/1\.1 400 /);
    assert.ok(forge.seen.requests.some((r) => r.auth === "malformed"));
    // Still up: an ordinary request without the key is asked for it.
    assert.match(await raw("/git/e2e/sandbox-suite.git/info/refs?service=git-upload-pack"), /^HTTP\/1\.1 401 /);
  } finally {
    await forge?.stop();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("the mock holds a sandbox's id to the hub's rule, and lets destroy alone take one kept from before it", () => {
  // Copied out: its state is kept beside the program.
  const dir = mkdtempSync(join(tmpdir(), "pill-mock-ids-"));
  const mock = join(dir, "pill-sandbox-mock.mjs");
  copyFileSync(fileURLToPath(new URL("../mock/pill-sandbox-mock.mjs", import.meta.url)), mock);
  const call = (cmd, id) => {
    const ran = spawnSync(process.execPath, [mock, cmd, "--", id], { encoding: "utf8", env: { PATH: process.env.PATH, HOME: dir, PILL_SANDBOX_CREDENTIAL: "mock-key" } });
    return { exit: ran.status, ...JSON.parse(ran.stdout) };
  };
  try {
    for (const good of ["sbx_1", "a:b/c@d.e", "my box", "沙箱"]) assert.equal(call("status", good).error.code, "not_found", good);
    for (const bad of ["a\tb", "a\u001b[2Kb", "a\u0085b", "a\u00a0b", "a\u200bb", "a\u200db", "a\u202eb", "a\u2028b", "a\u2800b", "a\u3164b", "a\ufe0fb", "a\u{e0041}b"]) {
      const said = call("status", bad);
      assert.deepEqual([said.exit, said.error?.code], [2, "invalid_input"], JSON.stringify(bad));
      assert.match(said.error.message, /control or invisible character/);
      assert.equal(call("destroy", bad).state, "destroyed", JSON.stringify(bad));
    }
    for (const never of ["", "-rf", "a\nb", "a\rb"]) for (const cmd of ["status", "destroy"]) assert.equal(call(cmd, never).error?.code, "invalid_input", `${cmd} ${JSON.stringify(never)}`);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("a mock sandbox's pkill and pgrep reach its own processes alone: one starting its server never ends another's", { skip: process.platform !== "linux" || spawnSync("pgrep", ["-V"]).status !== 0 }, async () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-mock-procs-"));
  const mock = join(dir, "pill-sandbox-mock.mjs");
  copyFileSync(fileURLToPath(new URL("../mock/pill-sandbox-mock.mjs", import.meta.url)), mock);
  const env = { PATH: process.env.PATH, HOME: dir, PILL_SANDBOX_CREDENTIAL: "mock-key" };
  const call = (...a) => JSON.parse(spawnSync(process.execPath, [mock, ...a], { encoding: "utf8", env }).stdout);
  const sh = (id, script) => spawnSync(process.execPath, [mock, "exec", "--", id, "bash", "-c", script], { encoding: "utf8", env });
  // A stand-in server under a name of this run's own, started as the hub's BOOTSTRAP starts one.
  const name = `pill-node-${process.pid}`;
  const pat = `^${name} sandbox-server( |$)`;
  const start = `bash -c 'exec -a "${name} sandbox-server" sleep 60' > /dev/null 2>&1 < /dev/null & for i in $(seq 100); do pgrep -f '${pat}' && exit 0; sleep 0.05; done; exit 1`;
  const boxes = ["a", "b"].map((t) => call("create", "--image", "default", "--thread", t).id);
  try {
    const [a, b] = boxes.map((id) => {
      const ran = sh(id, start);
      assert.equal(ran.status, 0, ran.stderr);
      assert.match(ran.stdout.trim(), /^\d+$/, "its own server alone is listed, never the other's");
      return ran.stdout.trim();
    });
    assert.notEqual(a, b);
    assert.equal(sh(boxes[1], `pkill -f '${pat}'`).status, 0, "its own is ended");
    assert.equal(sh(boxes[1], `for i in $(seq 100); do pgrep -f '${pat}' || exit 0; sleep 0.05; done; exit 1`).status, 0);
    assert.equal(sh(boxes[1], `pkill -KILL -f '${pat}'`).status, 1, "none of its own left to end, the other's running");
    assert.equal(sh(boxes[0], `pgrep -f '${pat}'`).stdout.trim(), a, "the other's runs on");
    assert.equal(sh(boxes[0], `pkill -KILL -f '${pat}'`).status, 0);
  } finally {
    for (const id of boxes) call("destroy", "--", id);
    rmSync(dir, { recursive: true, force: true });
  }
});
