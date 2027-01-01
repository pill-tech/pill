// The connect matrix's pure parts: the catalog plan, synthetic values, root
// causes and the verdict rules (phantom Connected, unsupported OS, gate).

import { test } from "node:test";
import assert from "node:assert/strict";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import { PILL_ROOT } from "../lib/hub.mjs";
import { DEV_CLIS, TRACKS, VDIRSYNCER, describe, heldBack, loadCatalog, offeredAuth, planFor, staticAudit, trackFeatures, trackOf, unifiedUnder } from "../lib/integration-matrix/catalog.mjs";
import { HUB_GAVE_UP, builtInHelpers, errorJargon, execRootCause, fakeField, fakeSecret, installRootCause, literalPrefix, moreBin, nodePath, runnable, UV_VERSION_TIMEOUT_MS, versionProbe, versionTimeoutOf } from "../lib/integration-matrix/probes.mjs";
import { diskCheck, diskLine } from "../lib/integration-matrix/disk.mjs";
import { gateBreaches, noteLine, secretEchoes, verdict } from "../lib/integration-matrix/verdict.mjs";
import { profileState, stateOf } from "../integration-connect-matrix.mjs";
import { renderMarkdown } from "../lib/integration-matrix/render.mjs";
import { CELLS, CUTS, INSPECT, OFFER_SLOW_MS, addFaults, closeAndCheck, errorPass, manifests, markdown, namedBy, offerDrawn, offerLost, offerTimed, owedOn, sticksOut, sweepOne } from "../integration-connect-ui-matrix.mjs";
import { INSTALL_TIMEOUT_S, LARGE_INSTALL_TIMEOUT_S, VERSION_TIMEOUT_MS, installTimeoutOf, main, parseArgs, tryOne } from "../integration-connect-matrix.mjs";
import { saidAt } from "../../client/app/test/product-features.mjs";

const keyed = describe("ex", { id: "dev.pill.ex", name: "Ex", install: { strategy: "github_release", download_urls: { linux_x86_64: "u" }, sha256: { linux_x86_64: "s" } }, runtime: { mode: "cli", command: "ex", os_support: ["linux", "macos"] }, auth: { flow: "api_key_guided", secrets: [{ name: "api_key", env: "EX_KEY", pattern: "^ex_[A-Za-z0-9]{20,}$" }], test_args: ["whoami"] } });
const keyless = describe("kl", { id: "dev.pill.kl", name: "Kl", install: { strategy: "npm" }, runtime: { mode: "cli", command: "kl", os_support: ["linux"] }, auth: { flow: "none" } });
const macOnly = describe("mac", { id: "dev.pill.mac", name: "Mac", install: { strategy: "system_binary" }, runtime: { mode: "cli", command: "m", os_support: ["macos"] }, auth: { flow: "local_permission" } });

test("the shipped catalog loads and splits by OS", () => {
  const cat = loadCatalog(join(PILL_ROOT, "plugins", "integrations"));
  assert.ok(cat.length >= 200, `${cat.length} manifests`);
  const { eligible, other } = planFor(cat, { os: "linux" });
  assert.equal(eligible.length + other.length, cat.length);
  assert.ok(other.every((m) => !m.os.includes("linux")));
  assert.deepEqual(planFor(cat, { os: "linux", only: ["github"] }).eligible.map((m) => m.id), ["github"]);
  for (const m of cat) assert.equal(m.manifest_id, `dev.pill.${m.id}`);
});

test("the built-ins shown under another's entry are read from the app's source, each a shipped manifest", () => {
  const under = unifiedUnder();
  const ids = loadCatalog(join(PILL_ROOT, "plugins", "integrations")).map((m) => m.id);
  assert.equal(under.dia, "your-browser");
  for (const id of Object.entries(under).flat()) assert.ok(ids.includes(id), `${id} is shipped`);
  const map = (body) => `// UNIFIED_UNDER = { no: "x" };\nexport const UNIFIED_UNDER: Readonly<Record<string, string>> = {${body}};\nexport const after = { z: "z" };`;
  assert.deepEqual(unifiedUnder(map(' dia: "your-browser" ')), { dia: "your-browser" });
  assert.deepEqual(unifiedUnder(map('\n  dia: "your-browser", // a: "b"\n  "b-c": "d",\n')), { dia: "your-browser", "b-c": "d" });
  assert.deepEqual(unifiedUnder(map("")), {}, "none folded: every one has a page of its own");
  assert.throws(() => unifiedUnder(map(' dia: "your-browser" ').replace("export const UNIFIED_UNDER", "export const FOLDED_UNDER")), /no UNIFIED_UNDER/);
  assert.throws(() => unifiedUnder(""), /no UNIFIED_UNDER/);
  for (const odd of ["dia: PARENT", "...OTHERS", "dia", "[DIA.id]: \"your-browser\"", 'a: "b",, c: "d"']) assert.throws(() => unifiedUnder(map(` ${odd} `)), /is not read: /, odd);
});

test("the built-ins the hub holds back are read from its source, each a shipped manifest, and never tried", async () => {
  const held = heldBack();
  const ids = loadCatalog(join(PILL_ROOT, "plugins", "integrations")).map((m) => m.id);
  for (const id of held) assert.ok(ids.includes(id), `${id} is shipped`);
  // `integrations-hidden.test.mjs` (the app) and the hub's own test hold the list itself.
  assert.ok(!held.has("figma") && !held.has("figma-code-connect") && !held.has("stripe-link") && !held.has("github"));
  const none = "pub const HIDDEN_BUILT_IN_INTEGRATIONS: &[&str] = &[];\n";
  const lists = `pub const A: &str = "${DEV_CLIS}";\npub const HIDDEN_BUILT_IN_INTEGRATIONS: &[&str] = &[\n  "a", // "x"\n  "b-c",\n];\npub const STAGED_BUILT_IN_INTEGRATIONS: &[(&str, &str)] = &[\n  ("d", A), // ("y", A)\n  ("e", "${VDIRSYNCER}"),\n];`;
  assert.deepEqual([...heldBack([DEV_CLIS, VDIRSYNCER], lists)], ["a", "b-c"], "a hub that offers every staged one");
  assert.deepEqual([...heldBack([], lists)], ["a", "b-c", "d", "e"], "one that offers none");
  assert.deepEqual([...heldBack([DEV_CLIS], lists)], ["a", "b-c", "e"], "each by its own feature alone");
  assert.deepEqual([...heldBack([VDIRSYNCER], lists)], ["a", "b-c", "d"], "each by its own feature alone");
  assert.deepEqual([...heldBack([], `${none}pub const STAGED_BUILT_IN_INTEGRATIONS: &[(&str, &str)] = &[];`)], [], "none held back: every one is tried");
  assert.throws(() => heldBack([DEV_CLIS], "pub const RENAMED: &[&str] = &[];"), /no HIDDEN_BUILT_IN_INTEGRATIONS/);
  assert.throws(() => heldBack([DEV_CLIS], none), /no STAGED_BUILT_IN_INTEGRATIONS/);
  assert.throws(() => heldBack([], `${none}pub const STAGED_BUILT_IN_INTEGRATIONS: &[(&str, &str)] = &[("d", GONE)];`), /no GONE/);
  assert.throws(() => heldBack([], `${none}pub const STAGED_BUILT_IN_INTEGRATIONS: &[(&str, &str)] = &["d"];`), /is not read/);
  // The hosting CLIs and Calendar & Contacts are tried on either track: a Stable hub holds none of them back.
  const five = ["flyctl", "heroku", "netlify", "planetscale", "railway"];
  const staged = [...five, "vdirsyncer"];
  const stable = heldBack(trackOf("stable").features);
  assert.ok(staged.every((id) => !held.has(id) && ids.includes(id)));
  assert.deepEqual([...stable], [...held], "a Stable hub holds back what a Redpill one does, and no more");
  assert.equal(await main(["--static-only", "--track", "stable", "--only", "vdirsyncer"]), 0, "tried by a Stable run too");
  const neither = trackOf("stable").features.filter((id) => id !== DEV_CLIS && id !== VDIRSYNCER);
  const on = (...features) => { const back = heldBack([...neither, ...features]); return staged.filter((id) => !back.has(id)); };
  assert.deepEqual([on(), on(DEV_CLIS), on(VDIRSYNCER), on(DEV_CLIS, VDIRSYNCER)], [[], five, ["vdirsyncer"], staged], "neither, the hosting CLIs only, Calendar & Contacts only, both");
  const [one] = held;
  if (one) await assert.rejects(main(["--static-only", "--only", one]), /held back, not offered to connect/);
});

const FEATURES_RS = readFileSync(join(PILL_ROOT, "crates/proto/src/features.rs"), "utf8");
const table = (...entries) => `pub const PRODUCT_FEATURES: &[ProductFeature] = &[\n${entries.join("\n")}\n];\n`;

test("each track offers what the hub's own table of features says it does", () => {
  // Read another way than `trackFeatures` does: each entry's first line, by the call it is.
  const lines = [...FEATURES_RS.matchAll(/^    (hidden|redpill|stable)\("([a-z0-9_]+)"/gm)].map(([, stage, id]) => ({ stage, id }));
  assert.ok(lines.length > 5 && lines.some((f) => f.stage === "hidden"));
  const at = (...stages) => lines.filter((f) => stages.includes(f.stage)).map((f) => f.id);
  assert.deepEqual(TRACKS.redpill.features, at("redpill", "stable"));
  assert.deepEqual(TRACKS.stable.features, at("stable"));
  assert.ok(TRACKS.redpill.features.includes("telegram_in_app_login"), "on Redpill, or Stable since");
  assert.deepEqual([TRACKS.redpill.env, TRACKS.stable.env], [{ PILL_HUB_REDPILL: "1" }, {}]);
});

test("the table is read in either way of writing an entry, its comments never", () => {
  const read = trackFeatures(
    table(
      '    // redpill("commented_out", "No"),',
      '    hidden("a", "A, (hidden)"),',
      '    /* stable("blocked_out", "No"), */ redpill("b", "B // \\"not\\" a comment"), // stable("after", "No"),',
      '    stable(\n        "c",\n        // Why.\n        "C",\n    ),',
      '    ProductFeature { id: "d", stage: FeatureStage::Stable, summary: "FeatureStage::Hidden" },',
      '    ProductFeature {\n        id: "e",\n        stage: FeatureStage::Redpill, // soaking\n        summary: "E",\n    },',
      '    ProductFeature { id: "f", stage: FeatureStage::Hidden, summary: "F" }',
    ),
  );
  assert.deepEqual(read, { redpill: ["b", "c", "d", "e"], stable: ["c", "d"] });
  assert.deepEqual(trackFeatures(table()), { redpill: [], stable: [] });
});

test("a table renamed, or an entry written in a way not known, is an error, never a feature left out", () => {
  assert.throws(() => trackFeatures(FEATURES_RS.replace("pub const PRODUCT_FEATURES", "pub const GATED")), /no PRODUCT_FEATURES/);
  assert.throws(() => trackFeatures(`// ${table('    stable("a", "A"),')}`), /no PRODUCT_FEATURES/);
  for (const odd of ['beta("x", "X"),', "stable(X_ID, \"X\"),", 'ProductFeature { id: "x", stage: FeatureStage::Beta, summary: "X" },', 'ProductFeature { id: "x", stage: STAGE, summary: "X" },', "..MORE,"]) {
    assert.throws(() => trackFeatures(table('    stable("a", "A"),', `    ${odd}`, '    redpill("b", "B"),')), /is not read: /, odd);
    assert.throws(() => trackFeatures(table('    // stable("a", "A"),', `    ${odd}`)), /is not read: /, `${odd} after a comment`);
  }
  assert.throws(() => trackFeatures(table('    stable("a", "A")', '    stable("b", "B"),')), /is not read: /, "no comma between");
});

test("Telegram's sign-in made Stable is tried on the Stable track, with nothing changed here", () => {
  // A table of the test's own, so it holds whichever stage the hub's has reached.
  const at = (stage) => trackFeatures(table('    stable("other", "Other"),', `    ${stage}("telegram_in_app_login", "Telegram"),`));
  const [before, after] = [at("redpill"), at("stable")];
  assert.deepEqual([before.stable, after.stable], [["other"], ["other", "telegram_in_app_login"]]);
  assert.deepEqual(after.redpill, before.redpill, "Redpill offers what it did");
  const raw = JSON.parse(readFileSync(join(PILL_ROOT, "plugins/integrations/telegram/pill-plugin.json"), "utf8"));
  assert.equal(describe("telegram", raw, before.stable).provider, null);
  assert.equal(describe("telegram", raw, after.stable).provider, "telegram_login");
});

test("flags", () => {
  const o = parseArgs(["--tier", "all", "--os=linux", "--only", "a,b", "--concurrency", "99", "--gate"]);
  assert.equal(o.tier, "all");
  assert.deepEqual(o.only, ["a", "b"]);
  assert.equal(o.concurrency, 16);
  assert.equal(o.gate, true);
  assert.equal(o.healthMs, 20_000);
  assert.throws(() => parseArgs(["--os", "windows"]));
  assert.throws(() => parseArgs(["--nope"]));
});

test("synthetic secrets and fields keep their pattern's shape", () => {
  assert.equal(literalPrefix("^lin_api_[A-Za-z0-9]+$"), "lin_api_");
  assert.equal(literalPrefix("^sk-ant-[a-z]+$"), "sk-ant-");
  assert.equal(literalPrefix("^ab?c"), "a");
  const s = fakeSecret({ pattern: "^ex_[A-Za-z0-9]{20,}$" });
  assert.ok(s.matched && /^ex_/.test(s.value), s.value);
  assert.equal(fakeSecret({ pattern: null }).matched, true);
  assert.equal(fakeField({ name: "opt", required: false, default: null }), null);
  assert.equal(fakeField({ name: "host", type: "host", required: false, default: "gitlab.com" }).value, "gitlab.com");
  assert.match(fakeField({ name: "sso_region", required: true, pattern: "^[a-z]{2}(-[a-z]+)+-[0-9]{1,2}$" }).value, /^us-east-1$/);
});

test("root causes", () => {
  assert.equal(installRootCause("npm ERR! code ETARGET"), "npm_etarget");
  assert.equal(installRootCause("the download answered HTTP 404"), "asset_404");
  assert.equal(installRootCause("its SHA-256 does not match the manifest's"), "sha_mismatch");
  assert.equal(installRootCause("`uv` is not on this node's PATH"), "toolchain_missing");
  // The node's words for a script whose interpreter is not there, on macOS and on Linux.
  assert.equal(installRootCause("wp-cli needs PHP installed on this machine: install it (with Homebrew: `brew install php`), then try again"), "system_binary_absent");
  assert.equal(installRootCause("wp-cli needs PHP installed on this machine: install it with your system package manager (such as apt or dnf) or Homebrew (`brew install php`), then try again"), "system_binary_absent");
  assert.equal(installRootCause("ex needs lua installed on this machine: install lua, then try again"), "system_binary_absent");
  assert.equal(installRootCause("the install failed: it needs more room"), "other");
  assert.equal(execRootCause("cannot execute binary file: Exec format error", 126), "wrong_arch");
  assert.equal(execRootCause("/lib/x86_64-linux-gnu/libc.so.6: version `GLIBC_2.39' not found", 1), "glibc_too_old");
  assert.equal(execRootCause("Error: Cannot find module 'x'", 1), "module_not_found");
  assert.deepEqual(errorJargon("the machine answered something else: probed"), ["internal type names"]);
  assert.deepEqual(errorJargon("Signed out: sign in again"), []);
});

test("phantom Connected: a passing check with a fake key, or a failed one left ok", () => {
  const passed = verdict(keyed, { steps: { install: { ok: true }, connect: { ok: true }, profile_add: { ok: true, id: "prf_1", state: { auth_state: "ok", last_tested_at: null } }, test: { ok: true, summary: "Ex answered as audit" }, after_test: { auth_state: "ok" } } });
  assert.equal(passed.status, "fail");
  assert.ok(passed.findings.some((f) => f.kind === "phantom_connected_test" && f.severity === "P1"));
  assert.ok(passed.findings.some((f) => f.kind === "phantom_connected_before_probe" && f.systemic));
  const stuck = verdict(keyed, { steps: { install: { ok: true }, connect: { ok: true }, profile_add: { ok: true, id: "prf_1" }, test: { ok: false, error: "HTTP 500" }, after_test: { auth_state: "ok", auth_reason: null } } });
  assert.ok(stuck.findings.some((f) => f.kind === "phantom_connected_after_failed_test"));
  const good = verdict(keyed, { steps: { install: { ok: true }, connect: { ok: true }, profile_add: { ok: true, id: "prf_1", state: { auth_state: "unchecked" } }, test: { ok: false, error: "Signed out: the key was refused" }, after_test: { auth_state: "expired" } } });
  assert.equal(good.status, "pass", JSON.stringify(good.findings));
  // A keyless tool passing is the truth.
  assert.equal(verdict(keyless, { steps: { install: { ok: true }, connect: { ok: true }, profile_add: { ok: true, id: "prf_1", state: { auth_state: "ok" } }, test: { ok: true }, after_test: { auth_state: "ok" } } }).status, "pass");
});

test("install, hang and env causes", () => {
  assert.equal(verdict(keyless, { steps: { install: { ok: false, error: "npm ERR! code ETARGET" } } }).status, "fail");
  assert.equal(verdict(keyless, { steps: { install: { ok: false, error: "`npm` is not on this node's PATH" } } }).status, "env_missing");
  // A clean machine with no PHP is the environment's: a P2, never a gate breach.
  const php = verdict(keyless, { steps: { install: { ok: false, error: "wp-cli needs PHP installed on this machine: install it (with Homebrew: `brew install php`), then try again" } } }, { os: "macos" });
  assert.equal(php.status, "env_missing");
  assert.deepEqual(php.findings.map((f) => [f.severity, f.kind]), [["P2", "env_system_binary_absent"]]);
  assert.deepEqual(gateBreaches([{ id: "wp-cli", findings: php.findings }]), []);
  assert.equal(verdict(keyless, { steps: { install: { ok: true }, test: { ok: false, timedOut: true, ms: 120000 } } }).status, "timeout");
  const arch = verdict(keyless, { steps: { install: { ok: true }, version: { found: true, cause: "wrong_arch", args: ["--version"] } } });
  assert.ok(arch.findings.some((f) => f.kind === "exec_wrong_arch"));
});

test("a macOS-only manifest on Linux: a plain refusal passes, an install or a silent one does not", () => {
  assert.equal(verdict(macOnly, { unsupported: true, steps: { install: { ok: false, installed: false, error: "Mac only runs on macOS machines" }, connect: { ok: false } } }).status, "skipped_os");
  assert.equal(verdict(macOnly, { unsupported: true, steps: { install: { ok: true, installed: true } } }).status, "fail");
  assert.ok(verdict(macOnly, { unsupported: true, steps: { install: { ok: false, error: "" } } }).findings.some((f) => f.kind === "unsupported_os_silent"));
});

test("the gate counts P1s, installs and phantoms", () => {
  const results = [
    { id: "a", findings: [{ severity: "P1", kind: "install_asset_404" }] },
    { id: "b", findings: [{ severity: "P2", kind: "error_copy_jargon" }] },
    { id: "c", findings: [{ severity: "P1", kind: "phantom_connected_before_probe", systemic: true }] },
  ];
  assert.deepEqual(gateBreaches(results).map((b) => b.id), ["a", "c"]);
});

test("a hosted server that redirects is a breach that says its status and where to, on one line", () => {
  const hosted = describe("hs", { id: "dev.pill.hs", name: "Hs", runtime: { mode: "remote_mcp", url: "https://mcp.example.com/mcp", os_support: [] }, auth: { flow: "none" } });
  const says = (initialize) => gateBreaches([{ id: "hs", ...verdict(hosted, { steps: { remote: { url: "https://mcp.example.com/mcp", cause: "redirect", initialize } } }) }]).filter((b) => b.kind === "remote_redirect").map((b) => noteLine(b.note));
  assert.deepEqual(says({ status: 308, location: "https://mcp.example.com/v2/mcp" }), ["https://mcp.example.com/mcp redirects (308 → https://mcp.example.com/v2/mcp); the hub's check follows no redirect"]);
  assert.deepEqual(says({ status: 302 }), ["https://mcp.example.com/mcp redirects (302 → ?); the hub's check follows no redirect"]);
  assert.equal(noteLine("a\r\n::error::b\u001b[0m\u2028c"), "a ::error::b [0m c");
  assert.equal(noteLine(undefined), "");
  assert.equal(noteLine("x".repeat(401)), `${"x".repeat(400)}…`);
});

test("installed_but_not_found: the program missing, never an extension hint in a failed check", () => {
  const yb = describe("your-browser", JSON.parse(readFileSync(join(PILL_ROOT, "plugins", "integrations", "your-browser", "pill-plugin.json"), "utf8")));
  const hint = "extension connected: 0 browsers connected; if the extension is not installed, install it from https://chromewebstore.google.com/detail/browserskill";
  for (const error of [`its test failed: ${hint}`, hint]) {
    const v = verdict(yb, { steps: { install: { ok: true }, version: { found: true, ok: true }, connect: { ok: true }, profile_add: { ok: true, id: "prf_1", state: { auth_state: "unchecked" } }, test: { ok: false, error }, after_test: { auth_state: "expired" } } });
    assert.ok(!v.findings.some((f) => f.kind === "installed_but_not_found"), JSON.stringify(v.findings));
    assert.equal(gateBreaches([{ id: "your-browser", ...v }]).length, 0, JSON.stringify(v.findings));
  }
  const missing = (error, after_test) => verdict(keyed, { steps: { install: { ok: true }, connect: { ok: true }, profile_add: { ok: true, id: "prf_1", state: { auth_state: "unchecked" } }, test: { ok: false, error }, ...(after_test ? { after_test } : {}) } });
  const cases = [
    ["Ex could not start", { auth_state: "missing_binary" }],
    ["bsk is not installed on this machine", null],
    ["Ex is not installed on that machine", null],
    ["Ex is not installed on its machine: install it again", null],
    ["its test failed: AppDrop is not installed where Pill installs it: install it again", null],
  ];
  for (const [error, after] of cases) {
    const v = missing(error, after);
    assert.ok(v.findings.some((f) => f.kind === "installed_but_not_found" && f.severity === "P1"), `${error}: ${JSON.stringify(v.findings)}`);
    assert.ok(gateBreaches([{ id: "ex", ...v }]).some((b) => b.kind === "installed_but_not_found"), error);
  }
});

test("Pill's own helper beside pill-node (--bin-dir) is found as the node finds it, never a false program_not_linked", async (t) => {
  const root = mkdtempSync(join(realpathSync(tmpdir()), "pill-matrix-probe-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const [nodeData, binDir, onPath, home] = ["data", "release", "path", "home"].map((d) => join(root, d));
  const bin = join(nodeData, "integrations", "bin");
  for (const d of [bin, binDir, onPath, home]) mkdirSync(d, { recursive: true });
  const put = (dir, name) => writeFileSync(join(dir, name), `#!/bin/sh\necho "${name} 1.0.0"\n`, { mode: 0o755 });
  const probe = (program, dir = binDir) => versionProbe({ program, nodeData, binDir: dir, more: [], env: { PATH: onPath }, home });
  const cliq = describe("zoho-cliq", JSON.parse(readFileSync(join(PILL_ROOT, "plugins", "integrations", "zoho-cliq", "pill-plugin.json"), "utf8")));
  const notLinked = (m, version) => verdict(m, { steps: { install: { ok: true }, version } }).findings.some((f) => f.kind === "program_not_linked");

  // In none of the places: still said.
  const absent = await probe(cliq.program);
  assert.deepEqual([absent.found, absent.cause, notLinked(cliq, absent)], [false, "not_linked", true]);

  put(binDir, cliq.program);
  assert.equal((await probe(cliq.program)).found, false, "no pill-node there: nothing is beside it");
  put(binDir, "pill-node");
  const beside = await probe(cliq.program);
  assert.deepEqual([beside.found, beside.ok, beside.cause, beside.path, beside.linked], [true, true, "ok", join(binDir, cliq.program), false]);
  assert.equal(notLinked(cliq, beside), false);
  assert.equal((await probe(cliq.program, null)).found, false, "found through --bin-dir alone");

  // The node looks there for its helpers alone: another program beside it is not one it would run.
  put(binDir, keyed.program);
  const other = await probe(keyed.program);
  assert.deepEqual([other.found, notLinked(keyed, other)], [false, true]);

  // The node's order: its own folder, beside itself, then PATH.
  put(onPath, cliq.program);
  assert.equal((await probe(cliq.program)).path, join(binDir, cliq.program));
  put(bin, cliq.program);
  const own = await probe(cliq.program);
  assert.deepEqual([own.path, own.linked], [join(bin, cliq.program), true]);
});

test("the program probed is the first runnable regular file, as the node picks it", async (t) => {
  const root = mkdtempSync(join(realpathSync(tmpdir()), "pill-matrix-probe-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const [nodeData, binDir, real, one, two, home] = ["data", "release", "real", "one", "two", "home"].map((d) => join(root, d));
  const bin = join(nodeData, "integrations", "bin");
  for (const d of [bin, binDir, real, one, two, home]) mkdirSync(d, { recursive: true });
  const put = (dir, name, mode = 0o755) => {
    writeFileSync(join(dir, name), `#!/bin/sh\necho "${name} 1.0.0"\n`);
    chmodSync(join(dir, name), mode);
  };
  const helper = "pill-zoho-cliq";
  const probe = (program, path = [one, two]) => versionProbe({ program, nodeData, binDir, more: [], env: { PATH: path.join(delimiter) }, home });
  put(binDir, "pill-node");

  // PATH: the first match, not the last; a file nobody may run and a folder of that name hide nothing.
  put(one, "tool");
  put(two, "tool");
  assert.equal((await probe("tool")).path, join(one, "tool"));
  chmodSync(join(one, "tool"), 0o644);
  assert.deepEqual([runnable(join(one, "tool")), (await probe("tool")).path], [false, join(two, "tool")]);
  mkdirSync(join(one, "dir"));
  put(two, "dir");
  assert.deepEqual([runnable(join(one, "dir")), (await probe("dir")).path], [false, join(two, "dir")]);
  symlinkSync(join(two, "tool"), join(one, "link"));
  symlinkSync(join(root, "gone"), join(one, "dangling"));
  assert.deepEqual([runnable(join(one, "link")), runnable(join(one, "dangling"))], [true, false]);
  // Only PATH's absolute folders count, as on the node.
  assert.equal((await probe("tool", ["", ".", "two"])).found, false);

  // A helper nobody may run beside pill-node, one that runs on PATH: no false exec_permission_denied.
  put(binDir, helper, 0o644);
  assert.deepEqual([(await probe(helper)).found, (await probe(helper)).cause], [false, "not_linked"]);
  put(two, helper);
  const shadowed = await probe(helper);
  assert.deepEqual([shadowed.path, shadowed.ok], [join(two, helper), true]);
  assert.deepEqual(verdict(keyless, { steps: { install: { ok: true }, version: shadowed } }).findings.filter((f) => f.kind.startsWith("exec_")), []);

  // A linked pill-node: its helpers are beside the real one, not beside the link.
  rmSync(join(binDir, "pill-node"));
  put(real, "pill-node");
  symlinkSync(join(real, "pill-node"), join(binDir, "pill-node"));
  chmodSync(join(binDir, helper), 0o755);
  assert.equal((await probe(helper)).path, join(two, helper));
  put(real, helper);
  assert.equal((await probe(helper)).path, join(real, helper));

  // The node's own install that nobody may run, and none elsewhere: still the P1 it was.
  put(bin, "own", 0o644);
  const broken = await probe("own");
  assert.deepEqual([broken.found, broken.linked, broken.cause], [true, true, "permission_denied"]);
  assert.ok(verdict(keyless, { steps: { install: { ok: true }, version: broken } }).findings.some((f) => f.kind === "exec_permission_denied" && f.severity === "P1"));
  put(one, "own");
  assert.equal((await probe("own")).path, join(one, "own"));
});

test("a program only in a folder the node looks in after its PATH is found there, and run with that PATH", async (t) => {
  const root = mkdtempSync(join(realpathSync(tmpdir()), "pill-matrix-probe-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const [nodeData, onPath, brew, nodeHome, home] = ["data", "path", "brew", "node-home", "home"].map((d) => join(root, d));
  const local = join(nodeHome, ".local", "bin");
  for (const d of [nodeData, onPath, brew, local, home, join(home, ".local", "bin")]) mkdirSync(d, { recursive: true });
  const put = (dir, name, body = `echo "${name} 1.0.0"`) => writeFileSync(join(dir, name), `#!/bin/sh\n${body}\n`, { mode: 0o755 });
  const probe = (program, env = {}) => versionProbe({ program, nodeData, more: [brew, "~/.local/bin"], env: { PATH: onPath, HOME: nodeHome, ...env }, home });
  const notLinked = (version) => verdict(keyed, { steps: { install: { ok: true }, version } }).findings.some((f) => f.kind === "program_not_linked");

  // The probe's own throwaway home is not the node's.
  put(join(home, ".local", "bin"), keyed.program);
  assert.equal(notLinked(await probe(keyed.program)), true);
  // The node's home, then a fixed folder before it, then PATH before both.
  for (const dir of [local, brew, onPath]) {
    put(dir, keyed.program);
    const found = await probe(keyed.program);
    assert.deepEqual([found.path, found.ok, notLinked(found)], [join(dir, keyed.program), true, false]);
  }
  // The home the node was told is the person's comes before its HOME.
  put(local, "mine");
  assert.equal((await probe("mine", { HOME: home, PILL_NODE_REAL_HOME: nodeHome })).path, join(local, "mine"));
  assert.equal((await probe("mine", { PILL_NODE_REAL_HOME: home })).found, false);
  // What it runs is found on the same PATH: an interpreter in such a folder is no false exec_broken_shebang.
  put(brew, "interp", 'echo "interp ran $1"');
  writeFileSync(join(onPath, "script"), "#!/usr/bin/env interp\n", { mode: 0o755 });
  const script = await probe("script", { PATH: `${onPath}:/usr/bin:/bin` });
  assert.deepEqual([script.ok, script.cause, script.out], [true, "ok", `interp ran ${join(onPath, "script")}`]);
});

test("versionProbe looks in the node's MORE_BIN unless told otherwise", async (t) => {
  const root = mkdtempSync(join(realpathSync(tmpdir()), "pill-matrix-probe-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const [nodeData, onPath, nodeHome, home] = ["data", "path", "node-home", "home"].map((d) => join(root, d));
  const local = join(nodeHome, ".local", "bin");
  for (const d of [nodeData, onPath, local, home]) mkdirSync(d, { recursive: true });
  // A name no machine has: the default's fixed folders (/opt/homebrew/bin, …) are this machine's own.
  const program = "pill-matrix-default-more";
  writeFileSync(join(local, program), `#!/bin/sh\necho "${program} 1.0.0"\n`, { mode: 0o755 });
  const found = await versionProbe({ program, nodeData, env: { PATH: onPath, HOME: nodeHome }, home });
  assert.deepEqual([found.found, found.ok, found.path], [true, true, join(local, program)]);
});

test("the PATH a node looks on is its own, then its MORE_BIN, each folder once (its path_with_more)", () => {
  // The case of the node's own test (the_path_is_given_the_usual_bin_folders_after_its_own).
  assert.equal(nodePath({ PATH: "/usr/bin:/usr/local/bin", HOME: "/home/someone" }), "/usr/bin:/usr/local/bin:/opt/homebrew/bin:/home/someone/.local/bin:/home/someone/.cargo/bin");
  assert.equal(nodePath({ PATH: "/usr/bin" }), "/usr/bin:/opt/homebrew/bin:/usr/local/bin", "no home, no ~/ folder");
  assert.throws(() => moreBin("const RENAMED: [&str; 0] = [];"), /no MORE_BIN/);
});

test("a program's findings name every place the node looks, the folder beside pill-node (--bin-dir) too", () => {
  const places = (note) => ["integrations/bin", "pill-node", "--bin-dir", "PATH", ...moreBin()].filter((p) => !note.includes(p));
  const missing = verdict(keyed, { steps: { install: { ok: true }, version: { found: false, ok: false, cause: "not_linked" } } }).findings.find((f) => f.kind === "program_not_linked");
  assert.deepEqual(places(missing.note), []);
  const cliq = describe("zoho-cliq", { id: "dev.pill.zoho-cliq", install: { strategy: "system_binary" }, runtime: { mode: "cli", command: "pill-zoho-cliq", os_support: ["linux"] }, auth: { flow: "none" } });
  const refused = verdict(cliq, { steps: { install: { ok: false, error: "pill-zoho-cliq is not on this machine: install it, then check again" }, version: { found: true, ok: true, path: "/r/pill-zoho-cliq" } } }).findings.find((f) => f.kind === "install_refused_with_program_on_path");
  assert.deepEqual(places(refused.note), []);
  assert.match(refused.note, /already runs from \/r\/pill-zoho-cliq /);
});

test("Pill's own helpers are read from the node's source, or the read throws", () => {
  assert.ok(builtInHelpers().has("pill-zoho-cliq"));
  assert.deepEqual([...builtInHelpers('pub const BUILT_IN_HELPERS: &[&str] = &[\n  "pill-a", // "x"\n  "pill-b",\n];')], ["pill-a", "pill-b"]);
  assert.throws(() => builtInHelpers("pub const RENAMED: &[&str] = &[];"), /no BUILT_IN_HELPERS/);
});

test("static audit flags a missing linux download and a credentialed tool with no check", () => {
  const m = describe("x", { id: "dev.pill.x", install: { strategy: "github_release", download_urls: { darwin_arm64: "u" }, sha256: { darwin_arm64: "s" } }, runtime: { mode: "cli", os_support: ["macos", "linux"] }, auth: { flow: "api_key_guided", secrets: [{ name: "k", env: "K" }] }, setup_note: "Paste your API key." });
  const kinds = staticAudit(m).map((n) => n.kind);
  assert.ok(kinds.includes("anomaly_os_without_download"));
  assert.ok(kinds.includes("no_health_probe_credentialed"));
  assert.ok(kinds.includes("copy_jargon"));
});

test("smoke-run rules: node timeout, keyless signed out, install refused with the program present", () => {
  const hang = verdict(keyed, { steps: { install: { ok: true }, test: { ok: false, error: "its test timed out after 120s" }, after_test: { auth_state: "ok" } } });
  assert.ok(hang.findings.some((f) => f.kind === "probe_hang"));
  const kl = verdict(keyless, { steps: { install: { ok: true }, test: { ok: false, error: "its server exited before answering" }, after_test: { auth_state: "expired" } } });
  assert.ok(kl.findings.some((f) => f.kind === "keyless_marked_signed_out"));
  const brew = describe("ff", { id: "dev.pill.ff", install: { strategy: "brew_fallback" }, runtime: { mode: "cli", command: "ffmpeg", os_support: ["linux"] }, auth: { flow: "none" } });
  const r = verdict(brew, { steps: { install: { ok: false, error: "brew is not on this machine: install it, then try again" }, version: { found: true, ok: true, path: "/usr/bin/ffmpeg" } } });
  assert.equal(r.status, "env_missing");
  assert.ok(r.findings.some((f) => f.kind === "install_refused_with_program_on_path"));
  assert.ok(r.findings.some((f) => f.kind === "env_toolchain_missing"));
});

test("fields are required unless they say not, and get a value in their shape", () => {
  const m = describe("z", { id: "dev.pill.z", runtime: { mode: "cli", os_support: ["linux"] }, auth: { flow: "oauth_pkce", fields: [{ name: "region", type: "select", default: "us", options: [{ value: "us" }] }, { name: "client_id", placeholder: "1000.XXXXXXXX", pattern: "^1000\\.[A-Z0-9]{8,40}$" }, { name: "note", required: false }] } });
  assert.deepEqual(m.fields.map((f) => f.required), [true, true, false]);
  assert.equal(fakeField(m.fields[0]).value, "us");
  assert.ok(fakeField(m.fields[1]).matched);
  assert.equal(fakeField(m.fields[2]), null);
});

test("hosted URLs fill their placeholders from the way in's fields, or say they cannot", async () => {
  const { resolveRemoteUrl } = await import("../lib/integration-matrix/catalog.mjs");
  const fields = [{ name: "region", default: "eu", options: [{ value: "us", vars: { mcp: "mcp.example.com" } }, { value: "eu", vars: { mcp: "mcp.eu.example.com" } }] }];
  assert.equal(resolveRemoteUrl("https://{region.mcp}/mcp", fields).url, "https://mcp.eu.example.com/mcp");
  assert.equal(resolveRemoteUrl("https://{endpoint}", fields).url, null);
  assert.equal(resolveRemoteUrl("https://x.example/mcp", fields).templated, false);
  assert.ok(fakeField({ name: "client_id", required: true, pattern: "^[0-9]+\\.[0-9]+$" }).matched);
  const m = describe("v", { id: "dev.pill.v", runtime: { mode: "cli", os_support: ["linux"] }, auth: { flow: "api_key_guided", secrets: [{ name: "k", env: "K" }], test_args: ["--version"] } });
  assert.ok(staticAudit(m).some((n) => n.kind === "test_args_cannot_validate"));
});

test("a harness crash on a manifest is a P1 that fails the gate, with the steps it ran before", () => {
  const r = { steps: { install: { ok: true, installed: true } }, error: "TypeError: Invalid URL\n    at remoteMcpProbe" };
  const v = verdict(keyed, r);
  assert.equal(v.status, "fail");
  assert.deepEqual(v.findings.map((f) => [f.severity, f.kind]), [["P1", "harness_crash"]]);
  assert.match(v.findings[0].note, /after install: TypeError: Invalid URL$/);
  assert.equal(gateBreaches([{ id: "ex", ...v }]).length, 1);
  // Not on this OS either: a crash is never a clean refusal.
  assert.equal(verdict(macOnly, { unsupported: true, steps: {}, error: "boom" }).status, "fail");
  // Shown in the report.
  const md = renderMarkdown({ os: "linux", tier: "1", run_id: "r", started_at: "t", ms: 0, concurrency: 1, environment: {}, totals: { by_status: { fail: 1 }, by_severity: {} }, gate: { breaches: [] }, results: [{ id: "ex", strategy: "npm", mode: "cli", flow: "none", repro: "", ...r, ...v }], static: [], tier3: [], owner_connected: [] });
  assert.match(md, /## Harness errors \(1\)/);
  assert.match(md, /`ex` \(after install\): `TypeError: Invalid URL`/);
});

test("a profile row that cannot be read back is a P1, never a skipped phantom check", () => {
  assert.deepEqual(stateOf({ error: "get rows: hub gone" }, "prf_1"), { unreadable: true, error: "get rows: hub gone" });
  assert.equal(stateOf({ rows: [] }, "prf_1").unreadable, true);
  assert.equal(stateOf({ rows: [{ id: "prf_1", auth_state: "ok" }] }, "prf_1").auth_state, "ok");
  const base = { install: { ok: true }, connect: { ok: true }, profile_add: { ok: true, id: "prf_1", state: { unreadable: true, error: "get rows: hub gone" } } };
  const v = verdict(keyed, { steps: base });
  assert.ok(v.findings.some((f) => f.severity === "P1" && f.kind === "profile_row_unreadable" && /profile_add/.test(f.note)));
  assert.equal(v.status, "fail");
  const after = verdict(keyed, { steps: { ...base, profile_add: { ok: true, id: "prf_1", state: { auth_state: "unknown" } }, test: { ok: false, error: "401" }, after_test: { unreadable: true, error: "x" } } });
  assert.ok(after.findings.some((f) => f.kind === "profile_row_unreadable" && /after_test/.test(f.note)));
  const never = verdict(keyed, { steps: { ...base, profile_add: { ok: true, id: "prf_1", state: null } } });
  assert.ok(never.findings.some((f) => f.kind === "profile_row_unreadable"));
  assert.ok(gateBreaches([{ id: "ex", ...never }]).length >= 1);
});

test("profile_add ok with no row id is a P1 profile_row_unreadable that fails the gate", () => {
  const v = verdict(keyed, { steps: { install: { ok: true }, connect: { ok: true }, profile_add: { ok: true, id: null, state: null } } });
  const f = v.findings.filter((x) => x.kind === "profile_row_unreadable");
  assert.equal(f.length, 1);
  assert.equal(f[0].severity, "P1");
  assert.match(f[0].note, /named no profile row/);
  assert.equal(v.status, "fail");
  assert.ok(gateBreaches([{ id: "ex", ...v }]).some((b) => b.kind === "profile_row_unreadable"));
  // A refused add is its own finding, not an unreadable row.
  const refused = verdict(keyed, { steps: { install: { ok: true }, connect: { ok: true }, profile_add: { ok: false, error: "no", id: null } } });
  assert.ok(!refused.findings.some((x) => x.kind === "profile_row_unreadable"));
});

test("a profile row read right after its write is read again while missing, a bounded number of times", async () => {
  const hubOf = (answers) => {
    let n = 0;
    return { calls: () => n, get: async () => answers[Math.min(n++, answers.length - 1)] };
  };
  const row = { ok: true, result: [{ row: { id: "prf_1", auth_state: "unknown" } }] };
  const lag = hubOf([{ ok: true, result: [] }, { ok: true, result: [] }, row]);
  const st = await profileState(lag, "prf_1", [1, 1, 1, 1]);
  assert.equal(st.auth_state, "unknown");
  assert.equal(st.reads, 3);
  assert.equal(lag.calls(), 3);
  const never = hubOf([{ ok: true, result: [] }]);
  const gone = await profileState(never, "prf_1", [1, 1]);
  assert.equal(gone.unreadable, true);
  assert.equal(gone.reads, 3, "at most one read a wait, then unreadable");
  // A failed read is not retried: it is unreadable at once.
  const down = hubOf([{ ok: false, error: "hub gone" }, row]);
  const failed = await profileState(down, "prf_1", [1, 1]);
  assert.equal(failed.unreadable, true);
  assert.equal(down.calls(), 1);
  assert.equal(failed.reads, undefined);
});

test("a profile row read back only after a wait is a report-only Minor profile_read_lag, shown in the scorecard", () => {
  const steps = { install: { ok: true }, connect: { ok: true }, profile_add: { ok: true, id: "prf_1", state: { auth_state: "unknown", reads: 3 } }, test: { ok: false, error: "401" }, after_test: { auth_state: "expired", reads: 2 } };
  const v = verdict(keyed, { steps });
  const f = v.findings.filter((x) => x.kind === "profile_read_lag");
  assert.equal(f.length, 1);
  assert.equal(f[0].severity, "Minor");
  assert.match(f[0].note, /profile_add 3 reads, after_test 2 reads/);
  assert.ok(!gateBreaches([{ id: "ex", ...v }]).some((b) => b.kind === "profile_read_lag"), "report-only");
  assert.notEqual(v.status, "warn", "a Minor changes no status");
  // Read at once, or never read (unreadable is its own P1): no lag.
  const once = verdict(keyed, { steps: { ...steps, profile_add: { ok: true, id: "prf_1", state: { auth_state: "unknown" } }, after_test: { auth_state: "expired" } } });
  assert.ok(!once.findings.some((x) => x.kind === "profile_read_lag"));
  const gone = verdict(keyed, { steps: { ...steps, profile_add: { ok: true, id: "prf_1", state: { unreadable: true, error: "no integration_profile row prf_1", reads: 5 } }, after_test: undefined } });
  assert.ok(!gone.findings.some((x) => x.kind === "profile_read_lag"));
  assert.ok(gone.findings.some((x) => x.kind === "profile_row_unreadable"));
  // The scorecard's findings table names it.
  const md = renderMarkdown({ results: [{ id: "ex", status: v.status, strategy: "github_release", mode: "cli", flow: "api_key_guided", steps, findings: v.findings, repro: "" }], environment: {}, totals: { by_status: {}, by_severity: {} }, os: "linux", tier: "1", run_id: "r", started_at: "t", ms: 0, concurrency: 1 });
  assert.match(md, /\| Minor \| profile_read_lag \| 1 \| ex \|/);
});

test("a synthetic secret that comes back verbatim is a P1 secret_echo", () => {
  const secret = "pillauditfakeABCDEFGHIJKLMN";
  const steps = { test: { ok: false, error: `401 for key ${secret}`, summary: null }, after_test: { auth_state: "expired", auth_reason: "rejected", last_health_error: `bad ${secret}` } };
  const where = secretEchoes([secret, "123456789012", "short"], { steps });
  assert.deepEqual(where, ["steps.test.error", "steps.after_test.last_health_error"]);
  assert.deepEqual(secretEchoes([secret], { steps: { test: { error: "401: the key was refused" } } }), []);
  assert.deepEqual(secretEchoes(["123456789012"], { s: "123456789012" }), [], "digit-only values are a coincidence");
  const v = verdict(keyed, { steps: { ...steps, secret_echo: where } });
  const f = v.findings.find((x) => x.kind === "secret_echo");
  assert.equal(f.severity, "P1");
  assert.match(f.note, /steps\.test\.error, steps\.after_test\.last_health_error/);
  assert.doesNotMatch(f.note, new RegExp(secret), "the finding names where, never the value");
  assert.ok(gateBreaches([{ id: "ex", ...v }]).some((b) => b.kind === "secret_echo"));
});

test("Tier 1 timeouts: headroom for a full sweep under load, still bounded; --install-timeout still overrides", () => {
  assert.equal(parseArgs([]).installTimeout, INSTALL_TIMEOUT_S);
  assert.ok(INSTALL_TIMEOUT_S >= 3 * 180 && INSTALL_TIMEOUT_S < 15 * 60, "three times a 180 s install in a full run, under the node's own 15 min");
  assert.ok(VERSION_TIMEOUT_MS >= 3 * 14_650 && VERSION_TIMEOUT_MS <= 60_000, "three times a 14.65 s --version in a full run, a hang still caught in a minute");
  // Only what uv installed, whose first run compiles its Python, has longer.
  assert.ok(UV_VERSION_TIMEOUT_MS >= 2 * 79_000 && UV_VERSION_TIMEOUT_MS <= 180_000, "over prowler's 79 s first run under load");
  for (const m of loadCatalog(join(PILL_ROOT, "plugins", "integrations"))) assert.equal(versionTimeoutOf(m), m.strategy === "uv" ? UV_VERSION_TIMEOUT_MS : VERSION_TIMEOUT_MS, m.id);
  const given = parseArgs(["--install-timeout", "90"]);
  assert.deepEqual([given.installTimeout, given.largeInstallTimeout], [90, 90]);
});

test("a release past a machine's usual caps is waited for as long as the hub waits, no other install is", () => {
  const cat = loadCatalog(join(PILL_ROOT, "plugins", "integrations"));
  const large = cat.filter((m) => m.large_install);
  assert.deepEqual(large.map((m) => m.id), ["lean4"], "another one is looked at here first");
  const opts = parseArgs([]);
  assert.equal(installTimeoutOf(large[0], opts), LARGE_INSTALL_TIMEOUT_S);
  for (const m of cat.filter((m) => !m.large_install)) assert.equal(installTimeoutOf(m, opts), INSTALL_TIMEOUT_S, m.id);
  assert.equal(installTimeoutOf(large[0], parseArgs(["--install-timeout", "90"])), 90);
  // The hub's own wait for a machine's install (INSTALL_WAIT and ANSWER_GRACE), read from its source.
  const said = (file, re) => re.exec(readFileSync(join(PILL_ROOT, "crates/hub/src", file), "utf8"));
  const wait = Number(said("integrations/owner_setup.rs", /pub const INSTALL_WAIT: Duration = Duration::from_secs\((\d+) \* 60\);/)[1]) * 60;
  const grace = Number(said("integrations.rs", /pub const ANSWER_GRACE: Duration = Duration::from_secs\((\d+)\);/)[1]);
  assert.ok(LARGE_INSTALL_TIMEOUT_S > wait + grace && LARGE_INSTALL_TIMEOUT_S <= wait + grace + 60, `past the hub's ${wait + grace} s, by a minute at most`);
  // Out of time, it is the same breach as any other's.
  const late = verdict(large[0], { steps: { install: { ok: false, timedOut: true, ms: LARGE_INSTALL_TIMEOUT_S * 1000 } } });
  assert.deepEqual(gateBreaches([{ id: "lean4", ...late }]).map((b) => b.kind), ["install_timeout"]);
  // The hub out of time first, in its own words and as the CLI may wrap them, is the same kind; the note says who gave up.
  assert.equal(said("files.rs", /pub const MACHINE_DID_NOT_ANSWER: &str = "([^"]+)";/)[1], HUB_GAVE_UP);
  for (const error of [HUB_GAVE_UP, JSON.stringify({ failed: { error: HUB_GAVE_UP } })]) {
    const gaveUp = gateBreaches([{ id: "lean4", ...verdict(large[0], { steps: { install: { ok: false, ms: (wait + grace) * 1000, error } } }) }]);
    assert.deepEqual(gaveUp.map((b) => b.kind), ["install_timeout"]);
    assert.match(gaveUp[0].note, new RegExp(`the hub gave up waiting for it after ${wait + grace} s: .*${HUB_GAVE_UP}`));
  }
  assert.equal(installRootCause("the machine went away"), "other", "gone is not out of time");
});

test("each manifest's own time limits are the ones its install and its version run get", async (t) => {
  const tmp = mkdtempSync(join(realpathSync(tmpdir()), "pill-matrix-limits-"));
  t.after(() => rmSync(tmp, { recursive: true, force: true }));
  const cat = loadCatalog(join(PILL_ROOT, "plugins", "integrations"));
  const limits = async (id, argv = []) => {
    const got = {};
    const ctx = {
      call: async (name, _args, timeoutS) => {
        if (name === "integration.install") got.install = timeoutS;
        return { ok: true, ms: 1, out: { ok: true, installed: true }, json: { output: { row: { id: "prf_1" } } } };
      },
      hub: { bins: { dir: tmp }, get: async () => ({ ok: true, result: [{ row: { id: "prf_1", auth_state: "unknown" } }] }) },
      node: { id: "nod_1", env: {} },
      sandbox: { tmp, nodeData: tmp },
      opts: parseArgs(argv),
      probe: async ({ program, timeoutMs }) => {
        Object.assign(got, { program, version: timeoutMs });
        return { found: true, ok: true, cause: "ok" };
      },
    };
    await tryOne(ctx, cat.find((m) => m.id === id));
    return got;
  };
  assert.deepEqual(await limits("lean4"), { install: LARGE_INSTALL_TIMEOUT_S, program: "lean", version: VERSION_TIMEOUT_MS });
  assert.deepEqual(await limits("prowler"), { install: INSTALL_TIMEOUT_S, program: "prowler", version: UV_VERSION_TIMEOUT_MS });
  assert.deepEqual(await limits("github"), { install: INSTALL_TIMEOUT_S, program: "gh", version: VERSION_TIMEOUT_MS });
  assert.equal((await limits("lean4", ["--install-timeout", "90"])).install, 90);
});

test("the disk is timed as a run starts: its speed, a stall cut off in time, a fault that fails nothing", async (t) => {
  const dir = mkdtempSync(join(realpathSync(tmpdir()), "pill-matrix-disk-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const ok = await diskCheck(dir, { mib: 2, budgetMs: 60_000 });
  assert.deepEqual([ok.mib, ok.of, ok.stalled, ok.error], [2, 2, undefined, undefined]);
  assert.match(diskLine(ok), /^disk at start: 2 MiB written and synced in \d+ ms \(\d+ MiB\/s, slowest sync \d+ ms\)$/);
  assert.deepEqual(readdirSync(dir), [], "nothing left behind");
  // One MiB synced, then a sync that never ends.
  let syncs = 0;
  const stuck = async () => ({ appendFile: async () => {}, sync: () => (syncs++ ? new Promise(() => {}) : Promise.resolve()), close: async () => {} });
  const stalled = await diskCheck(dir, { mib: 4, budgetMs: 50, openFile: stuck });
  assert.deepEqual([stalled.mib, stalled.of, stalled.stalled], [1, 4, true]);
  assert.match(diskLine(stalled), /STALLED, 1 of 4 MiB .* suspect this machine before a plugin/);
  const none = await diskCheck(join(dir, "gone"));
  assert.match(diskLine(none), /could not be checked: ENOENT/);
  const md = renderMarkdown({ results: [], environment: { disk: stalled }, totals: { by_status: {}, by_severity: {} }, os: "linux", tier: "1", run_id: "r", started_at: "t", ms: 0, concurrency: 1 });
  assert.match(md, /\| Disk \| disk at start: STALLED/);
});

test("a run says its disk's speed before its hub starts, so a run that gets no further has said it", async (t) => {
  const dir = mkdtempSync(join(realpathSync(tmpdir()), "pill-matrix-start-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  for (const bin of ["pill-hub", "pill-node", ...builtInHelpers()]) writeFileSync(join(dir, bin), "#!/bin/sh\nexit 1\n", { mode: 0o755 });
  const lines = [];
  t.mock.method(console, "error", (line) => lines.push(String(line)));
  await assert.rejects(main(["--only", "github", "--bin-dir", dir]));
  assert.ok(lines.some((l) => l.startsWith("[matrix] disk at start: ")), lines.join("\n"));
});

test("prowler is never asked its --version, which goes online; a prowler that hangs is still an exec_hang", async (t) => {
  const root = mkdtempSync(join(realpathSync(tmpdir()), "pill-matrix-prowler-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const bin = join(root, "integrations", "bin");
  const log = join(root, "asked");
  mkdirSync(bin, { recursive: true });
  const put = (name, body) => writeFileSync(join(bin, name), `#!/bin/sh\necho "$*" >>"${log}"\n${body}\n`, { mode: 0o755 });
  const probe = (program, timeoutMs) => versionProbe({ program, nodeData: root, more: [], env: { PATH: process.env.PATH }, home: root, timeoutMs });
  put("prowler", 'echo "usage: prowler"');
  const ok = await probe("prowler");
  assert.deepEqual([ok.ok, ok.args], [true, ["--help"]]);
  put("other", 'echo "other 1.0"');
  assert.deepEqual((await probe("other")).args, ["--version"]);
  assert.deepEqual(readFileSync(log, "utf8").trim().split("\n"), ["--help", "--version"]);
  put("prowler", 'echo "usage: prowler"; exec sleep 30');
  const hung = await probe("prowler", 300);
  assert.equal(hung.cause, "hang");
  const m = loadCatalog(join(PILL_ROOT, "plugins", "integrations")).find((m) => m.id === "prowler");
  assert.equal(m.program, "prowler");
  assert.deepEqual(gateBreaches([{ id: "prowler", ...verdict(m, { steps: { install: { ok: true }, version: hung } }) }]).map((b) => b.kind), ["exec_hang"]);
});

test("Telegram is tried as a hub offers it: its sign-in in the app where the hub has it, else a pasted session", () => {
  const manifest = (id) => JSON.parse(readFileSync(join(PILL_ROOT, "plugins/integrations", id, "pill-plugin.json"), "utf8"));
  const raw = manifest("telegram");
  const on = describe("telegram", raw);
  assert.deepEqual([on.provider, on.flow, on.providers.map((w) => w.id), on.secrets, on.fields], ["telegram_login", "qr_code", ["telegram_login", "session_string"], [], []]);
  assert.deepEqual(describe("telegram", raw, trackOf("stable").features), on, "Stable offers it too");
  const m = describe("telegram", raw, []);
  assert.deepEqual([m.provider, m.flow, m.providers, m.secrets.map((s) => s.name), m.fields.map((f) => f.required)], [null, "api_key_guided", [], ["api_hash", "session_string"], [true]]);
  assert.equal(m.raw, raw, "the manifest itself is read whole");
  assert.equal(offeredAuth(raw.auth), raw.auth);
  // The hubs are put on the track by its own switch: nothing is named to them.
  assert.deepEqual([trackOf().env, trackOf("stable").env], [{ PILL_HUB_REDPILL: "1" }, {}]);
  assert.deepEqual([parseArgs([]).track, parseArgs(["--track", "stable"]).track], ["redpill", "stable"]);
  assert.throws(() => trackOf("beta"), /redpill or stable/);
  // Each track's list is the hub's own table's, whole, as the app's tests read it.
  const ids = (...stages) => saidAt(...stages).map((f) => f.slice("feat:".length));
  assert.deepEqual([trackOf("redpill").features, trackOf("stable").features], [ids("Redpill", "Stable"), ids("Stable")]);
  // No other integration's ways are touched.
  const aws = manifest("aws");
  assert.equal(offeredAuth(aws.auth), aws.auth);
  assert.equal(describe("aws", aws).provider, aws.auth.providers[0].id);
});

test("Tier 2: a page owes its Connect wherever a machine can keep it, and the note only where none can", () => {
  const [linux, mac] = [{ linux: true }, { linux: false }];
  const child = (parent) => ({ linux: false, under: { id: "p", name: "P", linux: parent } });
  assert.equal(owedOn(linux, "linux"), "connect");
  assert.equal(owedOn(mac, "linux"), "note", "macOS only, with no Mac");
  assert.equal(owedOn(mac, "macos"), "connect", "macOS only, with one");
  assert.equal(owedOn(child(true), "linux"), "connect", "its page is its parent's, which Linux runs");
  assert.equal(owedOn(child(false), "linux"), "note");
  assert.equal(owedOn(child(true), "macos"), "connect");
  for (const phase of ["linux", "macos"]) for (const m of [linux, mac, child(true)]) assert.equal(owedOn(m, phase, true), "", "connected already: neither");
  // Every shipped one, so a page a machine can keep is never let off with the note.
  for (const m of manifests()) {
    assert.equal(owedOn(m, "macos"), "connect", m.id);
    assert.equal(owedOn(m, "linux"), m.linux || m.under?.linux ? "connect" : "note", m.id);
  }
});

test("Tier 2: what a page owes reaches its wait: the early note is no answer where Connect is owed", async () => {
  // The note at once, Connect at the third look.
  const page = () => {
    let looks = 0;
    const document = { querySelector: (q) => (q === (looks >= 3 ? ".us-page .um-int-connect" : ".us-page .um-int-stuck") ? {} : null) };
    return {
      until: async (x) => {
        for (let i = 0; i < 5; i++) {
          looks++;
          const v = new Function("document", `return ${x}`)(document);
          if (v) return v;
        }
        throw new Error("not in time");
      },
      looks: () => looks,
    };
  };
  const [owed, none] = [page(), page()];
  const got = await offerDrawn(owed, owedOn({ linux: true }, "linux"));
  assert.deepEqual([got.drawn, got.noted, owed.looks()], [true, true, 3]);
  const note = await offerDrawn(none, owedOn({ linux: false }, "linux"));
  assert.deepEqual([note.drawn, note.noted, none.looks()], [true, false, 1]);
});

test("Tier 2: a Connect drawn late, or after the note that no machine is connected, is timed and noted once", () => {
  const rec = () => ({ checks: {}, ux: [], findings: [] });
  const prompt = rec();
  offerTimed(prompt, { drawn: true, ms: 300, noted: false }, "opened");
  offerTimed(prompt, { drawn: true, ms: OFFER_SLOW_MS, noted: false }, "opened");
  assert.deepEqual([prompt.checks.offerMs, prompt.ux], [OFFER_SLOW_MS, []], "timed, nothing to say");
  const noted = rec();
  offerTimed(noted, { drawn: true, ms: 2_200, noted: true }, "opened");
  assert.deepEqual(noted.ux.map((u) => [u.code, u.what]), [["connect-late", "opened, its page first said no machine that can keep it is connected, then drew Connect, 2200ms in"]], "however soon");
  // One UX note a record: a wait the page's note stood in before one that was only slow, in either order; then the longer.
  const said = (...waits) => {
    const r = rec();
    for (const [ms, stood, when] of waits) offerTimed(r, { drawn: true, ms, noted: stood }, when);
    assert.equal(r.checks.offerMs, Math.max(...waits.map(([ms]) => ms)), "the longest wait, whichever is said");
    return r.ux.map((u) => u.what);
  };
  const slow = [OFFER_SLOW_MS + 1, false, "after esc"];
  const first = (when, ms) => [`${when}, its page first said no machine that can keep it is connected, then drew Connect, ${ms}ms in`];
  assert.deepEqual(said([2_200, true, "opened"], slow), first("opened", 2_200));
  assert.deepEqual(said(slow, [2_200, true, "opened"]), first("opened", 2_200));
  assert.deepEqual(said([2_200, true, "opened"], [900, true, "after x"]), first("opened", 2_200));
  assert.deepEqual(said([900, true, "after x"], slow, [2_200, true, "opened"]), first("opened", 2_200));
  assert.deepEqual(said(slow, [OFFER_SLOW_MS + 9, false, "after x"]), [`after x, its page was slow to draw Connect, ${OFFER_SLOW_MS + 9}ms in`]);
  assert.deepEqual(said([OFFER_SLOW_MS + 9, false, "after x"], slow), [`after x, its page was slow to draw Connect, ${OFFER_SLOW_MS + 9}ms in`]);
  // Never drawn: the finding says it, no note beside it.
  const never = rec();
  offerTimed(never, { drawn: false, ms: 20_050, noted: true }, "opened");
  assert.deepEqual([never.checks.offerMs, never.ux], [20_050, []]);
  // Said in the report, and no finding.
  const md = markdown({ cells: [], records: [{ id: "aws", kind: "keys", cell: "phone-dark", phase: "linux", ...noted }], all: [] });
  assert.match(md, /P1: 0 · P2: 0 · UX notes: 1/);
  assert.match(md, /- \*\*connect-late\*\* \(1\)\n {2}- aws@phone-dark: opened, /);
});

test("Tier 2: after a close, the note is no answer where Connect is owed", () => {
  const stuck = "AWS needs a machine that is connected. None is.";
  const connectBtn = { label: "Connect", disabled: false };
  assert.equal(offerLost({ connectBtn, stuck: "" }, "connect"), "");
  assert.equal(offerLost({ connectBtn: null, stuck }, "connect"), `after the close its page offers no Connect: "${stuck}"`);
  assert.equal(offerLost({ connectBtn: null, stuck: "" }, "connect"), "after the close its page offers no Connect");
  assert.equal(offerLost({ connectBtn: null, stuck }, "note"), "", "none can keep it: the note is right");
  assert.equal(offerLost({ connectBtn: null, stuck: "" }, "note"), "after the close its page offers no Connect");
});

const [NOTE, CONNECT] = ["um-int-stuck", "um-int-connect"];
const AWS = { id: "aws", name: "AWS", kind: "keys", flow: "api_key_guided", os: ["linux", "macos"], linux: true };
const MAC = { ...AWS, id: "notes", name: "Notes", os: ["macos"], linux: false };

/**
 * One cell on a clock of its own, no sheet open: `drawn` is what its page shows, `[ms, class]` each (what stands is the
 * last one due), its rows are the hub's until `rowsGo`, and `stop` ends the run at the first expression it is true of.
 */
function cellOf(t, drawn, { m = AWS, phase = "linux", rowsGo = 0, stop = () => false } = {}) {
  let now = 0;
  t.mock.method(Date, "now", () => now);
  t.mock.method(globalThis, "setTimeout", (f, ms) => {
    now += ms;
    queueMicrotask(f);
  });
  const stands = () => drawn.filter(([at]) => now >= at).at(-1)?.[1] ?? "";
  const document = { querySelector: (q) => (q === ".us-page #us-t" ? { textContent: m.name } : q === `.us-page .${stands()}` ? {} : null), querySelectorAll: () => [] };
  const run = async (x) => {
    if (stop(x)) throw new Error("stopped here");
    if (x === INSPECT) return { connectBtn: stands() === CONNECT ? { label: "Connect", disabled: false } : null, stuck: stands() === NOTE ? "None is." : "", pageWords: "", pageActs: ["Add a machine"], faults: [], ux: [] };
    return new Function("document", "__pill", `return ${x}`)(document, { go: () => {} });
  };
  const until = async (x, ms) => {
    for (const end = now + ms; now <= end; now += 50) {
      const v = await run(x);
      if (v) return v;
    }
    throw new Error("not in time");
  };
  const rows = (kind) => (kind === "integration_connection" && now < rowsGo ? [{ id: "con_1", integration_id: m.id }] : []);
  const opts = { reps: new Set(), real: new Set(), closes: "one", errors: "none", index: () => 0 };
  const ctx = { app: { run, until, send: async () => {} }, rows, opts, baseline: { conns: [] }, tag: CELLS[0], shotsDir: "", reopen: async () => {} };
  const rec = { id: m.id, phase, checks: {}, findings: [], ux: [], errors: [], shots: [] };
  return { ctx, rec, m, phase };
}

test("Tier 2: what a page owes is asked for as it is opened, after a close and before a refusal", async (t) => {
  // The note, then Connect: read as an answer anywhere but where Connect is owed.
  const flash = [[0, NOTE], [2_000, CONNECT]];
  const late = (rec) => rec.ux.filter((u) => u.code === "connect-late").map((u) => u.what.split(",")[0]);
  const stub = (mode) => (x) => x.includes(`"mode":"${mode}"`);
  // `sweepOne`: up to its first Connect press, whose stub is the second it sets.
  let stubs = 0;
  const swept = cellOf(t, flash, { stop: (x) => stub("hang")(x) && ++stubs > 1 });
  assert.deepEqual(late(await sweepOne(swept.ctx, swept.m, { phase: "linux", expectOffer: true })), ["opened"]);
  const closed = cellOf(t, flash);
  await closeAndCheck(closed.ctx, closed.rec, closed.m, "x");
  assert.deepEqual([late(closed.rec), closed.rec.findings], [["after x"], []]);
  const refused = cellOf(t, flash, { stop: stub("fail") });
  await assert.rejects(errorPass(refused.ctx, refused.rec, refused.m, { tag: "raw", reason: "no", leak: /no/ }), /stopped here/);
  assert.deepEqual(late(refused.rec), ["opened"]);
  // Where no machine can keep it, the note is what is owed: nothing waited for, nothing said.
  const none = cellOf(t, [[0, NOTE]], { m: MAC });
  const rec = await sweepOne(none.ctx, none.m, { phase: "linux", expectOffer: false });
  assert.deepEqual([rec.findings, rec.ux], [[], []]);
  assert.ok(rec.ms < 1_000, `${rec.ms}`);
  const shut = cellOf(t, [[0, NOTE]], { m: MAC });
  await closeAndCheck(shut.ctx, shut.rec, shut.m, "x");
  assert.deepEqual([shut.rec.findings, shut.rec.ux, shut.rec.checks], [[], [], {}]);
});

test("Tier 2: after a close, Connect is timed from when the sheet was gone, not from when its rows were", async (t) => {
  const close = async (drawn, rowsGo) => {
    const { ctx, rec, m } = cellOf(t, drawn, { rowsGo });
    await closeAndCheck(ctx, rec, m, "x");
    return { ms: rec.checks.offerMs, ux: rec.ux.map((u) => u.what), codes: rec.findings.map((f) => f.code) };
  };
  // Rows gone at 3 s, Connect at 4.5 s: 4.5 s to the member, not 1.5 s.
  assert.deepEqual(await close([[4_500, CONNECT]], 3_000), { ms: 4_500, ux: ["after x, its page was slow to draw Connect, 4500ms in"], codes: [] });
  // A note that came and went while the rows were waited for is still said.
  assert.deepEqual(await close([[500, NOTE], [1_500, ""], [3_500, CONNECT]], 3_000), { ms: 3_500, ux: ["after x, its page first said no machine that can keep it is connected, then drew Connect, 3500ms in"], codes: [] });
  // A Connect that stood while slow rows went was never late; one that went away again is timed to when it was back.
  assert.deepEqual(await close([[0, CONNECT]], 6_000), { ms: 0, ux: [], codes: [] });
  assert.deepEqual(await close([[0, CONNECT], [1_000, ""], [5_000, CONNECT]], 3_000), { ms: 5_000, ux: ["after x, its page was slow to draw Connect, 5000ms in"], codes: [] });
  // Rows that never go are taken back by hand after 8 s, and the page is timed from there: the phantom is the finding.
  assert.deepEqual(await close([[8_300, CONNECT]], Infinity), { ms: 300, ux: [], codes: ["phantom-row"] });
});

test("Tier 2: an overflow is named by what its element is, however it stands", () => {
  assert.equal(namedBy("um-int-chips"), "um-int-chips");
  for (const now of ["open", "active", "focus", "focused", "hover", "selected", "checked", "disabled", "loading", "busy", "is-open", "has-value"]) {
    assert.equal(namedBy(`um-int-chips ${now}`), "um-int-chips", now);
    assert.equal(namedBy(`${now}  um-int-chips\n`), "um-int-chips", now);
  }
  assert.equal(namedBy("um-int-qr-wait um-int-qr-later"), namedBy("um-int-qr-wait"), "a phone's wait, before its QR and after");
  // What a kind of element is stays, and so does a name that only holds one of those words.
  for (const c of ["u-btn pri", "u-note fault", "u-panel u-on-panel", "um-int-say um-int-now", "um-int-setup-on", "um-int-in-place", "u-toggle"]) assert.equal(namedBy(c), c);
  assert.notEqual(namedBy("um-int-chips open"), namedBy("u-btn pri"));
  for (const none of [null, undefined, "", "  ", "open is-busy"]) assert.equal(namedBy(none), "");
});

test("Tier 2: a read sheet names the first element that sticks out of it", () => {
  // A 390px screen, its sheet as wide, and in the sheet's body one element 492px wide.
  const box = (more) => ({ innerText: "", childNodes: [], style: {}, parentElement: null, getClientRects: () => [1], getBoundingClientRect: () => ({ left: 0, right: 390, top: 0, bottom: 800, width: 390, height: 800 }), getAttribute: () => null, closest: () => null, querySelector: () => null, querySelectorAll: () => [], ...more });
  const faults = (cls) => {
    const body = box({ scrollWidth: 390, clientWidth: 390 });
    const wide = box({ innerText: "x", tagName: "DIV", parentElement: body, getBoundingClientRect: () => ({ left: 16, right: 492 }), getAttribute: (a) => (a === "class" ? cls : null) });
    const sheet = box({ querySelector: (q) => (q === ".u-sheet-b" ? body : null), querySelectorAll: (q) => (q === ".u-sheet-b *" ? [wide] : []) });
    const document = { body, documentElement: { scrollWidth: 390 }, querySelector: () => null, querySelectorAll: (q) => (q === ".u-sheet" ? [sheet] : []) };
    const styleOf = () => ({ visibility: "visible", position: "static", overflowX: "visible", display: "block" });
    return new Function("document", "getComputedStyle", "matchMedia", "innerWidth", "innerHeight", `return ${INSPECT}`)(document, styleOf, () => ({ matches: false }), 390, 800).faults;
  };
  const [plain] = faults("um-int-chips");
  assert.deepEqual([plain.code, plain.first], ["content-overflow", "um-int-chips"]);
  assert.match(plain.what, /^1 element\(s\) stick out of the sheet, first: um-int-chips 'x'$/);
  assert.equal(faults("um-int-chips is-open")[0].first, "um-int-chips", "one element, one overflow");
  assert.equal(faults("u-btn pri")[0].first, "u-btn pri");
  for (const none of [null, "open"]) assert.equal(faults(none)[0].first, "div");
});

test("Tier 2: overflows of two elements are two lines in the report and two findings of a record", () => {
  const wide = (first, n) => ({ sev: "P2", code: "content-overflow", what: `${n} element(s) stick out of the sheet, first: ${first} 'x'`, first });
  const rec = (cell, ...faults) => {
    const r = { id: "aws", kind: "keys", cell, phase: "linux", checks: {}, findings: [], ux: [] };
    for (const [state, f] of faults) addFaults(r, { faults: [f] }, state);
    return r;
  };
  const lines = (records) => markdown({ cells: [], records, all: [] }).split("\n").filter((l) => l.startsWith("  - `aws`"));
  const [chips, button] = ["um-int-chips", "u-btn pri"];
  const two = lines([rec(CELLS[0], ["idle", wide(chips, 2)]), rec(CELLS[1], ["idle", wide(button, 1)]), rec(CELLS[2], ["idle", wide(chips, 3)])]);
  assert.deepEqual(two, [
    `  - \`aws\` (keys) [idle] 2 element(s) stick out of the sheet, first: ${chips} 'x' (${CELLS[0]}; measured 2 ways, all in the JSON) — ${CELLS[0]}, ${CELLS[2]}`,
    `  - \`aws\` (keys) [idle] 1 element(s) stick out of the sheet, first: ${button} 'x' — ${CELLS[1]}`,
  ]);
  // In one record: the button's, found later, is not lost behind the chips'; the chips' own is kept once.
  const one = rec(CELLS[0], ["idle", wide(chips, 2)], ["challenge", wide(chips, 5)], ["challenge", wide(button, 1)]);
  assert.deepEqual(one.findings.map((f) => [f.first, f.state]), [[chips, "idle"], [button, "challenge"]]);
});

test("Tier 2: only a box that cuts off on purpose hides an overflow; what any other cuts off is lost, and said", () => {
  const sheet = { left: 0, right: 390 };
  const seen = (style, is = "", at = [16, 492]) => {
    const body = { parentElement: null };
    const box = { parentElement: body, style: { overflowX: "hidden", ...style }, matches: (q) => q.split(", ").includes(is), getBoundingClientRect: () => ({ left: 16, right: 374 }) };
    const e = { parentElement: box, style: {}, getBoundingClientRect: () => ({ left: at[0], right: at[1] }) };
    return sticksOut(e, sheet, body, CUTS, (n) => ({ position: "static", overflowX: "visible", display: "block", transform: "none", textOverflow: "clip", ...n.style }));
  };
  assert.equal(seen({}), true, "Review 1's case: 16..492 in a 16..374 box");
  assert.equal(seen({ overflowX: "clip" }), true);
  assert.equal(seen({}, "", [-90, 200]), true, "past the start edge");
  assert.equal(seen({ textOverflow: "ellipsis" }), false, "shortened text");
  assert.equal(seen({ textOverflow: "ellipsis", overflowX: "visible" }), true, "an ellipsis shortens nothing in a box that cuts nothing off");
  for (const is of CUTS.split(", ")) assert.equal(seen({}, is), false, is);
  assert.equal(seen({}, "", [16, 374]), false, "inside the sheet");
  // The app's own names, still boxes that cut off: renamed there alone, each would be a false overflow.
  const css = readFileSync(join(PILL_ROOT, "client/app/src/design/unified.css"), "utf8");
  for (const c of ["u-setup-bar", "u-sr"]) assert.match(css, new RegExp(`^\\.${c} \\{[^}]*overflow: hidden`, "m"), c);
});
