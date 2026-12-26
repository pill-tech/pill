// liveNode (integrations-live-node.mjs) when the node's start fails: it exits, a signal ends it, it cannot be run, it
// runs on with nothing said, the hub will not answer. Each rejects with why (how it ended, what the hub last said, its
// output and its own log), and leaves nothing behind: no process, no folder in the temp dir. No hub or build: the hub's
// CLI and the node are shell scripts (`bins`).
//
//   node --test test/live-node-start.test.mjs

import { test, after, beforeEach } from "node:test";
import assert from "node:assert/strict";
import childProcess from "node:child_process";
import { EventEmitter } from "node:events";
import fs, { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { syncBuiltinESMExports } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { alive, liveNode } from "./integrations-live-node.mjs";

const root = mkdtempSync(join(tmpdir(), "pill-live-node-start-"));
// liveNode's own folder (`pill-live-node-`) lands here: os.tmpdir() reads TMPDIR on every call.
const scratch = join(root, "tmp");
const hubDir = join(root, "hub");
const pidFile = join(root, "node.pid");
const saved = process.env.TMPDIR;
mkdirSync(hubDir);
writeFileSync(join(hubDir, "nodes.addr"), "127.0.0.1:1\n");

const script = (name, body) => {
  const p = join(root, name);
  writeFileSync(p, `#!/bin/sh\n${body}\n`);
  chmodSync(p, 0o755);
  return p;
};
const PAIRED = `if [ "$1" = pair ]; then echo '{"ok":true,"node":"nod_live","key":"the-node-key"}'; exit 0; fi`;
const hubSays = (name, status) => script(name, `${PAIRED}\n${status}`);
const nobody = hubSays("hub-nobody", `echo '{"ok":true,"result":{"connected":["nod_other"]}}'`);
const node = (name, body) => script(name, `echo $$ > '${pidFile}'\n${body}`);
const silent = node("node-silent", "exec sleep 120");

const start = (hub, nodeBin, more = {}) => liveNode({ hub: hubDir }, { bins: { hub, node: nodeBin }, startMs: 600, statusMs: 5_000, ...more });
/** Why the start failed, once it is sure nothing of it is left. */
const why = async (...args) => {
  const e = await start(...args).then(
    () => assert.fail("it started"),
    (e) => e,
  );
  assert.deepEqual(readdirSync(scratch), [], "its folder is gone");
  if (existsSync(pidFile)) assert.equal(alive(Number(readFileSync(pidFile, "utf8"))), false, "its process is gone");
  assert.ok(!e.message.includes("the-node-key"), "the node's key is never said");
  return e.message;
};

/** `body` with a built-in module's `name` stood in for, in every module that imports it by name too. */
const standingIn = async (module, name, fake, body) => {
  const real = module[name];
  module[name] = fake(real);
  syncBuiltinESMExports();
  try {
    return await body();
  } finally {
    module[name] = real;
    syncBuiltinESMExports();
  }
};

beforeEach(() => {
  rmSync(scratch, { recursive: true, force: true });
  mkdirSync(scratch);
  rmSync(pidFile, { force: true });
  process.env.TMPDIR = scratch;
});
after(() => {
  if (saved === undefined) delete process.env.TMPDIR;
  else process.env.TMPDIR = saved;
  rmSync(root, { recursive: true, force: true });
});

test("a node that never comes: what it is doing and what the hub said, on the first line, and no orphan left", async () => {
  const said = await why(nobody, silent);
  const [first] = said.split("\n");
  assert.match(first, /^pill-node never came on the hub's line \(node nod_live; pid \d+; /);
  assert.match(first, /PILL_HUB ws:\/\/127\.0\.0\.1:1; hub status connected \["nod_other"\]\)$/);
  if (process.platform === "linux") assert.match(first, /; S \(sleeping\), 1 threads/);
  assert.match(said, /\nits output: nothing\nits log: none$/);
});

test("a node a signal ends is said to have stopped, at once, with the signal: never taken for one that still runs", async () => {
  const t0 = Date.now();
  const said = await why(nobody, node("node-killed", "kill -ILL $$"), { startMs: 30_000 });
  assert.match(said, /^pill-node stopped \(SIGILL\)/);
  assert.ok(Date.now() - t0 < 15_000, "it did not wait the start out");
});

test("a node that exits: its code, its output and its own log", async () => {
  const said = await why(nobody, node("node-exits", `mkdir -p "$PILL_NODE_DATA/engine/logs"\necho 'INFO node starting' > "$PILL_NODE_DATA/engine/logs/zeron-node.log"\necho 'the folder is held' >&2\nexit 3`), { startMs: 30_000 });
  assert.match(said, /^pill-node stopped \(exit 3\)/);
  assert.match(said, /\nits output:\nthe folder is held\nits log:\nINFO node starting$/);
});

test("a node that cannot be run is said so, not thrown past the caller", async () => {
  assert.match(await why(nobody, join(root, "no-such-node"), { startMs: 30_000 }), /^pill-node did not start: spawn .*ENOENT \(node nod_live; pid none; /);
});

test("a hub that refuses, or never answers, is named: not a node that never came", async () => {
  const refuses = hubSays("hub-refuses", "echo 'the hub is not running' >&2\necho 'at all' >&2\nexit 7");
  assert.match((await why(refuses, silent)).split("\n")[0], /hub status failed: exit 7: the hub is not running at all\)$/);
  const hangs = hubSays("hub-hangs", "exec sleep 120");
  assert.match((await why(hangs, silent, { statusMs: 300 })).split("\n")[0], /hub status failed: no answer in 300 ms\)$/);
});

test("a node deaf to SIGTERM is killed all the same", async () => {
  assert.match(await why(nobody, node("node-deaf", "trap '' TERM\nwhile :; do sleep 0.1; done")), /^pill-node never came/);
});

test("a hub that will not pair leaves no folder", async () => {
  assert.match(await why(script("hub-no-pair", `echo '{"ok":false,"error":"no"}'`), silent), /^pair: /);
});

test("a node that comes is handed over, and its stop leaves nothing", async () => {
  const live = await start(hubSays("hub-has-it", `echo '{"ok":true,"result":{"connected":["nod_live"]}}'`), silent);
  assert.equal(live.id, "nod_live");
  for (let i = 0; i < 50 && !existsSync(pidFile); i++) await new Promise((r) => setTimeout(r, 100));
  const pid = Number(readFileSync(pidFile, "utf8"));
  assert.equal(alive(pid), true);
  await live.stop();
  assert.equal(alive(pid), false);
  assert.deepEqual(readdirSync(scratch), []);
});

test("a cleanup that fails is said beside why the start failed, never in its place", async (t) => {
  const said = t.mock.method(console, "error", () => {});
  let asked;
  const refuses = () => (path, options) => {
    asked = options;
    throw new Error(`ENOTEMPTY: directory not empty, rmdir '${path}'`);
  };
  await standingIn(fs, "rmSync", refuses, () => assert.rejects(start(nobody, node("node-exits-4", "exit 4"), { startMs: 30_000 }), /^Error: pill-node stopped \(exit 4\)/));
  assert.equal(said.mock.callCount(), 1);
  assert.match(said.mock.calls[0].arguments[0], /^liveNode: a failed start was not all cleaned up \(.*pill-live-node-.*\): ENOTEMPTY/);
  assert.ok(asked.maxRetries > 0, "a folder still written to is tried again");
});

test("a node there is no file left to start (EMFILE: no streams, its error a turn later) is said so", async () => {
  const noFiles = () => () => {
    const proc = Object.assign(new EventEmitter(), { pid: undefined, stdout: undefined, stderr: undefined, kill: () => false });
    process.nextTick(() => proc.emit("error", Object.assign(new Error("spawn EMFILE"), { code: "EMFILE" })));
    return proc;
  };
  assert.match(await standingIn(childProcess, "spawn", noFiles, () => why(nobody, silent, { startMs: 30_000 })), /^pill-node did not start: spawn EMFILE \(node nod_live; pid none; /);
});
