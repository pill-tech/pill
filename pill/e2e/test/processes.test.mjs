// A run's processes: found though they name its folder nowhere, known past their parent's end, and never another's.

import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { startHub } from "../lib/hub.mjs";
import { sleep } from "../lib/proc.mjs";
import { createTracker, listProcesses, parsePs, parseStat } from "../lib/processes.mjs";

const p = (pid, ppid, pgid, command, more = {}) => ({ pid, ppid, pgid, start: `s${pid}`, state: "S", command, ...more });
const SELF = p(10, 1, 10, "node gate");
/** A tracker over listings given one look at a time. */
const over = (...looks) => {
  let at = 0;
  const t = createTracker({ list: () => [SELF, ...looks[Math.min(at++, looks.length - 1)]], folder: "/tmp/pill-rel-x", self: SELF.pid });
  return { ...t, pids: () => t.look().map((q) => q.pid).sort((a, b) => a - b) };
};

test("both listings are read, a command with spaces and brackets too", () => {
  const tail = Array.from({ length: 18 }, (_, i) => i).join(" ");
  assert.deepEqual(parseStat(`42 (a (b) c) S 7 40 ${tail.split(" ").slice(0, 16).join(" ")} 98765 1 2`), { pid: 42, state: "S", ppid: 7, pgid: 40, start: "98765", name: "a (b) c" });
  assert.equal(parseStat(""), null);
  assert.deepEqual(parsePs("  42     7    40 Ss   Wed Dec  2 09:17:01 2026     /opt/pill-node run --x\nnonsense\n"), [{ pid: 42, ppid: 7, pgid: 40, state: "Ss", start: "Wed Dec 2 09:17:01 2026", command: "/opt/pill-node run --x" }]);
});

test("a node that names the run's folder nowhere is followed from the hub, and still known once the hub is gone", () => {
  const hub = p(20, 10, 20, "pill-hub run");
  const node = p(30, 20, 30, "pill-node run --exit-with-parent");
  const other = p(99, 1, 99, "pill-node run");
  const t = over([hub, node, other], [{ ...node, ppid: 1 }, other], [other]);
  t.follow(hub.pid);
  assert.deepEqual(t.pids(), [20, 30]);
  assert.deepEqual(t.pids(), [30], "the hub ended, its node did not");
  assert.deepEqual(t.pids(), []);
});

test("a hub that ended before the first look is forgotten: its id, given again, is another's", () => {
  const other = p(20, 1, 20, "someone else's");
  const child = p(21, 20, 20, "theirs too");
  const t = over([], [other, child]);
  t.follow(20);
  assert.deepEqual(t.pids(), [], "it ended already");
  assert.deepEqual(t.pids(), [], "the same id, another program");
  t.follow(20);
  assert.deepEqual(t.pids(), [20, 21], "one started later is followed as the first was");
});

test("what a followed process left in its group is found; an id given to another program is not", () => {
  const node = p(30, 1, 30, "pill-node run", { marked: true });
  const orphan = p(31, 1, 30, "codex app-server");
  assert.deepEqual(over([node, orphan]).pids(), [30, 31]);
  const late = over([node], [orphan]);
  late.pids();
  assert.deepEqual(late.pids(), [31], "its leader ended since the last look");
  const reused = over([node], [p(30, 1, 30, "someone else's", { start: "later" }), p(31, 30, 30, "theirs too")]);
  reused.pids();
  assert.deepEqual(reused.pids(), [], "the same id, another start");
});

test("the caller's own group is never the run's, though the run has a process in it", () => {
  const inGroup = p(40, 10, 10, "pill-hub --version", { marked: true });
  assert.deepEqual(over([inGroup, p(11, 1, 10, "the shell's other job")]).pids(), [40]);
});

test("what the caller runs under is never the run's, though it names the run's folder", () => {
  const mine = p(10, 9, 10, "node gate");
  const look = (...others) => createTracker({ list: () => [mine, ...others], folder: "/tmp/pill-rel-x", self: 10 }).look().map((q) => q.pid);
  const shell = p(9, 8, 9, "sh -c 'gate; ls /tmp/pill-rel-x'");
  const login = p(8, 1, 8, "zsh /tmp/pill-rel-x", { marked: true });
  const first = p(1, 0, 1, "init /tmp/pill-rel-x", { marked: true });
  assert.deepEqual(look(first, login, shell, p(12, 9, 9, "the shell's other job"), p(50, 1, 50, "pill-gateway /tmp/pill-rel-x/hub")), [50]);
  // One of the run's in the shell's own group brings none of its neighbours.
  assert.deepEqual(look(first, login, shell, p(12, 9, 9, "the shell's other job"), p(13, 1, 9, "pill-hub", { marked: true })), [13]);
});

test("the run's folder in a command line is enough", () => {
  assert.deepEqual(over([p(50, 1, 50, "pill-gateway /tmp/pill-rel-x/hub/gateway.json"), p(51, 1, 51, "pill-gateway /tmp/pill-rel-y/hub/gateway.json")]).pids(), [50]);
});

test("processes that cannot be listed are an error, never none", () => {
  assert.throws(() => listProcesses({ platform: "darwin", ps: "/no/such/ps" }), /cannot be listed: ps: .*ENOENT/);
  assert.throws(() => listProcesses({ platform: "darwin", ps: "true" }), /this one is not among the 0 seen/);
  assert.ok(listProcesses().some((q) => q.pid === process.pid));
});

test("this machine's own listing follows a real child to its orphan", async () => {
  const list = () => listProcesses({ mark: null });
  const t = createTracker({ list, folder: "/no/folder/of/this/name" });
  const parent = spawn("/bin/sh", ["-c", "sleep 47 & sleep 48"], { detached: true, stdio: "ignore" });
  const ended = new Promise((r) => parent.on("exit", r));
  t.follow(parent.pid);
  try {
    let seen = [];
    for (let i = 0; i < 50 && seen.length < 3; i++) {
      await sleep(50);
      seen = t.look();
    }
    assert.equal(seen.length, 3, JSON.stringify(seen));
    parent.kill("SIGKILL");
    await ended;
    const left = t.look();
    assert.deepEqual(left.map((q) => q.command).sort(), ["sleep 47", "sleep 48"]);
  } finally {
    for (const { pid } of t.look()) process.kill(pid, "SIGKILL");
  }
  for (let i = 0; i < 50 && t.look().length; i++) await sleep(50);
  assert.deepEqual(t.look(), []);
});

test("a hub that ends before it is ready is told of at once, stopped with its gateway, and says how it ended", async () => {
  const dir = mkdtempSync(join(tmpdir(), "pill-e2e-halfhub-"));
  try {
    const data = join(dir, "hub");
    mkdirSync(data);
    writeFileSync(join(data, "owner"), "mem_x");
    const bin = join(dir, "pill-hub");
    writeFileSync(bin, `#!/bin/sh\necho "$@" >> "${dir}/calls"\n[ "$1" = run ] && { echo "pill-hub: the gateway exited (exit status: 1); it is started again" >&2; exit 9; }\necho '{"ok":true}'\n`);
    chmodSync(bin, 0o755);
    const sandbox = { hubData: data, env: (extra) => ({ PATH: process.env.PATH, ...extra }) };
    let proc = null;
    const err = await startHub(sandbox, { bins: { hub: bin }, gateway: true, onSpawn: (got) => (proc = got) }).then(() => assert.fail("it never got ready"), (e) => e);
    assert.deepEqual({ by_itself: err.hub.by_itself, code: err.hub.code }, { by_itself: true, code: 9 });
    assert.match(proc.stderr, /the gateway exited/);
    assert.match(readFileSync(join(dir, "calls"), "utf8"), /^run\ngateway stop --data /m);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
