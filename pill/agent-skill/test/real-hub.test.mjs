// The built `pill-agent.mjs` against the real hub, and through the real pill.link relay: `PILL_HUB_BIN` and
// `PILL_LINK_BIN` name them, else the ones `client/sync`'s `npm run stand-in` builds. Skipped where neither is there.

import assert from "node:assert/strict";
import { execFile, execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";

import { AGENT } from "./hub.mjs";

const built = (name) => resolve(import.meta.dirname ?? new URL(".", import.meta.url).pathname, "../../target/release", name);
const HUB = process.env.PILL_HUB_BIN || built("pill-hub");
const LINK = process.env.PILL_LINK_BIN || built("pill-link");
const skip = existsSync(HUB) && existsSync(LINK) ? false : "no pill-hub and pill-link built";

const clean = (extra = {}) => ({ ...Object.fromEntries(Object.entries(process.env).filter(([name]) => !/^PILL_|_proxy$/i.test(name))), ...extra });
async function until(is, what, ms = 30_000) {
  for (const end = Date.now() + ms; Date.now() < end; await new Promise((r) => setTimeout(r, 50))) {
    const got = await is();
    if (got) return got;
  }
  throw new Error(`never: ${what}`);
}
const freePort = () =>
  new Promise((done) => {
    const server = createServer().listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => done(port));
    });
  });

/** A new workspace, its hub and a relay it is connected to. */
async function world(t) {
  const dir = mkdtempSync(join(tmpdir(), "pill-agent-real-"));
  const data = join(dir, "hub");
  const cli = (args) => {
    try {
      return JSON.parse(execFileSync(HUB, [...args, "--data", data], { env: clean() }).toString());
    } catch (e) {
      // It says why on stdout, and ends with 1.
      throw new Error(`${args.join(" ")}: ${e.stdout ?? e}`);
    }
  };
  cli(["init", "--workspace", "A workspace", "--owner", "Robin", "--timezone=UTC"]);
  const relayUrl = `http://127.0.0.1:${await freePort()}`;
  const relay = spawn(LINK, [], { env: clean({ PILL_LINK_LISTEN: relayUrl.slice(7), RUST_LOG: "warn" }), stdio: "ignore" });
  // Demo seats: the device is let in, and cut off again though it is the only one, from the command line.
  const hub = spawn(HUB, ["run"], {
    env: clean({ PILL_HUB_DATA: data, PILL_HUB_NODES: "127.0.0.1:0", PILL_HUB_GATEWAY: "off", PILL_HUB_HARNESSES: "off", PILL_HUB_LOCAL_NODE: "off", PILL_HUB_CLIENTS: "127.0.0.1:0", PILL_HUB_TAILSCALE_URL: "off", PILL_HUB_RELEASE_CHECK_MS: "0", PILL_HUB_DEMO_SEATS: "1" }),
    stdio: "ignore",
  });
  t.after(async () => {
    for (const child of [hub, relay]) {
      const ended = new Promise((r) => (child.exitCode === null ? child.on("exit", r) : r()));
      child.kill("SIGKILL");
      await ended;
    }
    rmSync(dir, { recursive: true, force: true });
  });
  await until(() => existsSync(join(data, "hub.sock")) && existsSync(join(data, "clients.addr")), "the hub listening");
  const cmd = (name, args) => {
    const answer = cli(["cmd", name, JSON.stringify(args)]);
    assert.equal(answer.ok, true, `${name}: ${JSON.stringify(answer)}`);
    return answer.result.output;
  };
  const health = async () => (await fetch(`${relayUrl}/healthz`)).json().catch(() => null);
  await until(() => health().catch(() => null), "the relay listening");
  cmd("workspace.set_connection", { relay_url: relayUrl, relay: true });
  await until(async () => (await health()).hubs === 1, "the hub connected to the relay");
  const home = join(dir, "agent");
  const run = (args, input = "") =>
    new Promise((done) => {
      const child = execFile(process.execPath, [AGENT, ...args], { env: clean({ PILL_AGENT_HOME: home }), maxBuffer: 64 << 20 }, (error, stdout, stderr) => {
        let answer;
        try {
          answer = JSON.parse(stdout);
        } catch {
          // Said by whoever wants it.
        }
        done({ code: error ? error.code : 0, stdout, stderr, answer });
      });
      child.stdin.end(input);
    });
  const ok = async (args, input) => {
    const got = await run(args, input);
    assert.equal(got.code, 0, `${args.join(" ")}: ${got.stderr}`);
    return got.answer;
  };
  /** Pairs by a new link, approved as a person at the app does. */
  const pair = async (via) => {
    // A link for an agent: a hub from before there were such links makes its one kind, which any may use.
    const { url } = cmd("device.pair_link", { via, kind: "external_agent" });
    await ok(["pair", url, "--name", "Meta Muse", "--platform", "meta_muse", "--background"]);
    const waiting = cli(["get", "rows", '{"kind":"workspace"}']).result[0].row.pairing_requests.find((r) => r.state === "waiting");
    assert.equal(waiting?.name, "Meta Muse");
    cmd("device.approve_pairing", { request: waiting.id });
    return until(async () => {
      const got = await run(["whoami"]);
      return got.answer?.paired && got.answer;
    }, "paired");
  };
  return { dir, home, cmd, cli, run, ok, pair };
}

test("through the real relay: pairs, does a day's work as the member, and is cut off when disconnected", { skip }, async (t) => {
  const { dir, home, cmd, run, ok, pair } = await world(t);
  const who = await pair("relay");
  assert.deepEqual([who.connected, who.member.name, who.hub.end_to_end_encrypted], [true, "Robin", true]);

  const { row } = await ok(["cmd", "project.create", '{"name":"Online Store"}']);
  assert.deepEqual((await ok(["projects"])).map((p) => [p.id, p.name]), [[row.id, "Online Store"]]);
  assert.equal((await ok(["status"])).projects.length, 1);

  // A post with a picture forwarded to a project: a thread the hub has, the words and the file in it.
  const big = randomBytes(3 * 1024 * 1024);
  const pic = join(dir, "photo.bin");
  writeFileSync(pic, big);
  const sent = await ok(["send", "online store", "-", "--file", pic, "--title", "A post"], "Ünï: look at this\n");
  assert.equal(sent.started, true);
  // The hub lists threads from its live copy, a batch behind the record at most.
  await until(async () => (await ok(["threads", "Online Store"])).some((x) => x.id === sent.thread && x.title === "A post"), "the thread listed", 5_000);
  // The last spoken in is the first of them.
  const later = await ok(["send", "Online Store", "Another", "--title", "Later"]);
  await until(async () => (await ok(["threads", "Online Store", "--limit", "1"]))[0]?.id === later.thread, "the later one listed first", 5_000);
  await ok(["read-thread", sent.thread]);
  const down = await ok(["download", sent.attachments[0], dir]);
  assert.ok(readFileSync(down.saved).equals(big), "the file comes back whole");

  await ok(["wiki", "Online Store", "write", "notes/tax", "# Tax", "--title", "Tax", "--summary", "What is owed"]);
  assert.match(JSON.stringify(await ok(["wiki", "Online Store", "read", "notes/tax"])), /# Tax/);
  assert.match(JSON.stringify(await ok(["wiki", "Online Store", "search", "Tax"])), /notes\/tax/);
  await ok(["board", "Online Store"]);
  assert.deepEqual(await ok(["deliverables", "Online Store"]), []);
  assert.deepEqual(await ok(["outcomes", "Online Store"]), []);

  // An ask raised in the workspace, answered here, stands answered there.
  cmd("ask.raise", { thread: sent.thread, title: "Launch copy", context: "Which of two headlines the launch page opens with. The answer picks the one that goes live.", parts: [{ kind: "choice", question: "Which?", options: [{ id: "a", label: "Bold", consequence: "Louder." }, { id: "b", label: "Calm", consequence: "Quieter." }] }] });
  const inbox = await ok(["inbox"]);
  assert.deepEqual(inbox.asks.map((a) => [a.title, a.parts[0].options.map((o) => o.label)]), [["Launch copy", ["Bold", "Calm"]]]);
  await ok(["answer-ask", inbox.asks[0].id, "calm"]);
  assert.deepEqual((await ok(["inbox"])).asks, []);

  // The rest of what a device may ask: every collection there is, a get, and a wrong name said as that.
  for (const collection of ["projects", "outcomes", "items", "roles", "rules", "routines", "channels", "contacts", "devices", "members", "places", "pages", "notices", "nodes", "models", "harnesses", "threads", "skills", "mcp_servers", "jobs", "workspace"]) {
    assert.ok(Array.isArray((await ok(["rows", collection])).rows), collection);
  }
  assert.ok((await ok(["get", "settings"])).settings.length > 0);
  await ok(["read", "threads.search", '{"query":"look"}']);
  for (const args of [["read", "no.such"], ["cmd", "no.such"], ["cmd", "project.create"], ["rows", "nope"]]) {
    const got = await run(args);
    assert.deepEqual([got.code, got.stderr.length > 20], [1, true], `${args}: ${got.stderr}`);
    t.diagnostic(`${args.join(" ")} -> ${got.stderr.trim().slice(0, 200)}`);
  }

  cmd("device.revoke", { device: who.device });
  const cut = await run(["projects"]);
  assert.deepEqual([cut.code, /disconnected in Pill/.test(cut.stderr)], [3, true], cut.stderr);
  assert.ok(!readFileSync(join(home, "config.json"), "utf8").includes('"token"'));
});

test("straight to the real hub: pairs, watches a change, and gives its access up", { skip }, async (t) => {
  const { home, cmd, cli, ok, pair } = await world(t);
  // Denied first: told by the words the hub itself says it in. The next link is a new start.
  const { url } = cmd("device.pair_link", { via: "local", kind: "external_agent" });
  await ok(["pair", "-", "--name", "Meta Muse", "--background"], url);
  assert.equal((await ok(["whoami"])).pairing, "waiting");
  cmd("device.deny_pairing", { request: cli(["get", "rows", '{"kind":"workspace"}']).result[0].row.pairing_requests.find((r) => r.state === "waiting").id });
  await until(async () => (await ok(["whoami"])).pairing === "denied", "told it was denied", 10_000);
  const who = await pair("local");
  assert.match(who.hub.at, /^ws:\/\/127\.0\.0\.1:/);
  const child = spawn(process.execPath, [AGENT, "watch"], { env: clean({ PILL_AGENT_HOME: home }), stdio: ["ignore", "pipe", "inherit"] });
  t.after(() => child.kill());
  let said = "";
  child.stdout.on("data", (d) => (said += d));
  await until(() => said.includes('"caught_up"'), "the watch caught up");
  cmd("project.create", { name: "Garden" });
  await until(() => said.includes('"Garden"'), "the change seen");
  assert.deepEqual(await ok(["disconnect"]), { disconnected: true });
  // The watch, cut off in the same moment, may note that it was: never with a token.
  assert.equal(await new Promise((r) => (child.exitCode === null ? child.on("exit", r) : r(child.exitCode))), 3);
  assert.ok(!existsSync(join(home, "config.json")) || !readFileSync(join(home, "config.json"), "utf8").includes('"token"'));
  const devices = cli(["get", "rows", '{"kind":"device"}']).result.map((r) => r.row);
  assert.equal(devices.find((d) => d.id === who.device).revoked, true);
});
