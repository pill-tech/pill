// The demo's seeds against a real hub (demo/run.mjs): the rich workspace goes in whole, with no command refused,
// and holds every state the screens draw (the Linux build box online among them); a demo started with --dir (the
// tests) stays lean; --reset deletes only a demo's folder (marked .pill-demo, or an older one holding both
// seeded.json and hub/owner) and never one a hub is running on; and a folder an older hub left (thread tokens kept
// unsealed) is refused in words that say what to do, then seeded fresh with --reset. A folder that holds other files
// is never seeded into, nor marked; keys sealed under another master key are refused in their own words; and the
// Studio server is started again once if it stops, and the demo stops if it stops again. A demo stopped while it starts
// takes its hub with it, and one whose hub goes while it is seeded keeps no seeded.json.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { chmodSync, closeSync, existsSync, mkdirSync, openSync, readdirSync, readFileSync, symlinkSync, writeFileSync, writeSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { connect } from "node:net";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { LEASE, RICH_PROJECTS, RICH_SWARMS, RICH_THREADS } from "../demo/rich.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const RUN = resolve(here, "../demo/run.mjs");
const HUB = resolve(here, "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
/** The nodes the hub knows, with whether each is connected now (`connected`). */
const nodesNow = (hub) => JSON.parse(execFileSync(HUB, ["get", "nodes", "{}", "--data", hub]).toString()).result.nodes;
/** Removes a test's folder, with retries: the hub may still be writing as it stops on a slow disk. */
const cleanup = (dir) => rm(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** `end` once it comes, else `late` after `ms`; its timer never keeps the tests running. */
const within = (end, ms, late) => Promise.race([end, new Promise((r) => setTimeout(() => r(late()), ms).unref())]);
/** Whether a hub answers on a demo folder's command socket now. */
const answers = (data) =>
  new Promise((res) => {
    const c = connect(join(data, "hub", "hub.sock"));
    c.once("connect", () => (c.destroy(), res(true)));
    c.once("error", () => res(false));
  });
/** Waits up to `ms` for a demo folder's hub to stop answering; whether it did. */
const hubGone = async (data, ms = 10_000) => {
  for (const end = Date.now() + ms; await answers(data); await sleep(50)) if (Date.now() > end) return false;
  return true;
};

/** The longest lease the hub grants a claim (`MAX_ITEM_LEASE_MS`), read from its own source. */
const MAX_LEASE = (() => {
  const m = readFileSync(resolve(here, "../../../crates/proto/src/command/project.rs"), "utf8").match(/pub const MAX_ITEM_LEASE_MS: Millis = ([\d_* ]+);/);
  assert.ok(m, "MAX_ITEM_LEASE_MS in command/project.rs");
  return m[1].split("*").reduce((n, x) => n * Number(x.trim().replaceAll("_", "")), 1);
})();
/** Whether a claim just seeded holds the longest lease there is: all of it left but the minutes the seed took. */
const longest = (claim) => {
  const left = Number(claim.lease_until) - Date.now();
  return left > MAX_LEASE - 10 * 60_000 && left <= MAX_LEASE;
};

// Each wait stays under the suite's --test-timeout (180 s), so a slow demo fails with its log, not a bare timeout.
/** The demo on a free port until `until` shows in its output (or it exits); its output, its exit code, and a stop. */
function demo(args, until, ms = 120_000) {
  const port = 9100 + Math.floor(Math.random() * 800);
  const child = spawn(process.execPath, [RUN, "--port", String(port), ...args], { stdio: ["ignore", "pipe", "pipe"] });
  let log = "";
  const done = new Promise((res) => {
    const timer = setTimeout(() => res({ log, code: null, timedOut: true }), ms);
    const look = (d) => {
      log += d;
      if (until && until.test(log)) (clearTimeout(timer), res({ log, code: null }));
    };
    child.stdout.on("data", look);
    child.stderr.on("data", look);
    child.on("exit", (code) => (clearTimeout(timer), res({ log, code })));
  });
  /** Whether `re` shows in what the demo says from now on, within `wait` ms and before it exits. */
  const sees = (re, wait = 30_000) => {
    const from = log.length;
    const started = Date.now();
    return new Promise((res) => {
      const timer = setInterval(() => {
        const seen = re.test(log.slice(from));
        if (seen || child.exitCode !== null || child.signalCode !== null || Date.now() - started > wait) (clearInterval(timer), res(seen));
      }, 100);
    });
  };
  /** Its output and exit code once it exits. */
  const ended = new Promise((res) => child.on("exit", (code) => res({ log, code })));
  const stop = async () => {
    if (child.exitCode !== null || child.signalCode !== null) return;
    const gone = new Promise((r) => child.once("exit", r));
    child.kill("SIGTERM");
    await Promise.race([gone, sleep(5_000)]);
    // Its hub too, which may outlive it: no longer answering, then a moment to close its files.
    await hubGone(args[args.indexOf("--dir") + 1]);
    await sleep(200);
  };
  return { done, stop, sees, ended, pid: child.pid, kill: (signal) => child.kill(signal), log: () => log };
}

test("the rich seed goes in whole and holds every state the screens draw", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-seed-"));
  const d = demo(["--dir", join(dir, "data"), "--rich"], /rich: ready/, 150_000);
  try {
    const { log, code, timedOut } = await d.done;
    assert.ok(!timedOut && code === null, `the demo did not get ready: ${log.slice(-2500)}`);
    const world = JSON.parse(readFileSync(join(dir, "data", "seeded.json"), "utf8"));
    assert.deepEqual(world.rich?.refused, [], `refused: ${JSON.stringify(world.rich?.refused)}`);
    const progress = JSON.parse(readFileSync(join(dir, "data", "rich.json"), "utf8"));
    assert.equal(progress.complete, true, `rich.json: ${JSON.stringify(progress)}`);
    const hub = join(dir, "data", "hub");
    // Projects, with outcomes, their parts, and tasks in every group.
    const projects = rows(hub, "project");
    for (const p of RICH_PROJECTS) assert.ok(projects.some((r) => r.name === p.name), `project ${p.name}`);
    const outcomes = rows(hub, "outcome");
    const native = outcomes.find((o) => o.title === "Companion app v1" && !o.parent);
    assert.ok(outcomes.filter((o) => o.parent === native.id).length >= 4, "Companion app v1 has its parts (Part of has somewhere to point)");
    assert.ok(outcomes.filter((o) => o.parent).length >= 12, "parts under outcomes across projects");
    assert.ok(outcomes.filter((o) => o.state === "done").length >= 10, "settled outcomes");
    const items = rows(hub, "item");
    assert.ok(items.some((i) => i.claim), "a moving task");
    // A demo left open keeps its tasks in progress as long as the hub lets it: the seed asks for the longest lease there
    // is, no more (the hub would cut it) and no less, and its claims hold it.
    assert.equal(LEASE, MAX_LEASE, "the seed's lease is the hub's longest");
    const richMoving = new Set(RICH_PROJECTS.flatMap((p) => p.outcomes.flatMap((o) => [...o.parts.flatMap((part) => part.tasks), ...o.tasks])).filter(([, stand]) => stand === "moving").map(([title]) => title));
    const moving = items.filter((i) => i.claim && richMoving.has(i.title));
    assert.ok(moving.length >= 5, `the rich seed's moving tasks: ${moving.length}`);
    assert.ok(moving.every((i) => longest(i.claim)), `claim leases: ${JSON.stringify(moving.map((i) => i.claim))}`);
    assert.ok(items.some((i) => i.holder?.kind === "member"), "a task on you");
    assert.ok(items.some((i) => i.holder?.kind === "outside"), "a task waiting outside");
    assert.ok(items.some((i) => i.stuck), "a stuck task");
    assert.ok(items.some((i) => i.state === "closed"), "a done task");
    // Each swarm: its outcome has tasks in progress in at least 4 roles, each held by a thread in that role that the
    // project's Hive started as its helper.
    const roleRows = rows(hub, "role");
    const threadRows = rows(hub, "thread");
    const roleName = (id) => roleRows.find((r) => r.id === id)?.name ?? null;
    // Every swarm command went in: a task the hub had already claimed for a worker of its own refuses its thread's claim.
    assert.doesNotMatch(log, /rich: swarm: \d+ refused/, `a swarm command refused: ${log.match(/rich: swarm: .*/)?.[0]?.slice(0, 1500)}`);
    for (const s of RICH_SWARMS) {
      const o = outcomes.find((x) => x.title === s.outcome && !x.parent);
      assert.ok(o, `outcome ${s.outcome}`);
      const under = new Set([o.id, ...outcomes.filter((x) => x.parent === o.id).map((x) => x.id)]);
      const held = items.filter((i) => under.has(i.outcome) && i.state === "open" && i.claim);
      const inRoles = new Set(held.map((i) => roleName(threadRows.find((t) => t.id === i.claim.thread)?.role)).filter(Boolean));
      assert.ok(inRoles.size >= 4, `${s.outcome}: in progress in ${inRoles.size} roles (${[...inRoles].join(", ")}): ${log.slice(-1500)}`);
      const hive = threadRows.find((t) => t.project === o.project && t.title === s.hive);
      for (const t of s.tasks) {
        const i = held.find((x) => x.title === t.task);
        assert.ok(i, `${s.outcome}: ${t.task} is in progress: ${log.slice(-1500)}`);
        const th = threadRows.find((x) => x.id === i.claim.thread);
        assert.equal(th?.title, t.thread, `${t.task} is held by ${t.thread}`);
        assert.equal(roleName(th.role), t.role, `${t.thread} is in ${t.role}`);
        assert.equal(th.parent?.thread, hive?.id, `${t.thread} is a helper of ${s.hive}`);
        assert.ok(longest(i.claim), `${t.task}: the longest lease: ${JSON.stringify(i.claim)}`);
      }
    }
    // Asks of every kind, some answered.
    const asks = rows(hub, "ask");
    const kinds = new Set(asks.flatMap((a) => (a.parts ?? []).map((p) => p.spec?.kind)));
    for (const k of ["approve", "choice", "draft", "pick", "spend", "text", "sign_off", "change"]) assert.ok(kinds.has(k), `an ask of kind ${k}`);
    assert.ok(asks.some((a) => (a.parts ?? []).filter((p) => p.spec?.kind === "approve").length >= 2), "a multi-part approval");
    assert.ok(asks.filter((a) => a.state === "answered").length >= 3, "answered asks");
    assert.ok(asks.filter((a) => a.state === "open" && (a.parts ?? []).some((p) => p.recommended)).length >= 4, "a batch with recommendations");
    // Threads: helpers under leads, settled ones archived, some still working.
    const threads = rows(hub, "thread");
    for (const t of RICH_THREADS) assert.ok(threads.some((r) => r.title === t.title), `thread ${t.title}`);
    assert.ok(threads.filter((t) => t.parent?.as === "helper").length >= 8, "helpers under Hive leads");
    const lead = threads.find((t) => t.title === "Companion app v1 plan");
    assert.ok(threads.some((t) => t.parent?.thread === threads.find((x) => x.title === "Accessibility pass")?.id), "a helper of a helper");
    assert.ok(Number(lead.last_seq) > 60, `the lead holds its later turn too (last_seq ${lead.last_seq})`);
    const settled = RICH_THREADS.filter((t) => t.settle).map((t) => threads.find((r) => r.title === t.title));
    assert.ok(settled.every((t) => t.state === "archived"), `settled threads archived: ${JSON.stringify(settled.map((t) => [t.title, t.state]))}`);
    // Real places only: each paired machine its own place, linked by its node; the cloud's sandboxes a sandbox
    // provider; no jobs-only place (jobs run on nodes or in sandboxes); no stand-in place rows for machines or sandboxes.
    const placeRows = rows(hub, "place");
    const places = placeRows.map((p) => p.name);
    for (const name of ["GPU workstation", "Offbox runners", "CI runners", "AWS box", "Cloud sandboxes"]) assert.ok(!places.includes(name), `a stand-in place ${name}: ${JSON.stringify(places)}`);
    assert.equal(placeRows.filter((p) => p.kind === "job_server").length, 0, `no job server: ${JSON.stringify(places)}`);
    const providerNames = (rows(hub, "workspace")[0]?.sandbox_providers ?? []).map((p) => p.name);
    assert.ok(providerNames.includes("Cloud sandboxes"), `the cloud's sandboxes: ${JSON.stringify(providerNames)}`);
    for (const name of ["Studio server", "Home server", "Linux build box"]) {
      const linked = placeRows.filter((p) => p.name === name);
      assert.equal(linked.length, 1, `${name}: one place: ${JSON.stringify(linked)}`);
      assert.ok(linked[0].node, `${name}'s place names its node`);
    }
    // Three nodes: the Studio server and the Linux build box connected (online), the Home server away (offline).
    let nodes = nodesNow(hub);
    for (let i = 0; i < 40 && !nodes.find((n) => n.name === "Linux build box")?.connected; i++) {
      await new Promise((r) => setTimeout(r, 250));
      nodes = nodesNow(hub);
    }
    const state = Object.fromEntries(nodes.filter((n) => !n.revoked).map((n) => [n.name, !!n.connected]));
    assert.equal(state["Linux build box"], true, `the Linux build box is online: ${JSON.stringify(state)}`);
    assert.equal(state["Studio server"], true, `the Studio server is online: ${JSON.stringify(state)}`);
    assert.equal(state["Home server"], false, `the Home server is offline: ${JSON.stringify(state)}`);
    await new Promise((r) => setTimeout(r, 1500));
    assert.equal(nodesNow(hub).find((n) => n.name === "Linux build box")?.connected, true, "the Linux build box stays online");
    // A sign-in's provider by its own id: an older row's `Anthropic` is Claude's, as the hub reads it.
    const providers = new Set(rows(hub, "account").map((a) => (/^anthropic$/i.test(a.provider) ? "claude" : a.provider)));
    for (const p of ["claude", "codex", "google-antigravity"]) assert.ok(providers.has(p), `an account on ${p}: ${JSON.stringify([...providers])}`);
    // Harnesses by their ids (claude-code, codex), never by a display name, on every harness, role and thread.
    const harnessNames = rows(hub, "harness").map((h) => h.name);
    for (const id of ["claude-code", "codex", "antigravity"]) assert.ok(harnessNames.includes(id), `the ${id} harness: ${JSON.stringify(harnessNames)}`);
    const byName = /[A-Z ]/;
    assert.deepEqual(harnessNames.filter((n) => byName.test(n)), [], "a harness named by its display name");
    assert.deepEqual(threads.filter((t) => t.harness && byName.test(t.harness)).map((t) => [t.title, t.harness]), [], "a thread on a display name");
    assert.deepEqual(roleRows.filter((r) => r.harness && byName.test(r.harness)).map((r) => [r.name, r.harness]), [], "a role on a display name");
    // The assistant is Pill-E.
    assert.equal(rows(hub, "workspace")[0]?.assistant_name, "Pill-E");
    // Subagents of subagents: a helper's helper's helper on the board, in a role of its own.
    const titled = (title) => threads.find((t) => t.title === title);
    const check = titled("Check the migration on a prod copy");
    const migration = titled("Migration for seq cursors");
    const cursorWork = titled("Cursor pagination for board reads");
    assert.ok(check && migration && cursorWork, "the nested helpers");
    assert.equal(check.parent?.thread, migration.id, "the check is the migration's helper");
    assert.equal(migration.parent?.thread, cursorWork.id, "the migration is the cursor work's helper");
    assert.notEqual(roleName(check.role), roleName(migration.role), "a helper in another role");
    assert.equal(titled("Review the burst profile")?.parent?.thread, titled("Profile the 500/s burst")?.id, "the second chain");
    // One outcome's tasks held by five roles.
    const release = outcomes.find((o) => o.title === "Release paths tested end to end" && !o.parent);
    const releaseRoles = new Set(items.filter((i) => i.outcome === release?.id && i.holder?.kind === "agent").map((i) => roleName(i.holder.role)));
    assert.ok(releaseRoles.size >= 5, `Release paths tested end to end in ${releaseRoles.size} roles: ${[...releaseRoles].join(", ")}`);
    // Each of those in progress on a thread of its own role, a helper of the discussion that started it.
    const releaseHeld = items.filter((i) => i.outcome === release?.id && i.holder?.kind === "agent" && i.claim).map((i) => threads.find((t) => t.id === i.claim.thread));
    assert.ok(releaseHeld.length >= 5 && releaseHeld.every((t) => t?.parent?.as === "helper" && roleName(t.role) !== "Hive"), `release tasks on role threads: ${JSON.stringify(releaseHeld.map((t) => [t?.title, roleName(t?.role)]))}`);
    // No task is held by a discussion: every claim's thread is a helper, or in a role other than Hive's.
    const hiveRoles = new Set(roleRows.filter((r) => r.project_role === "hive").map((r) => r.id));
    const byDiscussion = items
      .filter((i) => i.state === "open" && i.claim)
      .map((i) => [i.title, threads.find((t) => t.id === i.claim.thread)])
      .filter(([, t]) => t && hiveRoles.has(t.role) && t.parent?.as !== "helper");
    assert.deepEqual(byDiscussion.map(([title, t]) => [title, t.title]), [], "a task held by a discussion");
    // Hive's board agents are its helpers, so each is reached from the discussion it began in.
    for (const title of ["Cursor pagination for board reads", "Review PR #184", "Prod deploy train"]) assert.equal(titled(title)?.parent?.as, "helper", `${title} is a helper`);
    assert.doesNotMatch(log, /refused thread\.create/, "a thread the seed starts refused");
    assert.doesNotMatch(log, /refused ask\.raise/, "an ask the seed raises refused");
    // The text to Jordan is a real send, held by the hub behind an ask of its own: Always on it covers that one person.
    assert.doesNotMatch(log, /refused channel\.send/, "a send the seed makes refused");
    const jordan = rows(hub, "contact").find((c) => c.name === "Jordan Lee");
    const cobalt = projects.find((p) => p.name === "Cobalt");
    const sendKey = `channel.send:iMessage:${jordan?.id}:${cobalt?.id}`;
    const held = asks.filter((a) => a.state === "open" && (a.parts ?? []).some((p) => p.spec?.action === sendKey));
    assert.equal(held.length, 1, `one open ask for the text to Jordan (${sendKey})`);
    assert.equal(held[0].thread, world.threads[1], "on the second thread, which layout-lint's Desk walks");
    // Muse Code is on offer as a harness, with no account seeded: one through the hub could never serve a turn.
    assert.ok(rows(hub, "harness").some((h) => h.name === "muse"), "the Muse Code harness is seeded");
    assert.ok(!providers.has("meta"), `no Muse Code account that could never run: ${JSON.stringify([...providers])}`);
  } finally {
    await d.stop();
    await cleanup(dir);
  }
});

test("a demo started with --dir is lean, and --reset deletes only a demo's folder", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-seed-"));
  try {
    const lean = demo(["--dir", join(dir, "lean")], /app: http/);
    const { log } = await lean.done;
    await lean.stop();
    assert.match(log, /app: http/, log.slice(-2000));
    assert.equal(JSON.parse(readFileSync(join(dir, "lean", "seeded.json"), "utf8")).rich, undefined, "the tests' seed has no rich part");
    assert.ok(existsSync(join(dir, "lean", ".pill-demo")), "the demo marks the folder it set up");
    // Folders that are not a demo's are left alone: one with other files, and ones whose only file shares a name
    // with one the demo writes (node.json, device.json, seeded.json alone).
    const refuse = async (name, files) => {
      const other = join(dir, name);
      mkdirSync(other, { recursive: true });
      for (const [f, text] of files) writeFileSync(join(other, f), text);
      const refused = await demo(["--dir", other, "--reset"], null, 30_000).done;
      assert.equal(refused.code, 2, `${name}: ${refused.log}`);
      assert.match(refused.log, /does not look like a demo folder/, name);
      for (const [f, text] of files) assert.equal(readFileSync(join(other, f), "utf8"), text, `${name}: ${f} kept`);
      assert.ok(!existsSync(join(other, ".pill-demo")), `${name}: not marked`);
    };
    await refuse("notes", [["keep.txt", "mine"]]);
    await refuse("only-node", [["node.json", "{\"mine\":true}"]]);
    await refuse("only-device", [["device.json", "{\"mine\":true}"]]);
    await refuse("only-seeded", [["seeded.json", "{}"], ["keep.txt", "mine"]]);
    // A symlink to a demo folder is not deleted through.
    symlinkSync(join(dir, "lean"), join(dir, "link"));
    const viaLink = await demo(["--dir", join(dir, "link"), "--reset"], null, 30_000).done;
    assert.equal(viaLink.code, 2, viaLink.log);
    assert.ok(existsSync(join(dir, "lean", "seeded.json")), "the folder behind the link is kept");
  } finally {
    await cleanup(dir);
  }
});

test("--reset refuses a demo folder while a hub is running on it", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-seed-"));
  const data = join(dir, "data");
  const live = demo(["--dir", data, "--lean"], /app: http/);
  try {
    const { log } = await live.done;
    assert.match(log, /app: http/, log.slice(-2000));
    const refused = await demo(["--dir", data, "--lean", "--reset"], null, 30_000).done;
    assert.equal(refused.code, 2, refused.log);
    assert.match(refused.log, /a hub is running on/);
    for (const f of [".pill-demo", "seeded.json", "device.json", "node.json", join("hub", "owner"), join("hub", "keys.db")]) assert.ok(existsSync(join(data, f)), `${f} kept`);
    // The running demo's hub still answers.
    assert.ok(rows(join(data, "hub"), "project").length > 0, "the running hub still answers");
  } finally {
    await live.stop();
    await cleanup(dir);
  }
});

test("a folder an older hub left is refused in words that say what to do, and --reset seeds it fresh", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-seed-"));
  const data = join(dir, "data");
  try {
    // A demo folder as an older hub left it: thread tokens kept plain, not sealed.
    const first = demo(["--dir", data, "--lean"], /app: http/);
    await first.done;
    await first.stop();
    const { DatabaseSync } = await import("node:sqlite");
    const keys = new DatabaseSync(join(data, "hub", "keys.db"));
    keys.exec("DROP TABLE IF EXISTS token; CREATE TABLE token (thread TEXT PRIMARY KEY, token TEXT NOT NULL);");
    keys.close();
    const old = await demo(["--dir", data, "--lean"], null, 60_000).done;
    assert.equal(old.code, 1, old.log.slice(-2000));
    assert.match(old.log, /written by an older pill-hub/);
    assert.doesNotMatch(old.log, /different master key/);
    assert.match(old.log, /--reset/);
    const fresh = demo(["--dir", data, "--lean", "--reset"], /app: http/);
    const again = await fresh.done;
    await fresh.stop();
    assert.match(again.log, /--reset: deleted/);
    assert.match(again.log, /app: http/, again.log.slice(-2000));
  } finally {
    await cleanup(dir);
  }
});

test("a folder that holds other files is never seeded into, nor marked", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-seed-"));
  try {
    const other = join(dir, "mine");
    mkdirSync(other, { recursive: true });
    writeFileSync(join(other, "keep.txt"), "mine");
    const refused = await demo(["--dir", other, "--lean"], null, 30_000).done;
    assert.equal(refused.code, 2, refused.log);
    assert.match(refused.log, /is not empty and is not a demo folder/);
    assert.deepEqual(readdirSync(other), ["keep.txt"], "nothing written there, the mark least of all");
    assert.equal(readFileSync(join(other, "keep.txt"), "utf8"), "mine");
  } finally {
    await cleanup(dir);
  }
});

test("keys sealed under another master key are refused in words that say what to do", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-seed-"));
  const data = join(dir, "data");
  try {
    const first = demo(["--dir", data, "--lean"], /app: http/);
    const { log } = await first.done;
    await first.stop();
    assert.match(log, /app: http/, log.slice(-2000));
    // The folder's master key is swapped for another one.
    const key = join(data, "hub", "master.key");
    assert.ok(existsSync(key), "a test folder keeps its master key beside keys.db");
    chmodSync(key, 0o600);
    writeFileSync(key, "ab".repeat(32) + "\n");
    chmodSync(key, 0o400);
    // The last hub's hold on its log, kept as one slow to leave keeps it.
    const held = openSync(join(data, "hub.log"), "r+");
    const other = await demo(["--dir", data, "--lean"], null, 60_000).done;
    writeSync(held, "a last line\n", 100_000);
    closeSync(held);
    assert.ok(!readFileSync(join(data, "hub.log")).includes(0), "the last hub's lines go to its own log, not into this one's");
    assert.equal(other.code, 1, other.log.slice(-2000));
    assert.match(other.log, /sealed under a different master key than this hub has/);
    assert.match(other.log, /PILL_MASTER_KEY_HEX or PILL_KEY_FILE/);
    assert.match(other.log, /--reset/);
    assert.doesNotMatch(other.log, /written by an older pill-hub/);
  } finally {
    await cleanup(dir);
  }
});

test("the Studio server is started again once if it stops, and the demo stops if it stops again", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-seed-"));
  const data = join(dir, "data");
  const d = demo(["--dir", data, "--lean"], /app: http/, 150_000);
  try {
    const { log } = await d.done;
    assert.match(log, /app: http/, log.slice(-2000));
    const hub = join(data, "hub");
    const { node: id } = JSON.parse(readFileSync(join(data, "node.json"), "utf8"));
    const studio = () => nodesNow(hub).find((n) => n.id === id || n.name === "Studio server");
    /** Stops the Studio server's process, as a crash would. */
    const crash = () => {
      try {
        execFileSync("pkill", ["-KILL", "-f", `stand_in_node.*${id}`]);
      } catch {}
    };
    const again = d.sees(/Studio server stopped .*starting it again/);
    crash();
    assert.ok(await again, d.log().slice(-2000));
    let online = false;
    for (let i = 0; i < 80 && !online; i++) {
      await new Promise((r) => setTimeout(r, 250));
      online = !!studio()?.connected;
    }
    assert.ok(online, `the Studio server is back online: ${JSON.stringify(studio())}`);
    crash();
    const { code, log: after } = await Promise.race([d.ended, new Promise((r) => setTimeout(() => r({ code: null, log: d.log() }), 30_000))]);
    assert.equal(code, 1, after.slice(-2000));
    assert.match(after, /the Studio server stopped again/);
  } finally {
    await d.stop();
    await cleanup(dir);
  }
});

test("a demo stopped while it starts takes its hub with it", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-seed-"));
  try {
    for (const [name, signal, reached] of [
      ["its hub coming up", "SIGTERM", (d, data) => existsSync(join(data, "hub.log"))],
      ["its nodes dialling in", "SIGTERM", (d) => /node: Studio server is up/.test(d.log())],
      ["its nodes dialling in, by Ctrl-C", "SIGINT", (d) => /node: Studio server is up/.test(d.log())],
    ]) {
      const data = join(dir, name.replace(/\W+/g, "-"));
      const d = demo(["--dir", data, "--bare"], null, 60_000);
      for (const end = Date.now() + 60_000; !reached(d, data) && Date.now() < end; ) await sleep(5);
      assert.ok(reached(d, data), `${name}: not reached: ${d.log().slice(-2000)}`);
      d.kill(signal);
      const { code } = await within(d.ended, 15_000, () => ({ code: "still running" }));
      assert.equal(code, 0, `${name}: stopped by its own handler (null: by the signal itself): ${d.log().slice(-2000)}`);
      assert.doesNotMatch(d.log(), /app: http/, `${name}: stopped before it was up`);
      // Long enough for a hub left behind to come up and answer.
      await sleep(2_000);
      assert.ok(await hubGone(data), `${name}: its hub still answers`);
    }
  } finally {
    await cleanup(dir);
  }
});

test("a demo whose hub goes while it is seeded keeps no seeded.json", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-seed-"));
  const data = join(dir, "data");
  const d = demo(["--dir", data, "--lean"], null, 120_000);
  try {
    // Mid-seed: its first project is in, and seeded.json, written as the seed ends, is not there.
    const seeding = () => {
      try {
        return rows(join(data, "hub"), "project").length > 0;
      } catch {
        return false;
      }
    };
    for (const end = Date.now() + 60_000; !seeding() && Date.now() < end; ) await sleep(20);
    execFileSync("pkill", ["-KILL", "-P", String(d.pid), "-f", "pill-hub run"]);
    assert.ok(!existsSync(join(data, "seeded.json")), `the hub was stopped mid-seed: ${d.log().slice(-2000)}`);
    const { code, log } = await within(d.ended, 90_000, () => ({ code: "still running", log: d.log() }));
    assert.ok(!existsSync(join(data, "seeded.json")), "nothing kept of a seed whose hub was gone");
    assert.equal(code, 1, log.slice(-2000));
    // The seed ran to its end, refused, and the demo then heard its hub was gone: no error of the seed's own ended it.
    assert.match(log, /the hub stopped/, log.slice(-2000));
  } finally {
    await d.stop();
    await cleanup(dir);
  }
});
