// The host's compile cache (`NODE_COMPILE_CACHE`, named again in
// `PILL_HARNESS_COMPILE_CACHE`) is Pi's alone: loading the bridge takes both
// out of what its commands inherit, while Node.js still keeps and reads the
// code it compiles there. A person's own setting stays.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdtempSync, readdirSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';

const bridge = process.argv[2];
const at = mkdtempSync(join(tmpdir(), 'pi-compile-cache-'));
try {
  // As Pi does: the bridge is loaded, then more of Pi's own code.
  writeFileSync(join(at, 'late.mjs'), 'export const add = (a, b) => a + b;\n'.repeat(1) + '// pad\n'.repeat(500));
  writeFileSync(join(at, 'main.mjs'), `
    import {execFileSync} from 'node:child_process';
    await import(${JSON.stringify(bridge)});
    await import('./late.mjs');
    const child = 'const {NODE_COMPILE_CACHE: cache, PILL_HARNESS_COMPILE_CACHE: mark} = process.env; console.log(JSON.stringify({cache, mark}))';
    process.stdout.write(execFileSync(process.execPath, ['-e', child]));
  `);
  const run = (env, extra = {}) => {
    const base = {...process.env};
    for (const name of ['NODE_COMPILE_CACHE', 'PILL_HARNESS_COMPILE_CACHE', 'NODE_DISABLE_COMPILE_CACHE', 'NODE_DEBUG_NATIVE']) delete base[name];
    const {status, stdout, stderr} = spawnSync(process.execPath, [join(at, 'main.mjs')], {env: {...base, ...env, ...extra}, encoding: 'utf8'});
    assert.equal(status, 0, stderr);
    return {seen: JSON.parse(stdout.trim().split('\n').at(-1)), log: stdout + stderr};
  };
  const cache = join(at, 'cache');
  const ours = {NODE_COMPILE_CACHE: cache, PILL_HARNESS_COMPILE_CACHE: cache};
  assert.deepEqual(run(ours).seen, {});
  const kept = readdirSync(cache, {recursive: true, withFileTypes: true}).filter(entry => entry.isFile()).length;
  assert.ok(kept >= 3, `Node.js kept ${kept} modules' code`);
  // The next start reads it, what is loaded after the bridge included.
  const late = run(ours, {NODE_DEBUG_NATIVE: 'COMPILE_CACHE'}).log.split('\n').filter(line => line.includes('late.mjs'));
  assert.ok(late.some(line => /accepted|success/.test(line)), late.join('\n'));

  const own = join(at, 'own');
  assert.deepEqual(run({NODE_COMPILE_CACHE: own}).seen, {cache: own});
  assert.deepEqual(run({NODE_COMPILE_CACHE: own, PILL_HARNESS_COMPILE_CACHE: cache}).seen, {cache: own});
} finally {
  rmSync(at, {recursive: true, force: true});
}
