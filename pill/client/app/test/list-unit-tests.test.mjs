// tools/list-unit-tests.mjs picks CI's browser-free unit test files by what their code does, not by the words in
// them: a comment, an assertion's message, a regex or a readFileSync() of a helper's source keeps a file in; an
// import of a browser or hub helper, a read of process.env.CHROME / HUB / PILL_HUB, a hub binary path or a spawned
// Chrome (through node:child_process imported by name, as a default / namespace / `default: cp`, destructured,
// require()d or promisify()d; in an argv, a quote-aware shell command string past reserved words (also after a
// `((…))` / `[[ … ]]` head (its newlines, `( … )` groups, `=~` regex and `==` extglob its own), `time -p --` or
// `coproc`), env (its -S string split in place) / nohup / time / timeout / xvfb-run, a nested `sh -c` (past
// `-euo pipefail`), a heredoc a shell reads on stdin, a `$(…)` / backticks bare, in "…" (past a `case` pattern's
// `)`), in an unquoted heredoc or in `$((…))` / `((…))`, never a heredoc's delimiter, other heredoc text, arithmetic
// or a `#` comment; or a fork()ed shots script) takes it out. Synthetic cases pin each rule; the repo-level pins
// hold the 15 files the old grep dropped.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, writeFileSync, rmSync, mkdirSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import { classify, envSplitWords, heredocSubstitutions, importSpecifiers, isHelperSpecifier, lex, needsBrowserOrHub, ownReasons, shellCommands, shellRuns } from "../tools/list-unit-tests.mjs";

const needs = (src) => ownReasons(src).reasons;
// Spelled in pieces so this file's own literals name no hub binary, demo runner or headless flag (it runs here too).
const REL = "target/release/" + "pill-hub";
const DBG = "target/debug/" + "pill-hub";
const RUN = "demo/" + "run.mjs";
const HEADLESS = "--head" + "less";

/** CPU milliseconds (user + system) this process spends in `fn`: unlike the wall clock, no wait for a busy machine's other work. */
function cpuMs(fn) {
  const from = process.cpuUsage();
  fn();
  const { user, system } = process.cpuUsage(from);
  return (user + system) / 1000;
}

/** What one `fn()` costs in CPU ms: the mean over at least `ms` of it, so its share of the collector's work and a coarse clock are read well. */
function cpuEach(fn, ms) {
  let spent = 0;
  let runs = 0;
  while (spent < ms) {
    spent += cpuMs(fn);
    runs++;
  }
  return spent / runs;
}

/**
 * Ten times the input costs less than this many times the CPU. A quadratic walk takes about 100x, a linear one mostly
 * 5x to 40x (V8's old heap, which only the full size fills, costs more than its young one). A linear one has read 52.6x
 * though, so `staysLinear` reads growth this high once more, with `calmGrowth`, before it fails.
 */
const GROWTH = 50;
/** CPU ms only a runaway passes. */
const RUNAWAY = 15_000;
/**
 * The limit on what `calmGrowth` reads, as `GROWTH` is on the first reads. Linear walks have read up to 28x there, and
 * quadratic ones that first read over `GROWTH` 66x or more.
 */
const CALM = 35;

/**
 * How many times the CPU `big` takes over `small`, with V8's collector kept out of it: in a process of its own, whose
 * young heap is large enough to hold nearly all the full size allocates, swept before each read and not during it.
 */
function calmGrowth(small, big) {
  const read = `
    import { readFileSync } from "node:fs";
    const { shellRuns } = await import(process.argv[1]);
    const [small, big] = JSON.parse(readFileSync(0, "utf8"));
    const cpu = (text, runs) => {
      gc();
      const from = process.cpuUsage();
      for (let i = 0; i < runs; i++) shellRuns(text);
      const { user, system } = process.cpuUsage(from);
      return (user + system) / 1000;
    };
    const each = (ms) => {
      let spent = 0;
      let runs = 0;
      for (; spent < ms; runs += 8) spent += cpu(small, 8);
      return spent / runs;
    };
    each(100); // Warm, as in staysLinear.
    const tenths = [];
    const fulls = [];
    for (let i = 0; i < 3; i++) tenths.push(each(20)), fulls.push(cpu(big, 1));
    console.log(Math.min(...fulls) / Math.min(...tenths));`;
  const flags = ["--expose-gc", "--single-threaded-gc", "--min-semi-space-size=256", "--max-semi-space-size=256", "--input-type=module"];
  const tool = new URL("../tools/list-unit-tests.mjs", import.meta.url).href;
  const { status, signal, error, stdout, stderr } = spawnSync(process.execPath, [...flags, "-e", read, tool], { input: JSON.stringify([small, big]), encoding: "utf8" });
  const growth = Number(stdout);
  // No output reads as 0, which would pass as linear.
  assert.ok(
    status === 0 && Number.isFinite(growth) && growth > 0,
    `calmGrowth's process gave no growth: status ${status}, signal ${signal}, error ${error?.message}, stdout ${JSON.stringify(stdout)}, stderr ${stderr}`,
  );
  return growth;
}

/**
 * Each `[size, text(n), want]`: `shellRuns` reads `text` right at its full size and at a tenth of it, and its CPU time
 * grows with the text, not with its square. Read against itself, so a slow or busy machine moves both sides: the
 * fastest of each, read again (five times at most) only while the growth reads high, as when the collector paused.
 *
 * Growth that stays high is not yet a quadratic walk: V8 hardly collects a tenth that fits its young heap, but pays to
 * keep all the full size holds. So it is read once more without the collector, and must then be under `CALM`.
 */
function staysLinear(cases) {
  let worst = 0;
  let spent = 0;
  for (const [size, text, want] of cases) {
    const what = JSON.stringify(text(2)).slice(0, 80);
    const small = text(size / 10);
    const big = text(size);
    assert.deepEqual(shellRuns(small), want, what);
    cpuEach(() => shellRuns(small), 50); // Warm: a small run not compiled yet costs more, and would hide a quadratic walk.
    let each = Infinity;
    let best = Infinity;
    let growth = Infinity;
    for (let i = 0; i < 5 && growth >= GROWTH; i++) {
      each = Math.min(each, cpuEach(() => shellRuns(small), 20));
      let got;
      const ms = cpuMs(() => (got = shellRuns(big)));
      assert.deepEqual(got, want, what);
      assert.ok(ms < RUNAWAY, `${what}: ${ms.toFixed(0)}ms of CPU`);
      best = Math.min(best, ms);
      growth = best / each;
      spent += ms;
    }
    if (growth >= GROWTH) {
      const calm = calmGrowth(small, big);
      const read = `${what}: ten times the text takes ${growth.toFixed(1)}x the CPU, ${calm.toFixed(1)}x without the collector`;
      assert.ok(calm < CALM, read);
      console.log(`perf: ${read}`);
    }
    worst = Math.max(worst, growth);
  }
  console.log(`perf: ${cases.length} hostile texts, ten times the size at most ${worst.toFixed(1)}x the CPU, ${spent.toFixed(0)}ms at full size`);
}

test("lexer: comments go, literals become placeholders, regex and division are told apart", () => {
  const src = [
    "#!/usr/bin/env node",
    "const a = 4 / 2 / 1; // import './browser.mjs'",
    "const r = /\\/\\/ not a comment [/]/g;",
    "/* process.env.CHROME */ const s = 'it\\'s // not a comment';",
    "const t = `x ${ {k: 'in'}.k } // still template ${`nested ${1}`}`;",
    "if (x) return /re/.test(y);",
  ].join("\n");
  const { code, literals } = lex(src);
  assert.doesNotMatch(code, /browser\.mjs|process\.env/, "comments are gone");
  assert.match(code, /4 \/ 2 \/ 1/, "division stays code");
  assert.deepEqual(
    literals.map((l) => [l.kind, l.value]),
    [
      ["regex", "\\/\\/ not a comment [/]"],
      ["string", "it\\'s // not a comment"],
      ["template", "x "],
      ["string", "in"],
      ["template", " // still template "],
      ["template", "nested "],
      ["template", ""],
      ["template", ""],
      ["regex", "re"],
    ],
  );
});

test("lexer: `last` is one token, and a slash with no closing slash on its line is a division", () => {
  // After `else return` a regex starts: its backtick and `/*` are the regex's, so the import after it is still code.
  assert.deepEqual(needs("if (a) x(); else return /x`/*/;\nimport './browser.mjs';"), ["imports ./browser.mjs"]);
  assert.deepEqual(lex("else return /x`/*/;").literals.map((l) => l.kind), ["regex"]);
  // `i++ / 2` then a line break: never a regex that eats the next line's `import` as flags.
  assert.deepEqual(needs("i++ / 2\nimport './controls.mjs';"), ["imports ./controls.mjs"]);
  assert.deepEqual(needs("x = a\n/ 2\nimport './controls.mjs';"), ["imports ./controls.mjs"]);
});

test("kept: helpers named only in comments, assertion messages, regexes and readFileSync()", () => {
  for (const src of [
    "// the contact sheet (appdrop-release-shots.mjs) draws it; layout-lint checks it\nimport { test } from 'node:test';",
    "/* measured by test/ask-attached-shots.mjs in a real browser (browser.mjs) */",
    "assert.match(src, /x/, \"the toolbar stays a sideways strip layout-lint knows\");",
    "const lint = readFileSync(resolve(SRC, '../test/layout-lint.mjs'), 'utf8');",
    "assert.match(readFileSync(resolve(HERE, 'ni-p4-shots.mjs'), 'utf8'), /bar wraps onto/);",
    "const debt = JSON.parse(readFileSync(resolve(SRC, '../test/layout-lint.uux-debt.json'), 'utf8'));",
    `assert.ok(src.includes('${REL}'));`,
    "assert.match(log, /written by an older pill-hub/);",
    "const HUB = { kind: 'hub', why: 'Stale work' };",
    `test('a title naming ${RUN} and ${HEADLESS}', { skip: 'needs ${REL}' }, () => {});`,
    "const url = process.env.PILL_HUB_TAILSCALE_URL; const s = process.env.PILL_SHOTS;",
    "function chrome() { return 'chrome'; }",
    `assert.ok(!flags.includes('${HEADLESS}'), 'set CHROME=/path for a headed run');`,
    // A test's own helper named spawn, with a task that says pill-hub: runs nothing.
    "const spawn = (seq, state, run) => act(seq, 3, 'Agent', state, { subagent: run });\nspawn(3, 'running', { task: 'Restart pill-hub after the upgrade' });",
    // git on a path that says Chrome: runs git.
    "import { execFileSync } from 'node:child_process';\nexecFileSync('git', ['status', '--porcelain', '--', 'pill/client/app/src/shell/SessionChromePill.tsx']);",
    "import { spawn } from 'node:child_process';\nspawn('git', ['status']); spawn(process.execPath, ['tools/gen.mjs', 'chrome-tools.json']);",
    // spawn() that is not node:child_process's, even with a Chrome for a command.
    "import { spawn } from './fake-process.mjs';\nspawn('chromium', ['--version']);",
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
});

test("excluded: imports of browser and hub helpers, static, re-exported and dynamic", () => {
  for (const [src, spec] of [
    ["import { launch } from './browser.mjs';", "./browser.mjs"],
    ["import './controls.mjs';", "./controls.mjs"],
    ["export { lint } from '../test/layout-lint.mjs';", "../test/layout-lint.mjs"],
    ["const { seed } = await import(\"./deliverables-seed.mjs\");", "./deliverables-seed.mjs"],
    ["const m = await import(`./deliverables-inline-seed.mjs`);", "./deliverables-inline-seed.mjs"],
    ["await import(pathToFileURL(resolve(HERE, 'ux-audit-wave-c1-shots.mjs')).href);", "ux-audit-wave-c1-shots.mjs"],
    ["import { open } from './sandbox-frames-browser.mjs';", "./sandbox-frames-browser.mjs"],
    [`import run from '../${RUN}';`, `../${RUN}`],
  ]) {
    assert.deepEqual(needs(src), [`imports ${spec}`], src);
  }
  assert.deepEqual(importSpecifiers(lex("import a, { b } from 'x';\nexport * from \"y\";").code, lex("import a, { b } from 'x';\nexport * from \"y\";").literals), ["x", "y"]);
  assert.equal(isHelperSpecifier("./shots.mjs"), true);
  assert.equal(isHelperSpecifier("./deliverables-seed-data.json"), false);
  assert.equal(isHelperSpecifier("./run.mjs"), false, "only the demo's run.mjs starts a hub");
});

test("excluded: process.env.CHROME / HUB / PILL_HUB in any form", () => {
  for (const [src, name] of [
    ["const CHROME = process.env.CHROME || '/usr/bin/chromium';", "CHROME"],
    ["const hub = process.env.HUB;", "HUB"],
    ["const hub = process.env['PILL_HUB'];", "PILL_HUB"],
    ["const { CHROME, PATH: p } = process.env;", "CHROME"],
    ["const { PILL_HUB: hub = '' } = process.env;", "PILL_HUB"],
    ["const { CHROME = \"\" } = process.env;", "CHROME"],
    ["const { HUB: h = \"\" } = process.env;", "HUB"],
    ["const { PATH, HUB = 'http://127.0.0.1:1' } = process.env;", "HUB"],
  ]) {
    assert.deepEqual(needs(src), [`reads process.env.${name}`], src);
  }
});

test("excluded: a hub binary, demo/run.mjs, or a spawned Chrome / hub / shots script", () => {
  assert.deepEqual(needs(`const HUB = resolve(here, '../../../${REL}');`), [`names "../../../${REL}"`]);
  assert.deepEqual(needs(`const HUB = join(ROOT, \`${DBG}\`);`), [`names "${DBG}"`]);
  assert.deepEqual(needs(`const RUN = resolve(here, '../${RUN}');`), [`names "../${RUN}"`]);
  assert.deepEqual(needs(`const args = ['${HEADLESS}=new', '--no-sandbox'];`), [`names "${HEADLESS}=new"`]);
  const CP = "import { spawn, spawnSync, execFileSync as run } from 'node:child_process';\n";
  assert.deepEqual(needs(`${CP}spawn(bin, ['${HEADLESS}=new']);`), [`spawns "${HEADLESS}=new"`]);
  assert.deepEqual(needs(`${CP}run('chromium', ['--version']);`), ['spawns "chromium"'], "an aliased import");
  assert.deepEqual(needs(`${CP}run('/opt/google/chrome/google-chrome', []);`), ['spawns "/opt/google/chrome/google-chrome"']);
  assert.deepEqual(needs(`${CP}run(process.execPath, [resolve(HERE, 'layout-lint.mjs'), '--json']);`), ['spawns "layout-lint.mjs"']);
  assert.deepEqual(needs(`${CP}spawnSync(process.execPath, ['--no-warnings', 'test/board-shots.mjs']);`), ['spawns "test/board-shots.mjs"'], "after node's own flags");
  assert.deepEqual(needs(`${CP}spawn('node', ['shots.mjs']);`), ['spawns "shots.mjs"']);
  assert.deepEqual(needs(`${CP}spawn('pill-hub', ['serve']);`), ['spawns "pill-hub"']);
  assert.deepEqual(needs("import * as cp from 'node:child_process';\ncp.execFileSync('chromium', ['--version']);"), ['spawns "chromium"'], "a namespace import");
  assert.deepEqual(needs("import child_process from 'child_process';\nchild_process.spawnSync('pill-hub');"), ['spawns "pill-hub"'], "a default import");
  assert.deepEqual(needs("const { execFileSync: x } = await import('node:child_process');\nx('chromium');"), ['spawns "chromium"'], "a dynamic import");
  // The command and node's script are matched by exact name, never a word inside another argument.
  assert.deepEqual(needs(`${CP}spawnSync(process.execPath, ['tools/gen.mjs', 'layout-lint.mjs']);`), []);
  assert.deepEqual(needs(`${CP}run('chromedriver-notes', []); run('ls', ['pill-hub']);`), []);
});

test("excluded: a command string run by a shell, and fork()'s module", () => {
  const CP = "import { spawn, spawnSync, exec, execSync, fork } from 'node:child_process';\n";
  // The eight forms Review 2 found running a browser or hub unseen.
  assert.deepEqual(needs(`${CP}execSync('node test/layout-lint.mjs --json');`), ['spawns "test/layout-lint.mjs"']);
  assert.deepEqual(needs(`${CP}execSync('node test/board-shots.mjs');`), ['spawns "test/board-shots.mjs"']);
  assert.deepEqual(needs(`${CP}execSync('google-chrome ${HEADLESS}=new --dump-dom about:blank');`), ['spawns "google-chrome"', `spawns "${HEADLESS}=new"`]);
  assert.deepEqual(needs(`${CP}exec('pill-hub serve --port 0');`), ['spawns "pill-hub"']);
  assert.deepEqual(needs(`${CP}spawn('chromium ${HEADLESS}=new --no-sandbox', { shell: true });`), ['spawns "chromium"', `spawns "${HEADLESS}=new"`]);
  assert.deepEqual(needs(`${CP}spawnSync('sh', ['-c', 'node test/layout-lint.mjs']);`), ['spawns "test/layout-lint.mjs"']);
  assert.deepEqual(needs(`${CP}fork(resolve(HERE, 'layout-lint.mjs'));`), ['spawns "layout-lint.mjs"']);
  assert.deepEqual(needs(`${CP}fork('test/board-shots.mjs');`), ['spawns "test/board-shots.mjs"']);
  // Each command between separators, past env and VAR=value; bash -lc; a template rebuilt whole.
  assert.deepEqual(needs(`${CP}execSync('cd pill && NODE_ENV=test env node --no-warnings -r ./setup.mjs test/a-shots.mjs | tee log');`), ['spawns "test/a-shots.mjs"']);
  assert.deepEqual(needs(`${CP}execSync("make; \\"/opt/bin/pill-hub\\" run &");`), ['spawns "/opt/bin/pill-hub"']);
  assert.deepEqual(needs(`${CP}spawn('bash', ['-lc', 'true || chromium']);`), ['spawns "chromium"']);
  assert.deepEqual(needs(CP + "execSync(`node ${HERE}/layout-lint.mjs --json`);"), ['spawns "${…}/layout-lint.mjs"']);
  assert.deepEqual(shellRuns("A=1 B=2 node --import tsx -- test/x-shots.mjs\nnode -e 1 shots.mjs"), ["test/x-shots.mjs"]);
});

test("kept: a command string that runs neither, and calls that are not node:child_process's", () => {
  const CP = "import { spawnSync, exec, execSync, execFileSync, fork } from 'node:child_process';\n";
  for (const src of [
    // SQLite's exec(), with a child_process import beside it.
    `${CP}db.exec('CREATE TABLE chrome (id); -- pill-hub');`,
    "import Database from 'better-sqlite3';\nconst db = new Database(':memory:');\ndb.exec('node test/layout-lint.mjs');",
    // git, echo and ls name Chrome or a hub as arguments, never as the command.
    `${CP}execSync('git status -- pill/client/app/src/shell/SessionChromePill.tsx');`,
    `${CP}spawnSync('sh', ['-c', 'echo SessionChromePill.tsx']);`,
    `${CP}exec('echo pill-hub && ls chromium; cat layout-lint.mjs');`,
    `${CP}execSync('node tools/gen.mjs layout-lint.mjs');`,
    // node's inline code is not a script; fork()'s argv is not its module.
    `${CP}execFileSync(process.execPath, ['-e', 'void 0', 'layout-lint.mjs']);`,
    `${CP}execFileSync('node', ['--eval=1', 'layout-lint.mjs']);`,
    `${CP}execSync('node -p 1 board-shots.mjs');`,
    `${CP}fork('worker.mjs', ['layout-lint.mjs']);`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
});

test("excluded: node as process.argv0 / argv[0], past its value-taking flags, and every child_process binding", () => {
  const CP = "import { spawnSync } from 'node:child_process';\n";
  assert.deepEqual(needs(`${CP}spawnSync(process.argv0, ['test/x-shots.mjs']);`), ['spawns "test/x-shots.mjs"']);
  assert.deepEqual(needs(`${CP}spawnSync(process.argv[0], ['layout-lint.mjs']);`), ['spawns "layout-lint.mjs"']);
  // A flag's value is not the script: --require ./setup.mjs used to hide the shots script behind it.
  assert.deepEqual(needs(`${CP}spawnSync(process.execPath, ['--require', './setup.mjs', 'test/x-shots.mjs']);`), ['spawns "test/x-shots.mjs"']);
  assert.deepEqual(needs(`${CP}spawnSync('node', ['--import', 'tsx', '--test-reporter', 'spec', '--no-warnings', 'layout-lint.mjs']);`), ['spawns "layout-lint.mjs"']);
  assert.deepEqual(needs(`${CP}spawnSync('node', ['--', 'layout-lint.mjs']);`), ['spawns "layout-lint.mjs"']);
  assert.deepEqual(needs(`${CP}spawnSync('node', ['--require=./setup.mjs', 'layout-lint.mjs']);`), ['spawns "layout-lint.mjs"']);
  assert.deepEqual(needs(`${CP}spawnSync('node', ['-e', 'void 0', 'layout-lint.mjs']);`), [], "-e: inline code, no script");
  for (const [src, why] of [
    ["import cp from 'node:child_process';\nconst { spawnSync, execFile: ef } = cp;\nef('chromium');", "destructured from a default import"],
    ["import * as cp from 'child_process';\nconst { spawnSync } = cp;\nspawnSync('chromium');", "destructured from a namespace import"],
    ["import { execFile } from 'node:child_process';\nimport { promisify } from 'node:util';\nconst run = promisify(execFile);\nawait run('chromium', []);", "promisify()"],
    ["import util from 'node:util';\nimport * as cp from 'child_process';\nconst execAsync = util.promisify(cp.exec);\nawait execAsync('chromium --version');", "util.promisify(cp.exec)"],
    ["const require = createRequire(import.meta.url);\nconst { spawn } = require('node:child_process');\nspawn('chromium');", "require()"],
    ["const cp = createRequire(import.meta.url)('child_process');\ncp.spawnSync('chromium');", "createRequire(…)(…)"],
    ["const { execSync: x } = createRequire(join(dir, 'package.json'))('node:child_process');\nx('chromium');", "createRequire(…)(…) destructured"],
  ]) {
    assert.deepEqual(needs(src), ['spawns "chromium"'], why);
  }
  // Destructured or promisified from anything else: not child_process's.
  assert.deepEqual(needs("import cp from './fake.mjs';\nconst { spawn } = cp;\nspawn('chromium');"), []);
  assert.deepEqual(needs("import { readFile } from 'node:fs';\nconst run = promisify(readFile);\nrun('chromium');"), []);
});

test("excluded: a hub path inside a callback is that callback's code, never the outer call's argument", () => {
  // `t.test(…)` and `assert.rejects(…)` read like inspection; the code in their callbacks still runs.
  assert.deepEqual(needs(`test('x', async (t) => { await t.test('y', () => { const HUB = resolve(ROOT, '${REL}'); }); });`), [`names "${REL}"`]);
  assert.deepEqual(needs(`await assert.rejects(async () => { await start(join(ROOT, '${REL}')); });`), [`names "${REL}"`]);
  assert.deepEqual(needs(`assert.rejects(function () { return start('${DBG}'); });`), [`names "${DBG}"`]);
  // An object literal inside an assertion is still the assertion's argument.
  assert.deepEqual(needs(`assert.deepEqual(paths, { hub: '${REL}' });`), []);
});

test("a collection predicate's block body inside an assertion is still the assertion's; on its own it runs", () => {
  // Kept: .every / .some / .find / .map / … only compute the value the assertion inspects.
  for (const src of [
    `assert.ok(files.every((f) => { return f !== '${RUN}'; }));`,
    `assert.ok(list.some(function (p) { return p === '${REL}'; }), 'listed');`,
    `expect(flags.filter((f) => { return f !== '${HEADLESS}'; })).toEqual([]);`,
    `assert.equal(rows.find((r) => { return r.path === '${DBG}'; }), undefined);`,
    `assert.deepEqual(xs.flatMap((x) => { return [x, '${RUN}']; }), []);`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
  // Excluded: a standalone predicate, and predicates in t.test / assert.rejects / throws / doesNotReject / doesNotThrow bodies.
  assert.deepEqual(needs(`files.every((f) => { return start('${REL}'); });`), [`names "${REL}"`]);
  assert.deepEqual(needs(`test('x', async (t) => { await t.test('y', () => { [1].map(() => { run('${RUN}'); }); }); });`), [`names "${RUN}"`]);
  assert.deepEqual(needs(`await assert.rejects(async () => { xs.some((x) => { return start('${REL}'); }); });`), [`names "${REL}"`]);
  assert.deepEqual(needs(`assert.throws(() => { start('${DBG}'); });`), [`names "${DBG}"`]);
  assert.deepEqual(needs(`await assert.doesNotReject(async () => { await start('${DBG}'); });`), [`names "${DBG}"`]);
  assert.deepEqual(needs(`assert.doesNotThrow(function () { ['a'].every(() => { return start('${REL}'); }); });`), [`names "${REL}"`]);
});

test("M1: a member call on a receiver that is no name is a method, never a bare child_process call", () => {
  const CP = "import { exec, execSync } from 'node:child_process';\n";
  for (const src of [
    `${CP}/re/.exec('pill-hub serve');`,
    `${CP}new RegExp(x).exec('chromium ${HEADLESS}');`,
    `${CP}makeRe().exec('node test/layout-lint.mjs');`,
    `${CP}res[0].exec('pill-hub serve');`,
    `${CP}getRe()?.exec('pill-hub serve');`,
    `${CP}lines()\n  .exec('node test/x-shots.mjs');`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
  // A spread is no member access: `...exec(…)` is still child_process's exec.
  assert.deepEqual(needs(`${CP}fn(...exec('pill-hub serve'));`), ['spawns "pill-hub"']);
  assert.deepEqual(needs(`${CP}a?.b(execSync('pill-hub'));`), ['spawns "pill-hub"']);
});

test("M2: a shell command string splits into commands and words outside quotes, never at a redirection", () => {
  const CP = "import { exec, execSync } from 'node:child_process';\n";
  for (const src of [
    `${CP}execSync('git commit -m "fix; chromium crash"');`,
    `${CP}exec('echo "build done; pill-hub ready"');`,
    `${CP}execSync("echo 'a && chromium'");`,
    `${CP}execSync('git commit -m"fix; chromium"');`,
    `${CP}execSync('echo done &> /tmp/chrome');`,
    `${CP}execSync('make 2>&1 | tee chromium.log');`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
  assert.deepEqual(needs(`${CP}execSync('FOO="a;b" node test/x-shots.mjs');`), ['spawns "test/x-shots.mjs"']);
  assert.deepEqual(needs(`${CP}execSync('"/opt/my dir/pill-hub" serve');`), ['spawns "/opt/my dir/pill-hub"']);
  assert.deepEqual(needs(`${CP}execSync('make 2>&1 && pill-hub serve');`), ['spawns "pill-hub"']);
  assert.deepEqual(
    shellCommands(String.raw`a "b; c" d;e 2>&1 && f &> g | h || i -m"x y"'z' & j >| k
l \
m "\"q\" \$v \x" 'n\'`),
    [["a", "b; c", "d"], ["e", "2>&1"], ["f", "&>", "g"], ["h"], ["i", "-mx yz"], ["j", ">|", "k"], ["l", "m", '"q" $v \\x', "n\\"]],
  );
  assert.deepEqual(shellCommands("(cd x && y) ; z ''"), [["cd", "x"], ["y"], ["z", ""]]);
});

test("M3: exec()/execSync()'s command string is read only as shell, never matched whole; spawn*'s still is", () => {
  const CP = "import { spawn, exec, execSync } from 'node:child_process';\n";
  for (const src of [
    `${CP}execSync('git log -- crates/pill-hub');`,
    `${CP}exec('git diff HEAD -- vendor/chromium');`,
    `${CP}execSync('echo done > /tmp/chrome');`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
  const win = String.raw`C:\\Program Files\\Google\\Chrome\\chrome.exe`;
  assert.deepEqual(needs(`${CP}spawn('${win}', []);`), [`spawns ${JSON.stringify(win)}`], "an unquoted Windows path");
  assert.deepEqual(needs(`${CP}execSync('true;pill-hub');`), ['spawns "pill-hub"']);
  assert.deepEqual(needs(`${CP}execSync('"pill-hub"');`), ['spawns "pill-hub"']);
  assert.deepEqual(needs(`${CP}execSync('pill-hub');`), ['spawns "pill-hub"']);
});

test("M4: a predicate on a receiver that is no name, and control-flow blocks in its body, stay the assertion's", () => {
  for (const src of [
    `assert.ok(Object.keys(o).every((k) => { return k !== '${RUN}'; }));`,
    `assert.ok(['a', 'b'].every((x) => { return x !== '${REL}'; }));`,
    `assert.ok(getAll()?.some((x) => { return x === '${DBG}'; }));`,
    `assert.ok(xs.every((x) => { if (x) { return x !== '${REL}'; } return true; }));`,
    `assert.ok(xs.some((x) => { for (const y of x) { if (y === '${DBG}') { return true; } } return false; }));`,
    `assert.ok(xs.every((x) => { while (x) { x = x !== '${REL}'; } switch (x) { case '${RUN}': { return false; } } return true; }));`,
    `assert.ok(xs.every((x) => { try { f(x); } catch (e) { return x !== '${REL}'; } return true; }));`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
  // A control-flow block inside a callback that runs is still that callback's code; so is a function nested in a predicate.
  assert.deepEqual(needs(`test('x', async (t) => { await t.test('y', () => { if (x) { const HUB = '${REL}'; } }); });`), [`names "${REL}"`]);
  assert.deepEqual(needs(`assert.ok(xs.every((x) => { const go = () => { start('${REL}'); }; return true; }));`), [`names "${REL}"`]);
  assert.deepEqual(needs(`xs.every((x) => { if (x) { start('${DBG}'); } });`), [`names "${DBG}"`]);
  assert.deepEqual(needs(`assert.ok(xs.every(function (x) { function go() { start('${REL}'); } return true; }));`), [`names "${REL}"`]);
});

test("M5: a template's ${process.execPath} / ${process.argv0} / ${process.argv[0]} is node", () => {
  const CP = "import { spawnSync, execSync } from 'node:child_process';\n";
  assert.deepEqual(needs(CP + 'execSync(`"${process.execPath}" test/layout-lint.mjs`);'), ['spawns "test/layout-lint.mjs"']);
  assert.deepEqual(needs(CP + "execSync(`${process.argv0} --no-warnings test/board-shots.mjs`);"), ['spawns "test/board-shots.mjs"']);
  assert.deepEqual(needs(CP + "execSync(`${ process.argv[0] } test/layout-lint.mjs`);"), ['spawns "test/layout-lint.mjs"']);
  assert.deepEqual(needs(CP + "spawnSync('sh', ['-c', `\"${process.execPath}\" test/layout-lint.mjs`]);"), ['spawns "test/layout-lint.mjs"']);
  assert.deepEqual(needs(CP + "execSync(`${node} test/layout-lint.mjs`);"), [], "any other expression stays opaque");
});

test("M6: -c in a flag cluster, JS escapes, env / wrapper flags, subshells and nested sh -c", () => {
  const CP = "import { spawnSync, execSync } from 'node:child_process';\n";
  for (const [src, want] of [
    // -c anywhere in a flag cluster, past -o's value.
    [`${CP}spawnSync('bash', ['-ce', 'chromium']);`, "chromium"],
    [`${CP}spawnSync('bash', ['-o', 'pipefail', '-c', 'pill-hub serve']);`, "pill-hub"],
    // JS escapes undone before the shell reads the string.
    [String.raw`${CP}execSync('cd x\nnode test/layout-lint.mjs');`, "test/layout-lint.mjs"],
    [String.raw`${CP}execSync("sh -c \"node test/layout-lint.mjs\"");`, "test/layout-lint.mjs"],
    [String.raw`${CP}execSync('cd x && \
pill-hub serve');`, "pill-hub"],
    // env's flags and their values; nohup, exec, timeout, xvfb-run.
    [`${CP}execSync('env -i -u HOME --unset=LANG PATH=/bin node test/x-shots.mjs');`, "test/x-shots.mjs"],
    [`${CP}execSync('env - -C /tmp --chdir=/tmp -- pill-hub serve');`, "pill-hub"],
    [`${CP}execSync('nohup chromium --no-sandbox &');`, "chromium"],
    [`${CP}execSync('exec -a hub -l pill-hub serve');`, "pill-hub"],
    [`${CP}execSync('timeout -s KILL --kill-after=5 30 pill-hub serve');`, "pill-hub"],
    [`${CP}execSync('xvfb-run -a -s "-screen 0 1280x720x24" --server-num=9 -n 99 node test/x-shots.mjs');`, "test/x-shots.mjs"],
    [`${CP}execSync('FOO=1 env BAR=2 timeout 30 xvfb-run -a chromium');`, "chromium"],
    // A subshell; a nested sh -c, in a string and in an argv.
    [`${CP}execSync('(cd x && node test/x-shots.mjs)');`, "test/x-shots.mjs"],
    [String.raw`${CP}execSync('bash -lc "sh -c \'pill-hub serve\'"');`, "pill-hub"],
    [`${CP}spawnSync('sh', ['-c', 'bash -ec "chromium"']);`, "chromium"],
  ]) {
    assert.deepEqual(needs(src), [`spawns ${JSON.stringify(want)}`], src);
  }
  for (const src of [
    // -c after a script is the script's argument; echo in a nested shell runs echo; a quoted escape stays in its word.
    `${CP}spawnSync('sh', ['script.sh', '-c', 'pill-hub']);`,
    `${CP}execSync('sh script.sh -c pill-hub');`,
    `${CP}execSync('sh -c "echo pill-hub"');`,
    String.raw`${CP}execSync('echo "a\nb; chromium"');`,
    `${CP}execSync('timeout 30 git log -- pill-hub');`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
  // A nested shell is read at most 4 deep.
  assert.deepEqual(shellRuns("sh -c 'sh -c \"sh -c pill-hub\"'"), ["pill-hub"]);
  assert.deepEqual(shellRuns("sh -c 'sh -c \"sh -c \\\"sh -c \\\\\\\"sh -c pill-hub\\\\\\\"\\\"\"'"), []);
});

test("M7: node's other value-taking flags never hide the script behind their value", () => {
  const CP = "import { spawnSync, execSync } from 'node:child_process';\n";
  assert.deepEqual(needs(`${CP}spawnSync('node', ['--disable-warning', 'ExperimentalWarning', 'test/x-shots.mjs']);`), ['spawns "test/x-shots.mjs"']);
  assert.deepEqual(needs(`${CP}execSync('node --test-concurrency 2 --allow-fs-read /tmp test/layout-lint.mjs');`), ['spawns "test/layout-lint.mjs"']);
  for (const flag of [
    "--disable-warning", "--test-concurrency", "--test-timeout", "--watch-path", "--inspect-port", "--allow-fs-read",
    "--allow-fs-write", "--unhandled-rejections", "--dns-result-order", "--experimental-default-type",
    "--localstorage-file", "--test-coverage-include", "--test-coverage-exclude", "--test-isolation", "--report-dir",
  ]) {
    assert.deepEqual(needs(`${CP}spawnSync(process.execPath, ['${flag}', 'v', 'layout-lint.mjs']);`), ['spawns "layout-lint.mjs"'], flag);
  }
});

test("M8: child_process's default export bound as `{ default: cp }` or `{ default as cp }`", () => {
  assert.deepEqual(needs("const { default: cp } = await import('node:child_process');\ncp.spawnSync('chromium');"), ['spawns "chromium"']);
  assert.deepEqual(needs("import { default as cp, spawn } from 'node:child_process';\ncp.execFileSync('pill-hub');"), ['spawns "pill-hub"']);
  assert.deepEqual(needs("const { default: cp } = await import('./fake.mjs');\ncp.spawnSync('chromium');"), []);
});

test("Step 4 P2-1: a redirection is a word of its own, dropped with its target, before, between or after the command", () => {
  const CP = "import { execSync } from 'node:child_process';\n";
  for (const [src, want] of [
    [`${CP}execSync('cd x && pill-hub&>/dev/null');`, "pill-hub"],
    [`${CP}execSync('pill-hub&>/dev/null &');`, "pill-hub"],
    [`${CP}execSync('chromium>/dev/null 2>&1');`, "chromium"],
    [`${CP}execSync('2>/dev/null chromium --version');`, "chromium"],
    [`${CP}execSync('</dev/null pill-hub serve &');`, "pill-hub"],
    [`${CP}execSync('node 2>/dev/null test/layout-lint.mjs');`, "test/layout-lint.mjs"],
    [`${CP}execSync('FOO=1 >>log 2>&1 node --no-warnings 3<&- test/x-shots.mjs');`, "test/x-shots.mjs"],
  ]) {
    assert.deepEqual(needs(src), [`spawns ${JSON.stringify(want)}`], src);
  }
  for (const src of [
    `${CP}execSync('make 2>&1 | tee chromium.log');`,
    `${CP}execSync('echo done &> /tmp/chrome');`,
    `${CP}execSync('echo done >/tmp/chrome 2>/opt/pill-hub');`,
    `${CP}execSync('cat </opt/chromium');`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
  assert.deepEqual(shellCommands("a&>b c>d 2>&1 <e f"), [["a", "&>", "b", "c", ">", "d", "2>&1", "<", "e", "f"]]);
  // An fd is an unquoted all-digit word; `a2>x` and `"2">x` redirect stdout.
  assert.deepEqual(shellCommands(`a2>x "2">y 10>>z >&- <<<w`), [["a2", ">", "x", "2", ">", "y", "10>>", "z", ">&-", "<<<", "w"]]);
});

test("Step 4 Minor 1: a shell's command string is the first word that is no option after -c", () => {
  const CP = "import { spawnSync, execSync } from 'node:child_process';\n";
  for (const [src, want] of [
    [`${CP}execSync("bash -c -e 'pill-hub serve'");`, "pill-hub"],
    [`${CP}execSync("sh -c -- 'pill-hub serve'");`, "pill-hub"],
    [`${CP}execSync("bash -c -o pipefail 'chromium'");`, "chromium"],
    [`${CP}spawnSync('bash', ['-c', '-e', 'pill-hub serve']);`, "pill-hub"],
    [`${CP}spawnSync('sh', ['-c', '--', 'chromium']);`, "chromium"],
    [`${CP}spawnSync('bash', ['-c', '-o', 'pipefail', 'chromium']);`, "chromium"],
    // Code after -c is the command string itself.
    [CP + "spawnSync('sh', ['-c', `node ${HERE}/layout-lint.mjs`]);", "${…}/layout-lint.mjs"],
  ]) {
    assert.deepEqual(needs(src), [`spawns ${JSON.stringify(want)}`], src);
  }
  for (const src of [
    `${CP}spawnSync('sh', ['-c', cmd, 'pill-hub']);`,
    `${CP}execSync("sh -- -c 'pill-hub'");`,
    `${CP}execSync("bash -e script.sh -c 'pill-hub'");`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
});

test("Step 4 Minor 2: wrappers by path, short flag clusters with a value, and env -S's command line", () => {
  const CP = "import { execSync } from 'node:child_process';\n";
  for (const [src, want] of [
    [`${CP}execSync('/usr/bin/env node test/x-shots.mjs');`, "test/x-shots.mjs"],
    [`${CP}execSync('/usr/bin/timeout 30 pill-hub serve');`, "pill-hub"],
    [`${CP}execSync('exec -la hub pill-hub serve');`, "pill-hub"],
    [`${CP}execSync('timeout -vs KILL 30 pill-hub serve');`, "pill-hub"],
    [`${CP}execSync('timeout -sKILL 30 pill-hub serve');`, "pill-hub"],
    [`${CP}execSync('xvfb-run -an 99 chromium');`, "chromium"],
    [`${CP}execSync('env -iuHOME chromium');`, "chromium"],
    [`${CP}execSync('env -S "node test/x-shots.mjs"');`, "test/x-shots.mjs"],
    [`${CP}execSync('/usr/bin/env -iS "pill-hub serve"');`, "pill-hub"],
    [`${CP}execSync("env --split-string='chromium --no-sandbox'");`, "chromium"],
  ]) {
    assert.deepEqual(needs(src), [`spawns ${JSON.stringify(want)}`], src);
  }
  for (const src of [
    `${CP}execSync('env -S "echo pill-hub"');`,
    `${CP}execSync('exec -la chromium git status');`,
    `${CP}execSync('/usr/bin/timeout -k 5 30 git log -- pill-hub');`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
});

test("Step 4 Minor 3: exec()/execSync()'s literal is matched whole only when, unescaped, it has no whitespace, operator or quote", () => {
  const CP = "import { execSync } from 'node:child_process';\n";
  for (const src of [
    String.raw`${CP}execSync('ls\t/opt/chromium');`,
    `${CP}execSync('echo>/tmp/chrome');`,
    `${CP}execSync('true&&ls>/opt/chromium');`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
  const bare = String.raw`C:\\tools\\chrome.exe`;
  assert.deepEqual(needs(`${CP}execSync('${bare}');`), [`spawns ${JSON.stringify(bare)}`], "a bare Windows path is still matched whole");
});

test("Step 4 Minor 5: an inspecting call on a receiver that is no name still inspects", () => {
  for (const src of [
    `const hit = /x/.test('${REL}');`,
    `const has = (paths).includes('${DBG}');`,
    `const at = f().indexOf('${RUN}');`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
});

test("R2-N1: env -S's words take its place, ahead of the words after it, as env does", () => {
  const CP = "import { execSync } from 'node:child_process';\n";
  for (const [src, want] of [
    [`${CP}execSync('env -S "node" test/x-shots.mjs');`, "test/x-shots.mjs"],
    [`${CP}execSync('env -S "node --no-warnings" test/x-shots.mjs');`, "test/x-shots.mjs"],
    [`${CP}execSync('env --split-string="node --no-warnings" test/x-shots.mjs');`, "test/x-shots.mjs"],
    [`${CP}execSync('env -S "-i FOO=1 node" test/x-shots.mjs');`, "test/x-shots.mjs"],
    [`${CP}execSync('env -S "node" --no-warnings test/x-shots.mjs');`, "test/x-shots.mjs"],
    [`${CP}execSync("env -S \\"env -S 'node'\\" test/x-shots.mjs");`, "test/x-shots.mjs"],
    [`${CP}execSync('env -S "timeout 30" pill-hub serve');`, "pill-hub"],
    // Still: the whole command line in the -S string.
    [`${CP}execSync('env -S "node test/x-shots.mjs"');`, "test/x-shots.mjs"],
    [`${CP}execSync('/usr/bin/env -iS "pill-hub serve"');`, "pill-hub"],
    [`${CP}execSync("env --split-string='chromium --no-sandbox'");`, "chromium"],
  ]) {
    assert.deepEqual(needs(src), [`spawns ${JSON.stringify(want)}`], src);
  }
  for (const src of [
    `${CP}execSync('env -S "echo a" pill-hub');`,
    `${CP}execSync('env -S "git log --" pill-hub');`,
    `${CP}execSync('env -S "echo pill-hub"');`,
    // env -S is no shell: `;` is a word.
    `${CP}execSync('env -S "echo a; pill-hub"');`,
  ]) {
    assert.deepEqual(needs(src), [], src);
  }
  // A --headless in the split words is still one.
  assert.deepEqual(shellRuns(`env -S "chromium ${HEADLESS}=new" about:blank`), ["chromium", `${HEADLESS}=new`]);
  assert.deepEqual(shellRuns(`env -S "node" ${HEADLESS}`), [HEADLESS]);
  // GNU env's own splitting: \_ breaks a word outside quotes, a `#` word starts a comment, \c ends the string.
  assert.deepEqual(envSplitWords(String.raw`node\_a 'b c' "d\_e" 'f\'g' #x y`), ["node", "a", "b c", "d e", "f'g"]);
  assert.deepEqual(envSplitWords(String.raw`a\cb c`), ["a"]);
  assert.deepEqual(shellRuns(String.raw`env -S 'node\_#x' test/x-shots.mjs`), ["test/x-shots.mjs"]);
  // At most 4 splits per command: each `-S` here takes the next word as its string.
  const chain = (m) => `env ${"-S ".repeat(m)}node test/x-shots.mjs`;
  assert.deepEqual(shellRuns(chain(4)), ["test/x-shots.mjs"]);
  assert.deepEqual(shellRuns(chain(5)), []);
});

test("R2-N1: hostile env -S input stays linear", () => {
  staysLinear([
    [100_000, (n) => `env ${"-S ".repeat(n)}x`, []],
    [40_000, (n) => `env -S '${"-u x ".repeat(n)}-S node' test/x-shots.mjs`, ["test/x-shots.mjs"]],
    [100_000, (n) => `env -S "${"\\\\_".repeat(n)}"`, []],
  ]);
});

test("R2-N2: a heredoc's body is text, never commands", () => {
  const CP = "import { execSync } from 'node:child_process';\n";
  // The form Review 2 found: JS escapes undone, the body is a line of its own.
  assert.deepEqual(needs(String.raw`${CP}execSync('cat <<EOF\npill-hub\nEOF');`), []);
  assert.deepEqual(needs(String.raw`${CP}execSync('cat <<EOF\nhello\nEOF\npill-hub serve');`), ['spawns "pill-hub"']);
  for (const text of [
    "cat <<EOF\npill-hub\nEOF",
    "cat <<'EOF'\npill-hub\nEOF",
    'cat <<"EOF"\nchromium\nEOF',
    "cat <<\\EOF\npill-hub\nEOF",
    'cat <<E"O"F\npill-hub\nEOF',
    "cat <<-EOF\n\t\tpill-hub\n\t\tEOF",
    "cat <<EOF\r\npill-hub\r\nEOF",
    "cat <<A; cat <<B\npill-hub\nA\nchromium\nB",
    "cat <<EOF >out\npill-hub\nEOF",
    "cat 0<<EOF\npill-hub\nEOF",
    // Unterminated: the body runs to the end.
    "cat <<EOF\npill-hub",
    // An empty delimiter ends at an empty line.
    'cat <<""\npill-hub\n\nEOF',
  ]) {
    assert.deepEqual(shellRuns(text), [], JSON.stringify(text));
  }
  for (const [text, want] of [
    // On the heredoc's own line, and after its delimiter line.
    ["cat <<EOF && pill-hub\nhello\nEOF", ["pill-hub"]],
    ["cat <<EOF | pill-hub\nhello\nEOF", ["pill-hub"]],
    ["cat <<EOF\nhello\nEOF\nchromium", ["chromium"]],
    ["cat <<A; cat <<B\nx\nA\ny\nB\npill-hub", ["pill-hub"]],
    ['cat <<""\nhello\n\nchromium', ["chromium"]],
    // `<<-` strips tabs, never spaces.
    ["cat <<-EOF\n  EOF\npill-hub\n\tEOF\nchromium", ["chromium"]],
    // The delimiter must be the whole line.
    ["cat <<EOF\nEOF2\nEOF\npill-hub", ["pill-hub"]],
    // No delimiter word: no heredoc.
    ["cat <<; pill-hub", ["pill-hub"]],
    ["cat << >out\npill-hub", ["pill-hub"]],
    // `\` + newline continues the line; it starts no body.
    ["cat <<EOF \\\n&& pill-hub\nhello\nEOF", ["pill-hub"]],
    // A here-string is no heredoc.
    ["cat <<<pill-hub; chromium", ["chromium"]],
    ["cat <<<x\npill-hub", ["pill-hub"]],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(shellCommands("cat <<EOF\nnot a command\nEOF\nls"), [["cat", "<<", "EOF"], ["ls"]]);
});

test("R2-N2: hostile heredoc input stays linear", () => {
  staysLinear([
    [50_000, (n) => `cat ${"<<A ".repeat(n)}\n${"x\n".repeat(n)}`, []],
    [200_000, (n) => `cat <<-EOF\n${"\t".repeat(n)}x\n${"\t".repeat(n)}EOF\npill-hub`, ["pill-hub"]],
    [200, (n) => `cat <<-EOF\n${`${"\t".repeat(1_000)}pill-hub\n`.repeat(n)}`, []],
  ]);
});

test("R3-N1: a heredoc or here-string a shell reads on stdin is commands", () => {
  const CP = "import { execSync } from 'node:child_process';\n";
  assert.deepEqual(needs(String.raw`${CP}execSync("bash <<'SH'\npill-hub serve\nSH");`), ['spawns "pill-hub"']);
  for (const [text, want] of [
    // The forms Review 1 found.
    ["bash <<'SH'\npill-hub serve\nSH", ["pill-hub"]],
    ["sh -s <<EOF\nchromium --no-sandbox\nEOF", ["chromium"]],
    // `-s` takes the words after it as the script's arguments.
    ["bash -s -- a b <<EOF\npill-hub\nEOF", ["pill-hub"]],
    ["/bin/bash -e -o pipefail <<EOF\nnode test/x-shots.mjs\nEOF", ["test/x-shots.mjs"]],
    ["env FOO=1 bash <<-EOF\n\tpill-hub\n\tEOF", ["pill-hub"]],
    ["bash 0<<EOF >log 2>&1\npill-hub\nEOF", ["pill-hub"]],
    ["bash - <<EOF\npill-hub\nEOF", ["pill-hub"]],
    ["bash <<< 'pill-hub serve'", ["pill-hub"]],
    // Nested, in a heredoc and in a `-c` string.
    ["bash <<A\nsh <<B\npill-hub\nB\nA\nls", ["pill-hub"]],
    ["bash -c 'bash <<EOF\npill-hub\nEOF'", ["pill-hub"]],
    // Read as commands and as the outer shell's substitution: found once.
    ["bash <<EOF\necho $(pill-hub)\nEOF", ["pill-hub"]],
    // A shell that runs `-c` or a script reads no commands on stdin; only the last stdin redirection counts.
    ["bash script.sh <<EOF\npill-hub\nEOF", []],
    ["bash -c 'echo hi' <<EOF\npill-hub\nEOF", []],
    ["sh -s a <<EOF <in\npill-hub\nEOF", []],
    ["bash 3<<EOF\npill-hub\nEOF", []],
    ["bash <<<'echo hi' <<'EOF'\nchromium\nEOF", ["chromium"]],
    ["bash <<'EOF' <<<'echo hi'\nchromium\nEOF", []],
    ["cat <<'EOF'\nbash <<X\nX\nEOF", []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  // At most 4 shells deep.
  const nest = (levels) => `${Array.from({ length: levels }, (_, k) => `bash <<L${k}\n`).join("")}pill-hub\n${Array.from({ length: levels }, (_, k) => `L${levels - 1 - k}\n`).join("")}`;
  assert.deepEqual(shellRuns(nest(4)), ["pill-hub"]);
  assert.deepEqual(shellRuns(nest(5)), []);
});

test("R3-N1: an unquoted heredoc's $(…) and backticks run, whatever reads its body", () => {
  for (const [text, want] of [
    ["cat <<EOF\n$(pill-hub)\nEOF", ["pill-hub"]],
    ["cat <<EOF\nx `chromium` y\nEOF", ["chromium"]],
    ["cat >conf <<-EOF\n\tver=$(node test/a-shots.mjs)\n\tEOF", ["test/a-shots.mjs"]],
    ['cat <<EOF\n"$(echo ")" ; pill-hub)"\nEOF', ["pill-hub"]],
    ["cat <<EOF\n$(cat <<X\n$(chromium)\nX\n)\nEOF", ["chromium"]],
    ["bash <<'EOF'\ncat <<X\n$(pill-hub)\nX\nEOF", ["pill-hub"]],
    // A quoted delimiter keeps the body literal; so do `\$`, `` \` `` and arithmetic.
    ["cat <<'EOF'\n$(pill-hub)\nEOF", []],
    ['cat <<"EOF"\n`chromium`\nEOF', []],
    ["cat <<\\EOF\n$(pill-hub)\nEOF", []],
    ["cat <<EOF\n\\$(pill-hub) \\`chromium\\`\nEOF", []],
    ["cat <<EOF\n$((1<<2)) $(( (3) ))\nEOF", []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(heredocSubstitutions(String.raw`a $(b $(c)) ` + "`d \\` e`" + String.raw` $((1)) \$(f) $(g ')' "(")`), ["b $(c)", "d ` e", `g ')' "("`]);
});

test("R3-N2: `$((…))` and a `#` comment queue no heredoc", () => {
  for (const [text, want] of [
    // The forms Review 1 found.
    ["echo $((1<<2))\npill-hub serve", ["pill-hub"]],
    ["echo hi # see <<EOF\npill-hub serve", ["pill-hub"]],
    ["x=$(( (1 << 2) + 3 )); pill-hub", ["pill-hub"]],
    ["ls #x\nchromium", ["chromium"]],
    ["cat <<EOF # a comment\nbody\nEOF\npill-hub", ["pill-hub"]],
    // A comment runs to the end of its line, operators and all.
    ["# pill-hub\nls", []],
    ["ls # x; pill-hub && chromium", []],
    // `#` inside a word, or quoted, is no comment.
    ["echo a#b; pill-hub", ["pill-hub"]],
    ["echo '#' <<EOF\npill-hub\nEOF\nchromium", ["chromium"]],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(shellCommands("echo $((1<<2)) # c <<EOF\nls"), [["echo", "$((1<<2))"], ["ls"]]);
});

test("R3: hostile substitution, arithmetic and comment input stays linear", () => {
  staysLinear([
    // Unclosed: the substitution runs to the body's end; the line after the delimiter is a command.
    [100_000, (n) => `cat <<EOF\n${"$(".repeat(n)}\nEOF\npill-hub`, ["pill-hub"]],
    [100_000, (n) => `cat <<EOF\n${"`".repeat(2 * n + 1)}\nEOF`, []],
    [100_000, (n) => `echo ${"$((".repeat(n)}\npill-hub`, []],
    [100_000, (n) => `${"# x <<EOF\n".repeat(n)}pill-hub`, ["pill-hub"]],
    [50_000, (n) => `${"bash <<A\n".repeat(n)}pill-hub`, []],
    [50_000, (n) => `cat <<EOF\n${"$(x)".repeat(n)}\nEOF\nchromium`, ["chromium"]],
  ]);
});

test("R4-M1: the outer shell substitutes an unquoted heredoc's $(…) and backticks before a shell reads it as commands", () => {
  for (const [text, want] of [
    // The forms Review 1 found: quoted or in a comment for the shell that reads the body, never for the one around it.
    ["bash <<EOF\necho '$(pill-hub)'\nEOF", ["pill-hub"]],
    ["bash <<EOF\n# $(pill-hub)\nEOF", ["pill-hub"]],
    ["sh -s <<EOF\necho '`chromium`'\nEOF", ["chromium"]],
    ["bash <<A\nbash <<'B'\necho '$(pill-hub)'\nB\nA", ["pill-hub"]],
    // Both readings, each found once.
    ["bash <<EOF\npill-hub; echo `pill-hub` $(chromium)\nEOF", ["pill-hub", "chromium"]],
    // A quoted delimiter still keeps the body literal for the outer shell.
    ["bash <<'EOF'\necho '$(pill-hub)'\n# `chromium`\nEOF", []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
});

test("R4-M2: each o / O in a shell's short flag cluster takes the next word as its value", () => {
  for (const [text, want] of [
    // The forms Review 1 found.
    ["bash -euo pipefail <<'EOF'\npill-hub\nEOF", ["pill-hub"]],
    ["bash -eo pipefail -c 'pill-hub'", ["pill-hub"]],
    ["bash -oo pipefail nounset -c chromium", ["chromium"]],
    ["sh +eo pipefail -c pill-hub", ["pill-hub"]],
    ["bash -eO extglob -c pill-hub", ["pill-hub"]],
    ["bash -co pipefail pill-hub", ["pill-hub"]],
    ["bash -so pipefail a b <<EOF\nchromium\nEOF", ["chromium"]],
    ["bash -euxo pipefail - <<EOF\npill-hub\nEOF", ["pill-hub"]],
    // After its values, the next word is a script: no stdin, and no -c string after it.
    ["bash -euo pipefail script.sh <<EOF\npill-hub\nEOF", []],
    ["bash -eo pipefail script.sh -c pill-hub", []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
});

test("R4-M3: $(…) and backticks inside $((…)) arithmetic run", () => {
  for (const [text, want] of [
    // The forms Review 1 found.
    ["t=$(( $(pill-hub --x) + 1 ))", ["pill-hub"]],
    ["echo $(( `chromium` + 1 ))", ["chromium"]],
    // Nested arithmetic, in a heredoc's body, and the `<<` around them still no operator.
    ["echo $(( $(( $(pill-hub) )) << 1 ))\nls", ["pill-hub"]],
    ["cat <<EOF\n$(( $(chromium) + $(( `pill-hub` )) ))\nEOF", ["chromium", "pill-hub"]],
    ["echo $(( 1 << 2 )) $(( x )); chromium", ["chromium"]],
    // `\$` and `` \` `` stay literal; a `((` whose second paren closes before anything but `)` is a command substitution.
    ["echo $(( \\$(pill-hub) \\`chromium\\` ))", []],
    ["x=$((cd x) && pill-hub)", ["pill-hub"]],
    ["cat <<EOF\n$((cd x) && chromium)\nEOF", ["chromium"]],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(heredocSubstitutions("$(( $(a) + $(( `b` )) )) $((c) d)"), ["a", "b", "(c) d"]);
});

test("R4-M4: a ((…)) / for ((…)) arithmetic command queues no heredoc", () => {
  for (const [text, want] of [
    // The forms Review 1 found.
    ["(( x = 1 << 2 ))\npill-hub serve", ["pill-hub"]],
    ["for ((i=0; i<<2; i++)); do :; done\npill-hub serve", ["pill-hub"]],
    ["if (( a << b )); then :; fi\nchromium", ["chromium"]],
    ["((x <<= 1)) && pill-hub", ["pill-hub"]],
    // Its substitutions run.
    ["(( $(chromium) << 1 ))", ["chromium"]],
    // A second paren that closes before anything but `)` makes it a subshell in a subshell.
    ["((cd x) && pill-hub)", ["pill-hub"]],
    ["( (pill-hub) )", ["pill-hub"]],
    // `((` inside a word is no arithmetic command.
    ["a=((1)) ; chromium", ["chromium"]],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(shellCommands("for ((i=0; i<<2; i++)); do :; done"), [["for", "((i=0; i<<2; i++))"], ["do", ":"], ["done"]]);
});

test("R4: hostile arithmetic input stays linear", () => {
  staysLinear([
    // Failed tries are never retried inside what they spanned; nested arithmetic is scanned once.
    [50_000, (n) => `${"(".repeat(n)}${")a".repeat(n)}\npill-hub`, ["pill-hub"]],
    [50_000, (n) => `echo ${"$(".repeat(n)}(${")a".repeat(n)}\npill-hub`, ["pill-hub"]],
    [100_000, (n) => `${"((".repeat(n)}\npill-hub`, []],
    [50_000, (n) => `echo ${"$((".repeat(n)}${"))".repeat(n)}\nchromium`, ["chromium"]],
    [50_000, (n) => `cat <<EOF\n${"$((".repeat(n)}${"))".repeat(n)}\nEOF\nchromium`, ["chromium"]],
    [50_000, (n) => `cat <<EOF\n${"$((".repeat(n)}${")a".repeat(n)}\nEOF\nchromium`, ["chromium"]],
    // Quotes the arithmetic try counts as parens, but the command substitution it falls back to does not.
    [20_000, (n) => `cat <<EOF\n${"$(( '((' ) ) ".repeat(n)}${")a".repeat(2 * n - 1)}\nEOF\nchromium`, ["chromium"]],
    [50_000, (n) => `echo $((${" $(x)".repeat(n)} ))\npill-hub`, ["pill-hub"]],
  ]);
});

test("R5-m1: `<((…))` / `>((…))` is a process substitution's subshell, never arithmetic", () => {
  for (const [text, want] of [
    // The forms Review 1 found.
    ["cat <((pill-hub))", ["pill-hub"]],
    ["diff <((cd a && pill-hub --version)) want.txt", ["pill-hub"]],
    ["tee >((chromium)) </dev/null", ["chromium"]],
    // A `((` after a space is still an arithmetic command.
    ["echo a; ((x <<= 1))\npill-hub", ["pill-hub"]],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
});

test("R5-m2: `((` glued to a reserved word is its arithmetic command; to any other word, no arithmetic", () => {
  for (const [text, want] of [
    // The forms Review 1 found: the `<<` inside queues no heredoc.
    ["for((i=0;i<<2;i++)); do :; done\npill-hub", ["pill-hub"]],
    ["while((x<<1)); do :; done\nchromium", ["chromium"]],
    ["until((1<<2)); do :; done; pill-hub", ["pill-hub"]],
    ["if((a<<b)); then :; elif((b<<a)); then :; fi\npill-hub", ["pill-hub"]],
    ["!((x<<1)) && chromium", ["chromium"]],
    // A quoted reserved word is a command's name: `((` after it is a subshell.
    ['"for"((x)) <<EOF\npill-hub\nEOF', []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(shellCommands("for((i=0;i<<2;i++)); do :; done"), [["for", "((i=0;i<<2;i++))"], ["do", ":"], ["done"]]);
});

test("R5-m3: 130k+ substitutions inside arithmetic never overflow the call stack", () => {
  staysLinear([
    [200_000, (n) => `echo $((${" $(x)".repeat(n)} ))\npill-hub`, ["pill-hub"]],
  ]);
});

test("R5-m4: zsh's -O takes no value; bash's still does", () => {
  const CP = "import { spawnSync } from 'node:child_process';\n";
  for (const [text, want] of [
    // The forms Review 1 found.
    ["zsh -eO -c pill-hub", ["pill-hub"]],
    ["zsh -eO script.zsh <<EOF\npill-hub\nEOF", []],
    ["/bin/zsh -Oc chromium", ["chromium"]],
    // zsh's -o, and bash's -O, still take one.
    ["zsh -o pipefail -c chromium", ["chromium"]],
    ["bash -eO extglob script.sh <<EOF\npill-hub\nEOF", []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(needs(`${CP}spawnSync('zsh', ['-eO', '-c', 'pill-hub']);`), ['spawns "pill-hub"']);
  assert.deepEqual(needs(`${CP}spawnSync('bash', ['-eO', '-c', 'pill-hub']);`), [], "bash's -O takes -c as its value");
});

test("R5-a: a reserved word that starts a command hides no command after it", () => {
  const CP = "import { execSync } from 'node:child_process';\n";
  for (const [text, want] of [
    // The forms Step 1 left.
    ["for x in a; do pill-hub; done", ["pill-hub"]],
    ["if test -x x; then chromium; fi", ["chromium"]],
    ["if ! pill-hub; then :; else chromium; fi", ["pill-hub", "chromium"]],
    ["while true\ndo\n  { FOO=1 pill-hub; }\ndone", ["pill-hub"]],
    ["until false; do time -p chromium; done", ["chromium"]],
    ["/usr/bin/time -f %e -o out pill-hub serve", ["pill-hub"]],
    // Not in a command's place: a loop's words, an argument, after `VAR=value`.
    ["for x in pill-hub chromium; do :; done", []],
    ["echo do pill-hub", []],
    ["FOO=1 if pill-hub", []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(needs(`${CP}execSync('for f in *.mjs; do node test/x-shots.mjs; done');`), ['spawns "test/x-shots.mjs"']);
});

test("R5-b: `$(…)` and backticks in double quotes, and bare backticks, run", () => {
  const CP = "import { execSync } from 'node:child_process';\n";
  for (const [text, want] of [
    // The forms Step 1 left.
    ['echo "$(pill-hub)"', ["pill-hub"]],
    ['echo "`chromium`"', ["chromium"]],
    ["echo `pill-hub --version`", ["pill-hub"]],
    // Quotes and parens inside are the substitution's own; arithmetic reads on to its substitutions.
    ['v="a $(echo ")" ; pill-hub) b"; echo "$v"', ["pill-hub"]],
    ['echo "$(( $(chromium) + 1 ))" "$((1<<2))"\npill-hub', ["chromium", "pill-hub"]],
    ['echo "x `node test/x-shots.mjs` y"', ["test/x-shots.mjs"]],
    // Escaped in "…", or in '…': literal.
    ['echo "\\$(pill-hub) \\`chromium\\`"', []],
    ["echo '$(pill-hub)' '`chromium`'", []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(shellCommands('a "b $(c ")") d" e`f g`h'), [["a", 'b $(c ")") d', "e`f g`h"]]);
  assert.deepEqual(needs(`${CP}execSync('echo "$(pill-hub --version)"');`), ['spawns "pill-hub"']);
  assert.deepEqual(needs(String.raw`${CP}execSync("v=\`chromium --version\`");`), ['spawns "chromium"']);
});

test("R5: hostile quoted, backtick and glued-arithmetic input stays linear", () => {
  staysLinear([
    // Unclosed in "…": the substitution runs to the end.
    [100_000, (n) => `echo "${"$(".repeat(n)}"\npill-hub`, []],
    [100_000, (n) => `echo "${"`".repeat(2 * n + 1)}"`, []],
    [100_000, (n) => `echo ${"`".repeat(2 * n + 1)}`, []],
    [50_000, (n) => `echo "${"$((".repeat(n)}${"))".repeat(n)}"\nchromium`, ["chromium"]],
    [20_000, (n) => `echo "${"$(( '((' ) ) ".repeat(n)}${")a".repeat(2 * n - 1)}"\nchromium`, ["chromium"]],
    [100_000, (n) => `echo "${" $(x)".repeat(n)}" ${" `x`".repeat(n)}\npill-hub`, ["pill-hub"]],
    [100_000, (n) => `${"for((".repeat(n)}\npill-hub`, []],
    // 400k, not 100k: a tenth of 100k fits V8's young heap whole, which alone reads as 50x.
    [400_000, (n) => `${"<((".repeat(n)}pill-hub`, ["pill-hub"]],
    [200_000, (n) => `${"do ".repeat(n)}pill-hub`, ["pill-hub"]],
  ]);
});

test("R6-1: 130k+ distinct hits from a `$(…)`, backticks, a heredoc or a `sh -c` never overflow the call stack", () => {
  const CP = "import { execSync, spawnSync } from 'node:child_process';\n";
  const flags = Array.from({ length: 150_000 }, (_, k) => `${HEADLESS}=${k}`);
  const words = flags.join(" ");
  const from = process.cpuUsage();
  for (const text of [`echo "$(echo ${words})"`, `echo \`echo ${words}\``, `sh -c 'echo ${words}'`, `cat <<E\n$(echo ${words})\nE`, `bash <<E\necho ${words}\nE`]) {
    assert.deepEqual(shellRuns(text), flags, text.slice(0, 20));
  }
  assert.equal(needs(`${CP}execSync('echo \`echo ${words}\`');`).length, 150_000);
  assert.equal(needs(`${CP}spawnSync('sh', ['-c', 'echo \`echo ${words}\`']);`).length, 150_000);
  const { user, system } = process.cpuUsage(from);
  const ms = (user + system) / 1000;
  // Linear, read against itself so a busy machine moves both sides (#51214 n3): ten times the hits takes about ten
  // times as long (14x to 23x measured, alone and four at once), where a quadratic walk takes a hundred times or more.
  // Each side the fastest of three, so one pause of the collector is not read as the walk's.
  const fastest = (n) => {
    const text = `echo "$(echo ${flags.slice(0, n).join(" ")})"`;
    let best = Infinity;
    for (let i = 0; i < 3; i++) best = Math.min(best, cpuMs(() => shellRuns(text)));
    return best;
  };
  const tenfold = fastest(150_000) / fastest(15_000);
  assert.ok(tenfold < 60, `150k hits against 15k: ${tenfold.toFixed(1)}x`);
  // The CPU time only as a ceiling a runaway would pass: about 2.4s.
  assert.ok(ms < RUNAWAY, `${ms}ms of CPU`);
});

test("R6-2: a reserved word after a compound command's head, after `time` or `coproc`, hides no command (bash 5.2)", () => {
  for (const [text, want] of [
    // The forms Review 1 found.
    ["for ((i=0;i<1;i++)) do pill-hub; done", ["pill-hub"]],
    ["for((i=0;i<1;i++)) do pill-hub; done", ["pill-hub"]],
    ["for ((i=0;i<1;i++)) { pill-hub; }", ["pill-hub"]],
    ["if [[ -n a ]] then pill-hub; fi", ["pill-hub"]],
    ["time ! pill-hub", ["pill-hub"]],
    ["time { pill-hub; }", ["pill-hub"]],
    ["coproc pill-hub serve", ["pill-hub"]],
    ["{((x<<1)); }\npill-hub", ["pill-hub"]],
    ["coproc((x<<1))\npill-hub", ["pill-hub"]],
    // `&&` / `||` inside `[[ … ]]` join it; `((…))` heads `if` / `while` too; `time -p`; `coproc NAME { …; }`.
    ["if [[ -n a && -n b || -z c ]] then chromium; fi", ["chromium"]],
    ["[[ a || b ]] || pill-hub", ["pill-hub"]],
    // A `]]` glued to `&&` / `||` closes its `[[` first.
    ["[[ a ]]&& pill-hub", ["pill-hub"]],
    ["[[ -z a ]]|| chromium", ["chromium"]],
    ["[[ a ]]&&[[ b ]]&& chromium", ["chromium"]],
    ["[[ a && b ]]&&pill-hub", ["pill-hub"]],
    ['echo "$([[ a ]]&& pill-hub)"', ["pill-hub"]],
    ["if [[ a ]]&& [[ b ]]; then chromium; fi", ["chromium"]],
    ["if ((1)) then pill-hub; fi", ["pill-hub"]],
    ["while ((x++ < 1)) do chromium; done", ["chromium"]],
    ["time -p ! pill-hub", ["pill-hub"]],
    ["! time pill-hub", ["pill-hub"]],
    ["time -p time -p ! pill-hub", ["pill-hub"]],
    ["time ! time chromium", ["chromium"]],
    ["coproc NAME { chromium; }", ["chromium"]],
    // Not in a command's place, or quoted: no compound command, and no reserved word after it.
    ["echo [[ a ]] then pill-hub", []],
    ['"[[" a ]] then pill-hub', []],
    ['"if" ((x)) pill-hub', []],
    ["x ((1)) pill-hub", []],
    // `coproc NAME { …; }`: NAME names the coprocess, never a command.
    ["coproc pill-hub { x; }", []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(shellCommands("if ((1)) then x; fi"), [["if", "((1))"], ["then", "x"], ["fi"]]);
  assert.deepEqual(shellCommands("[[ a && b ]] then x"), [["[[", "a", "&&", "b", "]]"], ["then", "x"]]);
  assert.deepEqual(shellCommands("[[ a ]]&& x"), [["[[", "a", "]]"], ["x"]]);
});

test("R6-3: a `case` pattern's `)` closes no `$(…)`; a heredoc's delimiter word substitutes nothing", () => {
  for (const [text, want] of [
    // The forms Review 1 found.
    ['echo "$(case y in y) pill-hub;; esac)"', ["pill-hub"]],
    ['cat <<"$(pill-hub)"\nx\n$(pill-hub)', []],
    ["cat <<`pill-hub`\nx\n`pill-hub`", []],
    // A leading `(`, extglob parens, `;&` / `;;&`, a last clause with no `;;`, a nested case, in a heredoc.
    ['echo "$(case y in (y) pill-hub;; esac)"', ["pill-hub"]],
    ['echo "$(case y in @(y|z)) chromium;; esac)"', ["chromium"]],
    ['echo "$(case y in x) :;; y) pill-hub;& z) :;;& esac)"', ["pill-hub"]],
    ['echo "$(case y in y) pill-hub; esac)"', ["pill-hub"]],
    ['echo "$(case a in a) case b in b) pill-hub;; esac;; esac) $(chromium)"', ["pill-hub", "chromium"]],
    ["cat <<EOF\n$(case y in y) chromium;; esac)\nEOF", ["chromium"]],
    // `case` as an argument, or quoted, is no case; after `esac` a `)` closes again.
    ['echo "$(echo case in x) pill-hub)"', []],
    ['echo "$(echo "case" in y) pill-hub)"', []],
    ['echo "$(case y in y) echo a;; esac) pill-hub)"', []],
    // Unquoted delimiters, bare or glued: the delimiter runs nothing, the body's substitutions still do.
    ["cat <<$(pill-hub)\nx\n$(pill-hub)", []],
    ["cat <<$(x)\n$(pill-hub)\n$(x)", ["pill-hub"]],
    ["cat <<E$(x)\n`chromium`\nE$(x)", ["chromium"]],
    ['cat <<"$(x)"\n$(pill-hub)\n$(x)', []],
    ["cat <<$(( $(pill-hub) ))\nx\n$(( $(pill-hub) ))\nchromium", ["chromium"]],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(heredocSubstitutions("$(case y in (y) a;; esac) $(b)"), ["case y in (y) a;; esac", "b"]);
});

test("R6: hostile case, `[[`, compound-head, time and coproc input stays linear", () => {
  staysLinear([
    [100_000, (n) => `echo "$(${"case x in ".repeat(n)}y) pill-hub)"`, ["pill-hub"]],
    [100_000, (n) => `echo "$(case x in ${"(".repeat(n)}${")".repeat(n)} pill-hub)"\nchromium`, ["chromium"]],
    [100_000, (n) => `echo "$(case x in y) ${";;".repeat(n)} esac)"`, []],
    [100_000, (n) => `[[ ${"a && ".repeat(n)}]] then pill-hub`, ["pill-hub"]],
    [200_000, (n) => `${"[[ ".repeat(n)}pill-hub`, []],
    [100_000, (n) => `${"[[ a ]]&&".repeat(n)}pill-hub`, ["pill-hub"]],
    // Each `((…))` checks the command's place in O(1), never by rereading its words.
    [100_000, (n) => `${"do ".repeat(n)}x ${"((1))".repeat(n)}\npill-hub`, ["pill-hub"]],
    [100_000, (n) => `${"do ((1)) ".repeat(n)}pill-hub`, ["pill-hub"]],
    [100_000, (n) => `${"time -p ".repeat(n)}! pill-hub`, ["pill-hub"]],
    [200_000, (n) => `${"coproc ".repeat(n)}pill-hub`, ["pill-hub"]],
    [100_000, (n) => `cat <<${"$(".repeat(n)}\nx\npill-hub`, []],
  ]);
});

test("R7-1: a newline, a regex's `|` and parens, and `( … )` grouping inside `[[ … ]]` hide no command (bash 5.2)", () => {
  for (const [text, want] of [
    // The forms Review 1 found: a newline, and a regex's `|` and parens, inside `[[ … ]]`.
    ["if [[ -n a &&\n -n b ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ a =~ ^(a|b)$ ]] then pill-hub; fi", ["pill-hub"]],
    // A newline anywhere a word may end, after a comment, and its heredoc's body after it.
    ["if [[\n -n a ||\n -n b\n ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ -n a\n && -n b ]] then chromium; fi", ["chromium"]],
    ["if [[ -n a # c\n ]] then pill-hub; fi", ["pill-hub"]],
    ["cat <<E; if [[ -n a &&\n$(chromium)\nE\n -n b ]] then pill-hub; fi", ["chromium", "pill-hub"]],
    ["cat <<'E'; if [[ -n a &&\n$(chromium)\nE\n -n b ]] then pill-hub; fi", ["pill-hub"]],
    // A regex's `|` (`||` too, glued), and its `( … )` to the matching `)`: spaces, newlines, `;`, `&&`, `<`, `#`,
    // quoted or escaped parens and nested groups are regex text.
    ["if [[ ab =~ x||ab ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ab =~ |a ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ z =~ x(a)y|z ]] then pill-hub; fi", ["pill-hub"]],
    ['if [[ "a b" =~ (a b) ]] then pill-hub; fi', ["pill-hub"]],
    ["if [[ ab =~ (a\nb|ab) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ab =~ (a;b|a&&b|a<b|a #b|ab) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ab =~ (\")\"|')'|\\)|ab) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ab =~ ((a)|(b)) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ab =~ ((a))(b|c) ]] then chromium; fi", ["chromium"]],
    ["if [[ ab =~ ($((1))|ab) ]] then pill-hub; fi", ["pill-hub"]],
    ['if [[ " ]] then pill-hub; fi " =~ ( ]] then pill-hub; fi ) ]] then chromium; fi', ["chromium"]],
    // Its `$(…)` and backticks run (in `"…"` too, never in `'…'`); the regex ends at whitespace, `&&` ends it.
    ["if [[ ab =~ ($(pill-hub)ab) ]] then chromium; fi", ["pill-hub", "chromium"]],
    ["if [[ ab =~ (`pill-hub`ab) ]] then chromium; fi", ["pill-hub", "chromium"]],
    ['if [[ ab =~ ("$(pill-hub)"|ab) ]] then chromium; fi', ["pill-hub", "chromium"]],
    ["if [[ ab =~ ('$(pill-hub)'|ab) ]] then chromium; fi", ["chromium"]],
    ["if [[ ab =~ ab|$(pill-hub) ]] then chromium; fi", ["pill-hub", "chromium"]],
    ["if [[ ab =~ (a|b) && -n x ]] then pill-hub; fi", ["pill-hub"]],
    // `( … )` groups (glued, nested, after `!`, over a newline, around a regex); `$(…)`, `<(…)`, `>(…)` run.
    ["if [[ ( -n a && ( -z '' ) ) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[(-n a)&&(-n b)]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ! ( -z a ) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ (\n -n a\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ (ab =~ (a|b)) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ((-n a)) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ -z $(chromium) ]] then pill-hub; fi", ["chromium", "pill-hub"]],
    ["if [[ -z $(case y in y) chromium;; esac) ]] then pill-hub; fi", ["chromium", "pill-hub"]],
    ["if [[ -e <(chromium) ]] then pill-hub; fi", ["chromium", "pill-hub"]],
    ["if [[ -e >(chromium) ]] then pill-hub; fi", ["chromium", "pill-hub"]],
    ["([[ (-n a) ]]) && pill-hub", ["pill-hub"]],
    // `=~` as an operand is no operator; a `[[` never closed (by a `]]`, or a regex's `)`) runs nothing after it.
    ["if [[ =~ ]] then pill-hub; fi", ["pill-hub"]],
    ["[[ -n a\npill-hub", []],
    ["[[ a =~ (b ]] && pill-hub", []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(shellCommands("[[ a &&\n( b =~ (x|y z) ) ]] then c"), [["[[", "a", "&&", "(", "b", "=~", "(x|y z)", ")", "]]"], ["then", "c"]]);
  assert.deepEqual(shellCommands("[[ -n $(a) ]]; b"), [["[[", "-n", "$(a)", "]]"], ["b"]]);
});

test("R7-2: `time` (with `-p` / `--`) keeps a command's place, in a `$(…)` too; an argument never does (bash 5.2)", () => {
  for (const [text, want] of [
    // The form Review 1 found.
    ['echo "$(time case y in y) pill-hub;; esac)"', ["pill-hub"]],
    // `time -p`, `time --`, `time -p --`, `time !`, `! time`, `time time`, `time` then a newline.
    ['echo "$(time -p case y in y) pill-hub;; esac)"', ["pill-hub"]],
    ['echo "$(time -- case y in y) chromium;; esac)"', ["chromium"]],
    ['echo "$(time -p -- case y in y) pill-hub;; esac)"', ["pill-hub"]],
    ['echo "$(time ! case y in n) :;; *) pill-hub;; esac)"', ["pill-hub"]],
    ['echo "$(! time case y in y) pill-hub;; esac)"', ["pill-hub"]],
    ['echo "$(time time case y in y) pill-hub;; esac)"', ["pill-hub"]],
    ['echo "$(time\ncase y in y) pill-hub;; esac)"', ["pill-hub"]],
    // No command's place: a second `-p`, `-p` after `--`, another flag, an argument, a quoted or assigned-before
    // `case`, and a reserved word that is an argument (`echo if`); `time;` ends its place.
    ['echo "$(time -p -p case y in y) pill-hub)"', []],
    ['echo "$(time -- -p case y in y) pill-hub)"', []],
    ['echo "$(time -x case y in y) pill-hub)"', []],
    ['echo "$(echo time case y in y) pill-hub)"', []],
    ['echo "$(time "case" y in y) pill-hub)"', []],
    ['echo "$(x=1 case y in y) pill-hub)"', []],
    ['echo "$(echo if case y in y) pill-hub)"', []],
    ['echo "$(echo ! case y in y) pill-hub)"', []],
    ['echo "$(time; -p case y in y) pill-hub)"', []],
    // Outside a substitution: `time --` / `time -p --` before a reserved word or a `[[` / `((` head.
    ["time -- ! pill-hub", ["pill-hub"]],
    ["time -p -- ! chromium", ["chromium"]],
    ["if time -p [[ -n a ]] then pill-hub; fi", ["pill-hub"]],
    ["if time -p -- [[ -n a ]] then pill-hub; fi", ["pill-hub"]],
    ["if time -- ((1)) then chromium; fi", ["chromium"]],
    ["if time -p -p [[ -n a ]] then pill-hub; fi", []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
});

test("R7 Step 4 P2-1: a `case` pattern's `[[)` and `for [[` open no `[[ … ]]` (bash 5.2)", () => {
  for (const [text, want] of [
    // The forms Review 1 found: a `[[` with a `)` right after it is a `case` pattern, and `for [[` a loop variable.
    ["case '[[' in\n[[) pill-hub;;\nesac", ["pill-hub"]],
    ["case '[[' in a) :;; [[) pill-hub;; esac", ["pill-hub"]],
    ["case '[[' in ([[) pill-hub;; esac", ["pill-hub"]],
    ["case '[[' in a|[[) pill-hub;; esac", ["pill-hub"]],
    ["case '[[' in\n[[) chromium && pill-hub;;\nesac", ["chromium", "pill-hub"]],
    ["case '[[' in\n[[) echo one\n   pill-hub --x\n   ;;\nesac", ["pill-hub"]],
    ["case '[[' in\n[[) pill-hub ]] ;; esac", ["pill-hub"]],
    ["for [[ in a\ndo :\ndone\npill-hub", ["pill-hub"]],
    ["for [[\ndo :\ndone\npill-hub", ["pill-hub"]],
    // A spaced `)` is the pattern's too; a `[[` literal right before a group's `)` keeps the `[[ … ]]` open.
    ["case '[[' in [[ ) pill-hub;; esac", ["pill-hub"]],
    ["case '[[' in\n[[ ) pill-hub;; esac", ["pill-hub"]],
    ['if [[ ( "[[" == [[ ) ]]; then pill-hub; fi', ["pill-hub"]],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(shellCommands("case x in\n[[) a;; esac"), [["case", "x", "in"], ["[["], ["a"], ["esac"]]);
  assert.deepEqual(shellCommands('[[ ( "[[" == [[ ) ]] then a'), [["[[", "(", "[[", "==", "[[", ")", "]]"], ["then", "a"]]);
});

test("R7 Step 4 m1: a regex glued to its `=~` (`=~(…)`, `=~|…`) is one word (bash 5.2)", () => {
  for (const [text, want] of [
    ["if [[ x =~(x;y|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x =~(a b|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ a =~|a ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ a =~((x;y|a)) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ a =~||a ]] then pill-hub; fi", ["pill-hub"]],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(shellCommands("[[ x =~(a b|x) ]] then c"), [["[[", "x", "=~", "(a b|x)", "]]"], ["then", "c"]]);
});

test("R7: hostile `[[` newline, regex, grouping and `time` input stays linear", () => {
  staysLinear([
    [100_000, (n) => `[[ ${"-n a &&\n".repeat(n)}-n a ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ a =~ ${"(".repeat(n)}${")".repeat(n)} ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ a =~ ${"(a|b)".repeat(n)} ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ a =~ (${"(".repeat(n)} ]] then pill-hub`, []],
    [50_000, (n) => `[[ a =~ (${'"$(x)"|`y`|'.repeat(n)}) ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ ${"( ".repeat(n)}-n a${" )".repeat(n)} ]] then pill-hub`, ["pill-hub"]],
    [50_000, (n) => `[[ ${"-n $(x) && -e <(y) && ".repeat(n)}-n a ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ ${"a =~ ".repeat(n)}]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `echo "$(${"time -p -- ".repeat(n)}case y in y) pill-hub;; esac)"`, ["pill-hub"]],
    [100_000, (n) => `${"time -p -- ".repeat(n)}[[ -n a ]] then pill-hub`, ["pill-hub"]],
  ]);
});

test("R7 Step 4: hostile `case` pattern `[[)`, `for [[` and glued `=~` input stays linear", () => {
  staysLinear([
    [100_000, (n) => `case x in ${"[[) :;; ".repeat(n)}[[) pill-hub;; esac`, ["pill-hub"]],
    [100_000, (n) => `${"for [[ in a; do :; done; ".repeat(n)}pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ ${"a =~(a;b|a) && ".repeat(n)}a =~|a ]] then pill-hub`, ["pill-hub"]],
  ]);
});

test("R8: an extglob group after `==`, `=` or `!=` in `[[ … ]]` is a piece of its word (bash 5.2)", () => {
  for (const [text, want] of [
    // The forms R7's Review 1 found.
    ["if [[ x == @(a|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == @(a b|x) ]] then pill-hub; fi", ["pill-hub"]],
    // Each operator, and each kind of group.
    ["if [[ x = @(a b|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x != @(a b|y) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == !(a b|y) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == +(a b|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == *(a b|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == ?(a b|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["while [[ x == @(a b|x) ]] do chromium; break; done", ["chromium"]],
    // Anywhere in the word: after text, a quote, an expansion, another group; over a `\` + newline.
    ["if [[ xy == x@(a b|y) ]] then pill-hub; fi", ["pill-hub"]],
    ['if [[ xy == "x"@(b c|y) ]] then pill-hub; fi', ["pill-hub"]],
    ["if [[ x == ${z}@(a b|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ xy == @(a|x)@(b c|y) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == ?@(a b|) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == @\\\n(a b|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == \\\n@(a b|x) ]] then pill-hub; fi", ["pill-hub"]],
    // Inside it: nested groups, `((`, newlines, `;`, `&&`, `<`, `#`, `]]`, quoted or escaped parens.
    ["if [[ x == @(@(a b|q)|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["[[ x == @((a;b|x)) ]] || pill-hub", ["pill-hub"]],
    ["if [[ x == @(a\nb|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == @(a;b|a&&b|a<b|a #b|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == @(\")\"|')'|\\)|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == @(a]] then pill-hub; fi|x) ]] then chromium; fi", ["chromium"]],
    // Its `$(…)`, backticks, `<(…)` and `>(…)` run (`$(…)` in `"…"` too, nothing in `'…'`); so do a regex group's.
    ["if [[ x == @($(pill-hub)|x) ]] then chromium; fi", ["pill-hub", "chromium"]],
    ["if [[ x == @(`pill-hub`|x) ]] then chromium; fi", ["pill-hub", "chromium"]],
    ['if [[ x == @("$(pill-hub)"|x) ]] then chromium; fi', ["pill-hub", "chromium"]],
    ["if [[ x == @('$(pill-hub)'|x) ]] then chromium; fi", ["chromium"]],
    ["if [[ x == @(<(pill-hub; echo ')')|x) ]] then chromium; fi", ["pill-hub", "chromium"]],
    ["if [[ x == @(>(pill-hub)|x) ]] then chromium; fi", ["pill-hub", "chromium"]],
    ['if [[ x == @("<(pill-hub)"|\\<(pill-hub)|x) ]] then chromium; fi', ["chromium"]],
    ["if [[ x =~ (<(pill-hub)|x) ]] then chromium; fi", ["pill-hub", "chromium"]],
    // The word ends as any does: `&&` glued or not, a group's `)`, a comment, a newline; in a `$(…)` too.
    ["if [[ x == @(a|x)&& x == +(b c|x) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ (x == @(a b|x)) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == @(a|x) # c\n ]] then pill-hub; fi", ["pill-hub"]],
    ['echo "$([[ x == @(a b|x) ]] && pill-hub)"', ["pill-hub"]],
    // An operator that is an operand takes no pattern: `!( … )` after its `&&` is a negated group, comments and all.
    ["if [[ -n == && !(x == y # )\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ -n =~ && (x == x # )\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ !(x == y) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ == == @(a b|==) ]] then pill-hub; fi", ["pill-hub"]],
    // A group never closed runs nothing after it; bash takes no such group elsewhere, nor after a quoted `@`.
    ["[[ x == @(a|x ]] && pill-hub", []],
    ["if [[ -n @(a|x) ]] then pill-hub; fi", []],
    ["if [[ @(a|x) == x ]] then pill-hub; fi", []],
    ["if [[ x == \\@(a|x) ]] then pill-hub; fi", []],
    ['if [[ x == "@"(a|x) ]] then pill-hub; fi', []],
    ["if [[ x == a(a|x) ]] then pill-hub; fi", []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(shellCommands("[[ x == a@(a b|x)c ]] then d"), [["[[", "x", "==", "a@(a b|x)c", "]]"], ["then", "d"]]);
  assert.deepEqual(shellCommands("[[ -n = && !(x != y) ]]; d"), [["[[", "-n", "=", "&&", "!", "(", "x", "!=", "y", ")", "]]"], ["d"]]);
});

test("R8: hostile extglob input stays linear", () => {
  staysLinear([
    [100_000, (n) => `[[ a == ${"@(".repeat(n)}${")".repeat(n)} ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ a == ${"@(a b|c)".repeat(n)} ]] then pill-hub`, ["pill-hub"]],
    [200_000, (n) => `[[ a == ${"@".repeat(n)}(a b|c) ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ a == ${"@(".repeat(n)} ]] then pill-hub`, []],
    [100_000, (n) => `[[ ${"a == !(b c|d) && ".repeat(n)}a = a ]] then pill-hub`, ["pill-hub"]],
    [50_000, (n) => `[[ a == @(${'"$(x)"|`y`|<(z)|'.repeat(n)}) ]] then pill-hub`, ["pill-hub"]],
    // 400k as R5's `<((`: its tenth is past V8's young heap too.
    [400_000, (n) => `[[ a == @(${"<(".repeat(n)} ]] then pill-hub`, []],
    [100_000, (n) => `[[ ${"a == ".repeat(n)}]] then pill-hub`, ["pill-hub"]],
  ]);
});

test("R9: a `( … )` past an operand `=~` and its `&&` / `||` is a group; an extglob prefix ends with its word and at a quote (bash 5.2)", () => {
  for (const [text, want] of [
    // The `( … )` is a group, its comment's `'` no quote. With the `&&` / `||` spaced, these hold even if the `=~` is
    // read as an operator: R10's glued `||(` rows are what show it is an operand.
    ["if [[ -n =~ && (x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ -z =~ || (x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    // A pattern's last `?` or `*` opens no group in the words after it: `f()` is a function.
    ["[[ x == ? ]]; f() { pill-hub; }; f", ["pill-hub"]],
    ["[[ x = * ]]; f() { pill-hub; }; f", ["pill-hub"]],
    // Nor does a prefix with a quote between it and the `(`, even an empty one (bash: a syntax error).
    ['if [[ x == @""(a|x) ]] then pill-hub; fi', []],
    ["if [[ x == @''(a|x) ]] then pill-hub; fi", []],
    ['if [[ x != !""(a|y) ]] then pill-hub; fi', []],
    ['if [[ x == @"\\\n"(a|x) ]] then pill-hub; fi', []],
    // An empty quote before the prefix, or in the group, changes nothing.
    ['if [[ x == ""@(a b|x) ]] then pill-hub; fi', ["pill-hub"]],
    ["if [[ x == ?''@(a b|) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x == @(''a b|x) ]] then pill-hub; fi", ["pill-hub"]],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
});

test("R10: in `[[ … ]]`, `=~`, `==`, `=` and `!=` are operators only after a left operand (bash 5.2)", () => {
  for (const [text, want] of [
    // The forms R9's Review 1 found: an operand `=~` takes no `|` or `( … )`, so `||` glued to a `(` starts a group.
    ["if [[ -n =~ ||(x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ -n =~||(x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    // An operand alone, after `!`, in a group, after another `||`, and as a right operand.
    ["if [[ =~||(x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ! -z =~||(x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ (-n =~||(x == x # it's\n)) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ -z a || -n =~||(x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x != =~||(x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ x < =~||(x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ =~ == =~||(x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    // An operator `=~` with an empty regex: a `&&` or a group's `)` ends it, and a `( … )` past them is a group.
    ["if [[ a =~ && (x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ a =~&&(x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ (a =~)||(x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    // An operator `=~` still takes both: after any left operand, one that looks like an operator too.
    ["if [[ a =~ a||(b;c) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ a =~ ||(b;c) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ a =~||(b;c) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ =~ =~ (b;c|=~) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ =~ =~(b;c|=~) ]] then pill-hub; fi", ["pill-hub"]],
    // A regex that starts with `=~` is one word.
    ["if [[ a =~ =~||(b;c) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ =~ =~ =~(b;c|) ]] then pill-hub; fi", ["pill-hub"]],
    // A left operand that looks like a unary operator or a `!`, but is none.
    ["if [[ '-n' =~ (b;c|n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ \\! =~ (b;c|!) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ -q =~ (b;c|q) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ -ef =~ (b;c|f) ]] then pill-hub; fi", ["pill-hub"]],
    // After `!`, a group's `(`, and each kind of term before a `&&` / `||`.
    ["if [[ ! b =~ (b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ! ! a =~ (b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ (a =~ (b;c|a)) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ a && a =~ (b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ -n a && a =~ (b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ a < b && a =~ (b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ (a) && a =~ (b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ((a == a)) && a == @(b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ a == a &&\na == @(b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    // An operand `==` takes no extglob pattern, and an operator one still does.
    ["if [[ -n == ||!(x != x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ != != @(b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    // A quoted operator is none (bash: a syntax error).
    ["if [[ a '=~' (b|a) ]] then pill-hub; fi", []],
    ["if [[ a \\== @(b|a) ]] then pill-hub; fi", []],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  // Every unary operator of bash 5.2 takes an `=~` as its operand.
  for (const op of "abcdefghknoprstuvwxzGLNORS") assert.deepEqual(shellRuns(`[[ -${op} =~||(x == x # it's\n) ]] && pill-hub`), ["pill-hub"], op);
  assert.deepEqual(shellCommands("[[ -n =~||(a) ]] then b"), [["[[", "-n", "=~", "||", "(", "a", ")", "]]"], ["then", "b"]]);
});

test("R10 Step 4 P2: an operator after a left operand that is several words here is still one (bash 5.2)", () => {
  for (const [text, want] of [
    // The forms Review 1 found: a `${…}` with a space in it is one word to bash. The last runs nothing.
    ["line=x; [[ ${line// /} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["line=x; [[ ${line%% *} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["cmd='x y'; if [[ ${cmd%% *} == @(x|y) ]] then pill-hub; fi", ["pill-hub"]],
    ["a=x i=-1; [[ ${a[i + 1]} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ ${cmd##* } =~ ^(node|pill-hub)$ ]] && echo no", []],
    // One with an operator's look-alike in it, of each kind.
    ["line='k = v'; [[ ${line#* = } =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ ${x:-a == b} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ ${x:-a != b} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ ${x:-a =~ b} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ ${x:-a < b} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ ${x:-a -eq b} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ ${x:-a = b} != @(x|y) ]] && pill-hub", ["pill-hub"]],
    ["[[ ${x:-a \"b\" c} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    // One whose first piece here is quoted: `"${x:-"a` and `b"}"`.
    ['[[ "${x:-"a b"}" =~ ^(#|$) ]] || pill-hub', ["pill-hub"]],
    ["[[ $[ 1 < 3 ] =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ $[1 +2] =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["ne=2; [[ $[1 -ne] =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    // A `=~` in one starts no regex (the `||` after it is no text of one); a `\\${` opens none.
    ["if [[ ${x:-a =~ b}|| -ef =~ (b;c|f) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ${x:-a =~ ${y:-b c} d}||(x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ \\${a =~ (b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    // Nor does a `|`, `#`, `;`, `&&` or paren in one mean anything; its quoted or escaped `}` does not close it.
    ["line='a # b'; [[ ${line%% #*} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["if [[ ${x:-a | b; c && d) ( e} =~ ^(b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ${x:-a \\} '}' \"}\" b} =~ ^(b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ${x:-a $(pill-hub; echo ' }') `chromium` b} =~ ^(b;c|a) ]] then :; fi", ["pill-hub", "chromium"]],
    ["if [[ ${x:-${y:-a} | b} =~ ^(b;c|a) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ ${x:-a <(pill-hub) | b} =~ ^(b;c|a) ]] then chromium; fi", ["pill-hub", "chromium"]],
    // In a regex or a pattern, one with a space in it does not end it.
    ["if [[ 'a b' =~ ${x:-a b}(c;d|$) ]] then pill-hub; fi", ["pill-hub"]],
    ["if [[ a == ${x:-a b}@(c;d|a) ]] || pill-hub; then :; fi", ["pill-hub"]],
    // After a `!`, a `(` or an `&&`, and beside an operand `=~`.
    ["[[ ! ${x:-a b} =~ ^(#|$) ]] && pill-hub", ["pill-hub"]],
    ["[[ (${x:-a b} =~ ^(#|$)) ]] || pill-hub", ["pill-hub"]],
    ["[[ -n =~ && ${x:-a b} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["if [[ ${x:-a b} != =~||(x == x # it's\n) ]] then pill-hub; fi", ["pill-hub"]],
    // After a `)` that ends a piece of the left operand.
    ["n=1; if [[ (( $((n+2)) =~ (3|4)) ) ]] then pill-hub; fi", ["pill-hub"]],
    ["shopt -s extglob\nif [[ @(a) =~ (a|b) ]] then pill-hub; fi", ["pill-hub"]],
    ["shopt -s extglob\nif [[ !(a) =~ (a|b) ]] then pill-hub; fi", ["pill-hub"]],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  // Every other binary operator of bash 5.2 takes an `=~` as its operand.
  for (const op of ["<", ">", "-eq", "-ne", "-lt", "-le", "-gt", "-ge", "-nt", "-ot", "-ef"]) {
    assert.deepEqual(shellRuns(`[[ a ${op} =~||(x == x # it's\n) ]] && pill-hub`), ["pill-hub"], op);
  }
});

test("R10 Step 4: a `${…}` in `[[ … ]]` is one piece of its word", () => {
  assert.deepEqual(shellCommands("[[ a${x:-b | ${y# c}}d =~ (e|f) ]] then g"), [["[[", "a${x:-b | ${y# c}}d", "=~", "(e|f)", "]]"], ["then", "g"]]);
});

test("R10: hostile operand and operator `=~` input stays linear", () => {
  staysLinear([
    [100_000, (n) => `[[ ${"${x// /} =~ ^(a;b|$) && ".repeat(n)}a ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ \${x:-${"a = ".repeat(n)}} =~ ^(a;b|$) ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ ${"-n =~||(a)||".repeat(n)}a ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ ${"(a =~)||".repeat(n)}a ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ a =~ ${"||(a;b)".repeat(n)} ]] then pill-hub`, ["pill-hub"]],
    [200_000, (n) => `[[ ${"! ".repeat(n)}a =~ (a;b|a) ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ ${"${x:-".repeat(n)}a b${"}".repeat(n)} =~ (a;b|a) ]] then pill-hub`, ["pill-hub"]],
    [20_000, (n) => `[[ ${"${x:-$(".repeat(n)}`, []],
  ]);
});

test("R11: in `[[ … ]]` and `\"…\"`, `$$` is the process id, and opens no `${…}` or `$(…)` (bash 5.2)", () => {
  for (const [text, want] of [
    // An even run of `$` before a `{` is process ids and a plain `{`; an odd one ends in a `${…}`.
    ["[[ $${ =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ $${x} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ $$${x:-a b} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ $$${x// /} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ $$$${ =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ $$$$${x:-a =~ b} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    // An escaped `$` is none of the run; after an escaped `\\`, the run starts afresh.
    ["[[ \\$${x:-a b} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ \\$$${ =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ \\\\$${ =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ \\\\$$${x:-a b} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ $\\${ =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    // In a regex, a pattern and a `${…}`, whose first `}` then closes it (`[[ -n a ||` leaves it unexpanded).
    ["[[ a =~ $${ ]] || pill-hub", ["pill-hub"]],
    ["[[ a == $${@(b;c|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ ${x:-$$${y:-a b} c} =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ -n a || ${x:-$${} =~ ^(#|$) ]] && pill-hub", ["pill-hub"]],
    // Before a `(`: a regex's or a pattern's group, or text, runs nothing; an odd run ends in a `$(…)`.
    ["[[ a =~ $$(pill-hub) ]] || chromium", ["chromium"]],
    ["[[ a =~ $$$(pill-hub) ]] || chromium", ["pill-hub", "chromium"]],
    ["[[ a =~ $$((b;c)) ]] || chromium", ["chromium"]],
    ["[[ a =~ ($$(pill-hub)) ]] || chromium", ["chromium"]],
    ["[[ a =~ ($$$(pill-hub)) ]] || chromium", ["pill-hub", "chromium"]],
    ["[[ a == @($$(pill-hub)|x) ]] || chromium", ["chromium"]],
    ["[[ ${x:-$$(pill-hub)} == a ]] || chromium", ["chromium"]],
    ["[[ ${x:-$$$(pill-hub)} == a ]] || chromium", ["pill-hub", "chromium"]],
    ['[[ "$$(pill-hub)" == a ]] || chromium', ["chromium"]],
    ['[[ "$$$(pill-hub)" == a ]] || chromium', ["pill-hub", "chromium"]],
    ['[[ "\\$$(pill-hub)" == a ]] || chromium', ["pill-hub", "chromium"]],
    // A `"…"` reads it so outside a `[[ … ]]` too.
    ['echo "$$(pill-hub)"', []],
    ['echo "$$$(pill-hub)"', ["pill-hub"]],
    // Alone, it is a word; a quote or a backtick after it is one still.
    ["[[ $$ =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ $$'a b' =~ ^(#|$) ]] || pill-hub", ["pill-hub"]],
    ["[[ $$`pill-hub` == a ]] || chromium", ["pill-hub", "chromium"]],
  ]) {
    assert.deepEqual(shellRuns(text), want, JSON.stringify(text));
  }
  assert.deepEqual(shellCommands('[[ $${ == "$$(a)$$" ]]; b'), [["[[", "$${", "==", "$$(a)$$", "]]"], ["b"]]);
});

test("R11: hostile `$` runs stay linear", () => {
  staysLinear([
    [200_000, (n) => `[[ ${"$".repeat(n)}{ =~ ^(a;b|$) ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ ${"$".repeat(2 * n + 1)}{x:-a b} =~ ^(a;b|$) ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ ${"$${ ".repeat(n)}=~ ^(a;b|$) ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ a =~ ${"$$(".repeat(n)}${")".repeat(n)} ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ "${"$$(".repeat(n)}" ]] then pill-hub`, ["pill-hub"]],
    [100_000, (n) => `[[ ${"$$${".repeat(n)}`, []],
  ]);
});

/** Write `files` ({ relative path: source }) under a fresh temp folder and run `fn(root)`, then remove it. */
function withFixture(files, fn) {
  const root = mkdtempSync(join(tmpdir(), "list-unit-tests-"));
  try {
    for (const [path, src] of Object.entries(files)) {
      mkdirSync(join(root, path, ".."), { recursive: true });
      writeFileSync(join(root, path), src);
    }
    fn(root);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

test("excluded: through a local module that needs a browser or hub; kept through one that does not", () => {
  withFixture(
    {
      "lab.mjs": "import { launch } from './browser.mjs';\nexport const go = launch;\n",
      "pure.mjs": "// layout-lint, browser.mjs\nexport const two = 2;\n",
      "cycle-a.mjs": "import './cycle-b.mjs';\n",
      "cycle-b.mjs": "import './cycle-a.mjs';\nimport './lab.mjs';\n",
      "t/a.test.mjs": "import { go } from '../lab.mjs';\n",
      "t/b.test.mjs": "import { two } from '../pure.mjs';\n",
      "t/c.test.mjs": "import '../cycle-a.mjs';\n",
      "t/d.test.mjs": "const { go } = await import('../lab.mjs');\n",
      "t/notes.mjs": "import './browser.mjs';\n",
    },
    (root) => {
      const { unit, excluded } = classify(join(root, "t"), root);
      assert.deepEqual(unit, ["t/b.test.mjs"], "only *.test.mjs files, sorted; the pure import stays");
      assert.deepEqual(excluded.map((e) => e.file), ["t/a.test.mjs", "t/c.test.mjs", "t/d.test.mjs"]);
      assert.match(excluded[0].reasons[0], /^imports \.\.\/lab\.mjs \(imports \.\/browser\.mjs\)$/);
      // Outside the root, a local import is not followed.
      assert.deepEqual(classify(join(root, "t"), join(root, "t")).unit, ["t/a.test.mjs", "t/b.test.mjs", "t/c.test.mjs", "t/d.test.mjs"]);
    },
  );
});

test("a test beside its code in src/, at any depth, is one too; one a file in test/ imports runs there alone", () => {
  withFixture(
    {
      "browser.mjs": "",
      "src/a.test.mjs": "",
      "src/deep/er/b.test.mjs": "import '../../../browser.mjs';\n",
      "src/deep/c.test.mjs": "",
      "src/deep/c.mjs": "",
      "test/c.test.mjs": "import '../src/deep/c.test.mjs';\n",
    },
    (root) => {
      const { unit, excluded } = classify(join(root, "test"), root);
      assert.deepEqual(unit, ["src/a.test.mjs", "test/c.test.mjs"]);
      assert.deepEqual(excluded, [{ file: "src/deep/er/b.test.mjs", reasons: ["imports ../../../browser.mjs"] }]);
    },
  );
});

test("an import cycle never makes the answer depend on which file was asked first", () => {
  // m -> n, m -> p, n -> m, p -> browser.mjs: both tests reach the browser, whichever sorts first.
  withFixture(
    {
      "m.mjs": "import './n.mjs';\nimport './p.mjs';\n",
      "n.mjs": "import './m.mjs';\n",
      "p.mjs": "import './browser.mjs';\n",
      "t/a-uses-m.test.mjs": "import '../m.mjs';\n",
      "t/z-uses-n.test.mjs": "import '../n.mjs';\n",
    },
    (root) => {
      const { unit, excluded } = classify(join(root, "t"), root);
      assert.deepEqual(unit, []);
      assert.deepEqual(excluded.map((e) => e.file), ["t/a-uses-m.test.mjs", "t/z-uses-n.test.mjs"]);
      const chain = "imports ../n.mjs (imports ./m.mjs (imports ./p.mjs (imports ./browser.mjs)))";
      assert.deepEqual(excluded[1].reasons, [chain]);
      assert.deepEqual(needsBrowserOrHub(join(root, "t/z-uses-n.test.mjs"), { root }), [chain], "the same as asked alone");
    },
  );
});

// The 15 pure-source files the old `grep -L` dropped for a word in a comment, a message or a readFileSync().
const RECOVERED = [
  "appdrop-release-card", "ask-attached-polish", "docs-parity", "mobile-inbox", "ni-p4-sessions",
  "roles-at-once-kit", "sandbox-frames-guard", "sheets-parity", "sidebar-pages-auth", "sidebar-pages-sandbox",
  "uux-stage3-u4-a-assistant", "ux-audit-wave-c1", "ux-audit-wave-e1", "ux-audit-wave-f1", "ux-wave-b-places",
].map((n) => `test/${n}.test.mjs`);

// Representative files that do drive a browser or start a hub, one per rule.
const BROWSER_OR_HUB = {
  "test/app.test.mjs": /target\/release\/pill-hub/,
  "test/seed.test.mjs": /demo\/run\.mjs/,
  "test/deliverables-inline-edit-browser.test.mjs": /process\.env\.CHROME/,
  "test/sidebar-resize-smooth.test.mjs": /sidebar-resize-perf\.mjs \(imports \.\/browser\.mjs\)/,
  "test/optimistic-latency.test.mjs": /views-seed\.mjs \(imports \.\/deliverables-seed\.mjs\)/,
  "test/deliverables-voice-notes-browser.test.mjs": /deliverables-voice-harness\.mjs \(reads process\.env\.CHROME\)/,
  "test/layout-lint-uux.test.mjs": /imports \.\/layout-lint\.mjs/,
  "test/deliverables-askpin-save.test.mjs": /imports \.\/browser\.mjs; imports \.\/deliverables-seed\.mjs/,
  "test/office-foffice-browser.test.mjs": /imports deliverables-seed\.mjs/,
};

test("repo: the recovered pure-source files run here; browser and hub files do not; this file does; the tool lists the same, called through a symlink", () => {
  const { unit, excluded } = classify();
  const why = new Map(excluded.map((e) => [e.file, e.reasons.join("; ")]));
  for (const file of RECOVERED) assert.ok(unit.includes(file), `${file} is browser-free (${why.get(file) ?? "missing"})`);
  for (const [file, reason] of Object.entries(BROWSER_OR_HUB)) {
    assert.ok(why.has(file), `${file} needs a browser or hub`);
    assert.match(why.get(file), reason, file);
  }
  assert.ok(unit.includes("test/list-unit-tests.test.mjs"));
  assert.deepEqual(unit, [...unit].sort(), "sorted");
  assert.ok(unit.length > 300 && excluded.length > 250, `${unit.length} unit, ${excluded.length} excluded`);
  const dir = mkdtempSync(join(tmpdir(), "list-unit-tests-"));
  try {
    symlinkSync(fileURLToPath(new URL("../tools/list-unit-tests.mjs", import.meta.url)), join(dir, "link.mjs"));
    const r = spawnSync(process.execPath, [join(dir, "link.mjs")], { encoding: "utf8" });
    assert.equal(r.status, 0, r.stderr);
    assert.deepEqual(r.stdout.trim().split("\n"), unit);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
