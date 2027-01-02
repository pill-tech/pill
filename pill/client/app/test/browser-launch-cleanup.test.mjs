// openApp (browser.mjs) when the launch fails: no Chrome, a Chrome that stops at once (nice's 127), a debugging socket
// that never opens, a demo that stops or will not, room on This Mac refused. Each rejects with why, and leaves nothing behind: no demo or browser
// running, no folder in the temp dir, nothing that keeps node (and `node --test`) from exiting. No hub or build: a
// stand-in demo (openApp's `demoScript`) says a port and waits, a stand-in hub (`hubCli`) and stand-in Chromes are shell
// scripts. The launches that work, or fail once the page is up, take a real Chrome (CHROME; skipped without).
//
//   node --test test/browser-launch-cleanup.test.mjs

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { cmd, labChrome, openApp, rows, STALL_MS, stallMsOf } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = mkdtempSync(join(tmpdir(), "pill-launch-cleanup-"));
// openApp's temp folders (`pill-app-`, `pill-chrome-`) land here: os.tmpdir() reads TMPDIR on every call.
const scratch = join(root, "tmp");
// What the stand-ins started: `demo-<pid>` (its --dir), `argv-<pid>` (the demo's arguments), `chrome-<pid>` (its arguments).
const marks = join(root, "marks");
const demoScript = join(root, "demo.mjs");
// A real headless Chrome, when the run names one (CHROME=$(sh pill/client/sync/bench/chrome.sh)): the launch that works.
const realChrome = process.env.CHROME;
const saved = { CHROME: process.env.CHROME, TMPDIR: process.env.TMPDIR, LAUNCH_MARKS: process.env.LAUNCH_MARKS };

writeFileSync(
  demoScript,
  `import { writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { join } from "node:path";
const dir = process.argv[process.argv.indexOf("--dir") + 1];
writeFileSync(join(process.env.LAUNCH_MARKS, "demo-" + process.pid), dir);
writeFileSync(join(process.env.LAUNCH_MARKS, "argv-" + process.pid), JSON.stringify(process.argv.slice(2)));
if (process.env.LAUNCH_DEMO_EXIT) {
  console.error("demo: the hub would not start");
  process.exit(Number(process.env.LAUNCH_DEMO_EXIT));
}
// Stubborn: deaf to SIGTERM, so only the SIGKILL after 5 s stops it.
process.on("SIGTERM", () => (process.env.LAUNCH_DEMO_STUBBORN ? null : process.exit(0)));
if (process.env.LAUNCH_DEMO_SERVE) {
  // As the demo when it works: a seeded folder and a page the app's readiness check takes.
  writeFileSync(join(dir, "seeded.json"), JSON.stringify({ stand_in: true }));
  const page = "<!doctype html><div class=col></div><script>globalThis.__pill = {};</script>";
  const server = createServer((_, res) => res.writeHead(200, { "content-type": "text/html" }).end(page));
  server.listen(0, "127.0.0.1", () => console.log("app: http://127.0.0.1:" + server.address().port + "/"));
} else console.log("app: http://127.0.0.1:1/");
setInterval(() => {}, 1 << 30);
`,
);

const script = (name, body) => {
  const p = join(root, name);
  writeFileSync(p, `#!/bin/sh\nprintf '%s\\n' "$@" >"$LAUNCH_MARKS/chrome-$$"\n${body}\n`);
  chmodSync(p, 0o755);
  return p;
};
// As a Chrome missing a library stops: a line on stderr, exit 127, before DevTools listens.
const dies127 = script("chrome-127", `echo "chrome-headless-shell: error while loading shared libraries: libnss3.so: cannot open shared object file" >&2\nexit 127`);
// Says it listens, on a port where nothing does, and stays up (exec: the browser's pid is the sleep's).
const deafSocket = script("chrome-deaf", `echo "DevTools listening on ws://127.0.0.1:1/devtools/browser/none" >&2\nexec sleep 120`);

// Stays up and never says it listens: a launch that hangs.
const silent = script("chrome-silent", "exec sleep 120");

const pids = (kind) => readdirSync(marks).filter((f) => f.startsWith(`${kind}-`)).map((f) => Number(f.slice(kind.length + 1)));
const alive = (pid) => {
  try {
    process.kill(pid, 0);
    return true;
  } catch (e) {
    return e.code === "EPERM";
  }
};
const reset = () => {
  for (const d of [scratch, marks]) {
    rmSync(d, { recursive: true, force: true });
    mkdirSync(d, { recursive: true });
  }
  delete process.env.LAUNCH_DEMO_EXIT;
  delete process.env.LAUNCH_DEMO_STUBBORN;
  delete process.env.LAUNCH_DEMO_SERVE;
};
/** openApp's rejection and how long it took, given up on with the test `t` (or as `opts.signal` says); it must not open. */
async function fails(t, opts = {}) {
  const t0 = Date.now();
  try {
    const app = await openApp({ demoScript, signal: t.signal, ...opts });
    await app.close();
  } catch (e) {
    return { error: e, ms: Date.now() - t0 };
  }
  assert.fail("openApp opened");
}
/** The real Chrome's processes: it leaves no mark of its own, so found by its profile, under the scratch temp dir. */
const realChromes = () => execFileSync("ps", ["-ww", "-eo", "pid,args"], { encoding: "utf8" }).split("\n").filter((l) => l.includes(`--user-data-dir=${scratch}`));
/** Nothing left: every demo and browser started is gone, a real Chrome too, and no temp folder stays. */
async function nothingLeft() {
  for (const kind of ["demo", "chrome"]) for (const pid of pids(kind)) assert.equal(alive(pid), false, `${kind} ${pid} still running`);
  // A killed Chrome's own children (its renderers) go a moment after it; one never killed stays.
  for (let i = 0; i < 30 && realChromes().length; i++) await new Promise((r) => setTimeout(r, 100));
  assert.deepEqual(realChromes().map((l) => l.trim().slice(0, 200)), [], "a real Chrome still running");
  assert.deepEqual(readdirSync(scratch), [], "temp folders left behind");
}

before(() => {
  process.env.TMPDIR = scratch;
  process.env.LAUNCH_MARKS = marks;
});
after(() => {
  for (const [k, v] of Object.entries(saved)) v === undefined ? delete process.env[k] : (process.env[k] = v);
  rmSync(root, { recursive: true, force: true });
});

test("no CHROME, or none at its path, or not executable: rejects at once naming it, starting nothing", async (t) => {
  reset();
  const notExec = join(root, "not-executable");
  writeFileSync(notExec, "#!/bin/sh\n");
  chmodSync(notExec, 0o644);
  const cases = [
    [undefined, /CHROME is not set/],
    [join(root, "no-such-chrome"), /no-such-chrome does not exist/],
    [notExec, /not-executable is not executable/],
    [root, /is not a file/],
    ["no-such-chrome-on-path-xyz", /no executable file of that name on PATH/],
  ];
  for (const [chrome, why] of cases) {
    chrome === undefined ? delete process.env.CHROME : (process.env.CHROME = chrome);
    const { error, ms } = await fails(t);
    assert.match(error.message, why);
    if (chrome) assert.ok(error.message.includes(`CHROME=${chrome}`), error.message);
    assert.match(error.message, /sh pill\/client\/sync\/bench\/chrome\.sh/);
    assert.ok(ms < 1000, `took ${ms} ms`);
  }
  assert.deepEqual(pids("demo"), [], "a demo was started");
  await nothingLeft();
});

test("a Chrome that stops at once (127): rejects with its code and last words, the demo stopped, folders removed", async (t) => {
  reset();
  process.env.CHROME = dies127;
  const { error, ms } = await fails(t);
  assert.match(error.message, /^the browser stopped \(127\): /);
  assert.match(error.message, /libnss3\.so: cannot open shared object file/);
  assert.ok(ms < 5000, `took ${ms} ms`);
  assert.equal(pids("demo").length, 1);
  assert.equal(pids("chrome").length, 1);
  assert.match(readFileSync(join(marks, `chrome-${pids("chrome")[0]}`), "utf8"), /--user-data-dir=.*pill-chrome-/);
  await nothingLeft();
});

test("a debugging socket that never opens: rejects, the browser killed, the demo stopped", async (t) => {
  reset();
  process.env.CHROME = deafSocket;
  const { error, ms } = await fails(t);
  assert.match(error.message, /debugging socket ws:\/\/127\.0\.0\.1:1\/devtools\/browser\/none (failed|closed)/);
  assert.ok(ms < 5000, `took ${ms} ms`);
  assert.equal(pids("chrome").length, 1);
  await nothingLeft();
});

test("a demo that stops before it says its port: rejects with what it said, no browser started", async (t) => {
  reset();
  process.env.CHROME = dies127;
  process.env.LAUNCH_DEMO_EXIT = "3";
  const { error } = await fails(t);
  assert.match(error.message, /^the demo stopped \(3\): .*the hub would not start/s);
  assert.deepEqual(pids("chrome"), []);
  await nothingLeft();
});

test("quiet: the demo is started with --quiet; without it, never", async (t) => {
  process.env.CHROME = dies127;
  const argv = async (opts) => {
    reset();
    await fails(t, opts);
    const [pid] = pids("demo");
    assert.equal(pids("demo").length, 1);
    await nothingLeft();
    return JSON.parse(readFileSync(join(marks, `argv-${pid}`), "utf8"));
  };
  const quiet = await argv({ quiet: true });
  assert.ok(quiet.includes("--quiet"), JSON.stringify(quiet));
  assert.ok(quiet.includes("--dir"), JSON.stringify(quiet));
  const plain = await argv({});
  assert.ok(!plain.includes("--quiet"), JSON.stringify(plain));
  assert.ok(plain.includes("--dir"), JSON.stringify(plain));
});

test("a demo deaf to SIGTERM is killed after 5 s", { timeout: 20_000 }, async (t) => {
  reset();
  process.env.CHROME = dies127;
  process.env.LAUNCH_DEMO_STUBBORN = "1";
  const { error, ms } = await fails(t);
  assert.match(error.message, /^the browser stopped \(127\)/);
  assert.ok(ms >= 5000 && ms < 10_000, `took ${ms} ms`);
  await nothingLeft();
});

test("a failed launch leaves node free to exit on its own (no hang)", { timeout: 30_000 }, async () => {
  reset();
  const code = `import(${JSON.stringify(join(here, "browser.mjs"))}).then((m) => m.openApp({ demoScript: ${JSON.stringify(demoScript)} })).then(() => process.exit(9), (e) => { console.error(e.message); process.exitCode = 7; });`;
  const child = spawn(process.execPath, ["--input-type=module", "-e", code], { env: { ...process.env, CHROME: dies127 }, stdio: ["ignore", "ignore", "pipe"] });
  let err = "";
  child.stderr.on("data", (d) => (err += d));
  const t0 = Date.now();
  const exit = await new Promise((res) => {
    const t = setTimeout(() => (child.kill("SIGKILL"), res("hung")), 15_000);
    child.on("exit", (c) => (clearTimeout(t), res(c)));
  });
  assert.equal(exit, 7, `node did not exit by itself (${exit}, ${Date.now() - t0} ms): ${err}`);
  assert.match(err, /the browser stopped \(127\)/);
  await nothingLeft();
});

// The files whose tests share one app: node:test never aborts a hook's own `t.signal`, so the launch takes the file's.
test("an app shared from before(): the hook timed out mid-launch, after() aborting the file's own signal leaves nothing behind", { timeout: 40_000 }, async () => {
  reset();
  const file = join(root, "shared.mjs");
  writeFileSync(
    file,
    `import { after, before, test } from "node:test";
import { openApp } from ${JSON.stringify(join(here, "browser.mjs"))};
let app;
const stop = new AbortController();
before(async () => {
  app = await openApp({ demoScript: ${JSON.stringify(demoScript)}, signal: stop.signal });
}, { timeout: 2_000 });
after(async () => {
  await app?.close();
  stop.abort();
});
test("never reached", () => {});
`,
  );
  // NODE_TEST_CONTEXT is this run's own: with it the child would report to it rather than run by itself.
  const { NODE_TEST_CONTEXT, ...env } = process.env;
  const child = spawn(process.execPath, [file], { env: { ...env, CHROME: silent }, stdio: ["ignore", "pipe", "pipe"] });
  let out = "";
  for (const s of [child.stdout, child.stderr]) s.on("data", (d) => (out += d));
  const exit = await new Promise((res) => {
    const t = setTimeout(() => (child.kill("SIGKILL"), res("hung")), 25_000);
    child.on("exit", (c) => (clearTimeout(t), res(c)));
  });
  assert.equal(exit, 1, `the file did not fail and exit by itself (${exit}): ${out}`);
  assert.match(out, /timed out after 2000ms/);
  assert.equal(pids("demo").length, 1, "the demo had started");
  assert.equal(pids("chrome").length, 1, "the browser had started");
  await nothingLeft();
});

test("a real Chrome: opens, runs, and close() leaves nothing behind", { skip: realChrome ? false : "CHROME is not set (sh pill/client/sync/bench/chrome.sh)", timeout: 60_000 }, async (t) => {
  reset();
  process.env.CHROME = realChrome;
  process.env.LAUNCH_DEMO_SERVE = "1";
  const app = await openApp({ demoScript, signal: t.signal });
  try {
    assert.deepEqual(app.world, { stand_in: true });
    assert.equal(await app.run("1 + 1"), 2);
    assert.equal(await app.run("document.querySelectorAll('.col').length"), 1);
  } finally {
    await app.close();
  }
  // Closed twice: the same teardown, once.
  await app.close();
  await assert.rejects(app.run("1"), /debugging socket is closed/);
  await nothingLeft();
});

// The hub's CLI as `room` calls it (`<bin> get rows …`, then `<bin> cmd place.update …`): each says `body`'s answer.
const hubStandIn = (name, body) => {
  const p = join(root, name);
  writeFileSync(p, `#!/bin/sh\necho "$1 $2" >>"$LAUNCH_MARKS/hub-calls"\n${body}\n`);
  chmodSync(p, 0o755);
  return p;
};
const places = (...rows) => `echo '${JSON.stringify({ result: rows.map((row) => ({ row })) })}'`;
const thisMac = places({ id: "plc_hub", name: "Hub", at_once: 1 }, { id: "plc_mac", name: "This Mac", at_once: 8 });
// [what, the hub's CLI, why the launch says it failed, the calls made of the hub, how long one may take]
const ROOM_REFUSED = [
  ["no hub to ask", join(root, "no-such-hub"), /no-such-hub ENOENT/, []],
  ["no This Mac", hubStandIn("hub-no-mac", places({ id: "plc_hub", name: "Hub", at_once: 1 })), /^room on This Mac: the demo has no This Mac$/, ["get rows"]],
  ["place.update refused, an exit code", hubStandIn("hub-refuses", `[ "$1" = get ] && { ${thisMac}; exit 0; }\necho "not the member's to change" >&2\nexit 1`), /^room on This Mac: place\.update refused: not the member's to change/, ["get rows", "cmd place.update"]],
  ["place.update refused, an answer", hubStandIn("hub-says-no", `[ "$1" = get ] && { ${thisMac}; exit 0; }\necho '{"ok":false,"refused":"at_once is too high"}'`), /^room on This Mac: place\.update refused: .*at_once is too high/, ["get rows", "cmd place.update"]],
  // exec: the CLI's pid is the sleep's, so killing it leaves nothing to hold its pipes open.
  ["a hub that never answers the read", hubStandIn("hub-deaf", "exec sleep 120"), /^room on This Mac: the hub did not answer get rows in 700 ms$/, ["get rows"], 700],
  ["a hub that never answers place.update", hubStandIn("hub-deaf-update", `[ "$1" = get ] && { ${thisMac}; exit 0; }\nexec sleep 120`), /^room on This Mac: the hub did not answer cmd place\.update in 700 ms$/, ["get rows", "cmd place.update"], 700],
];
for (const [what, bin, why, calls, timeoutMs = 20_000] of ROOM_REFUSED)
  test(`room refused once the page is up (${what}): rejects with why, the demo and the real Chrome stopped, folders removed`, { skip: realChrome ? false : "CHROME is not set (sh pill/client/sync/bench/chrome.sh)", timeout: 60_000 }, async (t) => {
    reset();
    process.env.CHROME = realChrome;
    process.env.LAUNCH_DEMO_SERVE = "1";
    // Asked for at the launch's last step: the demo and Chrome are up by then.
    const { error, ms } = await fails(t, { room: 64, hubCli: { bin, timeoutMs } });
    assert.match(error.message, why);
    assert.deepEqual(readdirSync(marks).includes("hub-calls") ? readFileSync(join(marks, "hub-calls"), "utf8").trim().split("\n") : [], calls);
    assert.ok(ms < 30_000, `took ${ms} ms`);
    assert.equal(pids("demo").length, 1, "the demo had started");
    await nothingLeft();
  });

test("rows: every row of the kind asked for; a hub that never answers has its CLI killed and throws, naming the call", () => {
  reset();
  assert.deepEqual(rows("/no/hub", "place", { bin: hubStandIn("hub-rows", thisMac) }).map((r) => r.id), ["plc_hub", "plc_mac"]);
  // Its pid is the sleep's (exec), so what is left running shows whether the CLI was killed.
  const deaf = hubStandIn("hub-rows-deaf", `echo $$ >"$LAUNCH_MARKS/cli-$$"\nexec sleep 120`);
  const t0 = Date.now();
  assert.throws(() => rows("/no/hub", "thread", { bin: deaf, timeoutMs: 700 }), /^Error: the hub did not answer get rows in 700 ms$/);
  assert.ok(Date.now() - t0 < 10_000, `took ${Date.now() - t0} ms`);
  assert.deepEqual(pids("cli").map(alive), [false], "the CLI still running");
});

test("cmd: the hub's answer; a CLI that never ends is killed, and the end of what it said on stderr is in the error", () => {
  reset();
  assert.deepEqual(cmd("/no/hub", "thread.archive", { thread: "thr_1" }, { bin: hubStandIn("hub-cmd", `echo "{\\"ok\\":true,\\"sent\\":$3}"`) }), { ok: true, sent: { thread: "thr_1" } });
  const stuck = hubStandIn("hub-cmd-stuck", `echo "waiting for hub.sock" >&2\nexec sleep 120`);
  assert.throws(() => cmd("/no/hub", "thread.archive", {}, { bin: stuck, timeoutMs: 700 }), (e) => e.timedOut === true && e.message === "the hub did not answer cmd thread.archive in 700 ms: waiting for hub.sock");
  // A CLI that said a lot: its last 400 characters.
  const chatty = hubStandIn("hub-chatty", `printf '%05000d' 0 >&2\necho "last words" >&2\nexec sleep 120`);
  assert.throws(() => rows("/no/hub", "thread", { bin: chatty, timeoutMs: 700 }), (e) => e.message === `the hub did not answer get rows in 700 ms: ${"0".repeat(390)}last words`);
});

test("stallMsOf: PILL_CDP_STALL_MS as a number of ms, 0 for no deadline; unset or no such number, the default", () => {
  assert.ok(STALL_MS > 0, "a call never answered fails by default");
  assert.equal(stallMsOf({}), STALL_MS);
  assert.equal(stallMsOf({ PILL_CDP_STALL_MS: "45000" }), 45_000);
  assert.equal(stallMsOf({ PILL_CDP_STALL_MS: "0" }), 0);
  for (const v of ["", " ", "-5", "soon"]) assert.equal(stallMsOf({ PILL_CDP_STALL_MS: v }), STALL_MS, JSON.stringify(v));
});

test("a real Chrome: the test's signal aborted (node:test timing the test out, no finally run) stops everything with no close()", { skip: realChrome ? false : "CHROME is not set (sh pill/client/sync/bench/chrome.sh)", timeout: 60_000 }, async () => {
  reset();
  process.env.CHROME = realChrome;
  process.env.LAUNCH_DEMO_SERVE = "1";
  const ac = new AbortController();
  const app = await openApp({ demoScript, signal: ac.signal });
  assert.equal(await app.run("1 + 1"), 2);
  // A call the test was stuck on as it was cut off: answered, by the browser going away.
  const stuck = app.run("new Promise(() => {})");
  ac.abort(new Error("test timed out after 300000ms"));
  await assert.rejects(stuck, /debugging socket (is )?closed/);
  for (let i = 0; i < 100; i++) {
    if (["demo", "chrome"].every((kind) => pids(kind).every((pid) => !alive(pid))) && readdirSync(scratch).length === 0) break;
    await new Promise((r) => setTimeout(r, 100));
  }
  await nothingLeft();
  // close() after it: the same teardown, once.
  await app.close();
});

test("labChrome: a Chrome that is not there, stops, never listens or whose socket never opens rejects with why, leaving nothing", async () => {
  const cases = [
    [join(root, "no-such-chrome"), /no-such-chrome does not exist/, 0],
    [dies127, /^the browser stopped \(127\)/, 1],
    [deafSocket, /debugging socket ws:\/\/127\.0\.0\.1:1\/devtools\/browser\/none did not open/, 1],
    [silent, /^the browser did not start in 400 ms$/, 1],
  ];
  for (const [chrome, why, started] of cases) {
    reset();
    const t0 = Date.now();
    const e = await labChrome({ profile: "pill-lab-none-", chrome, flags: ["--hide-me"], launchMs: chrome === silent ? 400 : 20_000 }).then(() => assert.fail("it opened"), (x) => x);
    assert.match(e.message, why);
    assert.ok(Date.now() - t0 < 10_000, `${chrome}: ${Date.now() - t0} ms`);
    assert.equal(pids("chrome").length, started, chrome);
    for (const pid of pids("chrome")) assert.match(readFileSync(join(marks, `chrome-${pid}`), "utf8"), /^--user-data-dir=.*\/pill-lab-none-[^\n]*\n[^]*^--hide-me$/m, "its own profile, and the caller's flags");
    await nothingLeft();
  }
});

test("a real Chrome: labChrome's tab says and takes back what its page throws; close() waits for Chrome's exit and its profile goes", { skip: realChrome ? false : "CHROME is not set (sh pill/client/sync/bench/chrome.sh)", timeout: 60_000 }, async () => {
  reset();
  const own = await labChrome({ profile: "pill-lab-real-", chrome: realChrome });
  try {
    const { send, run, said } = await own.tab({ consoleErrors: true });
    assert.equal(readdirSync(scratch).filter((d) => d.startsWith("pill-lab-real-")).length, 1, "a profile of its own");
    assert.deepEqual(await run("new Promise((r) => setTimeout(() => r({ a: [1, 2] }), 30))"), { a: [1, 2] });
    await assert.rejects(run("nope()"), (e) => /nope is not defined/.test(e.exceptionDetails.exception.description));
    await assert.rejects(send("No.such"), /\(No\.such\)/);
    // A rejection handled a moment late: thrown, then revoked by Chrome; the console's words stay.
    const until = async (ok, what) => {
      for (let i = 0; i < 200 && !ok(); i++) await new Promise((r) => setTimeout(r, 25));
      assert.ok(ok(), `${what}: ${JSON.stringify(said)}`);
    };
    await run(`console.error("kept"); globalThis.late = Promise.reject(new Error("early")); 1`);
    await until(() => said.length === 2, "both said");
    assert.equal(said[0], "kept");
    assert.match(said[1], /^Error: early/);
    await run("late.catch(() => {}); 1");
    await until(() => said.length === 1, "taken back");
    assert.deepEqual(said, ["kept"]);
    // A call the browser has not answered as it goes is told so, as is one after.
    const held = assert.rejects(run("new Promise(() => {})"), /the browser closed its debugging socket/);
    const closing = own.close();
    assert.equal(own.close("SIGKILL"), closing, "the one close, however often asked");
    await closing;
    assert.ok(own.proc.exitCode !== null || own.proc.signalCode !== null, "Chrome has exited");
    assert.deepEqual(readdirSync(scratch), [], "its profile went before close() was done");
    await held;
    await assert.rejects(send("Runtime.evaluate", { expression: "1" }), /the browser closed its debugging socket/);
  } finally {
    await own.close();
  }
  await nothingLeft();
});

test("a real Chrome: a call the page never answers (its main thread in a loop) fails after stallMs; PILL_CDP_DIAG says what it ran", { skip: realChrome ? false : "CHROME is not set (sh pill/client/sync/bench/chrome.sh)", timeout: 60_000 }, async (t) => {
  reset();
  process.env.CHROME = realChrome;
  process.env.LAUNCH_DEMO_SERVE = "1";
  const was = process.env.PILL_CDP_DIAG;
  process.env.PILL_CDP_DIAG = "1";
  let app;
  try {
    app = await openApp({ demoScript, stallMs: 1_500, signal: t.signal });
    const t0 = Date.now();
    const err = await app.send("Runtime.evaluate", { expression: "(function spinForever() { for (;;) {} })()" }).then(
      () => assert.fail("answered"),
      (e) => e,
    );
    const ms = Date.now() - t0;
    assert.equal(err.stalled, true, err.message);
    assert.match(err.message, /^Runtime\.evaluate: no answer from the browser in 1500 ms/);
    assert.match(err.message, /the page's main thread \(paused: [^)]*\): spinForever@/);
    assert.ok(ms >= 1_500 && ms < 15_000, `took ${ms} ms`);
  } finally {
    was === undefined ? delete process.env.PILL_CDP_DIAG : (process.env.PILL_CDP_DIAG = was);
    await app?.close();
  }
  await nothingLeft();
});

test("a real Chrome: a page's own dialogs never hold it: leaving a page that asks first leaves it, a confirm is answered no", { skip: realChrome ? false : "CHROME is not set (sh pill/client/sync/bench/chrome.sh)", timeout: 60_000 }, async (t) => {
  reset();
  process.env.CHROME = realChrome;
  process.env.LAUNCH_DEMO_SERVE = "1";
  // Unanswered, a dialog leaves every call after it waiting: `stallMs` ends the test then, rather than its timeout.
  const app = await openApp({ demoScript, stallMs: 10_000, signal: t.signal });
  try {
    assert.equal(await app.run("confirm('Drop it?')"), false);
    // A page asks before it is left only once a person has done something on it.
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: 20, y: 20, button: "left", clickCount: 1 });
    await app.run("(window.__leaving = true, addEventListener('beforeunload', (e) => { e.preventDefault(); e.returnValue = ''; }), true)");
    await app.send("Page.reload", {});
    await app.until("typeof __pill !== 'undefined' && !window.__leaving");
    assert.deepEqual(app.dialogs.map((d) => d.type), ["confirm", "beforeunload"]);
    assert.equal(app.dialogs[0].message, "Drop it?");
  } finally {
    await app.close();
  }
  await nothingLeft();
});

test("a real Chrome: a page that asks first is left for about:blank before app.send answers, so the next page loads", { skip: realChrome ? false : "CHROME is not set (sh pill/client/sync/bench/chrome.sh)", timeout: 120_000 }, async (t) => {
  reset();
  process.env.CHROME = realChrome;
  process.env.LAUNCH_DEMO_SERVE = "1";
  const app = await openApp({ demoScript, stallMs: 10_000, signal: t.signal });
  try {
    for (let i = 1; i <= 5; i++) {
      for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: 20, y: 20, button: "left", clickCount: 1 });
      await app.run("(window.__leaving = true, addEventListener('beforeunload', (e) => { e.preventDefault(); e.returnValue = ''; }), true)");
      // No wait between the two, as the tests have it: Chrome never answers the second sent while the page is being left.
      await app.send("Page.navigate", { url: "about:blank" });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?again=${i}` });
      await app.until(`typeof __pill !== 'undefined' && !window.__leaving && location.search === '?again=${i}'`);
      assert.equal(app.dialogs.length, i, "the page asked each time");
    }
  } finally {
    await app.close();
  }
  await nothingLeft();
});

test("a real Chrome: the test's signal aborted while the page is waited for: openApp rejects then, not at the end of its 30 s", { skip: realChrome ? false : "CHROME is not set (sh pill/client/sync/bench/chrome.sh)", timeout: 60_000 }, async (t) => {
  reset();
  process.env.CHROME = realChrome;
  // The stand-in demo names a port that serves nothing (no LAUNCH_DEMO_SERVE): the page is never ready.
  const ac = new AbortController();
  setTimeout(() => ac.abort(new Error("timed out as the page loaded")), 3_000);
  const { error, ms } = await fails(t, { signal: ac.signal });
  assert.match(error.message, /timed out as the page loaded/);
  assert.ok(ms >= 2_500 && ms < 15_000, `took ${ms} ms`);
  await nothingLeft();
});

test("a real Chrome: the test's signal aborted while another page() waits: its until rejects then, not at the end of its 30 s", { skip: realChrome ? false : "CHROME is not set (sh pill/client/sync/bench/chrome.sh)", timeout: 60_000 }, async (t) => {
  reset();
  process.env.CHROME = realChrome;
  process.env.LAUNCH_DEMO_SERVE = "1";
  const ac = new AbortController();
  // The test's own too: one that fails or times out before the abort below still stops its app.
  const app = await openApp({ demoScript, signal: AbortSignal.any([t.signal, ac.signal]) });
  const page = await app.page(`http://127.0.0.1:${app.port}/`);
  assert.equal(await page.until("1 + 1"), 2);
  const waits = assert.rejects(page.until("false", 30_000), /timed out as page\(\) waited/);
  await new Promise((r) => setTimeout(r, 300));
  const t0 = Date.now();
  ac.abort(new Error("timed out as page() waited"));
  await waits;
  assert.ok(Date.now() - t0 < 10_000, `took ${Date.now() - t0} ms`);
  await app.close();
  await nothingLeft();
});

test("a real Chrome: the test's signal aborted at any point of the launch leaves nothing behind", { skip: realChrome ? false : "CHROME is not set (sh pill/client/sync/bench/chrome.sh)", timeout: 120_000 }, async () => {
  process.env.CHROME = realChrome;
  process.env.LAUNCH_DEMO_SERVE = "1";
  // Before it starts, as its folder is made, as the demo says its port, as the browser starts, and once it is open.
  for (const ms of [-1, 0, 5, 30, 120, 400, 1_500]) {
    reset();
    process.env.LAUNCH_DEMO_SERVE = "1";
    const ac = new AbortController();
    if (ms < 0) ac.abort(new Error("timed out before it began"));
    else setTimeout(() => ac.abort(new Error(`timed out ${ms} ms in`)), ms);
    const app = await openApp({ demoScript, signal: ac.signal }).catch(() => null);
    if (!ac.signal.aborted) await new Promise((r) => ac.signal.addEventListener("abort", r, { once: true }));
    for (let i = 0; i < 100; i++) {
      if (["demo", "chrome"].every((kind) => pids(kind).every((pid) => !alive(pid))) && readdirSync(scratch).length === 0 && !realChromes().length) break;
      await new Promise((r) => setTimeout(r, 100));
    }
    assert.deepEqual(realChromes(), [], `no Chrome left running (aborted ${ms} ms in)`);
    await app?.close();
    await nothingLeft();
  }
});
