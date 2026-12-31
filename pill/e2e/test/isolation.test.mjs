import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { ATTRIBUTED_PILL_SKIP_DIRS, attributable, createIsolationGuard, markerPattern, realHarnessDirs, snapshot } from "../lib/isolation.mjs";
import { assertNotProtected, createSandbox } from "../lib/sandbox.mjs";

function fakeHome() {
  const home = mkdtempSync(join(tmpdir(), "pill-e2e-fakehome-"));
  for (const d of [".claude/projects", ".codex", ".gemini", ".config/opencode", ".config/muse"]) mkdirSync(join(home, d), { recursive: true });
  writeFileSync(join(home, ".claude/settings.json"), "{}");
  writeFileSync(join(home, ".codex/config.toml"), "");
  return home;
}

test("an untouched home passes", () => {
  const home = fakeHome();
  const g = createIsolationGuard({ dirs: realHarnessDirs(home), mode: "strict" });
  g.start();
  const proof = g.finish();
  assert.equal(proof.pass, true);
  assert.equal(proof.violations.length, 0);
  assert.equal(Object.keys(proof.dirs).length, 10, "the nine homes and Pi's");
  rmSync(home, { recursive: true, force: true });
});

test("strict: a file created in a harness home fails the guard", () => {
  const home = fakeHome();
  const g = createIsolationGuard({ dirs: realHarnessDirs(home), mode: "strict" });
  g.start();
  writeFileSync(join(home, ".gemini/oauth_creds.json"), "{}");
  const proof = g.finish();
  assert.equal(proof.pass, false);
  assert.ok(proof.violations.some((v) => v.change === "created" && v.path.endsWith("oauth_creds.json")));
  rmSync(home, { recursive: true, force: true });
});

test("strict: a file changed or removed fails the guard", () => {
  const home = fakeHome();
  const g = createIsolationGuard({ dirs: realHarnessDirs(home), mode: "strict" });
  g.start();
  const later = new Date(Date.now() + 5000);
  utimesSync(join(home, ".claude/settings.json"), later, later);
  rmSync(join(home, ".codex/config.toml"));
  const proof = g.finish();
  assert.equal(proof.pass, false);
  assert.ok(proof.violations.some((v) => v.change === "modified" && v.path.endsWith("settings.json")));
  assert.ok(proof.violations.some((v) => v.change === "removed" && v.path.endsWith("config.toml")));
  rmSync(home, { recursive: true, force: true });
});

test("a harness home that did not exist and was created is caught", () => {
  const home = mkdtempSync(join(tmpdir(), "pill-e2e-empty-home-"));
  const g = createIsolationGuard({ dirs: realHarnessDirs(home), mode: "strict" });
  g.start();
  mkdirSync(join(home, ".config/muse"), { recursive: true });
  const proof = g.finish();
  assert.equal(proof.pass, false);
  assert.ok(proof.violations.some((v) => v.path.endsWith(".config/muse")));
  rmSync(home, { recursive: true, force: true });
});

test("attributed: other processes' writes are noise, the run's own are violations", () => {
  const home = fakeHome();
  const marker = "pill-e2e-AbC123";
  const g = createIsolationGuard({ dirs: realHarnessDirs(home), mode: "attributed", markers: [marker] });
  g.start();
  writeFileSync(join(home, ".claude/projects/someone-else.jsonl"), "another agent's session\n");
  const quiet = g.finish();
  assert.equal(quiet.pass, true);
  assert.equal(quiet.noise, 1);
  mkdirSync(join(home, `.claude/projects/-private-tmp-${marker}`), { recursive: true });
  writeFileSync(join(home, ".codex/history.jsonl"), `cwd /tmp/${marker}/node-data\n`);
  const loud = g.finish();
  assert.equal(loud.pass, false);
  assert.ok(loud.violations.some((v) => v.path.includes(marker)));
  assert.ok(loud.violations.some((v) => v.path.endsWith("history.jsonl")));
  rmSync(home, { recursive: true, force: true });
});

test("the sandbox refuses to live inside a protected folder, and its env hides PILL_* and the real home", () => {
  const home = fakeHome();
  assert.throws(() => assertNotProtected(join(home, ".claude/x"), home), /must never touch/);
  assert.throws(() => assertNotProtected(join(home, ".local/share/pill"), home), /must never touch/);
  process.env.PILL_HUB_DATA = "/should/not/leak";
  const sb = createSandbox({ home });
  const env = sb.env();
  delete process.env.PILL_HUB_DATA;
  assert.equal(env.PILL_HUB_DATA, undefined);
  assert.equal(env.HOME, sb.home);
  assert.equal(env.PILL_NODE_REAL_HOME, sb.home);
  assert.ok(env.TMPDIR.startsWith(sb.root));
  assert.ok(sb.cleanup());
  rmSync(home, { recursive: true, force: true });
});

test("the guard watches ~/.claude.json, ~/.pill, ~/.local/share/pill and Application Support/pill.dev too", () => {
  const home = fakeHome();
  const dirs = realHarnessDirs(home);
  for (const p of [".claude.json", ".pill", ".local/share/pill", "Library/Application Support/pill.dev"]) assert.ok(dirs.includes(join(home, p)), p);
  writeFileSync(join(home, ".claude.json"), "{}");
  const g = createIsolationGuard({ dirs, mode: "strict" });
  g.start();
  writeFileSync(join(home, ".claude.json"), '{"changed":true}');
  mkdirSync(join(home, ".pill"), { recursive: true });
  const proof = g.finish();
  assert.ok(proof.violations.some((v) => v.path.endsWith(".claude.json")));
  assert.ok(proof.violations.some((v) => v.path.endsWith(".pill")));
  rmSync(home, { recursive: true, force: true });
});

test("attributed: a credential or config file changed fails even without the run's marker", () => {
  const home = fakeHome();
  const g = createIsolationGuard({ dirs: realHarnessDirs(home), mode: "attributed", markers: ["pill-e2e-ZZ9"] });
  g.start();
  writeFileSync(join(home, ".codex/auth.json"), '{"token":"someone"}');
  writeFileSync(join(home, ".claude/projects/session.jsonl"), "another agent\n");
  const proof = g.finish();
  assert.equal(proof.pass, false);
  assert.ok(proof.violations.some((v) => v.path.endsWith("auth.json")));
  assert.ok(!proof.violations.some((v) => v.path.endsWith("session.jsonl")), "an ordinary file without the marker is noise");
  rmSync(home, { recursive: true, force: true });
});

/** A fake home with a live host pill-node's runtime under ~/.pill/node. */
function fakePillHome() {
  const home = fakeHome();
  for (const d of ["node/threads/thr_1", "node/ephemeral/ask_memory_1/home/.gemini/antigravity-acp", "node/engine/profiles/local/journals", "node/homes/acct_1/.claude"]) mkdirSync(join(home, ".pill", d), { recursive: true });
  writeFileSync(join(home, ".pill/node/release-trust.json"), "{}");
  return home;
}

/** The live node's runtime writes, none naming the run (PB-4.0's 252/252 false violations). */
function writeNodeNoise(home) {
  writeFileSync(join(home, ".pill/node/ephemeral/ask_memory_1/home/.gemini/antigravity-acp/settings.json"), '{"theme":"x"}');
  writeFileSync(join(home, ".pill/node/engine/profiles/local/journals/x.jsonl"), "{}\n");
  writeFileSync(join(home, ".pill/node/threads/thr_1/file"), "turn\n");
}

test("attributed: a live pill-node's runtime folders under ~/.pill are skipped, not judged (PB-4.0)", () => {
  const home = fakePillHome();
  try {
    const g = createIsolationGuard({ dirs: realHarnessDirs(home), mode: "attributed", markers: ["hivebench-RUN1"] });
    g.start();
    writeNodeNoise(home);
    const proof = g.finish();
    assert.equal(proof.pass, true, JSON.stringify(proof.violations));
    assert.equal(proof.violations.length, 0);
    assert.equal(proof.noise, 0, "skipped folders are neither violations nor noise");
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("attributed: the rest of ~/.pill and the other homes stay guarded (PB-4.0)", () => {
  const home = fakePillHome();
  try {
    const marker = "hivebench-RUN2";
    const g = createIsolationGuard({ dirs: realHarnessDirs(home), mode: "attributed", markers: [marker] });
    g.start();
    writeNodeNoise(home);
    writeFileSync(join(home, ".pill/node/homes/acct_1/.claude/settings.json"), "{}");
    writeFileSync(join(home, ".claude/settings.json"), '{"changed":true}');
    writeFileSync(join(home, ".pill/node/release-trust.json"), `{"by":"/tmp/${marker}"}`);
    writeFileSync(join(home, ".pill/other"), `/tmp/${marker}\n`);
    const proof = g.finish();
    assert.equal(proof.pass, false);
    const hit = (end) => proof.violations.some((v) => v.path.endsWith(end));
    assert.ok(hit(".pill/node/homes/acct_1/.claude/settings.json"), "a credential file in node/homes");
    assert.ok(hit(".claude/settings.json"), "the person's own settings");
    assert.ok(hit(".pill/node/release-trust.json"), "an attributable write to release-trust.json");
    assert.ok(hit(".pill/other"), "an attributable write elsewhere in ~/.pill");
    assert.ok(!proof.violations.some((v) => /node\/(ephemeral|engine|threads)\//.test(v.path)), "the live node's runtime is skipped");
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("strict: writes inside ~/.pill/node/ephemeral, engine and threads still fail (PB-4.0)", () => {
  const home = fakePillHome();
  try {
    const g = createIsolationGuard({ dirs: realHarnessDirs(home), mode: "strict" });
    g.start();
    writeNodeNoise(home);
    const proof = g.finish();
    assert.equal(proof.pass, false);
    for (const end of ["antigravity-acp/settings.json", "journals/x.jsonl", "thr_1/file"]) assert.ok(proof.violations.some((v) => v.path.endsWith(end)), end);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("snapshot: `skip` drops an entry before it is listed or walked, and only under the folder it names", () => {
  const home = fakePillHome();
  try {
    const pill = join(home, ".pill");
    const skip = (dir, rel) => dir === pill && ATTRIBUTED_PILL_SKIP_DIRS.has(rel);
    const snap = snapshot([pill, join(home, ".claude")], { skip });
    const rels = Object.keys(snap.dirs[pill].entries);
    assert.ok(rels.includes("node") && rels.includes("node/homes") && rels.includes("node/release-trust.json"));
    assert.ok(!rels.some((r) => /^node\/(threads|ephemeral|engine)(\/|$)/.test(r)), rels.join(","));
    assert.ok(rels.length < Object.keys(snapshot([pill]).dirs[pill].entries).length);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("addMarkers: a marker registered after start() attributes a write at finish()", () => {
  const home = fakeHome();
  try {
    const g = createIsolationGuard({ dirs: realHarnessDirs(home), mode: "attributed", markers: ["hivebench-M1"] });
    g.start();
    writeFileSync(join(home, ".codex/history.jsonl"), "cwd /tmp/hivebench-M2/work\n");
    assert.equal(g.finish().pass, true, "unknown marker: noise");
    g.addMarkers(["hivebench-M2", null, "hivebench-M1"]);
    assert.deepEqual(g.markers, ["hivebench-M1", "hivebench-M2"], "deduplicated, empties dropped");
    const proof = g.finish();
    assert.equal(proof.pass, false);
    assert.ok(proof.violations.some((v) => v.path.endsWith("history.jsonl")));
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("addMarkers: one marker, a list, or nothing (PB-4.0 R1 nit)", () => {
  const g = createIsolationGuard({ dirs: [], mode: "attributed", markers: ["a"] });
  g.addMarkers("b");
  g.addMarkers(undefined);
  g.addMarkers(null);
  g.addMarkers();
  g.addMarkers(["c", "", null, "a"]);
  assert.deepEqual(g.markers, ["a", "b", "c"]);
});

test("markerPattern: one escaped alternation, each marker matched literally; no marker attributes nothing (PB-4.0 R1 M1)", () => {
  assert.equal(markerPattern([]), null);
  assert.equal(markerPattern([null, "", undefined]), null);
  const p = markerPattern(new Set(["/tmp/hb.run(1)+[x]", "hivebench-*?", "a|b", "^$\\"]));
  assert.ok(p instanceof RegExp);
  for (const m of ["/tmp/hb.run(1)+[x]", "hivebench-*?", "a|b", "^$\\"]) assert.ok(p.test(`pre ${m} post`), `literal: ${m}`);
  for (const miss of ["/tmp/hbXrun1x", "hivebench-", "a", "b", "", "^$"]) assert.equal(p.test(miss), false, `no regex meaning leaks: ${JSON.stringify(miss)}`);
  // attributable: a compiled pattern, a plain list, or null all answer alike.
  const home = mkdtempSync(join(tmpdir(), "pill-e2e-marker-"));
  try {
    const f = join(home, "history.jsonl");
    writeFileSync(f, "cwd /tmp/hivebench-*?/work\n");
    const change = { path: f, type: "file" };
    assert.equal(attributable(change, p), true, "found in the text");
    assert.equal(attributable(change, ["hivebench-*?"]), true, "a plain list still works");
    assert.equal(attributable(change, ["hivebench-x"]), false);
    assert.equal(attributable(change, null), false);
    assert.equal(attributable(change, []), false);
    assert.equal(attributable({ path: join(home, "a|b", "x"), type: "dir" }, p), true, "found in the path, no read");
    assert.equal(attributable({ path: join(home, "nothing"), type: "dir" }, p), false);
  } finally {
    rmSync(home, { recursive: true, force: true });
  }
});

test("a home listed only in part is named, whichever listing was cut short", () => {
  const home = fakeHome();
  const dirs = realHarnessDirs(home);
  const proof = (change) => {
    const g = createIsolationGuard({ dirs, mode: "strict", maxEntries: 2 });
    g.start();
    change();
    return g.finish().truncated;
  };
  const claude = join(home, ".claude");
  assert.deepEqual(proof(() => {}), []);
  assert.deepEqual(proof(() => writeFileSync(join(claude, "a"), "")), [claude], "past the most after the run");
  assert.deepEqual(proof(() => rmSync(join(claude, "a"))), [claude], "past the most before it");
  rmSync(home, { recursive: true, force: true });
});
