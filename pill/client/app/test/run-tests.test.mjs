// tools/run-tests.mjs runs every test file in exactly one of its three passes, the ones that read the clock and the
// browser ones a file at a time, and names what failed; tools/built-dist.mjs takes dist/ as built only while the
// sources, the version, NODE_ENV, VITE_* and dist/ itself are those of the last whole build that wrote it, so
// `test:built` never tests an old build. tools/full-chrome-tests.mjs runs every swipe-back browser suite in chrome.sh's
// full Chrome, and fails where those suites would skip themselves.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, symlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { MOST, inTime } from "./in-time.mjs";
import { runDirectly } from "../tools/run-directly.mjs";
import { INPUTS, begin, end, given, stale } from "../tools/built-dist.mjs";
import { classify } from "../tools/list-unit-tests.mjs";
import { FULL_CHROME, LONG, passes, readsClock, unitConcurrency } from "../tools/run-tests.mjs";
import { parseShard, shardOf, shardPasses } from "../tools/test-shard.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const RUNNER = join(APP, "tools/run-tests.mjs");
const GiB = 1024 ** 3;
const scratch = mkdtempSync(join(tmpdir(), "pill-run-tests-"));
after(() => rmSync(scratch, { recursive: true, force: true }));

// Every test file read and lexed: seconds, so once.
const picked = classify();

test("the passes together run every test file once; those that read the clock, and the browser's, one at a time", () => {
  const all = passes(undefined, picked, 4);
  assert.deepEqual(all.map((p) => [p.name, p.concurrency]), [["unit", 4], ["unit (timed)", 1], ["browser", 1]]);
  const ran = all.flatMap((p) => p.files).sort();
  const inTest = readdirSync(join(APP, "test")).filter((f) => f.endsWith(".test.mjs")).map((f) => `test/${f}`);
  assert.deepEqual(ran.filter((f) => f.startsWith("test/")), [...inTest].sort());
  // One kept beside its code runs by itself, or through the file in test/ that imports it: never both, never neither.
  const through = inTest.flatMap((f) => [...readFileSync(join(APP, f), "utf8").matchAll(/^import "\.\.\/(src\/.+\.test\.mjs)";$/gm)].map((m) => m[1]));
  const inSrc = readdirSync(join(APP, "src"), { recursive: true }).filter((f) => f.endsWith(".test.mjs")).map((f) => `src/${f}`);
  assert.deepEqual([...ran.filter((f) => !f.startsWith("test/")), ...through].sort(), inSrc.sort());
  for (const f of ["desktopAppImage", "desktopUpdater"]) assert.ok(ran.includes(`src/shell/${f}.test.mjs`), f);
  assert.deepEqual(passes("unit", picked, 4), all.slice(0, 2));
  assert.deepEqual(passes("browser", picked, 4), all.slice(2));
  assert.deepEqual(all[0].files.slice(0, LONG.length), LONG, "the longest first, every one still a unit file");
  // Budgets of 5 to 2000 ms, some of which failed with other files beside them.
  for (const f of ["list-unit-tests", "model-picker-cutover", "docs-parity", "sidebar-pages-charts"]) assert.ok(all[1].files.includes(`test/${f}.test.mjs`), f);
});

test("a test reads the clock by its code, never by a comment or a string", () => {
  for (const src of ["const t = performance.now();", "assert.ok(Date.now() - t < 50);", "process.hrtime.bigint()", "const c = process.cpuUsage();", "`${Date.now()}`", "inTime(2000, run);"]) assert.ok(readsClock(src), src);
  for (const src of ["// performance.now()", 'const s = "Date.now()";', "new Date(0)", "clock.now()", "/Date.now/.test(s)"]) assert.ok(!readsClock(src), src);
});

test("inTime: the fastest of three goes, the limit stretched only as far as the machine is slow, never past MOST", () => {
  // Each go, and the yardstick after one past the limit, takes what the list says next.
  const goes = (...takes) => {
    let now = 0;
    let ran = 0;
    const said = [];
    const take = () => void (now += takes.shift());
    const check = () => inTime(100, () => (ran++, take()), "the walk", { clock: () => now, stick: take, say: (line) => said.push(line) });
    return { check, said, ran: () => ran };
  };
  const quick = goes(99);
  quick.check();
  assert.equal(quick.ran(), 1);
  assert.deepEqual(quick.said, []);
  const paused = goes(150, 250, 99);
  paused.check();
  assert.equal(paused.ran(), 2, "one go held up is not the walk's");
  assert.deepEqual(paused.said, [], "within the limit itself: nothing to say");
  const stretched = goes(190, 500);
  stretched.check();
  assert.deepEqual(stretched.said, ["inTime: the walk took 190 ms, past its 100 ms limit: passed, the machine being 2.0x slow"]);
  assert.throws(goes(210, 500, 210, 500, 210, 500).check, /the walk took 210 ms \(the machine 2\.0x slow\), .*the limit is 100 ms/);
  assert.throws(goes(101, 10, 101, 10, 101, 10).check, /1\.0x slow/, "a fast machine never shortens it, nor passes a slow walk");
  assert.throws(goes(...Array(3).fill([100 * MOST, 1e6]).flat()).check, /4\.0x slow/);
  assert.throws(() => inTime(100, () => assert.fail("wrong answer")), /wrong answer/);
});

test("inTime: a walk that reads its input again for each piece fails at the tests' own 2 s limit and length, however slow the machine", () => {
  const limit = 2000;
  const text = "[[ ".repeat(100_000);
  // Past this no machine's stretch lets it by, so there is no need to wait for its end (some 10 s).
  const most = limit * MOST;
  let took = 0;
  let skipped = 0;
  const clock = () => performance.now() + skipped;
  const quadratic = () => {
    // The first go for real; the two after take as long by the clock alone.
    if (took) return void (skipped += took);
    const from = performance.now();
    let n = 0;
    for (let i = 0; i < text.length && took <= most; i += 3) {
      for (let j = i; j < text.length; j++) if (text[j] === "[") n++;
      took = performance.now() - from;
    }
    assert.ok(n > 0);
  };
  assert.throws(() => inTime(limit, quadratic, "the walk", { clock }), /the walk took .*the limit is 2000 ms/);
});

test("unit files at once: held to the CPUs and the memory, at least one; PILL_APP_UNIT_CONCURRENCY is taken as asked", () => {
  const at = (cpus, gib, env = {}) => unitConcurrency({ cpus, memory: gib * GiB, env });
  assert.equal(at(1, 8), 1);
  assert.equal(at(8, 15.6), 4);
  assert.equal(at(16, 31.3), 8);
  assert.equal(at(16, 3.5), 3, "a small container on a big machine");
  assert.equal(at(16, 0.5), 1);
  assert.equal(at(2, 1, { PILL_APP_UNIT_CONCURRENCY: "6" }), 6);
  for (const bad of ["0", "-1", "two", "1.5"]) assert.throws(() => at(8, 16, { PILL_APP_UNIT_CONCURRENCY: bad }), /whole number/);
});

test("its reporter names each test that failed itself, with its file", () => {
  const file = join(scratch, "some.test.mjs");
  writeFileSync(file, 'import { describe, test } from "node:test";\ntest("fine", () => {});\ntest("known", { todo: true }, () => { throw new Error("no"); });\ndescribe("outer", () => { test("broken", () => { throw new Error("no"); }); });\n');
  const env = { ...process.env };
  delete env.NODE_TEST_CONTEXT;
  const r = spawnSync(process.execPath, ["--test", `--test-reporter=${RUNNER}`, file], { encoding: "utf8", env });
  assert.equal(r.status, 1, r.stderr);
  assert.match(r.stdout, /^\S*some\.test\.mjs: broken\n$/);
});

test("an argument it does not know runs nothing", () => {
  const r = spawnSync(process.execPath, [RUNNER, "units"], { encoding: "utf8" });
  assert.equal(r.status, 2);
  assert.match(r.stderr, /usage/);
});

test("shards: every file of a pass in exactly one, each pass with its order and concurrency", () => {
  for (const which of ["unit", "browser", undefined]) {
    const whole = passes(which, picked, 4);
    for (const n of [1, 2, 8]) {
      const shards = Array.from({ length: n }, (_, i) => shardPasses(whole, { k: i + 1, n }));
      for (const pass of whole) {
        const parts = shards.map((s) => s.find((p) => p.name === pass.name)).filter(Boolean);
        assert.deepEqual(parts.flatMap((p) => p.files).sort(), [...pass.files].sort(), `${pass.name} over ${n}: each file once`);
        for (const p of parts) {
          assert.equal(p.concurrency, pass.concurrency);
          assert.deepEqual(p.files, pass.files.filter((f) => p.files.includes(f)), "in the pass's own order");
        }
      }
    }
  }
  assert.deepEqual(shardPasses(passes("browser", picked, 4), { k: 1, n: 1 }), passes("browser", picked, 4));
});

test("shards: a file stays in its shard whatever is added or removed beside it, so a bisect of one runs the same tests", () => {
  const list = (files) => [{ name: "browser", of: "browser", files, concurrency: 1 }];
  const files = Array.from({ length: 40 }, (_, i) => `test/f${i}-browser.test.mjs`);
  for (let k = 1; k <= 4; k++) {
    const before = shardPasses(list(files), { k, n: 4 })[0].files;
    const after = shardPasses(list(["test/a-new-browser.test.mjs", ...files.slice(1)]), { k, n: 4 })[0].files;
    assert.deepEqual(after.filter((f) => files.includes(f)), before.filter((f) => f !== files[0]));
  }
});

test("shards: K/N from 1 alone; too many shards, or one with no file, is an error and never a pass", () => {
  assert.deepEqual(parseShard("3/8"), { k: 3, n: 8 });
  assert.deepEqual(parseShard("1/1"), { k: 1, n: 1 });
  for (const bad of [undefined, "", "3", "0/8", "9/8", "1/0", "-1/8", "1.5/8", "01/8", "1/8/2", " 1/8", "a/b"]) assert.throws(() => parseShard(bad), /--shard is K\/N/, String(bad));
  const one = [{ name: "browser", of: "browser", files: ["test/a.test.mjs"], concurrency: 1 }];
  assert.throws(() => shardPasses(one, { k: 1, n: 2 }), /more shards than the 1 test files/);
  const at = (k) => Array.from({ length: 40 }, (_, i) => `test/f${i}.test.mjs`).filter((f) => shardOf(f, 2) === k).slice(0, 2);
  assert.deepEqual([at(1).length, at(2).length], [2, 2]);
  assert.throws(() => shardPasses([{ ...one[0], files: at(1) }], { k: 2, n: 2 }), /none of the 2 test files/);
  // A pass its shard has no file of is left out; one that was empty to begin with stays, and runPasses fails on it.
  const split = [{ ...one[0], name: "first", files: at(1) }, { ...one[0], name: "second", files: at(2) }];
  for (const [k, name] of [[1, "first"], [2, "second"]]) assert.deepEqual(shardPasses(split, { k, n: 2 }).map((p) => [p.name, p.files]), [[name, at(k)]]);
  assert.deepEqual(shardPasses([one[0], { name: "none", of: "unit", files: [], concurrency: 1 }], { k: 1, n: 1 }).map((p) => p.name), ["browser", "none"]);
});

test("shards: by the command line, a bad one runs nothing", () => {
  const run = (...args) => spawnSync(process.execPath, [RUNNER, ...args], { encoding: "utf8" });
  for (const args of [["--shard"], ["browser", "--shard", "9/8"], ["browser", "--shard", "1/9999"]]) {
    const r = run(...args);
    assert.equal(r.status, 2, args.join(" "));
    assert.match(r.stderr, /^run-tests: --shard /);
    assert.equal(r.stdout, "");
  }
  for (const args of [["--shard", "1/8", "browser"], ["browser", "--shards", "1/8"], ["browser", "1/8"]]) {
    const r = run(...args);
    assert.equal(r.status, 2, args.join(" "));
    assert.match(r.stderr, /usage/);
  }
});

test("shards: an error that is not the shard's own keeps its stack, as without one", () => {
  // An app with no test/ folder: classify() throws as it lists it.
  const tools = join(scratch, "no-tests/tools");
  for (const tool of ["run-tests", "run-directly", "list-unit-tests", "test-shard"]) cpSync(join(APP, `tools/${tool}.mjs`), join(tools, `${tool}.mjs`));
  for (const args of [[], ["browser", "--shard", "1/8"]]) {
    const r = spawnSync(process.execPath, [join(tools, "run-tests.mjs"), ...args], { encoding: "utf8" });
    assert.equal(r.status, 1, args.join(" "));
    assert.match(r.stderr, /ENOENT[^]*\n +at classify \(.*list-unit-tests\.mjs:\d+/, args.join(" "));
    assert.equal(r.stdout, "");
  }
});

test("full Chrome: every swipe-back browser suite", () => {
  const swipes = readdirSync(join(APP, "test")).filter((f) => /^(swipe-back-.*|phone-root-back)-browser\.test\.mjs$/.test(f)).map((f) => `test/${f}`);
  assert.deepEqual([...FULL_CHROME].sort(), swipes.sort());
});

test("full Chrome: the suites get chrome.sh --full's, whatever CHROME says; a red one, no hub, a suite gone or no Chrome fails", () => {
  const root = mkdtempSync(join(scratch, "full-"));
  const app = join(root, "client/app");
  const put = (rel, text) => {
    mkdirSync(dirname(join(root, rel)), { recursive: true });
    writeFileSync(join(root, rel), text);
  };
  for (const tool of ["full-chrome-tests", "run-tests", "run-directly", "list-unit-tests", "test-shard"]) put(`client/app/tools/${tool}.mjs`, readFileSync(join(APP, `tools/${tool}.mjs`), "utf8"));
  const chromeSh = "client/sync/bench/chrome.sh";
  put(chromeSh, '[ "$*" = --full ] && echo /full/chrome\n');
  const suite = (body) => `import { test } from "node:test";\nimport assert from "node:assert/strict";\ntest("in it", () => { ${body} });\n`;
  const env = { ...process.env, CHROME: "/headless/shell", PILL_CHROME_BIN: "/headless/shell" };
  const run = () => spawnSync(process.execPath, [join(app, "tools/full-chrome-tests.mjs")], { encoding: "utf8", env });
  const fine = suite('assert.deepEqual([process.env.CHROME, process.env.PILL_CHROME_BIN], ["/full/chrome", "/full/chrome"]);');
  for (const f of FULL_CHROME) put(`client/app/${f}`, fine);
  const hub = ["target", "release", "pill-hub"].join("/");

  let r = run();
  assert.equal(r.status, 1, "no hub: the suites would skip themselves");
  assert.match(r.stderr, /not there: \S*pill-hub\n/);
  put(hub, "");
  r = run();
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.match(r.stdout, /full Chrome: 3 files, 1 at a time/);

  put(`client/app/${FULL_CHROME[1]}`, suite("assert.fail();"));
  r = run();
  assert.equal(r.status, 1, "a red suite");
  assert.ok(r.stdout.includes(`run-tests: FAILED ${FULL_CHROME[1]}: in it`), r.stdout);
  rmSync(join(app, FULL_CHROME[1]));
  r = run();
  assert.equal(r.status, 1, "a suite gone");
  assert.ok(r.stderr.includes(FULL_CHROME[1]), r.stderr);
  put(`client/app/${FULL_CHROME[1]}`, fine);
  put(chromeSh, "exit 1\n");
  assert.notEqual(run().status, 0, "chrome.sh failing");
});

/** An app folder with the inputs a build reads, as `stale` sees it: `build()` stands in for `npm run build`. */
function appFixture() {
  const root = mkdtempSync(join(scratch, "tree-"));
  const app = join(root, "client/app");
  const put = (rel, text) => {
    mkdirSync(dirname(join(app, rel)), { recursive: true });
    writeFileSync(join(app, rel), text);
  };
  put("src/main.tsx", "one");
  put("package.json", "{}");
  put("../sync/src/index.ts", "sync");
  put("../../docs/spec.md", "doc");
  put("../sync/tsconfig.json", "{}");
  put("../sync/node_modules/.package-lock.json", "fflate 1");
  put(".env.production", "VITE_A=1");
  const build = ({ during = () => {}, env = {}, elsewhere = false, args = [] } = {}) => {
    // The one there is from a while ago: here two builds may fall in one tick of the file system's clock.
    if (existsSync(join(app, "dist/index.html"))) utimesSync(join(app, "dist/index.html"), new Date(0), new Date(0));
    begin(app, env);
    given(args, app);
    const out = elsewhere ? "other" : "dist";
    put(`${out}/index.html`, "<html>");
    put(`${out}/assets/main.js`, "built");
    during();
    return end(app, env);
  };
  return { app, put, build };
}

test("dist/ counts as built only for the sources, version and files of the last whole build", () => {
  const { app, put, build } = appFixture();
  assert.match(stale(app, {}), /no dist/);
  put("dist/index.html", "<html>");
  assert.match(stale(app, {}), /no finished build/, "a dist/ nobody vouches for");
  assert.equal(build(), null);
  assert.equal(stale(app, {}), null);

  for (const [rel, was] of [["src/main.tsx", "one"], ["../sync/src/index.ts", "sync"], ["../../docs/spec.md", "doc"], ["package.json", "{}"], ["../sync/tsconfig.json", "{}"], ["../sync/node_modules/.package-lock.json", "fflate 1"], [".env.production", "VITE_A=1"]]) {
    put(rel, "two");
    // As a sync that keeps modification times would leave it.
    utimesSync(join(app, rel), new Date(0), new Date(0));
    assert.match(stale(app, {}), /sources changed/, rel);
    put(rel, was);
    assert.equal(stale(app, {}), null, `${rel} put back`);
  }
  for (const added of ["src/new.ts", ".env.local"]) {
    put(added, "");
    assert.match(stale(app, {}), /sources changed/, `${added} added`);
    rmSync(join(app, added));
    assert.equal(stale(app, {}), null);
  }
  // Taken away: not installed, or there no more.
  rmSync(join(app, "../sync/node_modules/.package-lock.json"));
  assert.match(stale(app, {}), /sources changed/, "the sync package's install gone");
  put("../sync/node_modules/.package-lock.json", "fflate 1");
  assert.match(stale(app, { PILL_APP_VERSION: "9.9.9" }), /sources changed/, "built as another version");

  put("dist/assets/main.js", "another build's");
  assert.match(stale(app, {}), /not what the last build left/);
  assert.equal(build(), null);
  begin(app, {});
  assert.match(stale(app, {}), /no finished build/, "a build that never ended");
});

test("a source changed while it built is not vouched for", () => {
  const { app, put, build } = appFixture();
  assert.equal(build({ during: () => put("src/main.tsx", "two") }), "a source changed while it built");
  assert.match(stale(app, {}), /no finished build/);
});

test("a build under another NODE_ENV is not this one's; unset and empty are the same", () => {
  const { app, build } = appFixture();
  assert.equal(build({ env: { NODE_ENV: "development" } }), null);
  assert.match(stale(app, {}), /sources changed/);
  assert.match(stale(app, { NODE_ENV: "production" }), /sources changed/);
  assert.equal(stale(app, { NODE_ENV: "development" }), null);
  assert.equal(build(), null);
  assert.equal(stale(app, { NODE_ENV: "" }), null);
  assert.match(stale(app, { NODE_ENV: "development" }), /sources changed/);
});

test("a build under other VITE_* variables is not this one's; one set empty is not one unset", () => {
  const { app, build } = appFixture();
  const review = { VITE_PILL_REVIEW: "on" };
  assert.equal(build({ env: review }), null);
  assert.equal(stale(app, review), null);
  for (const env of [{}, { VITE_PILL_REVIEW: "off" }, { VITE_PILL_REVIEW: "" }, { ...review, VITE_OTHER: "1" }]) assert.match(stale(app, env), /sources changed/, JSON.stringify(env));
  assert.equal(stale(app, { ...review, PATH: "/bin" }), null, "only what Vite reads");
  assert.equal(build(), null);
  assert.match(stale(app, review), /sources changed/);
  // The order they were set in says nothing.
  assert.equal(build({ env: { VITE_A: "1", VITE_B: "2" } }), null);
  assert.equal(stale(app, { VITE_B: "2", VITE_A: "1" }), null);
});

test("a build that wrote its files elsewhere (--outDir) vouches for no dist/, there or not", () => {
  const { app, put, build } = appFixture();
  assert.equal(build({ elsewhere: true }), "the build did not write dist/", "none there");
  assert.match(stale(app, {}), /no dist/);
  assert.equal(build(), null);
  put("src/main.tsx", "two");
  assert.equal(build({ elsewhere: true }), "the build did not write dist/", "the old source's still there");
  assert.match(stale(app, {}), /no finished build/);
  assert.equal(build(), null);
  assert.equal(stale(app, {}), null);
  // An end with no beginning: nothing was keyed before the build.
  rmSync(join(app, "node_modules"), { recursive: true });
  assert.equal(end(app, {}), "no build was begun");
});

test("a build given arguments of its own (--mode test) vouches for no dist/, and unvouches the one before", () => {
  const { app, build } = appFixture();
  assert.equal(build(), null);
  assert.equal(build({ args: ["--mode", "test"] }), "it was built with --mode test");
  assert.match(stale(app, {}), /no finished build/);
  assert.equal(build(), null, "the next plain build is kept again");
  assert.equal(stale(app, {}), null);
});

test("--vite hands vite its arguments and ends as it did; killed, 128 and the signal, said", () => {
  // The tool in an app of its own, whose vite is a stand-in.
  const app = mkdtempSync(join(scratch, "vite-"));
  for (const tool of ["built-dist", "run-directly"]) cpSync(join(APP, `tools/${tool}.mjs`), join(app, `tools/${tool}.mjs`));
  mkdirSync(join(app, "node_modules/vite/bin"), { recursive: true });
  writeFileSync(join(app, "node_modules/vite/bin/vite.js"), 'console.log(JSON.stringify([process.cwd(), ...process.argv.slice(2)]));\nif (process.env.END === "SIGKILL") process.kill(process.pid, "SIGKILL");\nelse process.exit(Number(process.env.END));\n');
  const vite = (END, ...args) => spawnSync(process.execPath, [join(app, "tools/built-dist.mjs"), "--vite", ...args], { encoding: "utf8", env: { ...process.env, END } });
  let r = vite("0", "--mode", "a test");
  assert.equal(r.status, 0, r.stderr);
  assert.deepEqual(JSON.parse(r.stdout), [realpathSync(app), "build", "--mode", "a test"]);
  r = vite("3");
  assert.deepEqual([r.status, r.stderr], [3, ""]);
  assert.deepEqual(JSON.parse(r.stdout).slice(1), ["build"]);
  r = vite("SIGKILL");
  assert.deepEqual([r.status, r.signal, r.stderr], [137, null, "built-dist: vite build was killed (SIGKILL)\n"]);
});

test("both tools run when called through a symlink, to the file or a folder above it", () => {
  const folder = join(scratch, "app-link");
  symlinkSync(APP, folder, "dir");
  for (const tool of ["run-tests", "built-dist"]) {
    const file = join(scratch, `${tool}-link.mjs`);
    symlinkSync(join(APP, `tools/${tool}.mjs`), file);
    for (const at of [file, join(folder, `tools/${tool}.mjs`)]) {
      const r = spawnSync(process.execPath, [at, "--no-such"], { encoding: "utf8" });
      assert.equal(r.status, 2, `${at}: ${r.stdout}${r.stderr}`);
      assert.match(r.stderr, /usage/);
    }
  }
  assert.equal(runDirectly(import.meta.url, join(scratch, "not-there.mjs")), false);
});

test("the npm scripts are wired to them, and every input named is there", () => {
  const { scripts } = JSON.parse(readFileSync(join(APP, "package.json"), "utf8"));
  assert.match(scripts.prebuild, /gen-integrations-roster\.mjs --prebuild && node tools\/built-dist\.mjs --begin$/, "keyed after the roster is written");
  assert.equal(scripts.postbuild, "node tools/built-dist.mjs --end");
  // Last, so what follows `npm run build --` reaches it, and it notes it.
  assert.match(scripts.build, / && node tools\/built-dist\.mjs --vite$/);
  assert.equal(scripts.test, "npm run build && node tools/run-tests.mjs");
  assert.equal(scripts["test:unit"], "node tools/run-tests.mjs unit", "what ci.yml runs");
  assert.equal(scripts["test:built"], "node tools/built-dist.mjs && node tools/run-tests.mjs");
  const there = new Set([...readdirSync(APP), ...readdirSync(join(APP, "tools")).map((f) => `tools/${f}`)]);
  for (const input of INPUTS.filter((i) => !i.includes("node_modules"))) {
    if (input.startsWith("..")) assert.ok(readdirSync(resolve(APP, input, "..")).includes(input.split("/").at(-1)), input);
    else assert.ok(there.has(input), input);
  }
});
