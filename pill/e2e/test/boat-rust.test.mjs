// pill/scripts/boat-rust-tools.sh and pill/scripts/boat-rust-env.sh, which
// set up the Rust tools and environment inside a sandbox (home-rust's VM,
// pill-deploy's builds, Pill's own job_start sandboxes), with no sandbox and
// no network. The out-of-band boat CLI wrapper pill/scripts/boat-rust is
// retired (Pill's job_start and pill/scripts/home-rust build instead): it
// stays gone, and nothing under pill/ or crates/ calls the boat CLI (but for
// what quotes a call as data, and pill-sandbox-boat, the native plugin).
// boat-rust-tools.sh fails without rsync and carries on without mold.
// boat-rust-env.sh holds cargo's jobs to the memory (13 GiB for the first,
// 2.25 GiB for each more, one per CPU at most, the cgroup's limit when
// lower; less for PILL_CARGO_BUILD_MODE=check, and worked out again
// when sourced again), as offbox-verify.sh build does by sourcing it, and turns
// incremental compilation and (on Linux) test debug info off unless asked
// for, from sh, dash and bash under `set -eu` and pipefail, leaving none of
// its own variables behind. It turns sccache on by itself only with a
// bucket, its credentials (or
// SCCACHE_S3_NO_CREDENTIALS true, 1 or on) and sccache there, or with Pill's
// own R2 read keys (SCCACHE_R2_READ_*: only ever read), which reach sccache's
// server alone; leaves no SCCACHE_R2_* in the shell however it ends; uses a
// server that is up only if it caches where asked; leaves sccache off, saying
// so once, when its server will not start, and whatever is set under
// PILL_RELEASE_CLEAN=1; and leaves a RUSTC_WRAPPER of the caller's own to the
// caller. pill/scripts/ci/upload-sccache-r2.mjs, which alone writes to that
// bucket, sends nothing but cache entries and writes over none. Where sccache
// 0.21.0 and cargo are installed, real builds against a stand-in bucket
// (../lib/mock-s3.mjs) hold them to that, from the one's disk to the other's
// hits. On Linux it points the hub tests'
// scratch (PILL_TEST_SCRATCH_DIR) at a folder of its own in /dev/shm when
// that is a tmpfs, not noexec, with 1 GiB free, and never moves TMPDIR.
// Both stop before any work with under 5 GiB of disk free and warn under 20;
// boat-rust-env.sh warns outside pill/.

import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, test } from "node:test";
import { PILL_ROOT } from "../lib/install.mjs";
import { sign, upload } from "../../scripts/ci/upload-sccache-r2.mjs";

const TOOLS = join(PILL_ROOT, "scripts/boat-rust-tools.sh");
const ENV_SH = join(PILL_ROOT, "scripts/boat-rust-env.sh");
const dir = mkdtempSync(join(tmpdir(), "boat-rust-"));
after(() => rmSync(dir, { recursive: true, force: true }));

const which = (name) => spawnSync("sh", ["-c", `command -v ${name}`], { encoding: "utf8" }).stdout.trim();
const BASH = which("bash");

// --- The boat CLI wrapper is retired ---

// The repository (the folder above pill/): every file under pill/, crates/ and .github/ is read for a call into the boat CLI,
// but for what quotes one as data (a fixture, a test's sample) and pill-sandbox-boat, the native
// plugin that talks to boat.dev's API itself.
const REPO = join(PILL_ROOT, "..");
const SKIP_DIRS = new Set([".git", "node_modules", "target", "dist", ".webkit-qa-out"]);
const NOT_CALLS = new Set([
  "pill/crates/sandbox-boat",
  "crates/harness/tests/fixtures/fake-acp.sh",
  "pill/crates/record/src/store.rs",
  "pill/e2e/test/boat-rust.test.mjs",
]);
const BOAT_CALL = /(^|[\s;&|(`"'])("?\$\{?boat\}?"?|boat) (new|exec|push|files|forward|delete|snapshot|scp|list|extend)\b/m;

function repoFiles() {
  const files = [];
  const walk = (rel) => {
    for (const e of readdirSync(join(REPO, rel), { withFileTypes: true })) {
      const path = rel ? `${rel}/${e.name}` : e.name;
      if (NOT_CALLS.has(path)) continue;
      if (e.isDirectory()) {
        if (!SKIP_DIRS.has(e.name)) walk(path);
      } else if (e.isFile()) files.push(path);
    }
  };
  for (const top of ["pill", "crates", ".github"]) if (existsSync(join(REPO, top))) walk(top);
  return files;
}

test("pill/scripts/boat-rust is gone, and nothing in the repository calls the boat CLI", () => {
  assert.ok(!existsSync(join(PILL_ROOT, "scripts/boat-rust")), "pill/scripts/boat-rust");
  const files = repoFiles();
  assert.ok(files.includes("pill/scripts/pill-deploy") && files.includes("pill/client/app/test/webkit-qa/boat.sh"), "the walk reaches the scripts");
  const calling = [];
  for (const f of files) {
    const buf = readFileSync(join(REPO, f));
    if (buf.length > 4 * 1024 * 1024 || buf.includes(0)) continue; // binaries and large blobs: no shell in them
    const text = buf.toString("utf8");
    if (BOAT_CALL.test(text) || /\bPILL_BOAT_RUST\b|\$\{BOAT:-/.test(text)) calling.push(f);
  }
  assert.deepEqual(calling, [], "files that call the boat CLI");
});

// boat-rust-tools.sh on a Linux x86_64 box (a fake uname) with no passwordless
// sudo, so apt installs nothing. PATH holds only what is given here.
function tools({ withRsync, free, env = {} }) {
  const run = mkdtempSync(join(dir, "tools-"));
  const shims = join(run, "shims");
  const bin = join(run, ".local/bin");
  mkdirSync(shims);
  mkdirSync(bin, { recursive: true });
  const script = (path, body) => {
    writeFileSync(path, `#!/bin/sh\n${body}\n`);
    chmodSync(path, 0o755);
  };
  script(join(shims, "uname"), 'case "$1" in -s) echo Linux ;; -m) echo x86_64 ;; *) echo "Linux x86_64" ;; esac');
  script(join(shims, "sudo"), "exit 1");
  for (const tool of ["mkdir", "awk"]) symlinkSync(which(tool), join(shims, tool));
  if (withRsync) script(join(shims, "rsync"), 'echo "rsync  version 3.2.7  protocol version 31"');
  if (free !== undefined) script(join(shims, "df"), `echo "Filesystem 1024-blocks Used Available Capacity Mounted on"; echo "/dev/vda1 99 0 ${free} 0% /"`);
  // Already at the pinned versions, so nothing is downloaded.
  script(join(bin, "sccache"), 'echo "sccache 0.21.0"');
  script(join(bin, "cargo-nextest"), 'echo "cargo-nextest 0.9.152 (fake)"');
  return spawnSync(BASH, [TOOLS], { encoding: "utf8", env: { PATH: shims, HOME: run, ...env } });
}

test("boat-rust-tools.sh fails when rsync is still missing", () => {
  const r = tools({ withRsync: false });
  assert.equal(r.status, 1, r.stderr);
  assert.match(r.stderr, /rsync is missing and did not install/);
});

test("boat-rust-tools.sh carries on without mold", () => {
  const r = tools({ withRsync: true });
  assert.equal(r.status, 0, r.stderr);
  assert.match(r.stderr, /without mold, links stay on rustc's own linker/);
  assert.match(r.stdout, /rsync {2}version 3\.2\.7.*sccache 0\.21\.0.*cargo-nextest 0\.9\.152/);
});

test("boat-rust-tools.sh stops first thing with under 5 GiB of disk free, and warns under 20", () => {
  let r = tools({ withRsync: true, free: 5 * GiB - 1 });
  assert.equal(r.status, 1, r.stderr);
  assert.match(r.stderr, /^boat-rust-tools: 4 GiB free on this disk, under the 5 GiB a build needs: stopping .*\n$/, "and nothing after it");
  r = tools({ withRsync: true, free: 5 * GiB - 1, env: { PILL_PREFLIGHT: "0" } });
  assert.equal(r.status, 0, r.stderr);
  r = tools({ withRsync: true, free: 5 * GiB });
  assert.equal(r.status, 0, r.stderr);
  assert.match(r.stderr, /only 5 GiB free/);
  for (const free of [20 * GiB, "lots"]) {
    r = tools({ withRsync: true, free });
    assert.equal(r.status, 0, r.stderr);
    assert.doesNotMatch(r.stderr, /GiB free/, String(free));
  }
});

// boat-rust-env.sh sourced by `shell` under `set -eu` (and pipefail where the
// shell has it), with a fake /proc/meminfo (`meminfo`: its text, or null for
// none), a fake cgroup memory.max (`cgroup`: its text, or null for none), a
// fake nproc printing `cpus` (null: no nproc) and, given `getconf`, a fake
// getconf printing it, and a fake uname printing `uname` (default Linux;
// null: no uname). `bare` leaves PATH only the fakes, awk and cat, so no
// real nproc, getconf or uname is found. The caller's own `_f`, `_jobs` and
// `_mem_kib` are set beforehand and must come through. Says CARGO_BUILD_JOBS,
// CARGO_INCREMENTAL, CARGO_PROFILE_TEST_DEBUG and any of the script's own
// variables still set after it.
const GiB = 1024 * 1024; // in KiB, as MemTotal is
const DASH = which("dash");
const SHELLS = [["sh", "/bin/sh"], ["dash", DASH], ["bash", BASH]];
const OWN = ["_pbe_mem_kib", "_pbe_f", "_pbe_cg", "_pbe_cpus", "_pbe_jobs", "_pbe_first", "_pbe_each", "_pbe_shm", "_pbe_fs", "_pbe_free", "_pbe_dir", "_pbe_sc", "_pbe_r2", "_pbe_kind", "_pbe_bucket", "_pbe_at", "_pbe_uds", "_pbe_maps", "_pbe_up", "_pbe_out"];
function envJobs(shell, { meminfo = null, cgroup = null, cpus = "4", getconf, uname = "Linux", bare = false, sccache, shm, disk = 100 * GiB, cwd = PILL_ROOT, before = "", env: extra = {} } = {}) {
  const run = mkdtempSync(join(dir, "env-"));
  const shims = join(run, "shims");
  mkdirSync(shims);
  const fake = (name, body) => {
    writeFileSync(join(shims, name), `#!/bin/sh\n${body}\n`);
    chmodSync(join(shims, name), 0o755);
  };
  if (cpus !== null) fake("nproc", `echo ${cpus}`);
  if (getconf !== undefined) fake("getconf", `echo ${getconf}`);
  if (uname !== null) fake("uname", `echo ${uname}`);
  if (bare) for (const tool of ["awk", "cat", "env"]) symlinkSync(which(tool), join(shims, tool));
  const mem = join(run, "meminfo");
  const cg = join(run, "memory.max");
  if (meminfo !== null) writeFileSync(mem, meminfo);
  if (cgroup !== null) writeFileSync(cg, cgroup);
  // `shm`: a fake /dev/shm, a folder in `run` (said back as `shmDir`; made
  // unless `made` is false), with a fake mount table giving it `shm.mount`
  // (type and options; `tmpfs rw,nosuid,nodev` left out, null for no line
  // for it, `table: false` for no table) and a fake df saying `shm.free`
  // KiB free on it (null: df fails). Left out, neither folder nor table is
  // there, so the real /dev/shm is never looked at.
  const shmDir = join(run, "shm");
  const mounts = join(run, "mounts");
  // `disk`: the KiB free df says of anywhere but `shm` (the build's disk);
  // `cwd`: where it is sourced from; `before`: shell run ahead of it.
  const row = (free) => `echo "Filesystem 1024-blocks Used Available Capacity Mounted on"; echo "none 16428984 0 ${free} 0% $2"`;
  const shmDf = !shm ? "exit 1" : shm.free === null ? "exit 1" : row(shm.free ?? 0);
  fake("df", `if [ "$2" = "${shmDir}" ]; then ${shmDf}; else ${row(disk)}; fi`);
  if (shm) {
    if (shm.made !== false) mkdirSync(shmDir);
    if (shm.table !== false) writeFileSync(mounts, `/dev/vda1 / ext4 rw,noatime 0 0\n${shm.mount === null ? "" : `tmpfs ${shmDir} ${shm.mount ?? "tmpfs rw,nosuid,nodev"} 0 0\n`}`);
  }
  const env = { PATH: bare ? shims : `${shims}:${process.env.PATH}`, HOME: run, PILL_BOAT_MEMINFO: mem, PILL_BOAT_CGROUP_MEM_MAX: cg, PILL_BOAT_SHM: shmDir, PILL_BOAT_MOUNTS: mounts, ...extra };
  // `sccache`: the fake's body (it logs each call, and the settings its
  // server would start with, to $HOME/sccache.log first), null for none;
  // left out, one that works when PILL_SCCACHE=1.
  const sc = sccache !== undefined ? sccache : extra.PILL_SCCACHE === "1" ? "exit 0" : null;
  if (sc !== null) fake("sccache", `echo "$* idle=$SCCACHE_IDLE_TIMEOUT prefix=\${SCCACHE_S3_KEY_PREFIX-} region=\${SCCACHE_REGION-}" >> "$HOME/sccache.log"\n[ "$1" != --start-server ] || env > "$HOME/sccache.env"\n${sc}`);
  const body = `_f=keep _jobs=keep _mem_kib=keep
set -eu
(set -o pipefail) 2>/dev/null && set -o pipefail
${before}
. "$1"
echo "jobs=\${CARGO_BUILD_JOBS-unset}"
echo "auto=\${PILL_CARGO_BUILD_JOBS_AUTO-unset}"
echo "inc=\${CARGO_INCREMENTAL-unset}"
echo "tdebug=\${CARGO_PROFILE_TEST_DEBUG-unset}"
echo "wrapper=\${RUSTC_WRAPPER-unset}"
echo "prefix=\${SCCACHE_S3_KEY_PREFIX-unset}"
echo "region=\${SCCACHE_REGION-unset}"
echo "dir=\${SCCACHE_DIR-unset}"
echo "scratch=\${PILL_TEST_SCRATCH_DIR-unset}"
echo "tmpdir=\${TMPDIR-unset}"
env > "$HOME/caller.env" 2>/dev/null || true
echo "callers=$_f,$_jobs,$_mem_kib"
for v in ${OWN.join(" ")}; do eval "[ -z \\"\\\${$v+x}\\" ]" || echo "leaked=$v"; done
echo done`;
  const r = spawnSync(shell, ["-c", body, "sh", ENV_SH], { encoding: "utf8", env, cwd });
  const lines = r.stdout.split("\n");
  // The AWS_*, SCCACHE_* and wrapper variables in an environment written above.
  const vars = (file) => {
    if (!existsSync(join(run, file))) return null;
    const all = readFileSync(join(run, file), "utf8").split("\n").map((l) => /^((?:AWS|SCCACHE)_\w+|(?:CARGO_BUILD_)?RUSTC_(?:WORKSPACE_)?WRAPPER|PILL_SCCACHE_UDS_AUTO|(?:PILL_)?CARGO_BUILD_RUSTFLAGS(?:_AUTO)?)=(.*)$/.exec(l));
    return Object.fromEntries(all.filter(Boolean).map((m) => [m[1], m[2]]));
  };
  const said = (key) => lines.find((l) => l.startsWith(`${key}=`))?.slice(key.length + 1);
  return {
    r,
    jobs: said("jobs"),
    auto: said("auto"),
    inc: said("inc"),
    tdebug: said("tdebug"),
    wrapper: said("wrapper"),
    prefix: said("prefix"),
    region: said("region"),
    scDir: said("dir"),
    scratch: said("scratch"),
    tmpdir: said("tmpdir"),
    shmDir,
    scLog: existsSync(join(run, "sccache.log")) ? readFileSync(join(run, "sccache.log"), "utf8") : "",
    home: run,
    server: vars("sccache.env"),
    shell: vars("caller.env"),
    callers: said("callers"),
    leaked: lines.filter((l) => l.startsWith("leaked=")).map((l) => l.slice(7)),
    done: lines.includes("done"),
  };
}
const memTotal = (gib) => `MemTotal:       ${Math.round(gib * GiB)} kB\nMemFree:        1024 kB\n`;

for (const [name, shell] of SHELLS) {
  const skip = !shell && `${name} is not installed`;
  const run = (opts, what) => {
    const got = envJobs(shell, opts);
    assert.equal(got.r.status, 0, `${what}: ${got.r.stderr}`);
    assert.equal(got.r.stderr, "", what);
    assert.ok(got.done, `${what}: the sourcing shell carried on`);
    assert.equal(got.callers, "keep,keep,keep", `${what}: the caller's own variables`);
    assert.deepEqual(got.leaked, [], what);
    return got;
  };
  const expect = (opts, jobs, what) => assert.equal(run(opts, what).jobs, jobs, what);

  test(`boat-rust-env.sh (${name}): 13 GiB for the first job and 2.25 GiB for each more`, { skip }, () => {
    for (const [gib, cpus, jobs] of [
      [1.5, 2, "1"],
      [4, 2, "1"], // boat.dev small
      [7.0, 4, "1"], // boat.dev default, as usable
      [7.8, 4, "1"],
      [8.0, 4, "1"],
      [12.9, 8, "1"], // under the first job's share: still one
      [13.0, 8, "1"],
      [15.2, 8, "1"],
      [15.25, 8, "2"],
      [15.6, 8, "2"], // boat.dev large, as usable
      [16.0, 8, "2"],
      [17.4, 8, "2"],
      [17.5, 8, "3"],
      [24.0, 8, "5"],
      [30.9, 16, "8"],
      [31.0, 16, "9"],
      [31.34, 16, "9"], // boat.dev xlarge, as usable
      [32.0, 16, "9"],
      [64.0, 16, "16"], // one per CPU
    ]) {
      expect({ meminfo: memTotal(gib), cpus: String(cpus) }, jobs, `${gib} GiB / ${cpus} CPUs`);
    }
  });

  test(`boat-rust-env.sh (${name}): under 5 GiB of disk free it ends 1 with no sccache, under 20 it warns`, { skip }, () => {
    const at = (disk, env = {}) => envJobs(shell, { meminfo: memTotal(16), cpus: "8", disk, env });
    let got = at(5 * GiB - 1);
    assert.equal(got.r.status, 1);
    assert.ok(!got.done, "set -e stops there");
    assert.match(got.r.stderr, /^boat-rust-env: 4 GiB free on the build's disk, under the 5 GiB .*\n$/);
    // Without set -e it is `.` that ends 1, never the shell, which has cargo's jobs held if it goes on.
    got = envJobs(shell, { meminfo: memTotal(16), cpus: "8", disk: 5 * GiB - 1, env: { PILL_SCCACHE: "1", ...R2_READ }, before: `set +e; . "$1"; echo "status=$?"; echo "jobs=$CARGO_BUILD_JOBS"; echo "wrapper=\${RUSTC_WRAPPER-unset}"; env > "$HOME/caller.env"; exit 7` });
    assert.equal(got.r.status, 7, "the shell lives on");
    assert.match(got.r.stdout, /^status=1$/m);
    assert.deepEqual([got.jobs, got.wrapper, got.scLog], ["2", "unset", ""]);
    assert.deepEqual(Object.keys(got.shell).filter((k) => k.startsWith("SCCACHE_R2_")), []);
    got = at(5 * GiB - 1, { PILL_PREFLIGHT: "0" });
    assert.ok(got.done && got.r.stderr === "", got.r.stderr);
    for (const [disk, warns] of [[5 * GiB, true], [20 * GiB - 1, true], [20 * GiB, false], ["lots", false], ["", false]]) {
      got = at(disk);
      assert.ok(got.done, `${disk}: ${got.r.stderr}`);
      assert.equal(/only \d+ GiB free/.test(got.r.stderr), warns, String(disk));
      assert.deepEqual(got.leaked, []);
      assert.equal(got.jobs, "2");
    }
  });

  test(`boat-rust-env.sh (${name}): sourced outside pill/ it warns that pill/.cargo/config.toml will not apply`, { skip }, () => {
    const said = (cwd, env) => envJobs(shell, { meminfo: memTotal(16), cwd, env });
    for (const cwd of [PILL_ROOT, join(PILL_ROOT, "crates/hub"), join(PILL_ROOT, "crates/node")]) assert.equal(said(cwd).r.stderr, "", cwd);
    for (const cwd of [REPO, "/", dir]) {
      const got = said(cwd);
      assert.ok(got.done, `${cwd}: carries on`);
      assert.match(got.r.stderr, /^boat-rust-env: not in pill\/ .*cd there before cargo.*\n$/, cwd);
      assert.equal(said(cwd, { PILL_PREFLIGHT: "0" }).r.stderr, "", cwd);
    }
  });

  test(`boat-rust-env.sh (${name}): PILL_CARGO_BUILD_MODE=check gives a job less; test, release and unset the same`, { skip }, () => {
    for (const [gib, cpus, release, check] of [
      [7.8, 4, "1", "1"],
      [15.25, 8, "2", "7"],
      [15.6, 8, "2", "8"], // large
      [31.34, 16, "9", "16"], // xlarge
      [31.34, 4, "4", "4"], // one per CPU still
    ]) {
      const at = (env) => ({ meminfo: memTotal(gib), cpus: String(cpus), env });
      for (const PILL_CARGO_BUILD_MODE of ["", "release", "test"]) expect(at({ PILL_CARGO_BUILD_MODE }), release, `${gib} GiB, '${PILL_CARGO_BUILD_MODE}'`);
      expect(at({ PILL_CARGO_BUILD_MODE: "check" }), check, `${gib} GiB, check`);
    }
    expect({ meminfo: memTotal(32), cgroup: `${8 * 1024 ** 3}\n`, cpus: "16", env: { PILL_CARGO_BUILD_MODE: "check" } }, "1", "check in an 8 GiB cgroup");
    expect({ meminfo: memTotal(16), cpus: "8", env: { PILL_CARGO_BUILD_MODE: "check", CARGO_BUILD_JOBS: "3" } }, "3", "the caller's count");
    const odd = envJobs(shell, { meminfo: memTotal(16), cpus: "8", env: { PILL_CARGO_BUILD_MODE: "chekc" } });
    assert.equal(odd.jobs, "2", "an unknown word is release");
    assert.match(odd.r.stderr, /^boat-rust-env: PILL_CARGO_BUILD_MODE=chekc is not release, test or check: taken as release\n$/);
  });

  test(`boat-rust-env.sh (${name}): sourced again it sizes for the mode it has now, never over the caller's count`, { skip }, () => {
    const box = { meminfo: memTotal(16), cpus: "8" };
    const again = run({ ...box, before: 'export PILL_CARGO_BUILD_MODE=check; . "$1"; PILL_CARGO_BUILD_MODE=release' }, "check, then release");
    assert.deepEqual([again.jobs, again.auto], ["2", "2"], "check's count never reaches a release build");
    assert.equal(run({ ...box, before: '. "$1"; export PILL_CARGO_BUILD_MODE=check' }, "release, then check").jobs, "8");
    const own = run({ ...box, before: 'export PILL_CARGO_BUILD_MODE=check; . "$1"; CARGO_BUILD_JOBS=5' }, "the caller's after");
    assert.deepEqual([own.jobs, own.auto], ["5", "unset"]);
  });

  test(`boat-rust-env.sh (${name}): at most one job per CPU`, { skip }, () => {
    expect({ meminfo: memTotal(32), cpus: "2" }, "2", "32 GiB / 2 CPUs");
    // An nproc that says nothing usable is one CPU.
    expect({ meminfo: memTotal(32), cpus: "lots" }, "1", "nproc says lots");
    expect({ meminfo: memTotal(32), cpus: "" }, "1", "nproc says nothing");
    expect({ meminfo: memTotal(32), cpus: "1234567890123456789" }, "1", "nproc says 19 digits");
    // No nproc: getconf's count, and with neither, one.
    expect({ meminfo: memTotal(32), cpus: null, getconf: "6", bare: true }, "6", "getconf says 6");
    expect({ meminfo: memTotal(32), cpus: null, bare: true }, "1", "no nproc and no getconf");
  });

  test(`boat-rust-env.sh (${name}): a lower cgroup v2 memory.max wins`, { skip }, () => {
    const bytes = (gib) => `${gib * 1024 * 1024 * 1024}\n`;
    expect({ meminfo: memTotal(32), cgroup: bytes(8), cpus: "16" }, "1", "8 GiB cgroup on a 32 GiB host");
    expect({ meminfo: memTotal(32), cgroup: bytes(16), cpus: "16" }, "2", "16 GiB cgroup on a 32 GiB host");
    // A higher limit, none, or one not a number: MemTotal.
    expect({ meminfo: memTotal(16), cgroup: bytes(64), cpus: "16" }, "2", "a higher limit");
    for (const cgroup of ["max\n", "max", "", "lots\n", "8G\n", "0\n", "-1\n", "8589934592 extra\n", "99999999999999999999999\n"]) {
      expect({ meminfo: memTotal(32), cgroup, cpus: "16" }, "9", `memory.max ${JSON.stringify(cgroup)}`);
    }
    // Only a limit, with no MemTotal: nothing set.
    expect({ cgroup: bytes(8) }, "unset", "a cgroup and no meminfo");
  });

  test(`boat-rust-env.sh (${name}): CARGO_BUILD_JOBS set beforehand is kept`, { skip }, () => {
    expect({ meminfo: memTotal(7.8), env: { CARGO_BUILD_JOBS: "5" } }, "5", "preset 5 on 7.8 GiB");
    expect({ meminfo: memTotal(32), cgroup: "8589934592\n", cpus: "16", env: { CARGO_BUILD_JOBS: "12" } }, "12", "preset 12");
    // Set but empty is not set.
    expect({ meminfo: memTotal(7.8), env: { CARGO_BUILD_JOBS: "" } }, "1", "preset empty");
  });

  test(`boat-rust-env.sh (${name}): no usable MemTotal sets nothing and fails nothing`, { skip }, () => {
    for (const meminfo of [
      null,
      "",
      "MemFree: 1024 kB\n",
      "MemTotal: lots kB\n",
      "MemTotal:\n",
      "MemTotal: -5 kB\n",
      "MemTotal: 0 kB\n",
      "MemTotal: 08388608 kB\n",
      "MemTotal: 1234567890123456789 kB\n",
      "MemTotal: 99999999999999999999999 kB\n",
    ]) {
      expect({ meminfo }, "unset", `meminfo ${JSON.stringify(meminfo)}`);
    }
  });

  test(`boat-rust-env.sh (${name}): incremental compilation is off unless asked for, and always under sccache`, { skip }, () => {
    const inc = (env, what) => run({ meminfo: memTotal(8), env }, what).inc;
    assert.equal(inc({}, "unset"), "0");
    assert.equal(inc({ CARGO_INCREMENTAL: "" }, "empty"), "0");
    assert.equal(inc({ CARGO_INCREMENTAL: "1" }, "asked for"), "1");
    assert.equal(inc({ CARGO_INCREMENTAL: "1", PILL_SCCACHE: "0" }, "asked for, sccache off"), "1");
    assert.equal(inc({ CARGO_INCREMENTAL: "1", PILL_SCCACHE: "1" }, "asked for, under sccache"), "0");
    // With no MemTotal too.
    assert.equal(run({}, "no meminfo").inc, "0");
  });

  test(`boat-rust-env.sh (${name}): test builds carry no debug info on Linux unless set beforehand`, { skip }, () => {
    const tdebug = (opts, what) => run({ meminfo: memTotal(8), ...opts }, what).tdebug;
    assert.equal(tdebug({}, "Linux, unset"), "0");
    assert.equal(tdebug({ env: { CARGO_PROFILE_TEST_DEBUG: "" } }, "Linux, empty"), "0");
    assert.equal(tdebug({ env: { CARGO_PROFILE_TEST_DEBUG: "line-tables-only" } }, "Linux, set"), "line-tables-only");
    assert.equal(tdebug({ env: { CARGO_PROFILE_TEST_DEBUG: "2" } }, "Linux, set to 2"), "2");
    // A Mac's builds, and a box with no uname to ask, are left as they are.
    assert.equal(tdebug({ uname: "Darwin" }, "macOS"), "unset");
    assert.equal(tdebug({ uname: null, bare: true }, "no uname"), "unset");
    assert.equal(tdebug({ uname: "Darwin", env: { CARGO_PROFILE_TEST_DEBUG: "1" } }, "macOS, set"), "1");
  });

  test(`boat-rust-env.sh (${name}): hub test scratch goes to a tmpfs /dev/shm with 1 GiB free, never TMPDIR`, { skip }, () => {
    const uid = String(process.getuid());
    const scratch = (shm, opts, what) => run({ meminfo: memTotal(32), cpus: "16", shm, ...opts }, what);
    const got = scratch({ free: "16428984" }, {}, "tmpfs, 16 GiB free");
    const own = join(got.shmDir, `pill-tests-${uid}`);
    assert.equal(got.scratch, own, "tmpfs, 16 GiB free");
    assert.equal(statSync(own).mode & 0o777, 0o700, "a folder of its own, for its user alone");
    assert.equal(got.tmpdir, "unset", "TMPDIR is left alone");
    const exactly = scratch({ free: "1048576" }, {}, "exactly 1 GiB free");
    assert.equal(exactly.scratch, join(exactly.shmDir, `pill-tests-${uid}`), "exactly 1 GiB free");
    // Sourced again, its folder already there and its own: the same.
    const again = run({ meminfo: memTotal(32), shm: { free: "2097152" }, env: { PILL_BOAT_SHM: got.shmDir, PILL_BOAT_MOUNTS: join(dirname(got.shmDir), "mounts") } }, "again");
    assert.equal(again.scratch, own, "sourced again");
    for (const [shm, what] of [
      [{ free: "1048575" }, "under 1 GiB free"],
      [{ free: "0" }, "nothing free"],
      [{ free: "lots" }, "df says no number"],
      [{ free: "0123" }, "a leading zero"],
      [{ free: null }, "df fails"],
      [{ free: "2097152", mount: "tmpfs rw,nosuid,nodev,noexec" }, "noexec: the stand-ins could not run"],
      [{ free: "2097152", mount: "ext4 rw,noatime" }, "on a disk, not tmpfs"],
      [{ free: "2097152", mount: null }, "not a mount point"],
      [{ free: "2097152", table: false }, "no mount table to read"],
      [{ free: "2097152", made: false }, "no /dev/shm"],
    ]) {
      assert.equal(scratch(shm, {}, what).scratch, "unset", what);
    }
    // Set beforehand, empty included, it is the caller's.
    assert.equal(scratch({ free: "2097152" }, { env: { PILL_TEST_SCRATCH_DIR: "/somewhere" } }, "set").scratch, "/somewhere");
    assert.equal(scratch({ free: "2097152" }, { env: { PILL_TEST_SCRATCH_DIR: "" } }, "set empty").scratch, "");
    // A Mac's, and a box with no uname to ask, are left as they are.
    assert.equal(scratch({ free: "2097152" }, { uname: "Darwin" }, "macOS").scratch, "unset");
  });

  test(`boat-rust-env.sh (${name}): hub test scratch is never a link someone put where its folder goes`, { skip }, () => {
    // As another user could in a shared /dev/shm, before the first run.
    const first = run({ meminfo: memTotal(32), shm: { free: "2097152" } }, "first");
    const at = join(first.shmDir, `pill-tests-${process.getuid()}`);
    rmSync(at, { recursive: true });
    symlinkSync(mkdtempSync(join(dir, "elsewhere-")), at);
    const env = { PILL_BOAT_SHM: first.shmDir, PILL_BOAT_MOUNTS: join(dirname(first.shmDir), "mounts") };
    assert.equal(run({ meminfo: memTotal(32), shm: { free: "2097152" }, env }, "a link there").scratch, "unset");
  });

  // A bucket with credentials, as a sandbox would be given them.
  const BUCKET = { SCCACHE_BUCKET: "pill-sccache", AWS_ACCESS_KEY_ID: "id", AWS_SECRET_ACCESS_KEY: "secret" };
  const sc = (opts, what) => {
    const got = envJobs(shell, { meminfo: memTotal(16), cpus: "8", ...opts });
    assert.equal(got.r.status, 0, `${what}: ${got.r.stderr}`);
    assert.ok(got.done, `${what}: the sourcing shell carried on`);
    assert.equal(got.callers, "keep,keep,keep", `${what}: the caller's own variables`);
    assert.deepEqual(got.leaked, [], what);
    assert.deepEqual(Object.keys(got.shell).filter((k) => k.startsWith("SCCACHE_R2_")), [], `${what}: Pill's keys left in the shell`);
    return got;
  };
  // A server already up, that says it caches at `at`.
  const upAt = (at) => `case "$1" in --show-stats) echo 'Cache location                  ${at}' ;; *) echo 'sccache: error: Server startup failed: Address in use' >&2; exit 2 ;; esac`;

  test(`boat-rust-env.sh (${name}): sccache is on by itself only with a bucket, its credentials and sccache`, { skip }, () => {
    let got = sc({ sccache: "exit 0", env: BUCKET }, "bucket, credentials, sccache");
    assert.equal(got.r.stderr, "");
    assert.equal(got.wrapper, "sccache");
    assert.equal(got.inc, "0");
    assert.equal(got.prefix, "pill-rust");
    assert.equal(got.region, "unset", "no endpoint: no region set");
    assert.equal(got.scDir, "unset", "a bucket, not the disk");
    // Its server was started here, never to stop for being idle.
    assert.match(got.scLog, /^--start-server idle=0 prefix=pill-rust /);
    // Asked for incremental, still off under sccache.
    assert.equal(sc({ sccache: "exit 0", env: { ...BUCKET, CARGO_INCREMENTAL: "1" } }, "incremental asked").inc, "0");
    // A public bucket needs no credentials: true, 1 or on, in any case, as
    // sccache reads it; anything else is not taken for it.
    for (const v of ["true", "1", "on", "TRUE", "On"]) {
      assert.equal(sc({ sccache: "exit 0", env: { SCCACHE_BUCKET: "b", SCCACHE_S3_NO_CREDENTIALS: v } }, `public ${v}`).wrapper, "sccache", v);
    }
    for (const v of ["false", "0", "off", "yes", ""]) {
      got = sc({ sccache: "exit 0", env: { SCCACHE_BUCKET: "b", SCCACHE_S3_NO_CREDENTIALS: v } }, `not public ${v}`);
      assert.equal(got.wrapper, "unset", v);
      assert.equal(got.scLog, "", `${v}: sccache not run`);
    }
    // R2: an endpoint, the region `auto` unless given, the prefix kept if given.
    got = sc({ sccache: "exit 0", env: { ...BUCKET, SCCACHE_ENDPOINT: "https://acct.r2.cloudflarestorage.com", SCCACHE_S3_KEY_PREFIX: "ci" } }, "R2");
    assert.equal(got.wrapper, "sccache");
    assert.equal(got.region, "auto");
    assert.equal(got.prefix, "ci");
    assert.match(got.scLog, /prefix=ci region=auto/);
    got = sc({ sccache: "exit 0", env: { ...BUCKET, SCCACHE_ENDPOINT: "https://s3.example", SCCACHE_REGION: "eu-west-1" } }, "region given");
    assert.equal(got.region, "eu-west-1");
    // Without any one of them it stays off, says nothing and starts nothing.
    for (const [opts, what] of [
      [{ sccache: "exit 0", env: {} }, "no bucket"],
      [{ sccache: "exit 0", env: { SCCACHE_BUCKET: "b" } }, "no credentials"],
      [{ sccache: "exit 0", env: { SCCACHE_BUCKET: "b", AWS_ACCESS_KEY_ID: "id" } }, "half the credentials"],
      [{ sccache: "exit 0", env: { AWS_ACCESS_KEY_ID: "id", AWS_SECRET_ACCESS_KEY: "s" } }, "credentials, no bucket"],
      [{ sccache: null, bare: true, env: BUCKET }, "no sccache"],
      [{ sccache: "exit 0", env: { ...BUCKET, PILL_SCCACHE: "0" } }, "PILL_SCCACHE=0"],
    ]) {
      got = sc(opts, what);
      assert.equal(got.r.stderr, "", what);
      assert.equal(got.wrapper, "unset", what);
      assert.equal(got.inc, "0", `${what}: incremental off as on any sandbox`);
      assert.equal(got.scLog, "", `${what}: sccache not run`);
    }
  });

  test(`boat-rust-env.sh (${name}): PILL_SCCACHE=1 with no bucket caches on the disk`, { skip }, () => {
    const got = sc({ sccache: "exit 0", env: { PILL_SCCACHE: "1" } }, "disk");
    assert.equal(got.wrapper, "sccache");
    assert.match(got.scDir, /\/\.cache\/sccache$/);
    assert.equal(got.prefix, "unset");
  });

  test(`boat-rust-env.sh (${name}): a server that will not start leaves sccache off, said once; one already up is up`, { skip }, () => {
    for (const env of [BUCKET, { PILL_SCCACHE: "1" }, { ...BUCKET, RUSTC_WRAPPER: "sccache" }]) {
      const got = sc({ sccache: "echo 'sccache: error: Server startup failed: storage check failed' >&2; exit 2", env }, JSON.stringify(env));
      assert.equal(got.wrapper, "unset");
      assert.equal(got.inc, "0");
      assert.equal(got.r.stderr.trim().split("\n").length, 1, got.r.stderr);
      assert.match(got.r.stderr, /^boat-rust-env: sccache's server would not start .*building without it/);
    }
    // A server already running (sourced a second time) is up.
    const again = sc({ sccache: upAt("s3, name: pill-sccache, prefix: /pill-rust/"), env: BUCKET }, "already up");
    assert.equal(again.wrapper, "sccache");
    assert.equal(again.r.stderr, "");
    // A wrapper of the caller's own that is not sccache is left alone.
    assert.equal(sc({ sccache: "exit 2", env: { ...BUCKET, RUSTC_WRAPPER: "mine" } }, "own wrapper").wrapper, "mine");
  });

  test(`boat-rust-env.sh (${name}): a RUSTC_WRAPPER set beforehand other than sccache is the caller's, and sccache is not started`, { skip }, () => {
    for (const wrapper of ["mine", "/opt/bin/sccache"]) {
      let got = sc({ sccache: "exit 0", env: { ...BUCKET, RUSTC_WRAPPER: wrapper } }, `auto, ${wrapper}`);
      assert.equal(got.wrapper, wrapper);
      assert.equal(got.scLog, "", `${wrapper}: sccache not started`);
      assert.equal(got.r.stderr, "", `${wrapper}: nothing said under auto`);
      assert.equal(got.prefix, "unset", `${wrapper}: sccache not set up`);
      assert.equal(got.inc, "0");
      // Asked for with PILL_SCCACHE=1: still the caller's, said once.
      got = sc({ sccache: "exit 0", env: { PILL_SCCACHE: "1", RUSTC_WRAPPER: wrapper } }, `asked, ${wrapper}`);
      assert.equal(got.wrapper, wrapper);
      assert.equal(got.scLog, "");
      assert.equal(got.scDir, "unset");
      assert.equal(got.r.stderr, `boat-rust-env: RUSTC_WRAPPER is already set (${wrapper}); leaving sccache to it\n`);
    }
    // sccache itself, or empty, is taken as none: sccache runs as usual.
    for (const wrapper of ["sccache", ""]) {
      const got = sc({ sccache: "exit 0", env: { ...BUCKET, RUSTC_WRAPPER: wrapper } }, `wrapper '${wrapper}'`);
      assert.equal(got.wrapper, "sccache");
      assert.match(got.scLog, /^--start-server /);
      assert.equal(got.r.stderr, "");
    }
  });

  test(`boat-rust-env.sh (${name}): \`. boat-rust-env.sh && cmd\` runs cmd, sccache on, off or failing`, { skip }, () => {
    for (const [sccache, env] of [["exit 0", BUCKET], ["exit 2", BUCKET], [null, {}]]) {
      const run = mkdtempSync(join(dir, "and-"));
      const shims = join(run, "shims");
      mkdirSync(shims);
      if (sccache !== null) {
        writeFileSync(join(shims, "sccache"), `#!/bin/sh\n${sccache}\n`);
        chmodSync(join(shims, "sccache"), 0o755);
      }
      const r = spawnSync(shell, ["-c", '. "$1" && echo ran', "sh", ENV_SH], {
        encoding: "utf8",
        cwd: PILL_ROOT,
        env: { PATH: `${shims}:${process.env.PATH}`, HOME: run, PILL_BOAT_MEMINFO: join(run, "none"), PILL_BOAT_CGROUP_MEM_MAX: join(run, "none"), PILL_BOAT_SHM: join(run, "none"), PILL_BOAT_MOUNTS: join(run, "none"), ...env },
      });
      assert.equal(r.stdout, "ran\n", `${sccache}: ${r.stderr}`);
    }
  });

  // Pill's own R2 read keys, as a sandbox is given them, and the write keys
  // sccache-warm.yml's upload has, which nothing here may use.
  const READ = { SCCACHE_R2_READ_KEY: "read-id", SCCACHE_R2_READ_SECRET: "read-secret" };
  const WRITE = { SCCACHE_R2_WRITE_KEY: "write-id", SCCACHE_R2_WRITE_SECRET: "write-secret" };
  const SECRET = /(read|write)-(id|secret)/;
  const SOCKET = /^\/tmp\/pill-sccache-\d+\/(r2|s3|disk)-[0-9a-f]{32}\.sock$/;

  test(`boat-rust-env.sh (${name}): Pill's R2 read keys turn sccache on, read-only, and reach its server alone`, { skip }, () => {
    for (const env of [READ, { ...READ, PILL_SCCACHE: "1" }, { ...READ, PILL_SCCACHE: "auto" }]) {
      const got = sc({ sccache: "exit 0", env }, JSON.stringify(env));
      assert.equal(got.r.stderr, "");
      assert.equal(got.wrapper, "sccache");
      assert.equal(got.inc, "0");
      assert.match(got.scLog, /^--start-server idle=0 prefix=pill-rust region=auto\n$/);
      const { SCCACHE_BASEDIRS: serverDirs, CARGO_BUILD_RUSTFLAGS: _f, PILL_CARGO_BUILD_RUSTFLAGS_AUTO: _a, SCCACHE_SERVER_UDS: socket, ...server } = got.server;
      assert.match(socket, SOCKET);
      assert.equal(statSync(dirname(socket)).mode & 0o777, 0o700, "the socket's folder is this user's alone");
      assert.deepEqual(server, {
        AWS_ACCESS_KEY_ID: "read-id",
        AWS_SECRET_ACCESS_KEY: "read-secret",
        SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS: "CARGO_MANIFEST_DIR,CARGO_MANIFEST_PATH",
        SCCACHE_BUCKET: "pill-sccache",
        SCCACHE_ENDPOINT: "https://cdb61729213cc0188d1c39fd210fce1b.r2.cloudflarestorage.com",
        SCCACHE_IDLE_TIMEOUT: "0",
        SCCACHE_IGNORE_SERVER_IO_ERROR: "1",
        SCCACHE_REGION: "auto",
        SCCACHE_S3_KEY_PREFIX: "pill-rust",
        SCCACHE_S3_RW_MODE: "READ_ONLY",
      });
      // The shell keeps what sccache's client reads, and no key or bucket.
      const { SCCACHE_BASEDIRS: dirs, CARGO_BUILD_RUSTFLAGS: flags, PILL_CARGO_BUILD_RUSTFLAGS_AUTO: auto, ...shellVars } = got.shell;
      assert.equal(flags, `--remap-path-prefix=${realpathSync(REPO)}=/pill-src --remap-path-prefix=${got.home}/.cargo=/cargo-home`);
      assert.equal(auto, flags);
      assert.deepEqual(shellVars, {
        PILL_SCCACHE_UDS_AUTO: socket,
        RUSTC_WRAPPER: "sccache",
        SCCACHE_SERVER_UDS: socket,
        SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS: "CARGO_MANIFEST_DIR,CARGO_MANIFEST_PATH",
        SCCACHE_IDLE_TIMEOUT: "0",
        SCCACHE_IGNORE_SERVER_IO_ERROR: "1",
      });
      assert.equal(dirs, serverDirs);
      assert.equal(dirs, `${realpathSync(REPO)}:${got.home}/.cargo`, "the checkout and CARGO_HOME");
    }
    // Other names for the bucket and the rest are kept.
    const mine = { SCCACHE_BUCKET: "b", SCCACHE_ENDPOINT: "http://127.0.0.1:9", SCCACHE_REGION: "eu", SCCACHE_S3_KEY_PREFIX: "p", SCCACHE_BASEDIRS: "/x", CARGO_HOME: "/ch" };
    let got = sc({ sccache: "exit 0", env: { ...READ, ...mine } }, "named");
    for (const k of ["SCCACHE_BUCKET", "SCCACHE_ENDPOINT", "SCCACHE_REGION", "SCCACHE_S3_KEY_PREFIX", "SCCACHE_BASEDIRS"]) {
      assert.equal(got.server[k], mine[k], k);
      assert.equal(got.shell[k], mine[k], `${k}: the caller's own, still there`);
    }
    // Read-only whatever the caller's mode says.
    assert.equal(sc({ sccache: "exit 0", env: { ...READ, SCCACHE_S3_RW_MODE: "READ_WRITE" } }, "mode").server.SCCACHE_S3_RW_MODE, "READ_ONLY");
    // A list sccache's server would refuse is never made: a relative CARGO_HOME, or one with the separator in it.
    // Nor flags cargo would split in the middle.
    for (const CARGO_HOME of ["rel/cargo", "/a:b", "/a b", "/a=b"]) {
      got = sc({ sccache: "exit 0", env: { ...READ, CARGO_HOME } }, CARGO_HOME);
      assert.equal(got.server.SCCACHE_BASEDIRS, realpathSync(REPO), CARGO_HOME);
      assert.equal(got.shell.CARGO_BUILD_RUSTFLAGS, `--remap-path-prefix=${realpathSync(REPO)}=/pill-src`, CARGO_HOME);
    }
    // Flags of the caller's own are kept as they are.
    got = sc({ sccache: "exit 0", env: { ...READ, CARGO_BUILD_RUSTFLAGS: "-Cdebuginfo=0" } }, "own flags");
    assert.equal(got.shell.CARGO_BUILD_RUSTFLAGS, "-Cdebuginfo=0");
    // A bucket of the caller's own changes no flag.
    assert.equal(sc({ sccache: "exit 0", env: BUCKET }, "own bucket").shell.CARGO_BUILD_RUSTFLAGS, undefined);
    // Half of them is none; none starts nothing.
    for (const k of Object.keys(READ)) {
      got = sc({ sccache: "exit 0", env: { [k]: "x" } }, `only ${k}`);
      assert.equal(got.wrapper, "unset");
      assert.equal(got.scLog, "");
      assert.equal(got.r.stderr, "");
    }
  });

  test(`boat-rust-env.sh (${name}): the caller's own AWS_* are untouched by Pill's R2 keys, and not used with them`, { skip }, () => {
    const own = { AWS_ACCESS_KEY_ID: "own-id", AWS_SECRET_ACCESS_KEY: "own-secret", AWS_SESSION_TOKEN: "own-token", AWS_PROFILE: "own-profile", AWS_ROLE_ARN: "own-role", AWS_WEB_IDENTITY_TOKEN_FILE: "/own", AWS_DEFAULT_PROFILE: "own-default", AWS_CONFIG_FILE: "/own/config", AWS_SHARED_CREDENTIALS_FILE: "/own/credentials", AWS_ENDPOINT_URL: "http://own", AWS_ENDPOINT_URL_S3: "http://own-s3", AWS_REGION: "us-east-1" };
    const got = sc({ sccache: "exit 0", env: { ...own, ...READ, SCCACHE_S3_NO_CREDENTIALS: "true" } }, "own AWS_*");
    assert.deepEqual(Object.fromEntries(Object.entries(got.server).filter(([k]) => k.startsWith("AWS_"))), { AWS_ACCESS_KEY_ID: "read-id", AWS_SECRET_ACCESS_KEY: "read-secret", AWS_REGION: "us-east-1" });
    assert.equal(got.server.SCCACHE_S3_NO_CREDENTIALS, undefined);
    for (const [k, v] of Object.entries(own)) assert.equal(got.shell[k], v, k);
    assert.equal(got.shell.SCCACHE_S3_NO_CREDENTIALS, "true");
  });

  test(`boat-rust-env.sh (${name}): Pill's R2 write keys are never used, whatever is asked`, { skip }, () => {
    for (const asked of [{}, { PILL_SCCACHE_WRITE: "1" }, { PILL_SCCACHE: "1", PILL_SCCACHE_WRITE: "1" }]) {
      const what = JSON.stringify(asked);
      let got = sc({ sccache: "exit 0", env: { ...READ, ...WRITE, ...asked } }, what);
      assert.equal(got.server.AWS_ACCESS_KEY_ID, "read-id", what);
      assert.equal(got.server.SCCACHE_S3_RW_MODE, "READ_ONLY", what);
      assert.doesNotMatch(JSON.stringify(got.server), /write-/, `${what}: sccache never sees them`);
      got = sc({ sccache: "exit 0", env: { ...WRITE, ...asked } }, `${what}, write keys alone`);
      assert.doesNotMatch(JSON.stringify(got.server), /write-|SCCACHE_BUCKET/, what);
      if (!asked.PILL_SCCACHE) assert.equal(got.wrapper, "unset", what);
    }
  });

  test(`boat-rust-env.sh (${name}): Pill's R2 keys are out of the shell however it ends`, { skip }, () => {
    const all = { ...READ, ...WRITE };
    // `sc` itself holds every case here (and above) to it; first, that it would see one.
    assert.deepEqual(Object.keys(envJobs(shell, { meminfo: memTotal(16), env: READ, before: "set --; . /dev/null; exec env > \"$HOME/caller.env\"" }).shell).filter((k) => k.startsWith("SCCACHE_R2_")).length, 2);
    for (const [what, opts] of Object.entries({
      "PILL_RELEASE_CLEAN=1": { sccache: "exit 0", env: { ...all, PILL_RELEASE_CLEAN: "1" } },
      "PILL_SCCACHE=0": { sccache: "exit 0", env: { ...all, PILL_SCCACHE: "0" } },
      "a wrapper of the caller's own": { sccache: "exit 0", env: { ...all, RUSTC_WRAPPER: "mine" } },
      "a wrapper of the caller's own, sccache asked for": { sccache: "exit 0", env: { ...all, RUSTC_WRAPPER: "mine", PILL_SCCACHE: "1" } },
      "no sccache": { sccache: null, bare: true, env: all },
      "a key with no secret": { sccache: "exit 0", env: { SCCACHE_R2_READ_KEY: "read-id" } },
      "a secret with no key": { sccache: "exit 0", env: { SCCACHE_R2_READ_SECRET: "read-secret" } },
      "write keys alone": { sccache: "exit 0", env: WRITE },
      "half the write keys": { sccache: "exit 0", env: { SCCACHE_R2_WRITE_SECRET: "write-secret" } },
      "the server will not start": { sccache: "exit 2", env: all },
      "the server started": { sccache: "exit 0", env: all },
      "a bucket of the caller's own": { sccache: "exit 0", env: { ...BUCKET, ...WRITE } },
    })) {
      const got = sc(opts, what);
      assert.doesNotMatch(JSON.stringify(got.shell), SECRET, what);
    }
    // The one end that is not its last line: no disk left.
    const run = mkdtempSync(join(dir, "full-"));
    writeFileSync(join(run, "df"), '#!/bin/sh\necho header\necho "none 9 0 1048576 0% /"\n', { mode: 0o755 });
    const r = spawnSync(shell, ["-c", '. "$1" || echo "status=$?"; env', "sh", ENV_SH], { encoding: "utf8", cwd: PILL_ROOT, env: { PATH: `${run}:${process.env.PATH}`, HOME: run, ...all } });
    assert.match(r.stdout, /^status=1$/m, r.stderr);
    assert.doesNotMatch(r.stdout, /SCCACHE_R2_|(read|write)-(id|secret)/);
  });

  test(`boat-rust-env.sh (${name}): no R2 key is printed or passed as an argument, under set -x too`, { skip }, () => {
    for (const sccache of ["exit 0", "echo 'sccache: error: Server startup failed: cache storage failed to read' >&2; exit 2", upAt("s3, name: pill-sccache, prefix: /pill-rust/")]) {
      const got = sc({ sccache, env: { ...READ, ...WRITE }, before: "set -x" }, sccache);
      assert.match(got.r.stderr, /_pbe_r2/, "traced");
      assert.doesNotMatch(got.r.stderr + got.r.stdout + got.scLog, SECRET);
    }
    // The caller's own bucket's keys, tested the same way.
    assert.doesNotMatch(sc({ sccache: "exit 0", env: { ...BUCKET, AWS_SECRET_ACCESS_KEY: "own-secret" }, before: "set -x" }, "own").r.stderr, /own-secret/);
  });

  test(`boat-rust-env.sh (${name}): sourced again, the server that was given the R2 keys is kept`, { skip }, () => {
    for (const more of [{}, { PILL_SCCACHE: "1" }, BUCKET]) {
      const got = sc({ sccache: "exit 0", env: { ...READ, ...more }, before: '. "$1"' }, `twice ${JSON.stringify(more)}`);
      assert.equal(got.wrapper, "sccache");
      assert.equal(got.scLog.trim().split("\n").length, 1, "one server");
      assert.match(got.shell.SCCACHE_SERVER_UDS, /\/r2-/, "never another storage's");
      assert.equal(got.r.stderr, "");
    }
    // Off, then on again: whole again.
    const got = sc({ sccache: "exit 0", env: READ, before: '. "$1"; PILL_SCCACHE=0; . "$1"; PILL_SCCACHE=auto SCCACHE_R2_READ_KEY=read-id SCCACHE_R2_READ_SECRET=read-secret' }, "off and on");
    assert.equal(got.wrapper, "sccache");
    assert.match(got.shell.CARGO_BUILD_RUSTFLAGS, /=\/pill-src /);
  });

  test(`boat-rust-env.sh (${name}): a server that is up is used only if it caches where asked`, { skip }, () => {
    const R2 = "s3, name: pill-sccache, prefix: /pill-rust/";
    for (const [env, at, used] of [
      [READ, R2, true],
      [{ ...READ, SCCACHE_BUCKET: "b", SCCACHE_S3_KEY_PREFIX: "/p/" }, "s3, name: b, prefix: /p/", true],
      [BUCKET, R2, true],
      [{ PILL_SCCACHE: "1", SCCACHE_DIR: "/d" }, 'Local disk: "/d"', true],
      [READ, 'Local disk: "/root/.cache/sccache"', false],
      [READ, "s3, name: other, prefix: /pill-rust/", false],
      [READ, "s3, name: pill-sccache, prefix: /pill-rust-old/", false],
      [READ, "", false],
      [BUCKET, 'Local disk: "/d"', false],
      [{ PILL_SCCACHE: "1", SCCACHE_DIR: "/d" }, R2, false],
      [{ PILL_SCCACHE: "1", SCCACHE_DIR: "/d" }, 'Local disk: "/d/e"', false],
    ]) {
      const what = `${JSON.stringify(env)} with one at ${at}`;
      const got = sc({ sccache: upAt(at), env }, what);
      assert.equal(got.wrapper, used ? "sccache" : "unset", what);
      if (used) assert.equal(got.r.stderr, "", what);
      else assert.match(got.r.stderr, /^boat-rust-env: sccache's server would not start .*; building without it\n$/, what);
    }
    // One socket for each way of starting it, whatever address the caller names.
    const socket = (env) => sc({ sccache: "exit 0", env: { SCCACHE_BASEDIRS: "/x", SCCACHE_SERVER_UDS: "/tmp/mine.sock", SCCACHE_SERVER_PORT: "4226", ...env } }, JSON.stringify(env)).shell.SCCACHE_SERVER_UDS;
    const ways = [READ, { ...READ, SCCACHE_R2_READ_KEY: "other" }, { ...READ, SCCACHE_BUCKET: "b" }, { ...READ, SCCACHE_ENDPOINT: "https://e" }, { ...READ, SCCACHE_S3_KEY_PREFIX: "p" }, BUCKET, { ...BUCKET, SCCACHE_S3_RW_MODE: "READ_ONLY" }, { PILL_SCCACHE: "1", SCCACHE_DIR: "/d" }, { PILL_SCCACHE: "1", SCCACHE_DIR: "/e" }, { PILL_SCCACHE: "1", SCCACHE_DIR: "/d", PILL_SCCACHE_REMAP: "1" }].map(socket);
    for (const at of ways) assert.match(at, SOCKET);
    assert.equal(new Set(ways).size, ways.length, ways.join("\n"));
    assert.equal(socket(READ), ways[0], "the same each time");
  });

  test(`boat-rust-env.sh (${name}): sccache's socket is never put in a folder that is a link`, { skip }, () => {
    // As another user could leave in /tmp. `id` says a uid of this test's own, so the real one's folder is not touched.
    const uid = `9${process.pid}${name.length}`;
    const at = `/tmp/pill-sccache-${uid}`;
    const elsewhere = mkdtempSync(join(dir, "elsewhere-"));
    chmodSync(elsewhere, 0o755);
    const before = `id() { echo ${uid}; }`;
    try {
      for (const env of [READ, BUCKET, { PILL_SCCACHE: "1" }]) {
        const what = JSON.stringify(env);
        rmSync(at, { recursive: true, force: true });
        const own = sc({ sccache: "exit 0", env, before }, `${what}, a folder of its own`);
        assert.equal(own.wrapper, "sccache", what);
        assert.ok(own.shell.SCCACHE_SERVER_UDS.startsWith(`${at}/`), what);
        rmSync(at, { recursive: true });
        symlinkSync(elsewhere, at);
        const got = sc({ sccache: "exit 0", env, before }, `${what}, a link`);
        assert.equal(got.wrapper, "unset", what);
        assert.equal(got.shell.SCCACHE_SERVER_UDS, undefined, what);
        assert.equal(got.scLog, "", `${what}: no server started`);
        assert.match(got.r.stderr, /^boat-rust-env: sccache's server would not start .*; building without it\n$/, what);
        assert.deepEqual(readdirSync(elsewhere), [], what);
        assert.equal(statSync(elsewhere).mode & 0o777, 0o755, `${what}: the folder it names is left as it was`);
      }
    } finally {
      rmSync(at, { recursive: true, force: true });
    }
  });

  test(`boat-rust-env.sh (${name}): with Pill's R2 keys, a server that will not start leaves the build to rustc`, { skip }, () => {
    const flags = `--remap-path-prefix=${realpathSync(REPO)}=/pill-src --remap-path-prefix=`;
    for (const env of [READ, { ...READ, PILL_SCCACHE: "1" }, { ...READ, RUSTC_WRAPPER: "sccache" }]) {
      const got = sc({ sccache: "echo 'sccache: error: Server startup failed: cache storage failed to read' >&2; exit 2", env }, JSON.stringify(env));
      assert.equal(got.wrapper, "unset");
      assert.equal(got.shell.SCCACHE_SERVER_UDS, undefined);
      assert.equal(got.r.stderr, "boat-rust-env: sccache's server would not start (bucket pill-sccache); building without it\n");
      assert.ok(got.shell.CARGO_BUILD_RUSTFLAGS.startsWith(flags), "the flags stay, or cargo would rebuild a warm target/");
    }
    // Not installed, or a wrapper of the caller's own: nothing is started.
    assert.equal(sc({ sccache: null, bare: true, env: READ }, "no sccache").wrapper, "unset");
    const mine = sc({ sccache: "exit 0", env: { ...READ, RUSTC_WRAPPER: "mine" } }, "own wrapper");
    assert.equal(mine.wrapper, "mine");
    assert.equal(mine.scLog, "");
    assert.equal(mine.shell.CARGO_BUILD_RUSTFLAGS, undefined);
  });

  test(`boat-rust-env.sh (${name}): PILL_SCCACHE_REMAP=1 makes a disk cache's keys and flags a sandbox's own`, { skip }, () => {
    const DISK = { PILL_SCCACHE: "1", SCCACHE_DIR: "/d" };
    const got = sc({ sccache: "exit 0", env: { ...DISK, PILL_SCCACHE_REMAP: "1" } }, "remap");
    const r2 = sc({ sccache: "exit 0", env: READ }, "R2");
    const same = (v, home) => v.replaceAll(home, "~");
    for (const k of ["CARGO_BUILD_RUSTFLAGS", "SCCACHE_BASEDIRS", "SCCACHE_BASEDIRS_VERBATIM_ENV_DEPS"]) assert.equal(same(got.shell[k], got.home), same(r2.shell[k], r2.home), k);
    assert.equal(got.server.SCCACHE_DIRECT, "false", "C files keyed as in a bucket");
    assert.equal(got.server.SCCACHE_BUCKET, undefined);
    const plain = sc({ sccache: "exit 0", env: DISK }, "no remap");
    for (const k of ["CARGO_BUILD_RUSTFLAGS", "SCCACHE_BASEDIRS"]) assert.equal(plain.shell[k], undefined, k);
    assert.equal(plain.server.SCCACHE_DIRECT, undefined);
  });

  test(`boat-rust-env.sh (${name}): PILL_RELEASE_CLEAN=1 and PILL_SCCACHE=0 keep sccache off, whatever is set`, { skip }, () => {
    const all = { ...BUCKET, ...READ, ...WRITE };
    const CLEAN = [{ PILL_RELEASE_CLEAN: "1" }, { PILL_RELEASE_CLEAN: "1", PILL_SCCACHE: "1" }, { PILL_RELEASE_CLEAN: "true", PILL_SCCACHE: "auto" }];
    for (const off of [...CLEAN, { PILL_SCCACHE: "0" }]) {
      // Exported empty, which overrides a Cargo config file's; unset would not.
      const none = off.PILL_RELEASE_CLEAN ? "" : "unset";
      for (const wrapper of [undefined, "sccache", "/opt/bin/sccache"]) {
        const what = JSON.stringify({ ...off, wrapper });
        const got = sc({ sccache: "exit 0", env: { ...all, ...off, ...(wrapper ? { RUSTC_WRAPPER: wrapper, CARGO_BUILD_RUSTC_WRAPPER: wrapper } : {}) } }, what);
        assert.equal(got.wrapper, none, what);
        assert.equal(got.shell.CARGO_BUILD_RUSTC_WRAPPER, undefined, what);
        assert.equal(got.shell.SCCACHE_BASEDIRS, undefined, what);
        assert.equal(got.scLog, "", `${what}: sccache not run`);
        assert.equal(got.r.stderr, "", what);
      }
    }
    // A wrapper that is not sccache is the caller's, but for a clean release, which runs none.
    assert.equal(sc({ sccache: "exit 0", env: { ...all, PILL_SCCACHE: "0", RUSTC_WRAPPER: "/opt/remap" } }, "own").wrapper, "/opt/remap");
    for (const off of CLEAN) {
      const got = sc({ sccache: "exit 0", env: { ...all, ...off, RUSTC_WRAPPER: "/opt/remap", RUSTC_WORKSPACE_WRAPPER: "sccache", CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER: "sccache" } }, "clean, every wrapper");
      assert.equal(got.shell.RUSTC_WRAPPER, "");
      assert.equal(got.shell.RUSTC_WORKSPACE_WRAPPER, "");
      assert.equal(got.shell.CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER, undefined);
    }
    // Turned off in a shell where it was on: nothing of it stays.
    const after = sc({ sccache: "exit 0", env: READ, before: '. "$1"; export PILL_RELEASE_CLEAN=1' }, "clean after").shell;
    assert.deepEqual(after, { RUSTC_WRAPPER: "", RUSTC_WORKSPACE_WRAPPER: "" });
    for (const v of ["", "0"]) assert.equal(sc({ sccache: "exit 0", env: { ...READ, PILL_RELEASE_CLEAN: v } }, `clean='${v}'`).wrapper, "sccache");
  });
}

// --- real sccache, a stand-in bucket ---

// Real builds, where cargo and the pinned sccache are installed (CI's
// e2e-harness-unit-tests has no sccache; a sandbox has after boat-rust-tools.sh).
// Two checkouts of one little workspace, at two paths with two CARGO_HOMEs, as
// a sandbox and sccache-warm.yml's runner have: `leaf` (its source written by
// a build script), `mid` (on leaf, and on the proc macro `mac`) and `where`
// (which reads its own CARGO_MANIFEST_DIR) are cached; `mac`, the build
// script and `app`, a program, are not, as nothing that links is.
const SCCACHE = which("sccache");
const CAN_BUILD = !!BASH && !!which("cargo") && !!which("cc") && SCCACHE && spawnSync(SCCACHE, ["--version"], { encoding: "utf8" }).stdout.trim() === "sccache 0.21.0";
// What a build does after cargo's: a C file by sccache, as a build script's cc does.
const AND_C = '[ -z "${RUSTC_WRAPPER-}" ] || sccache cc -O2 -c c/add.c -o add.o';
const real = { skip: !CAN_BUILD && "cargo, cc and sccache 0.21.0 are not all installed" };

function checkout(at) {
  const put = (rel, body) => {
    mkdirSync(dirname(join(at, rel)), { recursive: true });
    writeFileSync(join(at, rel), body);
  };
  const crate = (name, src, deps = "") => {
    put(`pill/${name}/Cargo.toml`, `[package]\nname = "${name}"\nversion = "0.1.0"\nedition = "2021"\n[dependencies]\n${deps}`);
    put(`pill/${name}/src/${name === "app" ? "main" : "lib"}.rs`, src);
  };
  put("pill/Cargo.toml", '[workspace]\nresolver = "2"\nmembers = ["leaf", "mac", "mid", "where", "app"]\n');
  crate("leaf", 'include!(concat!(env!("OUT_DIR"), "/leaf.rs"));\n');
  put("pill/leaf/build.rs", 'fn main() {\n    std::fs::write(std::env::var("OUT_DIR").unwrap() + "/leaf.rs", "pub fn leaf() -> u32 { 40 }").unwrap();\n}\n');
  crate("mac", "#[proc_macro]\npub fn two(_: proc_macro::TokenStream) -> proc_macro::TokenStream { \"2u32\".parse().unwrap() }\n", "[lib]\nproc-macro = true\n");
  crate("mid", "pub fn mid() -> u32 { leaf::leaf() + mac::two!() }\n", 'leaf = { path = "../leaf" }\nmac = { path = "../mac" }\n');
  crate("where", 'pub fn at() -> &\'static str { env!("CARGO_MANIFEST_DIR") }\n');
  crate("app", 'fn main() { println!("{} {}", mid::mid(), r#where::at()); }\n', 'mid = { path = "../mid" }\nwhere = { path = "../where" }\n');
  put("pill/c/add.c", '#include "add.h"\nint add(int a) { return a + ADD; }\n');
  put("pill/c/add.h", "#define ADD 2\n");
  for (const f of [".cargo/config.toml", "scripts/fast-link"]) cpSync(join(PILL_ROOT, f), join(at, "pill", f), { recursive: true });
  return at;
}

// Runs `f` with a stand-in bucket and a sandbox maker, and stops every server after.
async function withBucket(f) {
  const s3 = spawn(process.execPath, [join(PILL_ROOT, "e2e/lib/mock-s3.mjs")], { stdio: ["ignore", "pipe", "inherit"], env: { ...process.env, MOCK_S3_KEYS: JSON.stringify({ "read-id": "read-secret", "write-id": "write-secret", "own-id": "own-secret" }) } });
  const boxes = [];
  try {
    const url = `http://127.0.0.1:${await new Promise((ok, no) => {
      s3.stdout.once("data", (d) => ok(String(d).trim()));
      s3.once("exit", () => no(new Error("mock-s3.mjs ended")));
    })}`;
    const box = (what, env) => {
      const home = realpathSync(mkdtempSync(join(dir, `${what}-`)));
      const root = checkout(join(home, "work"));
      const vars = { PATH: process.env.PATH, HOME: home, CARGO_HOME: join(home, ".cargo"), RUSTUP_HOME: process.env.RUSTUP_HOME || join(process.env.HOME, ".rustup"), ...(process.env.RUSTUP_TOOLCHAIN ? { RUSTUP_TOOLCHAIN: process.env.RUSTUP_TOOLCHAIN } : {}), PILL_PREFLIGHT: "0", SCCACHE_ENDPOINT: url, ...env };
      const run = (cmd) => spawnSync(BASH, ["-c", cmd], { encoding: "utf8", cwd: join(root, "pill"), env: vars });
      boxes.push(run);
      const STATS = "sccache --show-stats --stats-format json > stats.json";
      return {
        root,
        run,
        source: () => run(SOURCE),
        // Builds after `. boat-rust-env.sh`; its counts, and what `app` prints.
        build(before = "true", after = "true") {
          rmSync(join(root, "pill/stats.json"), { force: true });
          const r = run(`set -e; ${SOURCE}; ${before}; cargo build --offline; ${after}; if [ -n "\${RUSTC_WRAPPER-}" ]; then sleep 1; ${STATS}; fi; target/debug/app`);
          const file = join(root, "pill/stats.json");
          const s = existsSync(file) ? JSON.parse(readFileSync(file, "utf8")).stats : null;
          const sum = (o) => Object.values(o?.counts ?? {}).reduce((a, b) => a + b, 0);
          return { r, said: r.stdout.trim(), stats: s && { hits: sum(s.cache_hits), misses: sum(s.cache_misses), writes: s.cache_writes, writeErrors: s.cache_write_errors } };
        },
      };
    };
    const s3stats = async () => (await fetch(`${url}/_stats`)).json();
    const s3mode = (q) => fetch(`${url}/_mode?${q}`, { method: "POST" });
    await f({ box, s3stats, s3mode, url });
  } finally {
    for (const run of boxes) run('[ ! -f "$HOME/sockets" ] || sort -u "$HOME/sockets" | while read -r s; do SCCACHE_SERVER_UDS="$s" sccache --stop-server >/dev/null 2>&1; done');
    s3.kill();
  }
}

// Sourced, and its server's socket noted for withBucket to stop.
const SOURCE = `. "${ENV_SH}"; [ -z "\${PILL_SCCACHE_UDS_AUTO-}" ] || echo "$PILL_SCCACHE_UDS_AUTO" >> "$HOME/sockets"`;

const R2_READ = { SCCACHE_R2_READ_KEY: "read-id", SCCACHE_R2_READ_SECRET: "read-secret" };
const R2_WRITE = { SCCACHE_R2_WRITE_KEY: "write-id", SCCACHE_R2_WRITE_SECRET: "write-secret" };
const UPLOAD = join(PILL_ROOT, "scripts/ci/upload-sccache-r2.mjs");
const uploads = (from, env) => spawnSync(process.execPath, [UPLOAD, from], { encoding: "utf8", env: { PATH: process.env.PATH, ...env } });

test("real sccache: what main compiled on its disk and upload-sccache-r2.mjs sent is a sandbox's hits, at another path, with a token that can only read", real, async () => {
  await withBucket(async ({ box, s3stats, s3mode, url }) => {
    // sccache-warm.yml's compile: no key, a cache on its disk.
    const main = box("main", { PILL_SCCACHE: "1", PILL_SCCACHE_REMAP: "1" });
    const cache = join(main.root, "../sccache-local");
    let got = main.build(`export SCCACHE_DIR="${cache}"; ${SOURCE}`, AND_C);
    assert.equal(got.r.status, 0, got.r.stderr);
    assert.equal(got.said, `42 ${main.root}/pill/where`);
    assert.deepEqual(got.stats, { hits: 0, misses: 4, writes: 4, writeErrors: 0 });
    assert.deepEqual((await s3stats()).requests, {}, "the bucket is never asked");

    // Its upload: every entry, then none of them again.
    let sent = uploads(cache, { ...R2_WRITE, SCCACHE_ENDPOINT: url });
    assert.equal(sent.status, 0, sent.stderr);
    assert.match(sent.stdout, /^upload-sccache-r2: 4 entries: 4 sent \(0\.\d MiB\), 0 already there\n$/);
    let s3 = await s3stats();
    assert.equal(s3.objects, 4);
    assert.deepEqual(s3.keys, ["write-id"]);
    assert.deepEqual(s3.requests, { "HEAD 404": 4, "PUT 200": 4 });
    sent = uploads(cache, { ...R2_WRITE, SCCACHE_ENDPOINT: url });
    assert.match(sent.stdout, /: 0 sent \(0\.0 MiB\), 4 already there\n$/, sent.stderr);

    await s3mode("put=403");
    const sandbox = box("sandbox", { ...R2_READ, AWS_ACCESS_KEY_ID: "own-id", AWS_SECRET_ACCESS_KEY: "own-secret", AWS_SESSION_TOKEN: "own-token" });
    got = sandbox.build("true", AND_C);
    assert.equal(got.r.status, 0, got.r.stderr);
    // `leaf`, `mid` and the C file hit. `where` reads its own path: compiled here, and says here.
    assert.equal(got.stats.hits, 3);
    assert.equal(got.stats.misses, 1);
    assert.equal(got.said, `42 ${sandbox.root}/pill/where`);
    // A miss is never sent: no PUT to be refused.
    writeFileSync(join(sandbox.root, "pill/leaf/src/lib.rs"), "pub fn leaf() -> u32 { 41 }\n");
    got = sandbox.build();
    assert.equal(got.r.status, 0, got.r.stderr);
    assert.match(got.said, /^43 /);
    assert.equal(got.stats.writes, 0);
    s3 = await s3stats();
    assert.equal(s3.requests["PUT 403"], undefined, JSON.stringify(s3));
    assert.ok(s3.requests["GET 200"] >= 3 && s3.requests["GET 404"] >= 1, JSON.stringify(s3));
    assert.deepEqual(s3.keys, ["read-id"], "never the caller's own");
    assert.equal(s3.tokens, 0, "nor their session token");
    // Cargo takes what came from the cache as built: nothing to do again, nor with the bucket gone.
    assert.doesNotMatch(sandbox.run(`${SOURCE}; cargo build --offline`).stderr, /Compiling/);
    const gone = sandbox.run(`export SCCACHE_ENDPOINT=http://127.0.0.1:1; ${SOURCE}; cargo build --offline`);
    assert.match(gone.stderr, /building without it/);
    assert.doesNotMatch(gone.stderr, /Compiling/, "the flags do not come and go with the bucket");
  });
});

test("real sccache: a server that is up is used again only by who would have started the same one", real, async () => {
  await withBucket(async ({ box }) => {
    const at = (b, env = "true") => b.run(`${env}; ${SOURCE}; echo "\${RUSTC_WRAPPER-none} \${SCCACHE_SERVER_UDS-none}"; [ -z "\${RUSTC_WRAPPER-}" ] || sccache --show-stats | grep "Cache location"`);
    const b = box("reuse", R2_READ);
    const first = at(b);
    assert.match(first.stdout, /^sccache \/tmp\/pill-sccache-\d+\/r2-\w+\.sock\nCache location +s3, name: pill-sccache, prefix: \/pill-rust\/\n$/, first.stderr);
    assert.equal(at(b).stdout, first.stdout, "the same one");
    // On the disk, in the same shell's terms: another server, never the bucket's.
    const disk = at(b, "unset SCCACHE_R2_READ_KEY; export PILL_SCCACHE=1");
    assert.match(disk.stdout, /\/disk-\w+\.sock\nCache location +Local disk: /, disk.stderr);
    // The bucket's server gone, a client starts one of its own there, which caches on the disk: not taken for it.
    const usurped = b.run(`${SOURCE}; sccache --stop-server >/dev/null; sccache rustc --crate-name x --crate-type lib --emit=dep-info,metadata,link --out-dir . mid/../where/src/lib.rs; sccache --show-stats | grep "Cache location"`);
    assert.match(usurped.stdout, /Local disk: /, usurped.stderr);
    const after = at(b);
    assert.equal(after.stdout, "none none\n");
    assert.match(after.stderr, /building without it/);
  });
});

test("real sccache: a PUT answered 403 never fails a build, at the server's start or in the middle", real, async () => {
  await withBucket(async ({ box, s3stats, s3mode }) => {
    await s3mode("put=403");
    // Not told it may only read (the caller's own bucket): it finds out at the start.
    const own = { SCCACHE_BUCKET: "b", AWS_ACCESS_KEY_ID: "own-id", AWS_SECRET_ACCESS_KEY: "own-secret" };
    let got = box("told", own).build();
    assert.equal(got.r.status, 0, got.r.stderr);
    assert.equal(got.stats.misses, 3);
    assert.deepEqual((await s3stats()).requests["PUT 403"], 1, ".sccache_check alone");
    // It could write when it started and cannot any more: each upload is refused once, and the build goes on.
    await s3mode("put=200");
    const b = box("revoked", { ...own, SCCACHE_BUCKET: "b2" });
    assert.equal(b.source().status, 0);
    await s3mode("put=403");
    got = b.build();
    assert.equal(got.r.status, 0, got.r.stderr);
    assert.match(got.said, /^42 /);
    assert.equal(got.stats.writes, 0);
    assert.equal(got.stats.writeErrors, 3);
    // Sourced again, `--start-server` looks at the bucket before it finds the socket taken: that is the fourth.
    const { refused } = await s3stats();
    assert.equal(refused.filter((o) => o.endsWith("/.sccache_check")).length, 1, refused.join("\n"));
    assert.equal(refused.length, 4, refused.join("\n"));
    assert.equal(new Set(refused).size, 4, "no object tried twice");
  });
});

test("real sccache: no bucket, a refused key, a server gone or a clean release all build with rustc", real, async () => {
  await withBucket(async ({ box, s3stats, s3mode }) => {
    const plain = (got) => {
      assert.equal(got.r.status, 0, got.r.stderr);
      assert.match(got.said, /^42 /);
    };
    let got = box("nowhere", { ...R2_READ, SCCACHE_ENDPOINT: "http://127.0.0.1:1" }).build();
    plain(got);
    assert.equal(got.stats, null);
    assert.match(got.r.stderr, /sccache's server would not start \(bucket pill-sccache\); building without it/);

    await s3mode("get=403");
    got = box("refused", R2_READ).build();
    plain(got);
    assert.equal(got.stats, null);

    await s3mode("get=200");
    got = box("clean", { ...R2_READ, ...R2_WRITE, PILL_RELEASE_CLEAN: "1", RUSTC_WRAPPER: "sccache" }).build();
    plain(got);
    assert.equal(got.stats, null);
    assert.deepEqual((await s3stats()).requests, {}, "the bucket is never asked");
    // A Cargo config file's sccache, and the workspace's wrapper: neither runs.
    const file = box("config", { ...R2_READ, PILL_RELEASE_CLEAN: "1", RUSTC_WORKSPACE_WRAPPER: "sccache", SCCACHE_DIR: join(dir, "config-cache"), SCCACHE_SERVER_UDS: join(tmpdir(), `pill-config-${process.pid}.sock`) });
    mkdirSync(join(file.root, "../.cargo"), { recursive: true });
    writeFileSync(join(file.root, "../.cargo/config.toml"), '[build]\nrustc-wrapper = "sccache"\nrustc-workspace-wrapper = "sccache"\n');
    plain(file.build());
    assert.ok(!existsSync(join(dir, "config-cache")), "sccache never ran");
    // They would have, unasked.
    const would = file.run("unset RUSTC_WORKSPACE_WRAPPER; export CARGO_INCREMENTAL=0; cargo clean -q; cargo build --offline; sccache --stop-server >/dev/null");
    assert.ok(existsSync(join(dir, "config-cache")), would.stderr);

    // The server gone after the shell was set up, and the bucket refusing from then on.
    plain(box("gone", R2_READ).build("sccache --stop-server >/dev/null"));
    const late = box("late", R2_READ);
    assert.equal(late.source().status, 0);
    await s3mode("get=403");
    plain(late.build());
  });
});

// --- upload-sccache-r2.mjs ---

// A disk cache of `n` entries, sccache's own shape.
function diskCache(n = 3) {
  const at = mkdtempSync(join(dir, "disk-"));
  writeFileSync(join(at, "CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55\n");
  const keys = Array.from({ length: n }, (_, i) => createHash("sha256").update(String(i)).digest("hex"));
  for (const k of keys) {
    mkdirSync(join(at, k[0], k[1]), { recursive: true });
    writeFileSync(join(at, k[0], k[1], k), `PK\x03\x04${k}`);
  }
  return { at, keys, path: (k) => join(at, k[0], k[1], k) };
}

test("upload-sccache-r2.mjs signs as AWS's own worked example does", () => {
  // "Example: GET Object", Signature Version 4's header-based authentication (Amazon S3 API reference).
  const got = sign({
    method: "GET",
    url: new URL("https://examplebucket.s3.amazonaws.com/test.txt"),
    headers: { range: "bytes=0-9" },
    bodyHash: createHash("sha256").update("").digest("hex"),
    keyId: "AKIAIOSFODNN7EXAMPLE",
    secret: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
    region: "us-east-1",
    now: new Date("2013-05-24T00:00:00Z"),
  });
  assert.equal(got.authorization, "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request,SignedHeaders=host;range;x-amz-content-sha256;x-amz-date,Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41");
});

test("upload-sccache-r2.mjs sends nothing at all when one thing in the folder is not a cache entry", async () => {
  await withBucket(async ({ s3stats, url }) => {
    const env = { ...R2_WRITE, SCCACHE_ENDPOINT: url };
    const key = "ab".padEnd(64, "0");
    const put = (at, rel, body = "PK\x03\x04") => {
      mkdirSync(dirname(join(at, rel)), { recursive: true });
      writeFileSync(join(at, rel), body);
    };
    for (const [what, spoil, said] of [
      ["a file beside the entries", (c) => put(c.at, "stats", "{}"), /"stats" is not part of/],
      ["a preprocessor cache", (c) => put(c.at, "preprocessor/a/b/c/x"), /"preprocessor" is not part of/],
      ["a folder that is no digit", (c) => put(c.at, "a/zz/x"), /"a\/zz" is not part of/],
      ["a key somewhere else's", (c) => put(c.at, `c/d/${key}`), /is not a cache key in its place/],
      ["a short key", (c) => put(c.at, "a/b/ab12"), /is not a cache key in its place/],
      ["an upper-case key", (c) => put(c.at, `a/b/${key.toUpperCase()}`), /is not a cache key in its place/],
      ["a temporary file", (c) => put(c.at, "a/b/.sccachetmpX"), /is not a cache key in its place/],
      ["a folder for a key", (c) => mkdirSync(join(c.at, "a/b", key), { recursive: true }), /is not a plain file/],
      ["a link for a key", (c) => (mkdirSync(join(c.at, "a/b"), { recursive: true }), symlinkSync("/etc/passwd", join(c.at, "a/b", key))), /is not a plain file/],
      ["a link for a folder", (c) => (rmSync(join(c.at, "a"), { recursive: true, force: true }), symlinkSync(c.at, join(c.at, "a"))), /"a" is not a folder/],
      ["a link for the tag", (c) => (rmSync(join(c.at, "CACHEDIR.TAG")), symlinkSync("/etc/passwd", join(c.at, "CACHEDIR.TAG"))), /"CACHEDIR\.TAG" is not part of/],
      ["not sccache's zip", (c) => put(c.at, `a/b/${key}`, "#!/bin/sh"), /is not a sccache entry/],
      ["an empty entry", (c) => put(c.at, `a/b/${key}`, ""), /is not a sccache entry/],
    ]) {
      const c = diskCache();
      spoil(c);
      const r = uploads(c.at, env);
      assert.equal(r.status, 1, what);
      assert.match(r.stderr, said, what);
      assert.match(r.stderr, /: nothing uploaded\n$/, what);
    }
    assert.match(uploads(mkdtempSync(join(dir, "empty-")), env).stderr, /holds no cache entry/);
    assert.deepEqual((await s3stats()).requests, {}, "not one request");
  });
});

test("upload-sccache-r2.mjs writes over nothing, says what failed, and never prints a key", async () => {
  await withBucket(async ({ s3stats, s3mode, url }) => {
    const env = { ...R2_WRITE, SCCACHE_ENDPOINT: url };
    const c = diskCache(40);
    let r = uploads(c.at, env);
    assert.equal(r.status, 0, r.stderr);
    assert.match(r.stdout, /40 entries: 40 sent/);
    const object = (k) => fetch(`${url}/pill-sccache/pill-rust/${k[0]}/${k[1]}/${k[2]}/${k}`).then((x) => x.text());
    assert.equal(await object(c.keys[0]), `PK\x03\x04${c.keys[0]}`, "one folder deeper than on the disk");
    // Another object under a key that is there: the first stays, and one that is new goes.
    writeFileSync(c.path(c.keys[0]), "PK\x03\x04other");
    const extra = "ab".padEnd(64, "1");
    mkdirSync(join(c.at, "a/b"), { recursive: true });
    writeFileSync(join(c.at, "a/b", extra), "PK\x03\x04new");
    r = uploads(c.at, env);
    assert.match(r.stdout, /41 entries: 1 sent .* 40 already there/, r.stderr);
    assert.equal(await object(c.keys[0]), `PK\x03\x04${c.keys[0]}`);
    // One that came in after HEAD looked: PUT's own condition holds.
    await assert.doesNotReject(upload([{ file: c.path(c.keys[0]), object: "x/y/z/raced", size: 9 }], { ...at(url), pause: 1 }));
    await s3mode("get=404");
    assert.deepEqual(await upload([{ file: c.path(c.keys[0]), object: "x/y/z/raced", size: 9 }], { ...at(url), pause: 1 }), { sent: 0, bytes: 0, there: 1 });
    assert.equal((await s3stats()).requests["PUT 412"], 1);
    await s3mode("get=200&put=200");

    // Refused: said once, tried once a worker, no key in it.
    const other = diskCache(40);
    const fresh = { ...env, SCCACHE_S3_KEY_PREFIX: "fresh" };
    await s3mode("put=403");
    r = uploads(other.at, fresh);
    assert.equal(r.status, 1);
    assert.match(r.stderr, /^upload-sccache-r2: PUT \S+: 403 AccessDenied \(until then 0 sent \(0\.0 MiB\), 0 already there\)\n$/);
    assert.ok((await s3stats()).requests["PUT 403"] <= 16, "not tried again");
    await s3mode("put=200");
    r = uploads(other.at, { ...fresh, SCCACHE_R2_WRITE_SECRET: "wrong" });
    assert.match(r.stderr, /403/);
    // A server that fails for a while is asked again.
    await s3mode("put=503&times=3");
    assert.equal((await upload([{ file: other.path(other.keys[0]), object: "x/y/z/later", size: 9 }], { ...at(url), pause: 1 })).sent, 1);
    // Never in the clear to anywhere but this machine, nor with half a key.
    assert.match(uploads(c.at, { ...env, SCCACHE_ENDPOINT: "http://203.0.113.1" }).stderr, /is not https/);
    assert.match(uploads(c.at, { ...env, SCCACHE_S3_KEY_PREFIX: "a/../b" }).stderr, /is not a plain name/);
    assert.match(uploads(c.at, { SCCACHE_R2_WRITE_KEY: "write-id" }).stderr, /are not set/);
    assert.doesNotMatch(r.stdout + r.stderr, /write-(id|secret)|wrong/);
  });
});
const at = (endpoint) => ({ endpoint, bucket: "pill-sccache", region: "auto", prefix: "pill-rust", keyId: "write-id", secret: "write-secret" });

// --- sccache-warm.yml ---

test("sccache-warm.yml: from main alone, its write keys never on a machine that builds, and nothing set that changes a key", () => {
  const text = readFileSync(join(REPO, ".github/workflows/sccache-warm.yml"), "utf8").split("\n").filter((l) => !/^\s*#/.test(l)).join("\n");
  assert.match(text, /^on:\n {2}push:\n {4}branches: \[main\]\n {2}workflow_dispatch:\n\n/m, "no pull request, no other branch");
  assert.match(text, /^permissions:\n {2}contents: read\n\n/m);
  assert.equal(text.match(/permissions:/g).length, 1, "no job asks for more");
  assert.match(text, /group: sccache-warm-main\n {2}cancel-in-progress: false\n/);
  const [top, ...rest] = text.split(/^ {2}(?=\w+:\n {4}name:)/m);
  const jobs = Object.fromEntries(rest.map((j) => [/^\w+/.exec(j)[0], j]));
  assert.deepEqual(Object.keys(jobs), ["gate", "compile", "upload"]);
  assert.ok(!top.includes("secrets."));
  const steps = (job) => jobs[job].split(/^ {6}- /m).slice(1);
  for (const [name, job] of Object.entries(jobs)) {
    assert.match(job, /^ {4}if: \$\{\{ github\.ref == 'refs\/heads\/main'( && [^|]*)? \}\}$/m, `${name}: main alone, by hand too`);
    assert.match(job, /^ {4}runs-on: ubuntu-24\.04$/m, `${name}: a sandbox's own system`);
    for (const step of steps(name)) {
      const uses = /^(?:.*\n\s+)?uses: (.*)$/m.exec(step)?.[1];
      if (uses) assert.match(uses, /^actions\/[\w-]+@[0-9a-f]{40} # v\d/, `${name}: pinned, GitHub's own`);
      if (uses?.startsWith("actions/checkout@")) assert.match(step, /^ {10}persist-credentials: false$/m, name);
    }
  }
  // The keys: the environment's, in one step of each job that has them, and there nothing is built.
  for (const name of ["gate", "upload"]) {
    assert.match(jobs[name], /^ {4}environment: sccache-warm$/m, name);
    assert.equal(steps(name).filter((s) => s.includes("secrets.")).length, 1, name);
    assert.ok(!jobs[name].split(/^ {4}steps:/m)[0].includes("secrets."), `${name}: not for the whole job`);
    assert.doesNotMatch(jobs[name], /\b(cargo|rustc|rustup|sccache --|cc|make|npm|npx|pip|apt|apt-get|sudo|curl)\b|\.sh\b/, `${name}: no compiler, no package`);
  }
  assert.equal(jobs.upload.match(/^ {8}run: (.*)$/gm).length, 1);
  assert.match(jobs.upload, /^ {8}run: node pill\/scripts\/ci\/upload-sccache-r2\.mjs "\$RUNNER_TEMP\/sccache-local"$/m);
  assert.doesNotMatch(readFileSync(UPLOAD, "utf8"), /from "(?!node:)|import\(|child_process|require\(/, "Node alone, and nothing run");
  assert.doesNotMatch(jobs.compile, /secrets\b|environment:|WRITE|SCCACHE_R2|AWS_/, "compile: no key of any kind");
  assert.match(jobs.gate, /enabled: \$\{\{ steps\.keys\.outputs\.enabled \}\}/);
  assert.match(jobs.compile, /^ {4}needs: \[gate\]\n {4}if: .*needs\.gate\.outputs\.enabled == 'true'/m);
  assert.match(jobs.upload, /^ {4}needs: \[compile\]\n {4}if: .*needs\.compile\.outputs\.packed == 'true'/m);
  assert.match(steps("compile").at(-1), /id: packed\n/, "said once all of it is done");
  assert.doesNotMatch(jobs.compile, /always\(\)|cancelled\(\)|failure\(\)/, "and not when some of it failed");
  // A sandbox's keys: each build sources what a sandbox does, told to key as one, and no more.
  assert.match(jobs.compile, /^ {6}PILL_SCCACHE: "1"\n {6}PILL_SCCACHE_REMAP: "1"\n {6}PILL_GIT_SHA: ""$/m, "no commit in pill-hub, as with no .git");
  assert.equal(text.match(/PILL_GIT_SHA/g).length, 1, "for the whole of compile, and nowhere else");
  const builds = steps("compile").filter((s) => /^\s+cargo /m.test(s));
  assert.equal(builds.length, 2);
  // pill-hub by itself too: --workspace gives its dependencies, and ours, other keys. target/ goes in between, or cargo would not build again what the first left. Never its unit tests, too big for the runner.
  assert.deepEqual(jobs.compile.match(/^ +(?:cargo|rm) .*$/gm).map((l) => l.trim()), [
    "cargo check --locked --workspace --all-targets --keep-going",
    "rm -rf target",
    "cargo check --locked -p pill-hub",
    "cargo test --locked -p pill-hub --test test_inventory --no-run",
    "rm -rf target",
    "cargo test --locked --workspace --exclude pill-hub --lib --no-run",
  ]);
  for (const s of builds) assert.match(s, /^ {10}\. scripts\/boat-rust-env\.sh\n {10}\[ "\$\{RUSTC_WRAPPER:-\}" = sccache \] \|\| .*exit 1; \}\n {10}cargo /m);
  // sccache hashes CARGO_* but these; RUSTFLAGS would replace the flags that take the paths out.
  assert.deepEqual(text.match(/\bCARGO_(?!TARGET_DIR\b|BUILD_)\w+/g), null, "no CARGO_* a sandbox would not have");
  assert.doesNotMatch(text, /RUSTFLAGS/);
});

test("pill-hub's generated code names no path of the checkout, which sccache would key it by", () => {
  const build = readFileSync(join(PILL_ROOT, "crates/hub/build.rs"), "utf8").split("\n").filter((l) => !/^\s*\/\//.test(l)).join("\n");
  assert.match(build, /join\("embedded_integrations\.rs"\)/);
  assert.match(build, /join\("stock_views\.rs"\)/);
  assert.doesNotMatch(build, /\benv!\(|include_(?:str|bytes)!/);
});

// --- offbox-verify.sh build ---

// offbox-verify.sh and boat-rust-env.sh in a tree of their own, run as `build`
// on a fake 15.6 GiB, 8 CPU box: cargo and npm are fakes, cargo logging the
// CARGO_BUILD_JOBS and arguments of each call.
function verifyBuild({ uname = "Linux", disk = 100 * GiB, fails = false, node = false, env: extra = {} } = {}) {
  const run = mkdtempSync(join(dir, "verify-"));
  const put = (rel, body, mode = 0o644) => {
    mkdirSync(dirname(join(run, rel)), { recursive: true });
    writeFileSync(join(run, rel), body);
    chmodSync(join(run, rel), mode);
  };
  put("pill/e2e/scripts/offbox-verify.sh", readFileSync(join(PILL_ROOT, "e2e/scripts/offbox-verify.sh")));
  put("pill/scripts/boat-rust-env.sh", readFileSync(ENV_SH));
  for (const f of ["target/release/pill-hub", "target/release/pill-sendblue", "target/release/examples/stand_in_node", "client/app/dist/index.html", "client/sync/dist/bench/scale.js"]) put(`pill/${f}`, "");
  put("meminfo", memTotal(15.6));
  put("shims/uname", `#!/bin/sh\necho ${uname}\n`, 0o755);
  put("shims/nproc", "#!/bin/sh\necho 8\n", 0o755);
  put("shims/npm", "#!/bin/sh\n", 0o755);
  put("shims/df", `#!/bin/sh\necho head; echo "none 0 0 ${disk} 0% /"\n`, 0o755);
  // pill-node is a workspace of its own: cargo leaves it in that one's target folder.
  put("pill/crates/node/Cargo.toml", "");
  put("shims/cargo", '#!/bin/sh\necho "jobs=${CARGO_BUILD_JOBS-unset} $*" >> "$HOME/cargo.log"\ncase "$*" in *"--bin pill-node"*) mkdir -p target/release && echo real > target/release/pill-node ;; esac\n', 0o755);
  const none = join(run, "none");
  const r = spawnSync(BASH, [join(run, "pill/e2e/scripts/offbox-verify.sh"), "build"], {
    encoding: "utf8",
    env: { PATH: `${join(run, "shims")}:${process.env.PATH}`, HOME: run, PILL_BOAT_MEMINFO: join(run, "meminfo"), PILL_BOAT_CGROUP_MEM_MAX: none, PILL_BOAT_SHM: none, PILL_BOAT_MOUNTS: none, ...extra },
  });
  if (fails) {
    assert.equal(r.status, 1, r.stderr);
    assert.ok(!existsSync(join(run, "cargo.log")), "no cargo ran");
    return { err: r.stderr };
  }
  assert.equal(r.status, 0, r.stderr);
  const builds = readFileSync(join(run, "cargo.log"), "utf8").split("\n").filter((l) => / build /.test(l));
  assert.equal(builds.length, node ? 4 : 3, "every release build ran");
  assert.equal(existsSync(join(run, "pill/target/release/pill-node")), node, "pill-node beside pill-hub, only when asked for");
  assert.ok(builds.every((l) => / build --release /.test(l)), builds.join("\n"));
  return { out: r.stdout, jobs: [...new Set(builds.map((l) => l.split(" ")[0]))] };
}

test("offbox-verify.sh build holds cargo's jobs to the memory on Linux, a caller's own kept", { skip: !BASH && "bash is not installed" }, () => {
  const got = verifyBuild();
  assert.deepEqual(got.jobs, ["jobs=2"]);
  assert.match(got.out, /^offbox-verify build: CARGO_BUILD_JOBS=2$/m);
  assert.deepEqual(verifyBuild({ env: { CARGO_BUILD_JOBS: "" } }).jobs, ["jobs=2"], "empty is not set");
  assert.deepEqual(verifyBuild({ env: { CARGO_BUILD_JOBS: "6" } }).jobs, ["jobs=6"], "the caller's");
  // Sized for a check earlier in the same shell: a release build's own count, not that.
  assert.deepEqual(verifyBuild({ env: { PILL_CARGO_BUILD_MODE: "check", CARGO_BUILD_JOBS: "8", PILL_CARGO_BUILD_JOBS_AUTO: "8" } }).jobs, ["jobs=2"], "check's count is not a release's");
  // A full disk stops it before cargo, unless the caller's PILL_PREFLIGHT=0 says to go on.
  assert.match(verifyBuild({ disk: 5 * GiB - 1, fails: true }).err, /under the 5 GiB a build needs/);
  assert.deepEqual(verifyBuild({ disk: 5 * GiB - 1, env: { PILL_PREFLIGHT: "0" } }).jobs, ["jobs=2"]);
  // Not Linux: cargo's own default.
  assert.deepEqual(verifyBuild({ uname: "Darwin" }).jobs, ["jobs=unset"], "a Mac");
});

test("offbox-verify.sh build with PILL_E2E_BUILD_NODE=1 puts pill-node beside pill-hub", { skip: !BASH && "bash is not installed" }, () => {
  assert.deepEqual(verifyBuild({ node: true, env: { PILL_E2E_BUILD_NODE: "1" } }).jobs, ["jobs=2"], "held to the memory too");
  verifyBuild({ env: { PILL_E2E_BUILD_NODE: "0" } });
});

// --- home-rust run ---

test("home-rust run hands the caller's PILL_PREFLIGHT to the VM's build, 1 unless set, and nothing but 0 or 1", { skip: !BASH && "bash is not installed" }, () => {
  // A stand-in ssh: keeps the script each call would run on the VM, and says the run ended 0.
  const ssh = join(dir, "home-ssh");
  writeFileSync(ssh, `#!/bin/sh\nfor a in "$@"; do last=$a; done\nprintf '%s\\n' "$last" >> "$HOME/ssh.log"\ncase "$last" in *.rc*gone*) echo 0 ;; esac\n`);
  chmodSync(ssh, 0o755);
  const run = (env) => {
    const home = mkdtempSync(join(dir, "home-"));
    const r = spawnSync(BASH, [join(PILL_ROOT, "scripts/home-rust"), "run", "vm1", "cargo", "clean"], { encoding: "utf8", env: { PATH: process.env.PATH, HOME: home, PILL_HOME_BUILDER_SSH: ssh, PILL_HOME_BUILDER_HOST: "vm.invalid", PILL_HOME_BUILDER_POLL_S: "0", ...env } });
    const log = join(home, "ssh.log");
    return { r, sent: existsSync(log) ? readFileSync(log, "utf8").replace(/\\/g, "") : "" };
  };
  for (const [env, want] of [[{}, 1], [{ PILL_PREFLIGHT: "0" }, 0], [{ PILL_PREFLIGHT: "1" }, 1]]) {
    const { r, sent } = run(env);
    assert.equal(r.status, 0, r.stderr);
    assert.match(sent, new RegExp(`export PILL_PREFLIGHT=${want} PILL_SCCACHE=1 .*boat-rust-env\\.sh && cargo clean`));
  }
  const bad = run({ PILL_PREFLIGHT: "0; reboot" });
  assert.notEqual(bad.r.status, 0);
  assert.match(bad.r.stderr, /PILL_PREFLIGHT is 0 or 1/);
  assert.doesNotMatch(bad.sent, /reboot/);
});
