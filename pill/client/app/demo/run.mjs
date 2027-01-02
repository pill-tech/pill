// The client against a real hub: `pill-hub run` with a stand-in node, a
// workspace seeded through the hub's own program, and one small server that
// serves the built app and passes its feed through to the hub.
//
//   node demo/run.mjs [--port 8790 | --port 0] [--dir <data>] [--threads 1000] [--bare] [--gate | --pages] [--rich | --lean] [--realistic] [--quiet] [--reset] [--plugins <dir>]
//
// --pages: served as Cloudflare Pages serves app.pill.link: as --gate, but `/pill.json` away from localhost, and any
// other path with no file, is the app's index.html (Pages' SPA fallback, 200), every file of the app carries the
// headers dist/_headers names (`!` taking off one an earlier rule set), and an `.html` file is answered as Pages does
// (its pretty URLs): `/a.html` redirects to `/a`, which serves it, and so takes `/a`'s headers.
//
// --rich: the rich workspace on top of the lean seed (demo/rich.mjs): more projects, outcomes with parts, asks
// of every kind, threads that talk in several turns, Hive leads with helpers, more places and accounts. It is
// the default when no --dir is given (the demo a person opens); with --dir (the tests, e2e, bench) the seed is
// lean unless --rich says otherwise. --lean: the lean seed alone. A folder seeded one way stays that way until
// --reset.
// --realistic: production density on top of the lean seed (demo/realistic.mjs), for layout checks and QA: a dozen
// and more projects, Home and project lists long enough to fold behind `All N` (pinned, snoozed and settled threads
// among them), nested wiki folders, asks and notices across projects, routines with runs, queued threads, two Git
// accounts and three assistant channels. It takes the place of the rich default when no --dir is given; with --rich
// too, both go in. All of it made up: example.com addresses, 555-01xx numbers, demo- tokens. It logs `realistic:
// ready` once it is all in, then `realistic: settled` once every realistic thread it sent a first message has told
// its first turn: look after that. For unread rows (above and behind each `All N` fold) open the app in a profile
// whose read marks start at nothing: `localStorage['pill.seen.threads'] = '{"base":0,"at":{}}'` before the page
// loads; a fresh profile otherwise takes everything older than its first load as read.
// --quiet: no busy discussions. The seeded first turns are told as ever (quickly) and the demo comes to rest: none is
// told slowly, and none is asked again 30s after each turn ends. For tests that read the page only once nothing
// works (sidebar-scroll.test.mjs); without it the busy discussions keep the project working while someone looks.
// --reset: delete the demo's folder first and seed it again. Only a folder marked .pill-demo (written when this
// script sets a folder up) or an older demo folder holding both seeded.json and hub/owner; refused for any other
// folder, a symlink, or while a hub is running on it.
// --bare: a workspace and its node, nothing seeded (Getting started). --gate: the
// address the app is opened from gives no hub, only http://localhost:<port> does
// (the sign-in page). --restartable: `POST /__demo/restart {"app_version": ..., "env"}`
// stops the hub and starts it again on the same addresses serving that app
// version, as an upgrade does (for the tests of the update offer), `env` more of its settings for that run, as
// PILL_DEMO_HUB_ENV gives them; `POST /__demo/update {"app_version", "to",
// "hold_ms"}` does it as a hub update does: `bye` with why `updating` on every line, away for `hold_ms` (dials
// refused, `/healthz` 503), then back (for the tests of "Updating the hub…").
//
// PILL_DEMO_HUB_CLIENTS and PILL_DEMO_HUB_ENV (for a container that puts the hub itself in front, as
// deploy/review-hub does; nothing else sets them): the address the hub takes screens on in place of a free port
// on 127.0.0.1, and a JSON object of more settings for the hub (each named `PILL_HUB_…`, or `PILL_KEYCHAIN`),
// set after the demo's own. This script's server still listens on 127.0.0.1 alone.
// PILL_DEMO_CONTAINER=1 (deploy/review-hub's container, never set otherwise): the hub, its node and the turns they
// tell, and nothing else of the demo's own: no device of the owner's is made (no device.json, no token anywhere), no
// page is served here at all (the hub serves the app itself), the hub's demo seats and demo usage are off, and a
// folder that is not seeded yet is refused (it is seeded at build). It says `container: ready` once the hub, its
// node and the turns' teller are up.
//
// The node answers every turn by telling it entry by entry (`say`), so a
// thread reads like work: a thought, actions, words, sometimes an ask.
// Needs the release builds of `pill-hub` and the stand-in node in
// pill/target/release (`npm -C ../sync run stand-in`, which also builds `pill-sendblue` beside the hub for --plugins).

import { execFileSync, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { createServer, request as httpRequest } from "node:http";
import { connect } from "node:net";
import { closeSync, copyFileSync, existsSync, lstatSync, mkdirSync, openSync, readdirSync, readFileSync, readSync, renameSync, rmSync, statSync, watch, writeFileSync } from "node:fs";
import { StringDecoder } from "node:string_decoder";
import { readFile } from "node:fs/promises";
import { createInterface } from "node:readline";
import { dirname, extname, join, resolve, sep } from "node:path";
import { homedir } from "node:os";
import { fileURLToPath } from "node:url";
import { hubEvents } from "./hubEvents.mjs";
import { parseHeaders, servedHeaders } from "./pagesHeaders.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const PILL = resolve(APP, "../..");
const HUB = resolve(PILL, "target/release/pill-hub");
const NODE = resolve(PILL, "target/release/examples/stand_in_node");

const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
// `--port 0`: any free port the OS gives, taken as the server binds (no port picked first and bound later, which
// another process could take in between: EADDRINUSE). The line `app: http://127.0.0.1:<port>/` names the port it took.
const PORT = (() => {
  const given = arg("port", "8790");
  const n = /^\d+$/.test(String(given ?? "")) ? Number(given) : NaN;
  if (!Number.isInteger(n) || n < 0 || n > 65535) throw new Error(`--port ${given}: not a port (0 for any free one, else 1 to 65535)`);
  return n;
})();
const DIR = resolve(arg("dir", join(homedir(), ".local/share/pill-client-demo")));
const THREADS = Number(arg("threads", "0"));
const LONG = Number(arg("long", "0"));
const ENTRIES = Number(arg("entries", "2000"));
const DIST = resolve(arg("dist", join(APP, "dist")));
const DATA = join(DIR, "hub");
const BARE = process.argv.includes("--bare");
const PAGES = process.argv.includes("--pages");
const GATE = PAGES || process.argv.includes("--gate");
const RESTARTABLE = process.argv.includes("--restartable");
const REALISTIC = !BARE && process.argv.includes("--realistic");
const RICH = !BARE && (process.argv.includes("--rich") || (!REALISTIC && !process.argv.includes("--lean") && !process.argv.includes("--dir")));
const RESET = process.argv.includes("--reset");
const QUIET = process.argv.includes("--quiet");
// --remote-commands: the Home server takes remote commands, with standing approvals, remote jobs and two asks (RC-2).
const REMOTE = process.argv.includes("--remote-commands");
// --plugins <dir>: the folder of built-in channel plugins the hub installs (`PILL_HUB_PLUGINS`), e.g. ../../plugins.
const PLUGINS = arg("plugins", "") ? resolve(arg("plugins", "")) : "";
let stopping = false;
/** The running hub ([`startHub`]). */
let hub;
/**
 * Stops the demo: each child it started is stopped as it exits (its own `exit` handler, set as it is started). The hub is
 * asked here too, so twice: one that hears both skips its drain. Two so close may be heard as one, and it then drains, so it
 * may outlive this script by a moment either way.
 */
const stop = () => {
  stopping = true;
  hub?.removeAllListeners("exit");
  hub?.kill("SIGTERM");
  process.exit(0);
};
// Before the first await: a signal nothing handles ends this script without its `exit` handlers, the hub and nodes left
// running. One that comes while the seed runs (`execFileSync`) is heard as the seed ends.
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
/** Settings given for the hub: an object of `PILL_HUB_…` (or `PILL_KEYCHAIN`) names to strings, `from` who gave it. */
const hubSettings = (given, from) => {
  if (!given || typeof given !== "object" || Array.isArray(given)) throw new Error(`${from} is a JSON object`);
  for (const [k, v] of Object.entries(given)) {
    // models.dev's stand-in, on this machine alone: a test's hub never reads the real one.
    if (k === "PILL_MODELS_DEV_URL" && typeof v === "string" && /^http:\/\/127\.0\.0\.1:\d+\//.test(v)) continue;
    // The desktop app's control server, stood in for on this machine alone (`test/desktop-app.mjs`).
    if (k === "PILL_DESKTOP_CONTROL_URL" && typeof v === "string" && /^http:\/\/127\.0\.0\.1:\d+$/.test(v)) continue;
    if (k === "PILL_DESKTOP_CONTROL_TOKEN" && typeof v === "string" && /^[0-9a-f]{64}$/.test(v)) continue;
    if (!(k.startsWith("PILL_HUB_") || k === "PILL_KEYCHAIN") || typeof v !== "string") throw new Error(`${from}: ${k} is no hub setting of text`);
  }
  return given;
};
/** The hub's settings from PILL_DEMO_HUB_ENV. */
const HUB_ENV = process.env.PILL_DEMO_HUB_ENV ? hubSettings(JSON.parse(process.env.PILL_DEMO_HUB_ENV), "PILL_DEMO_HUB_ENV") : {};
const HUB_CLIENTS = process.env.PILL_DEMO_HUB_CLIENTS || "127.0.0.1:0";
const CONTAINER = process.env.PILL_DEMO_CONTAINER === "1";
if (CONTAINER && !existsSync(join(DIR, "seeded.json"))) {
  console.error(`PILL_DEMO_CONTAINER: ${DIR} is not seeded; a container's workspace is seeded when its image is built.`);
  process.exit(2);
}

/** Whether a hub answers on the folder's command socket now. */
const hubListening = (sock) =>
  new Promise((res) => {
    if (!existsSync(sock)) return res(false);
    const c = connect(sock);
    c.once("connect", () => (c.destroy(), res(true)));
    c.once("error", () => res(false));
  });

// A folder this script made is marked with MARK when it is first set up. A folder seeded before the mark existed
// counts as a demo's only when it holds both seeded.json and hub/owner; no single common file name is proof.
const MARK = ".pill-demo";
const isDemoFolder = () => existsSync(join(DIR, MARK)) || (existsSync(join(DIR, "seeded.json")) && existsSync(join(DATA, "owner")));
if (RESET && existsSync(DIR)) {
  const empty = !lstatSync(DIR).isSymbolicLink() && lstatSync(DIR).isDirectory() && readdirSync(DIR).length === 0;
  if (lstatSync(DIR).isSymbolicLink() || !lstatSync(DIR).isDirectory() || (!empty && !isDemoFolder()) || DIR === resolve(homedir()) || DIR.split("/").filter(Boolean).length < 3) {
    console.error(`--reset: ${DIR} does not look like a demo folder (no ${MARK}, nor both seeded.json and hub/owner); not deleting it.`);
    process.exit(2);
  }
  if (await hubListening(join(DATA, "hub.sock"))) {
    console.error(`--reset: a hub is running on ${DATA}. Stop that demo first (launchctl bootout gui/$(id -u)/dev.pill.client-demo for hub.tail), then run with --reset again.`);
    process.exit(2);
  }
  if (!empty) {
    rmSync(DIR, { recursive: true, force: true });
    console.log(`--reset: deleted ${DIR}`);
  }
}
// A folder that holds anything and is not a demo's is never seeded into: refused before anything is written there,
// the mark least of all, so a later --reset can never take it for a demo's.
if (existsSync(DIR) && (!statSync(DIR).isDirectory() || (readdirSync(DIR).length > 0 && !isDemoFolder()))) {
  console.error(`${DIR} is not empty and is not a demo folder (no ${MARK}, nor both seeded.json and hub/owner); not seeding into it. Give a new or empty folder with --dir.`);
  process.exit(2);
}
// Marked when the folder is new, empty, or already a demo's (an older demo folder gets its mark here).
mkdirSync(DIR, { recursive: true });
if (!existsSync(join(DIR, MARK))) writeFileSync(join(DIR, MARK), "A pill client demo folder (demo/run.mjs). --reset may delete it.\n");

/** A test's stand-ins for dictation: the verified catalog's files and the pinned ffmpeg from elsewhere, and a command for local speech. */
function dictationHooks() {
  const out = {};
  for (const k of ["PILL_HUB_DICTATION_CATALOG", "PILL_HUB_FFMPEG_CATALOG", "PILL_LOCAL_STT_CMD"]) if (process.env[k]) out[k] = process.env[k];
  return out;
}
function clean(extra = {}) {
  const env = {};
  for (const [k, v] of Object.entries(process.env)) if (!k.startsWith("PILL_")) env[k] = v;
  return { ...env, ...extra };
}
function cli(args) {
  try {
    return JSON.parse(execFileSync(HUB, [...args, "--data", DATA], { env: clean(), stdio: ["ignore", "pipe", "pipe"], maxBuffer: 1 << 28 }).toString());
  } catch (e) {
    // Ctrl-C reaches the command and the hub too: stopped here, not seeded on against a hub that is gone.
    if (e.signal === "SIGINT") stop();
    try {
      return JSON.parse(String(e.stdout));
    } catch {
      return { ok: false, error: String(e.stderr || e.message).slice(0, 400) };
    }
  }
}
/** A command as the member, or (`as`, a thread's id) from that thread's seat: agents post on the board, the member never does. */
function cmd(name, args, quiet = false, as = null) {
  const out = cli(["cmd", name, JSON.stringify(args), ...(as ? ["--as-thread-id", as] : [])]);
  if (!out.ok && !quiet) console.error(`refused ${name}: ${JSON.stringify(out).slice(0, 400)}`);
  return out;
}
const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
/** Every row of a kind, page by page: `--threads 1000` alone is more than one answer holds. */
const rows = (kind) => {
  const all = [];
  for (let after = null; ; ) {
    const out = cli(["get", "rows", JSON.stringify({ kind, limit: 5000, ...(after !== null ? { after } : {}) })]);
    if (!out.ok) {
      // Some of them are never given as all.
      if (after !== null) throw new Error(`get rows ${kind}, after ${after}: ${JSON.stringify(out).slice(0, 400)}`);
      return [];
    }
    for (const r of out.result) all.push(r.row);
    if (!out.has_more) return all;
    after = out.next_after;
  }
};

// ------------------------------------------------------------------ the hub
if (!existsSync(join(DATA, "owner"))) {
  const init = JSON.parse(execFileSync(HUB, ["init", "--workspace", "pill.dev", "--owner", "Sam", "--timezone=UTC", "--data", DATA], { env: clean() }).toString());
  console.log("made a workspace", JSON.stringify(init).slice(0, 200));
}
const addr = (name) => (existsSync(join(DATA, name)) ? readFileSync(join(DATA, name), "utf8").trim() : "");
/**
 * A child's stderr as a file of `DIR` the child writes itself, shown here (`prefix`, and to `onText`) as it grows:
 * never a pipe this script must drain. The seed's commands are `execFileSync`, which holds this script's event loop
 * until the command answers; a child's stderr piped here fills meanwhile (64 KiB), and the hub, blocked writing a
 * line mid-command, never answers it (a publish's smoke check says why it fell back).
 */
function stderrFile(name, prefix, onText = () => {}) {
  const path = join(DIR, name);
  // A file of its own each time: the last one may still be written by a hub on its way out, whose next line, put at its old
  // place in a file cut short, would leave a hole of NULs over this child's first ones.
  rmSync(path, { force: true });
  // Its owner's alone, as device.json is.
  const fd = openSync(path, "w+", 0o600);
  const chunk = Buffer.alloc(64 * 1024);
  // Read as UTF-8 across reads (a character split between two is kept whole), and shown a line at a time, each
  // with its prefix: a line still being written waits for its end, or for `drain(true)` once the child is gone.
  const utf8 = new StringDecoder("utf8");
  let partial = "";
  let at = 0;
  let open = true;
  /** Whole lines, each ending in a newline. */
  const show = (text) => {
    if (text) process.stderr.write(text.slice(0, -1).split("\n").map((line) => `${prefix} ${line}\n`).join(""));
  };
  const drain = (final = false) => {
    while (open) {
      let got = 0;
      try {
        got = readSync(fd, chunk, 0, chunk.length, at);
      } catch {
        break;
      }
      if (got <= 0) break;
      at += got;
      const text = utf8.write(chunk.subarray(0, got));
      onText(text);
      const lines = partial + text;
      const end = lines.lastIndexOf("\n") + 1;
      show(lines.slice(0, end));
      partial = lines.slice(end);
    }
    if (final && open) {
      const rest = partial + utf8.end();
      if (rest) onText(rest.slice(partial.length));
      show(rest && `${rest}\n`);
      partial = "";
    }
  };
  // Shown as soon as it is written (inotify, where the system tells of a write), and every 100 ms besides: what
  // reads the demo's output (a test's `demoLog()`) sees a line about as soon as the child says it.
  let watcher = null;
  try {
    watcher = watch(path, () => drain());
    watcher.on("error", () => {});
    watcher.unref();
  } catch {}
  const tick = setInterval(drain, 100);
  tick.unref();
  return {
    fd,
    drain,
    close() {
      drain(true);
      open = false;
      clearInterval(tick);
      watcher?.close();
      closeSync(fd);
    },
  };
}
/** The running hub's stderr ([`stderrFile`]): `hub.log`. */
let hubLog;
/** How many times a hub has come up: a node started before the last one lost its line to a restart. */
let hubStarts = 0;
/** Starts the hub; `at` names the addresses it listens on, any free ones by default. */
// The seed's helpers at work (seed.mjs `rolesAtWork`) hold their items' claims with no turn running: the hub's orphan
// watch would wake them after 2 minutes and release their claims after 7. A day for both, so a demo left open keeps
// them as seeded; set before the hub settings given (PILL_DEMO_HUB_ENV, a restart's), which still win.
const ORPHAN_CLAIMS = { PILL_ORPHAN_CLAIM_GRACE_MS: "86400000", PILL_ORPHAN_CLAIM_RELEASE_MS: "86400000" };
/** models.dev is not read by a demo's hub on this machine, which the tests run on, unless given a stand-in: nothing answers here. */
const NO_MODELS_DEV = CONTAINER ? {} : { PILL_MODELS_DEV_URL: "http://127.0.0.1:9/api.json" };
/**
 * No ffmpeg pinned for a demo's hub on this machine, so a photo or a recording it cannot read never has it download one from
 * GitHub, unless given a catalog ([`dictationHooks`]). The setting names a file, so an empty catalog is one. In a container
 * it installs the pinned one, as any hub does.
 */
const FFMPEG_NONE = join(DIR, "ffmpeg-none.json");
if (!CONTAINER) writeFileSync(FFMPEG_NONE, "[]\n");
const NO_FFMPEG = CONTAINER ? {} : { PILL_HUB_FFMPEG_CATALOG: FFMPEG_NONE };
async function startHub(at = { nodes: "127.0.0.1:0", clients: HUB_CLIENTS }, more = {}) {
  for (const f of ["clients.addr", "nodes.addr", "hooks.addr"]) if (existsSync(join(DATA, f))) writeFileSync(join(DATA, f), "");
  hubLog?.close();
  let said = "";
  const log = (hubLog = stderrFile("hub.log", "[hub]", (d) => (said = (said + d).slice(-4000))));
  hub = spawn(HUB, ["run"], {
    env: clean({ PILL_HUB_DATA: DATA, PILL_HUB_NODES: at.nodes, PILL_HUB_GATEWAY: "off", PILL_HUB_HARNESSES: "off", PILL_HUB_LOCAL_NODE: "off", PILL_HUB_CLIENTS: at.clients, PILL_HUB_HOOKS: "127.0.0.1:0", PILL_HUB_HOOKS_URL: "https://hub.example", PILL_HUB_USAGE_DEMO: CONTAINER ? "0" : "1", PILL_HUB_DEMO_SEATS: CONTAINER ? "0" : "1", PILL_HUB_RELEASE_CHECK_MS: "0", PILL_HUB_INTEGRATION_RECONCILE: "off", ...NO_MODELS_DEV, ...NO_FFMPEG, ...ORPHAN_CLAIMS, ...(PLUGINS ? { PILL_HUB_PLUGINS: PLUGINS } : {}), ...(process.env.PILL_HUB_TAILSCALE_URL ? { PILL_HUB_TAILSCALE_URL: process.env.PILL_HUB_TAILSCALE_URL } : {}), ...dictationHooks(), ...HUB_ENV, ...more }),
    stdio: ["ignore", "ignore", log.fd],
  });
  hub.on("exit", (code) => {
    log.drain(true);
    console.error(`the hub stopped: ${code}`);
    // Data an older or other hub wrote, which this one refuses: say what to do, not just that it stopped.
    const unsealed = said.match(/keys\.db[^\n]*unsealed[^\n]*/i);
    const otherKey = said.match(/keys\.db[^\n]*sealed under another master key[^\n]*/i);
    if (unsealed) console.error(`\nThe demo's data in ${DIR} was written by an older pill-hub (${unsealed[0].trim()}).\nRun again with --reset to delete it and seed a fresh demo workspace.`);
    else if (otherKey) console.error(`\nThe demo's keys in ${DIR} were sealed under a different master key than this hub has (${otherKey[0].trim()}): the key changed, or the folder came from another machine or user.\nPut that master key back (PILL_MASTER_KEY_HEX or PILL_KEY_FILE), or run again with --reset to delete the folder and seed a fresh demo workspace.`);
    else if (/a hub is already listening there/.test(said)) console.error(`\nAnother demo's hub is running on ${DATA}. Stop it first, or give this one its own --dir.`);
    process.exit(1);
  });
  // The command socket too: the hub writes its addresses before it takes commands. A socket file a killed hub
  // left behind is not enough; one that answers is.
  while (!addr("clients.addr") || !addr("nodes.addr") || !(await hubListening(join(DATA, "hub.sock")))) await new Promise((r) => setTimeout(r, 50));
  hubStarts++;
}
process.on("exit", () => hub?.kill("SIGTERM"));
await startHub();
const CLIENTS = addr("clients.addr");
const OWNER = readFileSync(join(DATA, "owner"), "utf8").trim();
console.log(`hub: clients at ${CLIENTS}, nodes at ${addr("nodes.addr")}`);

// ------------------------------------------------------------- the device
// Its token is this script's own page's (`/pill.json`): a container serves no page here, so it makes none.
const devFile = join(DIR, "device.json");
if (!CONTAINER && !existsSync(devFile)) {
  const d = cli(["device", "This browser"]);
  if (!d.ok) throw new Error(JSON.stringify(d));
  writeFileSync(devFile, JSON.stringify({ device: d.device, token: d.token }), { mode: 0o600 });
}
const device = CONTAINER ? null : JSON.parse(readFileSync(devFile, "utf8"));

// ---------------------------------------------------------- the channel
// iMessage in the demo is the legacy webhook channel fixture (crates/plugin/tests/fixtures/webhook-channel), copied with phone addresses and a
// webhook proved by its secret itself, so the demo can post what a contact writes. The hub runs it as it runs any
// channel: what comes in is `channel.received`, and what a thread sends with `channel.send` goes out through it
// (`channel.sent`). Nothing a turn ends with is sent by itself.
const WEBHOOK = "a-demo-webhook-secret";
/** A secret kept by the hub under `name`, its value on stdin (never in the arguments). */
const putSecret = (name, value) => execFileSync(HUB, ["secret", name, "--data", DATA], { env: clean(), input: value, stdio: ["pipe", "ignore", "pipe"] });
/** A channel's name as its folder and secrets are named: `iMessage` is `imessage`. */
const channelSlug = (name) => name.toLowerCase().replace(/[^a-z0-9]+/g, "-");
/** The secrets a fixture channel's `channel.add` names. */
const channelSecrets = (name) => [{ name: "token", secret_ref: `demo/${channelSlug(name)}-token` }, { name: "webhook", secret_ref: `demo/${channelSlug(name)}-webhook` }];
/**
 * A channel plugin copied from the fixture into the demo's folder, as `id` and `name`, its addresses phone numbers
 * (`phone`) or the fixture's usernames, and its token and webhook secret kept under `demo/<slug>-token` and
 * `demo/<slug>-webhook`: what `plugin.install` and `channel.add` take.
 */
function fixtureChannel({ id, name, kind, webhook, token = `demo-${channelSlug(name)}-token` }) {
  const slug = channelSlug(name);
  const from = join(PILL, "crates/plugin/tests/fixtures/webhook-channel");
  const to = join(DIR, `${slug}-channel`);
  mkdirSync(to, { recursive: true });
  copyFileSync(join(from, "icon.svg"), join(to, "icon.svg"));
  const main = readFileSync(join(from, "main.mjs"), "utf8");
  // What comes in on a phone channel is from a phone number, as the contacts' addresses on it are, and by SMS where the
  // post says so (`transport: "basic"`).
  writeFileSync(join(to, "main.mjs"), kind === "phone" ? main.replace('from: { kind: "username"', 'from: { kind: "phone"').replace('transport: "rich"', 'transport: posted.transport ?? "rich"') : main);
  const m = JSON.parse(readFileSync(join(from, "pill-plugin.json"), "utf8"));
  m.id = id;
  m.name = name;
  // Phone numbers in place of usernames; a group keeps its own id (spec 2 needs one where groups are spoken).
  if (kind === "phone") m.capabilities.addresses = [{ kind: "phone", pattern: "\\+[0-9 ]{7,20}", example: "+1 415 555 0142" }, ...m.capabilities.addresses.filter((a) => a.kind === "group_id")];
  const audience = m.capabilities.audience ?? (m.capabilities.conversations?.includes("group") ? "groups" : "contacts");
  const kinds = m.capabilities.addresses.map((a) => a.kind);
  for (const a of m.auth) if (a.kind === "webhook_secret") a.verify = { header: "x-secret", scheme: "equals" };
  const manifest = JSON.stringify(m, null, 2);
  writeFileSync(join(to, "pill-plugin.json"), manifest);
  for (const [secret, value] of [[`demo/${slug}-token`, token], [`demo/${slug}-webhook`, webhook]]) putSecret(secret, value);
  return {
    install: {
      id: m.id, name: m.name, version: m.version, kind: m.kind,
      manifest_hash: `sha256:${createHash("sha256").update(manifest).digest("hex")}`,
      source: { kind: "file", path: to }, package: to,
      permissions: { network: m.permissions.network ?? [], public_webhook: !!m.permissions.public_webhook, files: [] },
      offers: { audience, addresses: kinds, voices: false },
    },
    secrets: channelSecrets(name),
  };
}
const channelPlugin = () => fixtureChannel({ id: "dev.example.demo.imessage", name: "iMessage", kind: "phone", webhook: WEBHOOK, token: "a-demo-token" });

// The files a turn made (`filesReply`): in the folder the first project sends, written whenever the demo starts.
const LAMP = join(DIR, "files", "Film", "Lamp");
mkdirSync(LAMP, { recursive: true });
writeFileSync(join(LAMP, "lamp.svg"), '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 160" width="240" height="320"><rect width="120" height="160" fill="#F4F4F1"/><path d="M30 60 L45 20 L75 20 L90 60 Z" fill="#E4573D"/><rect x="57" y="60" width="6" height="70" fill="#121311"/><rect x="35" y="130" width="50" height="8" rx="4" fill="#121311"/><ellipse cx="60" cy="66" rx="34" ry="6" fill="#FFD27A" opacity=".6"/></svg>');
writeFileSync(join(LAMP, "README.md"), "# Lamp\n\nA desk lamp: red shade, black stand. Drawn for the reading corner.\n");
writeFileSync(join(LAMP, "Shot list.txt"), "1. The shade, close\n2. The glow under it\n");
writeFileSync(join(LAMP, "wave-lab.html"), `<!doctype html><html><head><meta charset="utf-8"><title>Wave lab</title><style>body{margin:0;font:14px system-ui;background:#121311;color:#F4F4F1;padding:16px}canvas{width:100%;height:180px;display:block;border-radius:8px;background:#1D1E1B}label{display:flex;gap:8px;align-items:center;margin-top:12px}button{margin-top:12px;font:inherit;padding:6px 12px;border-radius:8px;border:1px solid #3A3B37;background:#1D1E1B;color:inherit}</style></head><body><canvas id="c" width="600" height="180"></canvas><label>Phase <input id="p" type="range" min="0" max="628" value="0"><output id="o">0.00</output></label><button id="use" type="button">Use this phase</button><script>const c=document.getElementById("c").getContext("2d"),p=document.getElementById("p"),o=document.getElementById("o"),api=window.pill;if(api&&api.state&&typeof api.state.phase==="number")p.value=String(api.state.phase);function draw(){const ph=p.value/100;o.textContent=ph.toFixed(2);c.clearRect(0,0,600,180);c.strokeStyle="#FFD27A";c.lineWidth=3;c.beginPath();for(let x=0;x<=600;x++){const y=90+60*Math.sin(x/40+ph);x?c.lineTo(x,y):c.moveTo(x,y)}c.stroke()}p.oninput=()=>{draw();api&&api.save({phase:Number(p.value)})};document.getElementById("use").onclick=()=>api&&api.send("phase",{phase:Number(p.value)/100});draw();</script></body></html>`);
// A one-page PDF that says "Lamp notes".
writeFileSync(join(LAMP, "lamp-notes.pdf"), (() => {
  const objs = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>", null, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"];
  const stream = "BT /F1 24 Tf 40 100 Td (Lamp notes) Tj ET";
  objs[3] = `<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`;
  let out = "%PDF-1.4\n";
  const at = [];
  objs.forEach((o, i) => { at.push(out.length); out += `${i + 1} 0 obj\n${o}\nendobj\n`; });
  const xref = out.length;
  out += `xref\n0 ${objs.length + 1}\n0000000000 65535 f \n` + at.map((n) => `${String(n).padStart(10, "0")} 00000 n \n`).join("") + `trailer\n<< /Size ${objs.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
  return out;
})());

// --------------------------------------------------------------- the seed
const seedFile = join(DIR, "seeded.json");
/** seeded.json written whole or not at all: a temporary file in the same folder, renamed over it. */
const saveSeeded = (world) => {
  const tmp = join(DIR, `.seeded.json.${process.pid}.tmp`);
  writeFileSync(tmp, JSON.stringify(world));
  renameSync(tmp, seedFile);
};
if (BARE && !existsSync(seedFile)) writeFileSync(seedFile, "{}");
if (!existsSync(seedFile)) {
  const seed = (await import("./seed.mjs")).seed;
  // Folders the first project sends with its work, on this machine (the stand-in node reads them).
  const film = join(DIR, "files", "Film");
  const brand = join(DIR, "files", "Brand assets");
  for (const d of [join(film, "Stills"), brand]) mkdirSync(d, { recursive: true });
  writeFileSync(join(film, "Shot list.txt"), "HARBOR, FILM CUT 3\nShot list, locked Monday 16 November\n\n 1  Harbour wall at dawn, wide   0:06\n 2  Rope coming off the bollard  0:03\n 3  Hands on the wheel           0:04\n\nTotal                           0:13\n");
  writeFileSync(join(film, "Budget.csv"), "Region,Budget,Spent\nGulf,40000,31200\nLevant,25000,12480\n");
  writeFileSync(join(film, "Stills", "Notes.txt"), "Stills from day two.\n");
  writeFileSync(join(film, "Poster.svg"), readFileSync(join(APP, "src/design/pill-dev-lockup-on-dark.svg")));
  writeFileSync(join(brand, "Colours.txt"), "Ink, Paper.\n");
  const t0 = Date.now();
  const out = seed({ cmd, made, rows, threads: THREADS, long: LONG, folders: [film, brand], channel: channelPlugin(), scaleOutcomes: 500, rich: RICH, realistic: REALISTIC, owner: OWNER });
  // The realistic workspace on top, through the same commands (demo/realistic.mjs); seed.mjs is left as it is.
  if (REALISTIC) {
    const { seedRealistic } = await import("./realistic.mjs");
    out.realistic = seedRealistic({ cmd, made, rows, owner: OWNER, place: rows("place").find((r) => r.name === "This Mac")?.id ?? null });
  }
  // A stop asked for, or a hub gone, while the seed ran is heard here: what was seeded without a hub is not kept. Twice:
  // signals and children's exits are heard as the event loop polls, and the first only ends the turn the seed held; the
  // second comes after the next poll. (A timer may come before it.)
  for (let i = 0; i < 2; i++) await new Promise((r) => setImmediate(r));
  saveSeeded(out);
  console.log(`seeded${[RICH && "rich", REALISTIC && "realistic"].filter(Boolean).map((w) => ` (${w})`).join("")} in ${Date.now() - t0} ms: ${JSON.stringify(out).slice(0, 300)}`);
  if (out.rich?.refused?.length) console.error(`rich seed: ${out.rich.refused.length} commands refused: ${JSON.stringify(out.rich.refused).slice(0, 1500)}`);
  if (out.realistic?.refused?.length) console.error(`realistic seed: ${out.realistic.refused.length} commands refused: ${JSON.stringify(out.realistic.refused).slice(0, 1500)}`);
  // The realistic Views (Sidebar Pages S4) are said apart: their publishes are smoke checked by the hub.
  if (out.realistic?.views?.refused?.length) console.error(`realistic views: ${out.realistic.views.refused.length} not published: ${JSON.stringify(out.realistic.views.refused).slice(0, 1500)}`);
} else {
  const had = BARE ? {} : JSON.parse(readFileSync(seedFile, "utf8"));
  if (RICH && !BARE && !had.rich) console.log(`this demo folder was seeded ${had.realistic ? "without --rich" : "lean"}; run with --reset to seed the rich workspace`);
  if (REALISTIC && !had.realistic) console.log(`this demo folder was seeded without --realistic; run with --reset to seed the realistic workspace`);
}

// ------------------------------------------------------------- usage
// A few months of turns for the usage screen, once (the hub keeps them), then a few
// live turns every few seconds when the demo is opened by a person (no --dir), or on
// `POST /__demo/usage-tick` (the tests).
const usageSeeded = join(DIR, "usage.seeded");
if (!BARE && !existsSync(usageSeeded)) {
  const got = cli(["usage", "demo", "--days", "120"]);
  if (got.ok === false) console.error(`usage demo: ${JSON.stringify(got)}`);
  else writeFileSync(usageSeeded, JSON.stringify(got));
}
const usageTick = () =>
  new Promise((done) => {
    const p = spawn(HUB, ["usage", "demo", "--live", "2", "--data", DATA], { env: clean(), stdio: "ignore" });
    p.on("exit", done);
    p.on("error", done);
  });
if (!BARE && !process.argv.includes("--dir")) setInterval(() => void usageTick(), 4000);

// ------------------------------------------------------------- the node
// Pair each demo node once and reuse its credentials across restarts (same pattern as device.json),
// so restarting or reseeding never leaves duplicate offline node rows behind.
const pairOnce = (file, name) => {
  const at = join(DIR, file);
  if (existsSync(at)) {
    const saved = JSON.parse(readFileSync(at, "utf8"));
    if (saved?.node && saved?.key && rows("node").some((r) => r.id === saved.node && !r.revoked)) return saved;
  }
  const paired = cli(["pair", name]);
  if (paired.ok === false || !paired.node || !paired.key) throw new Error(JSON.stringify(paired));
  writeFileSync(at, JSON.stringify({ node: paired.node, key: paired.key }), { mode: 0o600 });
  return { node: paired.node, key: paired.key };
};
const paired = pairOnce("node.json", "Studio server");
// Its Isolated VM (spec 18 rev 6): the machine can run one, and two VMs are up, one for 2 h 14 min, one for 18 min.
// The stand-in keeps the member's settings and drops a VM it is told to stop, then says so again.
const STARTED = Date.now();
const MICROVM = {
  available: true,
  driver: "mock",
  active_vms: [
    { id: "vm-demo-gateway", label: "Proxy client address", started_at: STARTED - (2 * 60 + 14) * 60_000, state: "running" },
    { id: "vm-demo-rollups", label: "Usage rollups", started_at: STARTED - 18 * 60_000, idle_since: STARTED - 60_000, state: "running" },
  ],
};
/** Its machine: 32 GB and 10 CPUs, room for all three of Isolated VMs' presets. */
const CAPACITY = { total_ram_mb: 32 * 1024, total_cpus: 10 };
/** A Linux machine with no KVM: its Isolated VM is unavailable, and says why. */
const NO_KVM = { available: false, reason: "This machine does not offer hardware virtualization", driver: "none" };
// What it says it carries: the three harnesses, Codex a version behind the workspace's (10g "A harness is behind").
const CARRIES = { harnesses: [{ name: "claude-code", installed: true, version: "1" }, { name: "codex", installed: true, version: "0.97" }, { name: "antigravity", installed: true, version: "1" }] };
// A small git folder whose uncommitted work is what a turn's "Changed 3 files" opens to: the node reads it with git (demo only).
const work = join(DIR, "gateway-repo");
if (!existsSync(join(work, ".git"))) {
  const git = (...args) => execFileSync("git", ["-C", work, ...args], { stdio: "ignore" });
  const put = (path, text) => {
    mkdirSync(dirname(join(work, path)), { recursive: true });
    writeFileSync(join(work, path), text);
  };
  mkdirSync(work, { recursive: true });
  git("init", "-q", "-b", "fix/caller-address");
  put("gateway/gateway.yaml", "gateway:\n  listen: 0.0.0.0:8443\n  # Only these proxies may name the caller in X-Forwarded-For; every other request is logged with its socket address, so a client cannot claim to be someone else by setting the header itself.\n  trusted_proxies: [0.0.0.0/0]\n  timeout: 30s\n");
  put("gateway/log.yaml", "log:\n  format: json\n  client_ip: remote_addr\n  level: info\n");
  put("ingress/values.yaml", "gateway:\n  forwarding: off\n  replicas: 2\n");
  git("add", "-A");
  git("-c", "user.name=Hive", "-c", "user.email=hive@pill.dev", "commit", "-q", "-m", "gateway as deployed");
  put("gateway/gateway.yaml", "gateway:\n  listen: 0.0.0.0:8443\n  # Only these proxies may name the caller in X-Forwarded-For; every other request is logged with its socket address, so a client cannot claim to be someone else by setting the header itself.\n  trusted_proxies: [10.20.0.0/16]\n  timeout: 30s\n");
  put("gateway/log.yaml", "log:\n  format: json\n  client_ip: x-forwarded-for\n  level: info\n");
  put("ingress/values.yaml", "gateway:\n  forwarding: on\n  trust: edge\n  replicas: 2\n");
  git("add", "-A");
}
// The stand-in node leaves for good when the hub closes its line. One the hub's restart (`/__demo/restart`) took
// down is started again once the hub is back. One that stops on its own is started again once; if it stops a
// second time the demo stops too, saying so, rather than going on with nothing telling turns (a supervisor such as
// launchd then starts the whole demo again).
let node;
/** The running stand-in node's stderr ([`stderrFile`]): `node.log`. */
let nodeLog;
/** The first time a Studio server says it is ready, the one started again included. */
let isReady;
const ready = new Promise((res) => (isReady = res));
let hubRestarting = false;
let nodeOwed = false;
let nodeRestarted = false;
let n = 0;
const waiting = new Map();
function startNode() {
  const hubAt = hubStarts;
  // Its stderr as the hub's: a file, never a pipe a seed's `execFileSync` would leave full ([`stderrFile`]).
  nodeLog?.close();
  const log = (nodeLog = stderrFile("node.log", "[node]"));
  // `--studio-os`: the system it says it runs ("macOS 26.1" for a Mac's states: Dia under Your Browser); else none.
  const os = arg("studio-os", "");
  const child = spawn(NODE, ["--hub", addr("nodes.addr"), "--node", paired.node, "--key", paired.key, "--carries", JSON.stringify(CARRIES), "--changes", work, "--microvm", JSON.stringify(MICROVM), "--capacity", JSON.stringify(CAPACITY), ...(os ? ["--os", os] : [])], { stdio: ["pipe", "pipe", log.fd] });
  child.stdin.on("error", () => {});
  node = child;
  createInterface({ input: child.stdout }).on("line", (line) => {
    let m;
    try {
      m = JSON.parse(line);
    } catch {
      return;
    }
    if (m.ready) return isReady();
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error !== undefined ? w.reject(new Error(m.error)) : w.resolve(m.ok);
  });
  child.on("exit", (code, signal) => {
    // What it said last, a crash's panic above all, is shown before anything is said of its stopping.
    log.drain(true);
    if (stopping) return;
    // What it was asked and never answered fails, so nothing waits on it.
    for (const w of waiting.values()) w.reject(new Error("the Studio server stopped"));
    waiting.clear();
    if (hubRestarting) return void (nodeOwed = true);
    if (hubAt < hubStarts) return startNode();
    // Revoked by the member (a test taking the machine away, as Settings' Remove does): the hub refuses it for good, so
    // it is never started again, and the demo goes on without it (no turn runs, the rest is drawn as it is).
    if (rows("node").some((r) => r.id === paired.node && r.revoked)) {
      console.error(`node: Studio server stopped (${signal ?? code}): it was revoked, so it is not started again`);
      return;
    }
    if (!nodeRestarted) {
      nodeRestarted = true;
      console.error(`node: Studio server stopped (${signal ?? code}); starting it again`);
      return startNode();
    }
    console.error(`\nnode: the Studio server stopped again (${signal ?? code}), so nothing tells the demo's turns. Stopping the demo.\nSee the [node] lines above (all of them in ${join(DIR, "node.log")}). Check that ${NODE} is built (npm -C ../sync run stand-in), then start the demo again.`);
    process.exit(1);
  });
}
startNode();
process.on("exit", () => node.kill("SIGTERM"));
const ask = (op, args = {}) =>
  new Promise((res, rej) => {
    if (node.exitCode !== null || node.signalCode !== null) return rej(new Error("the Studio server is not running"));
    const id = ++n;
    waiting.set(id, { resolve: res, reject: rej });
    node.stdin.write(JSON.stringify({ id, op, ...args }) + "\n");
  });
await ready;
console.log("node: Studio server is up");

// `--also-node "<name>|<os>"`: one more machine, connected, saying that system ("Linux box|Linux"), for a test that
// moves Runs on between two kinds of machine. Paired once; stdin stays an open pipe, so it stays until the demo stops.
if (arg("also-node", "")) {
  const [alsoName, alsoOs] = arg("also-node", "").split("|");
  const also = pairOnce("also-node.json", alsoName || "Second machine");
  const second = spawn(NODE, ["--hub", addr("nodes.addr"), "--node", also.node, "--key", also.key, "--carries", JSON.stringify({ harnesses: [{ name: "claude-code", installed: true, version: "1" }] }), ...(alsoOs ? ["--os", alsoOs] : []), "--microvm", JSON.stringify(NO_KVM)], { stdio: ["pipe", "ignore", "ignore"] });
  second.on("exit", (code, signal) => !stopping && console.error(`node: ${alsoName} stopped (${signal ?? code})`));
  process.on("exit", () => second.kill("SIGTERM"));
  console.log(`node: ${alsoName} is up`);
}

// The home server, a second node: paired once (home-node.json, 0600), it dials in and goes away on start
// so the health mark and Places explicitly show one offline place ("Offline since ...") without duplicate rows.
{
  const home = pairOnce("home-node.json", "Home server");
  // Paused while it is here: the seed's first turns are being handed out as it dials in, and one given to it would go
  // away with it, running for ever with nothing told (its discussion never gets its reply). One a kept folder holds
  // paused or off already takes no turn: it is left as it is, neither paused nor resumed.
  // This script's own pause is marked in the folder from before it until it is resumed: stopped in between (Ctrl-C takes
  // the hub too, so nothing can be undone as it goes), the next start finds Home paused with the mark, and resumes it.
  // The mark holds the hub's revision from before that pause: where Home was resumed and paused again since (a resume of
  // this script's own refused, then both by hand), the pause it is found in is somebody's, and stays.
  const pauseMark = join(DIR, "home-paused");
  const homeState = rows("node").find((r) => r.id === home.node)?.state ?? "running";
  const stillOurs = () => {
    const since = existsSync(pauseMark) ? readFileSync(pauseMark, "utf8").trim() : null;
    // one an older demo left says no more than that the pause was its own
    if (!/^\d+$/.test(since ?? "")) return since !== null;
    try {
      const set = hubEvents(DATA, Number(since), (_, request) => cli(["get", "events", JSON.stringify(request)]));
      return set.filter((e) => e.kind === "node.state_set" && e.row?.id === home.node).length <= 1;
    } catch (e) {
      console.error(`node: whose pause Home server is in could not be told (${e.message}); taken as the demo's own`);
      return true;
    }
  };
  const pausedHere = homeState === "running" || (homeState === "paused" && stillOurs());
  if (!pausedHere) rmSync(pauseMark, { force: true });
  if (homeState === "running") {
    writeFileSync(pauseMark, String(cli(["get", "status", "{}"])?.result?.revision ?? ""));
    cmd("node.pause", { node: home.node });
  }
  const away = spawn(NODE, ["--hub", addr("nodes.addr"), "--node", home.node, "--key", home.key, "--carries", JSON.stringify({ harnesses: [{ name: "claude-code", installed: true, version: "1" }] }), "--os", "Ubuntu 24.04", "--microvm", JSON.stringify(NO_KVM)], { stdio: ["ignore", "pipe", "ignore"] });
  process.on("exit", () => away.kill("SIGTERM"));
  await new Promise((res) => {
    createInterface({ input: away.stdout }).once("line", () => res());
    setTimeout(res, 5000);
  });
  await new Promise((res) => {
    away.once("exit", res);
    away.kill("SIGTERM");
    setTimeout(res, 2000);
  });
  // Resumed only once the hub says it is gone: resumed while still connected, it could be handed a turn.
  if (pausedHere) {
    const offline = () => {
      const connected = cli(["get", "status", "{}"])?.result?.connected;
      return Array.isArray(connected) && !connected.includes(home.node);
    };
    const end = Date.now() + 5000;
    let gone = offline();
    while (!gone && Date.now() < end) {
      await new Promise((r) => setTimeout(r, 40));
      gone = offline();
    }
    if (!gone) console.error("node: Home server still connected 5 s after it was stopped; resuming it anyway");
    if (cmd("node.resume", { node: home.node }).ok) rmSync(pauseMark, { force: true });
  }
  console.log("node: Home server came and went");
  // Remote commands (RC-2's screens), once both machines are paired: kept in seeded.json (`remote`), made once.
  if (REMOTE && !BARE) {
    const seeded = JSON.parse(readFileSync(seedFile, "utf8"));
    if (!seeded.remote) {
      const { remoteCommands } = await import("./seed.mjs");
      seeded.remote = remoteCommands({ cmd, rows, studio: paired.node, home: home.node });
      writeFileSync(seedFile, JSON.stringify(seeded, null, 2));
    }
    console.log(`remote: ${JSON.stringify(seeded.remote)}`);
  }
}

if (!rows("harness").some((h) => h.name === "antigravity")) cmd("harness.add", { name: "antigravity", version: "1" }, true);
if (!rows("model").some((m) => m.name === "Gemini 3 Pro")) cmd("model.add", { name: "Gemini 3 Pro", names: { harnesses: [{ harness: "antigravity", name: "gemini-3-pro" }] } }, true);
// Antigravity's sign-in, through the hub as every account is: the real google-antigravity provider, signed in with
// Google in the browser, its models refreshed from it. One is enough: the seed's own counts.
if (!rows("account").some((a) => a.provider === "google-antigravity")) {
  cmd("account.add", {
    name: "Antigravity", provider: "google-antigravity", kind: "sign_in", plan: "Pro", format: "gemini", address: "https://daily-cloudcode-pa.googleapis.com",
    models: { "Gemini 3 Pro": "" }, serves: { kind: "any" },
  }, true);
}

// Every turn the hub starts is told entry by entry. Two discussions are
// told slowly and asked again a little after each turn ends, so the
// project always has work running while someone looks.
const { reply, filesReply, FILES_ASK, madeReply, setupReply, timesReply, TIMES_ASK, longRun, LONG_RUN_ASK, manySteps, MANY_STEPS_ASK, longStream, STREAM_ASK, codeReply, CODE_ASK, liveWork, LIVE_ASK, liveAgent, LIVE_AGENT_ASK, LIVE_HOLD_MS, backgroundWait, BACKGROUND_WAIT_ASK, BACKGROUND_WAIT_RUN_MS, reviewSaid, actionLanguageWork, ACTION_LANGUAGE_ASK, integrationIconsWork, INTEGRATION_ICONS_ASK, integrationIconsLive, INTEGRATION_ICONS_LIVE_ASK, INTEGRATION_ICONS_HOLD_MS, codeModeWork, CODE_MODE_ASK, codeModeLive, CODE_MODE_LIVE_ASK, CODE_MODE_HOLD_MS, fileOpenWork, FILE_OPEN_ASK, discussionLineWork, DISCUSSION_LINE_ASK, runTimesWork, RUN_TIMES_ASK, plumbingAtWork, PLUMBING_ASK, growingRun, GROWING_ASK, compactionWork, COMPACTION_ASK, chatReply, chatNote, CHAT_ANSWER, NOOR, NOOR_BRIEF, BUSY: LEAN_BUSY } = await import("./seed.mjs");
const { richTurn, swarm, RICH_BUSY, RICH_SCRIPTS } = await import("./rich.mjs");
const { TOUR, TOUR_HELPERS, TOUR_REVIEW, tourWork } = await import("./discussionTour.mjs");
const { NATIVE_ACTIONS_ASK, nativeActionsWork } = await import("./nativeActions.mjs");
const { NATIVE_INTEGRATIONS_ASK, nativeIntegrationsWork } = await import("./nativeIntegrations.mjs");
const { NATIVE_CORE_ASK, nativeCoreWork } = await import("./nativeCoreTools.mjs");
// The rich workspace's threads say their own script's first turn; it keeps three more of them working.
const richSeeded = () => !!world.rich;
// --quiet: none, so nothing is told slowly or asked again.
const BUSY = QUIET ? [] : RICH ? [...LEAN_BUSY, ...RICH_BUSY] : LEAN_BUSY;
const lookup = {
  thread: (title) => world.rich?.threads?.[title] ?? null,
  page: (title) => rows("page").find((p) => p.title === title)?.id ?? null,
};
const told = new Map();
const heard = new Map();
const again = new Map();
// Per contact conversation, the `reply_on` it has answered.
const answeredOn = new Map();
// Each node turn said once: a pass still going on an old read of the threads can reach a turn a newer pass has said.
const saidTurns = new Set();
// Per thread, words the node was handed and never told, another message having come for the same turn first: `{ trn, text, answers }` (`answers`: it was to answer a contact).
const overtaken = new Map();
// Per thread, the threads it started that a Helper block has said already.
const helpersSaid = new Map();
/**
 * A Hive discussion's turn: each role the member tagged gets a thread of its own, started from the discussion as its
 * helper through its `thread_create` tool, as a node's harness would; then a Helper block for every thread the record
 * says this one started and no turn has shown yet, so each is reached from the thread it began in.
 */
async function helpersOf(t, mentions, entries, all, roles) {
  const hive = roles.find((r) => r.id === t.role)?.project_role === "hive";
  if (hive && t.project) {
    for (const m of (mentions ?? []).filter((x) => x.kind === "role" && x.role)) {
      try {
        const name = String(m.name || roles.find((r) => r.id === m.role)?.name || "Role");
        const got = JSON.parse((await ask("tool", { thread: t.id, tool: "thread_create", arguments: { project: t.project, role: m.role, title: `${name} on ${t.title}`, parent: { thread: t.id, as: "helper" } } })).content);
        const id = made(got);
        if (id) entries.push({ kind: "helper", thread: id, state: "running" });
        else console.error(`mentions: no thread for ${name}: ${JSON.stringify(got).slice(0, 200)}`);
      } catch (e) {
        console.error(`mentions: ${m.name} was not started: ${e.message}`);
      }
    }
  }
  const said = helpersSaid.get(t.id) ?? new Set();
  for (const e of entries) if (e.kind === "helper") said.add(e.thread);
  for (const c of all)
    if (c.parent?.thread === t.id && c.parent?.as === "helper" && !said.has(c.id)) {
      entries.push({ kind: "helper", thread: c.id, state: c.state === "archived" ? "done" : "running" });
      said.add(c.id);
    }
  helpersSaid.set(t.id, said);
}
/**
 * Tells one thread's new turn, entry by entry. Each runs on its own (turns() does not wait for it): waiting up to 3s
 * for the node's turn, or a slow turn told over minutes, holds up no other thread's. On a failure the turn is left
 * untold, so the next pass tries it again. Each names the turn it tells (`turn`): one stopped before this got to it is
 * never told, or its start would open a new turn in the thread just stopped.
 *
 * The node also refuses one that is no longer the last it was handed. The hub can hand a thread's next queued message
 * for the same turn before the first has begun (an ask answered before its thread had a machine waits there so), and
 * the record's turn is then the same one: taken for told, nothing would ever begin it, and the hub would end it
 * minutes later. So a refusal is a failure like any other: the next pass tells what the node was handed last, with
 * the words it overtook first. A stopped turn is off the thread's row by then, or has nothing newer to tell.
 */
async function tell(t, roles) {
  const busy = BUSY.includes(t.title);
  let claimed = null;
  try {
    // `after`: the node's last turn for the thread, so a new turn is waited for, never the last one told again.
    const turn = await ask("turn", { thread: t.id, within_ms: 3000, ...(heard.has(t.id) ? { after: heard.get(t.id) } : {}) });
    heard.set(t.id, turn.turn);
    if (saidTurns.has(turn.turn)) return;
    saidTurns.add(turn.turn);
    claimed = turn.turn;
    const held = overtaken.get(t.id);
    overtaken.delete(t.id);
    // The first words lead, as they would have; the later ones follow them. Only within the one turn of the record's.
    const later = held && turn.turn.startsWith(`turn:${t.id}:${held.trn}:`) ? turn.text : null;
    if (later !== null) turn.text = held.text;
    /** Tells the turn (`say` or `play`); throws when the node refuses it, keeping its words for what overtook it. */
    const put = async (op, args) => {
      const out = await ask(op, args);
      if (out.started !== false) return;
      overtaken.set(t.id, { trn: turn.turn.split(":")[2], text: turn.text, answers });
      throw new Error("the node refused the turn: it has ended, or another was handed since");
    };
    // On a contact's conversation, a turn their message on the channel began (it set `reply_on`), or the member's own.
    // `reply_on` is the thread's, set as soon as her message is in, so the member's own turn, told late on a busy
    // machine, sees it too: that turn is still the member's (its words are his brief), and she is answered once.
    // Read as it is now, not as this pass first read it.
    const fresh = t.origin?.kind === "channel" ? (rows("thread").find((x) => x.id === t.id) ?? t) : t;
    const on = JSON.stringify(fresh.reply_on ?? null);
    const own = String(turn.text ?? "") === NOOR_BRIEF;
    const answers = t.origin?.kind === "channel" && !!fresh.reply_on && !own && (answeredOn.get(t.id) !== on || (later !== null && held.answers));
    if (answers) answeredOn.set(t.id, on);
    const scripted = richSeeded() && RICH_SCRIPTS[t.title] && world.rich.threads[t.title] === t.id ? richTurn(t.title, 0, turn.text, OWNER, lookup) : null;
    // Live work: played piece by piece and held open, as a harness's node sends it while it works.
    // Asked by a member, or from another thread's seat (a helper's parent): the words are found inside what it was sent.
    const asked = String(turn.text ?? "").trim().toLowerCase();
    if (t.origin?.kind !== "channel" && (asked.includes(LIVE_ASK) || asked.includes(LIVE_AGENT_ASK))) {
      const from = t.parent?.thread ? { kind: "thread", thread: t.parent.thread } : null;
      const steps = asked.includes(LIVE_AGENT_ASK) ? liveAgent(turn.text, OWNER, from) : liveWork(turn.text, OWNER);
      // Each holds itself open, its subagent's call closed by its last step just before its turn ends (`liveAgent`).
      await put("play", { thread: t.id, turn: turn.turn, steps, hold_ms: 0 });
      return;
    }
    // The review's own threads, about its own work (demo/polish-review.mjs).
    const review = t.origin?.kind === "channel" ? null : reviewSaid(turn.text, OWNER);
    if (review) {
      await put("play", { thread: t.id, turn: turn.turn, steps: review, hold_ms: 0 });
      return;
    }
    // One long discussion as real work reads (discussionTour.mjs, discussions-ux-browser.test.mjs): its last turn is held at work.
    const tour = t.origin?.kind !== "channel" ? tourWork(turn.text, OWNER, lookup) : null;
    if (tour) {
      await put("play", { thread: t.id, turn: turn.turn, steps: tour, hold_ms: [TOUR.at(-1), TOUR_REVIEW, ...Object.values(TOUR_HELPERS)].includes(String(turn.text).trim()) ? 3_600_000 : 300 });
      return;
    }
    // A turn that waits on its background group, then runs on beside it, then ends with it still alive.
    if (t.origin?.kind !== "channel" && asked.includes(BACKGROUND_WAIT_ASK)) {
      const from = t.parent?.thread ? { kind: "thread", thread: t.parent.thread } : null;
      await put("play", { thread: t.id, turn: turn.turn, steps: backgroundWait(turn.text, OWNER, from), hold_ms: BACKGROUND_WAIT_RUN_MS });
      return;
    }
    // A turn told in the action language (AN-3): played piece by piece, ended soon after.
    if (t.origin?.kind !== "channel" && asked.includes(ACTION_LANGUAGE_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: actionLanguageWork(turn.text, OWNER, t.id), hold_ms: 300 });
      return;
    }
    // A turn whose actions used integrations, each said with the one it used (integration-icons shots); and the same
    // held open on one that still runs.
    if (t.origin?.kind !== "channel" && asked.includes(INTEGRATION_ICONS_LIVE_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: integrationIconsLive(turn.text, OWNER), hold_ms: INTEGRATION_ICONS_HOLD_MS });
      return;
    }
    if (t.origin?.kind !== "channel" && asked.includes(INTEGRATION_ICONS_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: integrationIconsWork(turn.text, OWNER), hold_ms: 300 });
      return;
    }
    // A turn whose actions open to native drawers (native-actions shots).
    if (t.origin?.kind !== "channel" && asked.includes(NATIVE_ACTIONS_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: nativeActionsWork(turn.text, OWNER), hold_ms: 300 });
      return;
    }
    // And one whose actions are flagship integrations' (native-integrations shots).
    if (t.origin?.kind !== "channel" && asked.includes(NATIVE_INTEGRATIONS_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: nativeIntegrationsWork(turn.text, OWNER), hold_ms: 300 });
      return;
    }
    // The same of the tools every turn uses: files, the board, the Wiki, tasks, jobs, pages (native-core-tools shots).
    if (t.origin?.kind !== "channel" && asked.includes(NATIVE_CORE_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: nativeCoreWork(turn.text, OWNER, Date.now(), rows("node").find((n) => n.name === "Home server")?.id, { peer: rows("thread").find((r) => r.id !== t.id && r.title && r.state !== "archived")?.id, item: rows("item").find((r) => r.title && r.state === "open")?.id }), hold_ms: 300 });
      return;
    }
    // A turn of Code Mode scripts, and a long one held open at work (code-mode shots).
    if (t.origin?.kind !== "channel" && asked.includes(CODE_MODE_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: codeModeWork(turn.text, OWNER), hold_ms: 300 });
      return;
    }
    if (t.origin?.kind !== "channel" && asked.includes(CODE_MODE_LIVE_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: codeModeLive(turn.text, OWNER), hold_ms: CODE_MODE_HOLD_MS });
      return;
    }
    // A turn of file actions whose files are real, on the thread's machine (action-file-open shots).
    if (t.origin?.kind !== "channel" && asked.includes(FILE_OPEN_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: fileOpenWork(turn.text, OWNER), hold_ms: 300 });
      return;
    }
    // A turn that opened a discussion with Hive (Wave S3c's shots: its line, paired once the device reads what it started).
    if (t.origin?.kind !== "channel" && asked.includes(DISCUSSION_LINE_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: discussionLineWork(turn.text, OWNER), hold_ms: 300 });
      return;
    }
    // Words that end in code around a sub-agent whose trace keeps some times (timestamps.test.mjs).
    if (t.origin?.kind !== "channel" && asked.includes(RUN_TIMES_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: runTimesWork(turn.text, OWNER), hold_ms: 300 });
      return;
    }
    // Plumbing running at the live end, held open; and a run that grows from one action into a fold.
    if (t.origin?.kind !== "channel" && asked.includes(PLUMBING_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: plumbingAtWork(turn.text, OWNER), hold_ms: LIVE_HOLD_MS });
      return;
    }
    if (t.origin?.kind !== "channel" && asked.includes(GROWING_ASK)) {
      await put("play", { thread: t.id, turn: turn.turn, steps: growingRun(turn.text, OWNER), hold_ms: 300 });
      return;
    }
    // A long reply streamed as a model streams it: about a minute at the default 48 parts (a number in the ask names more).
    if (t.origin?.kind !== "channel" && asked.startsWith(STREAM_ASK)) {
      await put("say", { thread: t.id, turn: turn.turn, entries: longStream(turn.text, OWNER), every_ms: 60, chunk: 12 });
      return;
    }
    // A reply that ends in one long code block, at the same pace.
    if (t.origin?.kind !== "channel" && CODE_ASK.test(asked)) {
      await put("say", { thread: t.id, turn: turn.turn, entries: codeReply(turn.text, OWNER), every_ms: 60, chunk: 12 });
      return;
    }
    // A turn whose context is compacted on the way (compaction-row-shots).
    if (t.origin?.kind !== "channel" && asked.startsWith(COMPACTION_ASK)) {
      await put("say", { thread: t.id, turn: turn.turn, entries: compactionWork(turn.text, OWNER), every_ms: 40, chunk: 5 });
      return;
    }
    // A long run of work, told quickly: each action is otherwise a tenth of a second or more.
    if (t.origin?.kind !== "channel" && asked.startsWith(LONG_RUN_ASK)) {
      await put("say", { thread: t.id, turn: turn.turn, entries: longRun(turn.text, OWNER), every_ms: 1, chunk: 200 });
      return;
    }
    // One turn of many steps, told quickly (style-recalc-bench.mjs).
    if (t.origin?.kind !== "channel" && asked.startsWith(MANY_STEPS_ASK)) {
      await put("say", { thread: t.id, turn: turn.turn, entries: manySteps(turn.text, OWNER), every_ms: 1, chunk: 400 });
      return;
    }
    // Integrations (Wave B; INTEGRATIONS_UNIFIED_SPEC 8.1, 8.2): the thread calls the hub's own tools as an agent does,
    // suggesting an integration that is not connected and asking for one its place cannot use, and its turn says
    // each call under the hub's label, where the thread draws that call's card. Played once and not held open.
    if (t.origin?.kind !== "channel" && asked.startsWith(INTEGRATIONS_ASK)) {
      writeFileSync(join(DIR, "integration-turn.json"), JSON.stringify({ thread: t.id, at: Date.now() }));
      // A word after it names the integration asked for ("show me integrations gitlab"); GitHub otherwise. A second, one
      // profile of it ("show me integrations github personal"); the whole integration otherwise. What follows "because" is
      // the reason it gives, as long as it is ("show me integrations github because the fix is ready").
      const [names, why] = String(turn.text ?? "").trim().slice(INTEGRATIONS_ASK.length).split(/\sbecause\s([^]*)/i);
      const [named, profile] = names.trim().toLowerCase().split(/\s+/);
      await put("play", { thread: t.id, turn: turn.turn, steps: integrationsWork(turn.text, OWNER, await integrationCalls(t.id, named || "github", profile, why?.trim())), hold_ms: 0 });
      return;
    }
    // A new project's Project setup discussion (`project.create`): the hub's opening, as a node says it, then its Hive
    // greets the member and asks what it needs.
    if (/^Project setup started for /.test(String(turn.text ?? ""))) {
      // `PILL_DEMO_SETUP_HOLD_MS`: said whole, its turn held open that long after, for a picture of the setup running.
      const hold = Number(process.env.PILL_DEMO_SETUP_HOLD_MS) || 0;
      if (hold) await put("play", { thread: t.id, turn: turn.turn, steps: setupReply(turn.text).map((entry, i) => ({ block: `s${i}`, entry })), hold_ms: hold });
      else await put("say", { thread: t.id, turn: turn.turn, entries: setupReply(turn.text), every_ms: 70, chunk: 6 });
      return;
    }
    if (/^What happened:[\s\S]*so the project .+ was made/.test(String(turn.text ?? ""))) {
      await put("say", { thread: t.id, turn: turn.turn, entries: madeReply(turn.text), every_ms: 70, chunk: 6 });
      return;
    }
    const asksFiles = String(turn.text ?? "").trim().toLowerCase() === FILES_ASK;
    const asksTimes = String(turn.text ?? "").trim().toLowerCase() === TIMES_ASK;
    const entries = t.origin?.kind === "channel" ? (answers ? chatReply(turn.text, t.id) : chatNote(turn.text, OWNER)) : (scripted ?? (asksFiles ? filesReply(turn.text, OWNER, LAMP, paired.node) : asksTimes ? timesReply(turn.text, OWNER) : reply(turn.text, OWNER)));
    // The member's message keeps the roles, models or projects it tagged, as a node keeps them on its entry.
    const said = Array.isArray(turn.mentions) && turn.mentions.length ? entries.find((e) => e.kind === "message" && e.from?.kind === "member") : null;
    if (said) said.mentions = turn.mentions;
    if (t.origin?.kind !== "channel") await helpersOf(t, turn.mentions, entries, rows("thread"), roles);
    if (later !== null) entries.splice(1, 0, { kind: "message", from: { kind: "member", member: OWNER }, text: later });
    await put("say", { thread: t.id, turn: turn.turn, entries, every_ms: busy ? 1500 : 40, chunk: 5 });
    if (answers) void answerOnChannel(t.id);
  } catch (e) {
    // Not said after all: the next pass tries it again.
    if (claimed) saidTurns.delete(claimed);
    told.delete(t.id);
  }
}
// One pass at a time: a pass reads the threads (a process each) and starts telling each turn not told yet.
let polling = false;
async function turns() {
  if (polling) return;
  polling = true;
  try {
    const all = rows("thread");
    const roles = rows("role");
    for (const t of all) {
      if (!t.turn || told.get(t.id) === t.turn) continue;
      told.set(t.id, t.turn);
      void tell(t, roles);
    }
    for (const t of all) {
      if (!BUSY.includes(t.title) || t.turn || t.state === "running" || t.state === "queued") continue;
      const at = again.get(t.id) ?? 0;
      if (at === 0) again.set(t.id, Date.now() + 30_000);
      else if (Date.now() >= at && (again.get(`${t.id}#n`) ?? 0) < 500) {
        again.set(t.id, 0);
        again.set(`${t.id}#n`, (again.get(`${t.id}#n`) ?? 0) + 1);
        cmd("thread.send", { thread: t.id, text: "Check it again against today's numbers." }, true);
      }
    }
  } finally {
    polling = false;
  }
}
setInterval(() => void turns().catch(() => {}), 700);

/** The message that has a thread call the integration tools (`integrationsWork`), word for word at its start. */
const INTEGRATIONS_ASK = "show me integrations";

/**
 * The two integration tools, called from the thread's seat as its agent would: a suggestion it names for a
 * job nothing connected does (Better Stack), and a request for GitHub (or the integration `asked` names, or its `profile` alone) at
 * Standard, for the reason `why` gives. Asked for iMessage, the suggestion names that instead. Each is named, so its card shows when it is connected too. What each answered is kept as the hub said it.
 */
async function integrationCalls(thread, asked = "github", profile = "", why = "") {
  const call = async (tool, args) => {
    try {
      return { args, output: (await ask("tool", { thread, tool, arguments: args })).content };
    } catch (e) {
      return { args, output: String(e?.message ?? e) };
    }
  };
  const calls = {
    suggest: await call("integration_suggest", asked === "imessage" ? { task: "Text the venue the final headcount", integrations: [asked] } : { task: "Watch the checkout service's errors in Better Stack", integrations: ["better-stack"] }),
    access: await call("integration_request_access", { integration: asked, reason: why || (asked === "imessage" ? "Text the venue the final headcount" : "Open a pull request with the fix"), tier: "standard", ...(profile ? { profile } : {}) }),
  };
  // What the hub answered, for a reader of the demo's folder (a screenshot run says it): nothing secret is in it.
  writeFileSync(join(DIR, "integration-calls.json"), JSON.stringify(calls));
  return calls;
}

/** The turn that says the two calls, each under the label the hub gives its tool, with what it was given and returned. */
function integrationsWork(text, member, calls) {
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: String(text ?? "") } },
    { block: "s", wait_ms: 150, entry: { kind: "action", label: "Suggested integrations", state: "done" }, detail: { tool: "integration_suggest", input: calls.suggest.args, output: calls.suggest.output } },
    { block: "r", wait_ms: 150, entry: { kind: "action", label: "Asked for an integration", state: "done" }, detail: { tool: "integration_request_access", input: calls.access.args, output: calls.access.output } },
  ];
}

// Once a turn a contact's message began has finished, the thread answers them as a harness does: it calls its
// `channel_send` tool (`channel.send`, `to` left out: whoever wrote last), and the hub sends it on the channel.
async function answerOnChannel(thread) {
  try {
    await ask("streamed", { thread });
    await ask("tool", { thread, tool: "channel_send", arguments: { messages: [CHAT_ANSWER] } });
    console.log("channel: answered Noor");
  } catch (e) {
    console.error(`channel: the answer was not sent: ${e.message}`);
  }
}

// A long history for each long thread, told once its first turn has ended:
// ENTRIES entries at least, in turns of a message and what answered it.
const world = JSON.parse(readFileSync(seedFile, "utf8"));
async function histories() {
  const want = new Set(world.long ?? []);
  if (want.size === 0) return;
  const done = join(DIR, "long.json");
  if (existsSync(done)) return console.log("long: ready");
  const entries = reply("Check it again against today's numbers.", OWNER);
  const turnsEach = Math.ceil(ENTRIES / entries.length);
  for (let i = 0; i < 600 && want.size; i++) {
    for (const t of rows("thread")) {
      if (!want.has(t.id) || !t.last_turn || t.turn) continue;
      want.delete(t.id);
      await ask("history", { thread: t.id, entries, turns: turnsEach });
    }
    await new Promise((r) => setTimeout(r, 300));
  }
  // Told when every long thread holds them all.
  const need = turnsEach * (entries.length + 2);
  for (let i = 0; i < 1200; i++) {
    const all = rows("thread").filter((t) => (world.long ?? []).includes(t.id));
    if (all.length && all.every((t) => Number(t.last_seq ?? 0) >= need)) break;
    await new Promise((r) => setTimeout(r, 500));
  }
  // The hub reads the told turns as the node's own; the last one is left open, so it is stopped.
  for (const t of rows("thread")) if ((world.long ?? []).includes(t.id) && t.turn) cmd("thread.interrupt", { thread: t.id }, true);
  writeFileSync(done, "{}");
  console.log("long: ready");
}
void histories().catch((e) => console.error(`long: ${e.message}`));

// The rich threads' later turns, told once their first has ended, one turn at a time and each waited for; then the
// settled ones are archived. Progress is kept per thread in rich.json (`told`: turns told so far; `finished`: told
// and put away), written after every turn, so a demo stopped mid-seed picks up where it was and never tells a
// turn twice. `complete` is set only once every thread is finished.
async function richHistories() {
  if (!world.rich) return;
  const file = join(DIR, "rich.json");
  let progress = { told: {}, finished: [], complete: false };
  const resumed = existsSync(file);
  if (resumed) {
    try {
      const saved = JSON.parse(readFileSync(file, "utf8"));
      // `{}` is what an earlier demo wrote once it had told everything.
      progress = Object.keys(saved).length === 0 ? { ...progress, complete: true } : { ...progress, ...saved };
    } catch {}
  }
  // The swarms: each project's Hive starts its role threads and they take their tasks, on every start (what is there
  // is kept), so a demo seeded before the swarms has them too. Their scripts tell their turns, as the seed's threads'.
  try {
    const tool = async (thread, name, args) => JSON.parse((await ask("tool", { thread, tool: name, arguments: args })).content);
    world.rich.threads ??= {};
    const s = await swarm({ cmd, made, rows, tool, threads: world.rich.threads });
    if (s.refused.length) console.error(`rich: swarm: ${s.refused.length} refused: ${JSON.stringify(s.refused).slice(0, 1500)}`);
  } catch (e) {
    console.error(`rich: swarm: ${e.message}`);
  }
  if (progress.complete) return console.log("rich: ready");
  const save = () => writeFileSync(file, JSON.stringify(progress));
  // Written at once, so a demo stopped before any history is told still resumes as one.
  if (!resumed) save();
  const settle = new Set(world.rich.settle ?? []);
  const want = new Map(
    Object.entries(world.rich.threads ?? {}).filter(([title, id]) => ((RICH_SCRIPTS[title]?.length ?? 0) > 1 || settle.has(id)) && !progress.finished.includes(title)),
  );
  const failed = new Set();
  for (let i = 0; i < 900 && want.size; i++) {
    for (const t of rows("thread")) {
      if (want.get(t.title) !== t.id || !t.last_turn || t.turn) continue;
      want.delete(t.title);
      try {
        for (let n = Number(progress.told[t.title] ?? 0) + 1; n < (RICH_SCRIPTS[t.title]?.length ?? 0); n++) {
          await ask("history", { thread: t.id, entries: richTurn(t.title, n, null, OWNER, lookup), turns: 1 });
          progress.told[t.title] = n;
          save();
          await ask("streamed", { thread: t.id });
        }
      } catch (e) {
        failed.add(t.title);
        console.error(`rich: ${t.title}: ${e.message}`);
      }
      // The hub reads told turns as the node's own; one left open is stopped before the thread is put away.
      for (let k = 0; k < 20 && rows("thread").find((x) => x.id === t.id)?.turn; k++) {
        cmd("thread.interrupt", { thread: t.id }, true);
        await new Promise((r) => setTimeout(r, 250));
      }
      if (settle.has(t.id)) cmd("thread.archive", { thread: t.id }, true);
      if (!failed.has(t.title)) {
        progress.finished.push(t.title);
        save();
      }
    }
    await new Promise((r) => setTimeout(r, 300));
  }
  const untold = [...want.keys(), ...failed];
  if (untold.length) {
    // A thread whose first turn was open when an earlier run was stopped keeps it open (the hub does not send it to
    // the node again), so it stays here until --reset.
    console.error(`rich: ${untold.length} thread(s) not told yet, tried again on the next start (if they stay, run with --reset): ${untold.join(", ")}`);
    return;
  }
  progress.complete = true;
  save();
  console.log("rich: ready");
}
void richHistories();

// A third node in the rich and realistic workspaces, a Linux build box that stays connected and takes no turns:
// Places shows one busy (Studio server), one idle and online, and one offline (Home server).
if (world.rich || world.realistic) {
  // Its place, named for the node before it dials in, and switched off: the hub sends no work to a place that is
  // off, so the box stays online without taking turns nobody here would tell. (There is no jobs-only kind of place:
  // jobs run on the nodes, or in cloud sandboxes.)
  if (!rows("place").some((p) => p.name === "Linux build box"))
    cmd("place.add", { provider: "ssh", name: "Linux build box", kind: "node", where: "away", at_once: 4, when_full: { then: "queue" } });
  const boxPlace = rows("place").find((p) => p.name === "Linux build box");
  if (boxPlace && boxPlace.state !== "off") cmd("place.update", { place: boxPlace.id, state: "off" }, true);
  const box = pairOnce("build-node.json", "Linux build box");
  // Paired first, dialled in only once each turn being handed out has its machine: one the hub was already placing
  // knows no box to keep off, and given to it (the idlest there) would run for ever with nothing told, as with the Home
  // server above. A turn placed from here on knows its place is off.
  let placing = null;
  for (const end = Date.now() + 30_000; ; await new Promise((r) => setTimeout(r, 100))) {
    const all = rows("thread");
    // A read that failed (no rows at all) says nothing: try again.
    if (all.length) {
      const unplaced = new Set(all.filter((t) => t.state === "running" && !t.node).map((t) => t.id));
      placing = placing ? placing.filter((id) => unplaced.has(id)) : [...unplaced];
      if (!placing.length) break;
    }
    if (Date.now() > end) {
      const why = placing ? `${placing.length} turn(s) had no machine` : "no thread could be read";
      console.error(`node: ${why} 30 s after the Linux build box was paired; starting it anyway`);
      break;
    }
  }
  // stdin stays an open pipe: the stand-in node leaves the hub when its stdin closes, as the Home server does above.
  const build = spawn(NODE, ["--hub", addr("nodes.addr"), "--node", box.node, "--key", box.key, "--carries", JSON.stringify({ harnesses: [{ name: "claude-code", installed: true, version: "1" }, { name: "codex", installed: true, version: "1" }] }), "--os", "Ubuntu 24.04", "--microvm", JSON.stringify(NO_KVM)], { stdio: ["pipe", "ignore", "ignore"] });
  build.on("exit", (code, signal) => !stopping && console.error(`node: Linux build box stopped (${signal ?? code})`));
  process.on("exit", () => build.kill("SIGTERM"));
  console.log("node: Linux build box is up");
  // Muse Code, shipped and on offer. No Muse Code account is seeded: its sign-in speaks MSP to the harness on a
  // node, which the hub's gateway does not, so one going through the hub with no models could never serve a turn.
  if (!rows("harness").some((h) => h.name === "muse")) cmd("harness.add", { name: "muse", version: "1", available: true }, true);
}

// The realistic workspace's part that needs the Studio server paired (demo/realistic.mjs): the Git accounts, one
// signed in through `gh` on it and one by a token kept for a self-hosted forge, and the Telegram and WhatsApp channels
// beside iMessage, each from the fixture as iMessage is. Run on every start, keeping what is there; what it did is
// kept in seeded.json (`realistic.postNode`).
if (world.realistic) {
  // The self-hosted forge's account names its secret and none is kept: its check fails on the hub, with no network.
  const { seedRealisticPostNode, CHANNELS } = await import("./realistic.mjs");
  const installed = new Set(rows("plugin").map((p) => p.id));
  // Each plugin's folder is written (and its secrets kept) once, when it is not installed yet.
  const channels = CHANNELS.map((c) => ({ ...c, ...(installed.has(c.id) ? { install: null, secrets: channelSecrets(c.name) } : fixtureChannel({ id: c.id, name: c.name, kind: c.kind, webhook: `demo-${channelSlug(c.name)}-webhook` })) }));
  const post = seedRealisticPostNode({ cmd, rows, nodeId: paired.node, channels });
  world.realistic.postNode = post;
  saveSeeded(world);
  if (post.refused.length) console.error(`realistic: ${post.refused.length} commands refused after the node: ${JSON.stringify(post.refused).slice(0, 1500)}`);
  console.log("realistic: ready");
  // Settled once each realistic thread sent a first message has told its first turn (one gone or archived aside; the
  // threads queued on a model nothing serves are not waited on, and one only waiting for a slot is waited for): until
  // then some rows sit under Working and the folds are shorter. Polled each second, at most 10 minutes.
  void (async () => {
    const wait = new Set(world.realistic.settleWait ?? []);
    for (const end = Date.now() + 600_000; Date.now() < end; await new Promise((r) => setTimeout(r, 1000))) {
      const all = rows("thread");
      // A read that failed (no rows at all) says nothing: try again.
      if (all.length) {
        const byId = new Map(all.map((t) => [t.id, t]));
        for (const id of [...wait]) {
          const t = byId.get(id);
          if (!t || t.state === "archived" || (t.last_turn && !t.turn)) wait.delete(id);
        }
      }
      if (!wait.size) return console.log("realistic: settled");
    }
    console.error(`realistic: ${wait.size} thread(s) had not told their first turn after 10 minutes`);
  })();
}

// Noor writes on iMessage once the member's own turn in her conversation has ended: the webhook the channel's
// plugin is posted, the hub writes it to the record (`channel.received`) and her turn answers back on the channel.
async function noorWrites() {
  const hooks = () => addr("hooks.addr");
  for (let i = 0; i < 600; i++) {
    const noor = rows("contact").find((c) => c.name === "Noor");
    const t = noor && rows("thread").find((x) => x.origin?.kind === "channel" && x.origin.contact === noor.id);
    if (t?.reply_on) return;
    if (t?.last_turn && !t.turn && !(t.queued ?? []).length && hooks()) {
      const body = JSON.stringify({ type: "message", from: NOOR.address, text: NOOR.text, id: "noor-1", at: Date.now() });
      const status = await new Promise((res) => {
        const [host, port] = hooks().split(":");
        const r = httpRequest({ host, port: Number(port), path: "/hooks/iMessage", method: "POST", headers: { "content-type": "application/json", "x-secret": WEBHOOK, "content-length": Buffer.byteLength(body) } }, (a) => (a.resume(), res(a.statusCode)));
        r.on("error", () => res(0));
        r.end(body);
      });
      if (status === 200) return console.log("channel: Noor wrote");
    }
    await new Promise((r) => setTimeout(r, 300));
  }
  console.error("channel: Noor's message did not go in");
}
if (!BARE) void noorWrites();

// ----------------------------------------------------------- the server
/**
 * dist/_headers as Cloudflare Pages reads and applies it (--pages; pagesHeaders.mjs, read as
 * pill/scripts/deploy-app-pages.py reads it where that check does not refuse the file): this server stands for
 * https://app.pill.link, so a host rule is matched there. A header name Pages' Headers refuses throws, as a request
 * there fails.
 */
function pagesHeaders() {
  let text = "";
  try {
    text = readFileSync(join(DIST, "_headers"), "utf8");
  } catch {
    return () => ({});
  }
  const rules = parseHeaders(text);
  return (path) => servedHeaders(rules, "app.pill.link", path);
}

/** Where Pages redirects an `.html` file's own address (its pretty URLs): `/a.html` to `/a`, `/b/index.html` to `/b/`. */
function prettyUrl(path) {
  if (!PAGES || !path.endsWith(".html")) return null;
  const file = resolve(DIST, "." + path);
  if (!file.startsWith(DIST + sep) || !existsSync(file)) return null;
  return path.endsWith("/index.html") ? path.slice(0, -"index.html".length) : path.slice(0, -".html".length);
}
/** The stand-in live view (`/__demo/live-browser`): a shop's page on a 1280x800 stage, fitted whole with `fit=1`, the
 * agent's pointer moving while it is watched (`readOnly=true`), the member's own pointer and keys once taken over. */
const LIVE_BROWSER_PAGE = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Northwind</title><style>
html,body{margin:0;height:100%;overflow:hidden;background:#fff;color:#111827;font:16px/1.4 system-ui,-apple-system,sans-serif}
.stage{position:absolute;left:0;top:0;width:1280px;height:800px;transform-origin:0 0}
nav{display:flex;align-items:center;gap:40px;height:72px;padding:0 40px;background:#f3f4f6}
nav b{font-size:28px;margin-right:auto}nav a{color:#6b7280;text-decoration:none;font-size:20px}nav a:hover,nav a.on{color:#111827}
h1{margin:48px 40px 8px;font-size:56px}p.sub{margin:0 40px;color:#4b5563;font-size:24px}
.row{display:flex;gap:16px;align-items:center;margin:28px 40px}
.row input{width:420px;height:52px;padding:0 20px;border:2px solid #d1d5db;border-radius:26px;font:inherit;font-size:20px}
.row input:focus{outline:none;border-color:#3b6cf6}
.row button{height:52px;padding:0 32px;border:0;border-radius:26px;background:#111827;color:#fff;font:600 20px system-ui,sans-serif;cursor:pointer}
.row button:hover{background:#3b6cf6}
.grid{display:grid;grid-template-columns:repeat(4,1fr);gap:24px;margin:8px 40px}
.card{height:150px;border-radius:16px;background:#f3f4f6}.card:hover,.card.on{background:#dbe4ff}
.cursor{position:absolute;width:28px;height:28px;pointer-events:none;transition:transform 900ms cubic-bezier(.4,0,.2,1)}
</style></head><body><div class="stage" id="stage">
<nav><b>Northwind</b><a href="#" class="on">Shop</a><a href="#">Pricing</a><a href="#">Teams</a><a href="#">Support</a></nav>
<h1 id="hero">Gear for every run</h1><p class="sub">Built to last. Priced to keep.</p>
<div class="row"><input id="q" placeholder="Search products" aria-label="Search products"><button type="button" id="go">Search</button></div>
<div class="grid">${Array.from({ length: 8 }, (_, i) => `<div class="card" data-i="${i}"></div>`).join("")}</div>
<svg class="cursor" id="cursor" viewBox="0 0 24 24" aria-hidden="true"><path d="M4 2l16 10-7 1.5L9 21z" fill="#111827" stroke="#fff" stroke-width="1.5"/></svg>
</div><script>
const q = new URLSearchParams(location.search);
const watch = q.get("readOnly") === "true";
const stage = document.getElementById("stage");
const fit = () => {
  const s = q.get("fit") === "1" ? Math.min(innerWidth / 1280, innerHeight / 800) : Math.max(innerWidth / 1280, 0.25);
  stage.style.transform = "scale(" + s + ")";
  stage.style.left = Math.max(0, (innerWidth - 1280 * s) / 2) + "px";
  stage.style.top = q.get("fit") === "1" ? Math.max(0, (innerHeight - 800 * s) / 2) + "px" : "0px";
};
addEventListener("resize", fit); fit();
document.documentElement.dataset.mode = watch ? "watch" : "takeover";
const cards = [...document.querySelectorAll(".card")];
const cursor = document.getElementById("cursor");
let i = 0;
const step = () => {
  if (!watch) { cursor.style.display = "none"; return; }
  cards.forEach((c, k) => c.classList.toggle("on", k === i % cards.length));
  cursor.style.transform = "translate(" + (cards[i % cards.length].offsetLeft + 120) + "px," + (cards[i % cards.length].offsetTop + 90) + "px)";
  i++;
};
step(); setInterval(step, 1200);
document.getElementById("go").addEventListener("click", () => { document.getElementById("hero").textContent = document.getElementById("q").value || "Gear for every run"; });
</script></body></html>`;
/** The stand-in of a cloud sandbox's own viewer (`/__demo/live-desktop?os=windows|macos|linux|android&w=1280&h=800[&drive=1]`):
 * a made-up desktop (or a phone's screen) of that size, fitted whole on a clear page, the agent's pointer moving on it
 * while it is watched and the person's own once it may be driven (`drive=1`). It says nothing to the page that frames it,
 * as the real one says nothing: the app hears its `load` alone. */
const LIVE_DESKTOP_PAGE = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Desktop</title><style>
html,body{margin:0;height:100%;overflow:hidden;background:none;color:#15181f;font:16px/1.4 system-ui,-apple-system,sans-serif}
.scr{position:absolute;left:0;top:0;transform-origin:0 0;overflow:hidden;background:linear-gradient(135deg,var(--a),var(--b))}
.top{height:30px;background:rgba(255,255,255,.78)}
.win{position:absolute;left:10%;top:9%;width:80%;height:76%;border-radius:10px;background:#fff;overflow:hidden}
.win header{height:38px;padding:0 18px;background:#e8ecf3;font:500 15px/38px system-ui,sans-serif}
.win input{display:block;width:calc(100% - 48px);height:42px;margin:20px 24px;padding:0 20px;box-sizing:border-box;border:0;border-radius:21px;background:#eef0f4;font:17px system-ui,sans-serif}
.row{display:flex;justify-content:space-between;height:48px;margin:0 24px 6px;padding:0 20px;border-radius:10px;font:600 16px/48px system-ui,sans-serif}.row.on{background:#e3ebff}
.bar{position:absolute;left:0;right:0;bottom:0;height:48px;background:#e4eaf4}
.cur{position:absolute;width:22px;height:22px;pointer-events:none;transition:transform 900ms cubic-bezier(.4,0,.2,1)}
</style></head><body><div class="scr" id="scr"><div class="top"></div><div class="win"><header>Ledger</header><input id="q" placeholder="Search" aria-label="Search">
${["1042", "1043", "1044", "1045", "1046"].map((n) => `<div class="row"><span>Invoice ${n}</span><span>$640.00</span></div>`).join("")}</div><div class="bar"></div>
<svg class="cur" id="cur" viewBox="0 0 24 24" aria-hidden="true"><path d="M4 2l16 10-7 1.5L9 21z" fill="#fff" stroke="#15181f" stroke-width="1.5"/></svg></div><script>
const q = new URLSearchParams(location.search);
const w = Number(q.get("w")) || 1280, h = Number(q.get("h")) || 800, os = q.get("os");
const scr = document.getElementById("scr"), cur = document.getElementById("cur");
const tone = { windows: ["#1f4e8c", "#6fa8dc"], macos: ["#40356f", "#c98a9b"], linux: ["#2b3440", "#4f6272"], android: ["#dfe8dd", "#f4f6f3"] }[os] || ["#1f4e8c", "#6fa8dc"];
scr.style.cssText = "width:" + w + "px;height:" + h + "px;--a:" + tone[0] + ";--b:" + tone[1];
const fit = () => { const s = Math.min(innerWidth / w, innerHeight / h); scr.style.transform = "translate(" + (innerWidth - w * s) / 2 + "px," + (innerHeight - h * s) / 2 + "px) scale(" + s + ")"; };
addEventListener("resize", fit); fit();
const drive = q.get("drive") === "1";
document.documentElement.dataset.mode = drive ? "takeover" : "watch";
const rows = [...document.querySelectorAll(".row")];
let i = 0;
const step = () => {
  if (drive) { cur.style.display = "none"; return; }
  rows.forEach((r, k) => r.classList.toggle("on", k === i % rows.length));
  cur.style.transform = "translate(" + w * 0.5 + "px," + (h * 0.09 + 130 + (i % rows.length) * 54) + "px)";
  i++;
};
step(); setInterval(step, 1200);
</script></body></html>`;
/** The stand-in Run Cloud viewer (`/__demo/live-device?platform=ios|android[&device=ipad]&embed=1`): a phone's screen of
 * 390x844 (or an iPad's of 820x1180), fitted whole and centred as Run Cloud's embedded viewer letterboxes its stream, a
 * tap ripple moving on it. It speaks the viewer's `postMessage` to the page that frames it, at that page's origin alone:
 * `ios-simulator:status` (streaming, portrait) once it draws, and `run-cloud:audio-status` after each
 * `run-cloud:audio-control`. A test drives the rest from this origin (`__emit("ios-simulator:auth-error")`,
 * `__emit("ios-simulator:session-ended")`) and turns the device (`__turn("landscape_left")`), as its status then says. */
const LIVE_DEVICE_PAGE = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Simulator</title><style>
html,body{margin:0;height:100%;overflow:hidden;background:#0b0c0f;font:16px/1.4 system-ui,-apple-system,sans-serif}
.dev{position:absolute;left:0;top:0;width:390px;height:844px;transform-origin:0 0;border-radius:54px;overflow:hidden;background:#f6f7f9;color:#111318;box-shadow:0 0 0 10px #1c1d22}
.bar{display:flex;justify-content:space-between;align-items:center;height:54px;padding:0 32px;font-weight:600}
.isl{width:120px;height:34px;border-radius:17px;background:#111318}
h1{margin:12px 24px 16px;font-size:34px}
.card{height:112px;margin:0 20px 14px;border-radius:22px;background:#e6e9ef}.card.on{background:#cfdcff}
.tabs{position:absolute;left:0;right:0;bottom:0;display:flex;justify-content:space-around;height:84px;padding-top:12px;background:#fff}
.tabs i{width:28px;height:28px;border-radius:9px;background:#c9ced8}.tabs i.on{background:#3b6cf6}
.tap{position:absolute;width:44px;height:44px;margin:-22px 0 0 -22px;border-radius:50%;background:rgba(59,108,246,.35);pointer-events:none;transition:left .9s,top .9s}
</style></head><body><div class="dev" id="dev"><div class="bar"><span>9:41</span><span class="isl"></span><span>100%</span></div>
<h1 id="title">Discover</h1>${Array.from({ length: 5 }, (_, i) => `<div class="card" data-i="${i}"></div>`).join("")}
<div class="tabs"><i class="on"></i><i></i><i></i><i></i></div><div class="tap" id="tap"></div></div><script>
const q = new URLSearchParams(location.search);
const android = q.get("platform") === "android";
const ipad = q.get("device") === "ipad";
const dev = document.getElementById("dev");
if (android) { dev.style.borderRadius = "28px"; document.getElementById("title").textContent = "Today"; }
if (ipad) { dev.style.borderRadius = "36px"; dev.querySelector(".isl").style.visibility = "hidden"; document.getElementById("title").textContent = "Library"; }
let way = "portrait";
const fit = () => {
  const long = ipad ? 1180 : 844, short = ipad ? 820 : 390;
  const w = way === "portrait" ? short : long, h = way === "portrait" ? long : short;
  const s = Math.min(innerWidth / (w + 20), innerHeight / (h + 20));
  dev.style.width = w + "px";
  dev.style.height = h + "px";
  dev.style.transform = "scale(" + s + ")";
  dev.style.left = Math.max(0, (innerWidth - w * s) / 2) + "px";
  dev.style.top = Math.max(0, (innerHeight - h * s) / 2) + "px";
};
addEventListener("resize", fit); fit();
const de = document.documentElement;
de.dataset.mode = "device";
de.dataset.embed = q.get("embed") || "";
de.dataset.muted = "true";
de.dataset.params = [...q.keys()].sort().join(",");
const to = (msg) => parent !== window && parent.postMessage(msg, location.origin);
window.__emit = (type, more) => to({ type, ...(more || {}) });
window.__turn = (o) => { way = o === "portrait" ? "portrait" : "landscape"; fit(); to({ type: "ios-simulator:status", streaming: true, orientation: o }); };
addEventListener("message", (e) => {
  if (e.source !== parent || e.origin !== location.origin || !e.data || e.data.type !== "run-cloud:audio-control") return;
  de.dataset.muted = e.data.muted ? "true" : "false";
  to({ type: "run-cloud:audio-status", state: "playing", muted: !!e.data.muted, error: null });
});
const cards = [...document.querySelectorAll(".card")];
const tap = document.getElementById("tap");
let i = 0;
const step = () => {
  cards.forEach((c, k) => c.classList.toggle("on", k === i % cards.length));
  const c = cards[i % cards.length];
  tap.style.left = c.offsetLeft + 260 + "px"; tap.style.top = c.offsetTop + 56 + "px";
  i++;
};
step(); setInterval(step, 1200);
requestAnimationFrame(() => { de.dataset.streaming = "true"; to({ type: "ios-simulator:status", streaming: true, orientation: "portrait" }); });
</script></body></html>`;
const headersFor = PAGES ? pagesHeaders() : () => ({});
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".png": "image/png", ".ico": "image/x-icon", ".json": "application/json", ".webmanifest": "application/manifest+json", ".map": "application/json" };
const server = createServer(async (req, res) => {
  let path;
  try {
    path = decodeURIComponent((req.url ?? "/").split("?")[0]);
  } catch {
    return res.writeHead(400).end(); // a malformed escape (`/%zz`)
  }
  // A file's bytes by its ticket (`/files/stream/<ticket>`, the hub's `file_stream.rs`): passed to the hub as it is,
  // method, headers (`Range`) and all, as a proxy in front of a hub (`tailscale serve`) passes every path. This page's
  // address is the screen's way to the hub (`directHttpOrigin`), so the app reads its files from here. Pages passes
  // nothing on (`--pages`): there the path is the app's own page, as app.pill.link answers it.
  if (!PAGES && path.startsWith("/files/stream/")) {
    const [host, port] = CLIENTS.split(":");
    const up = httpRequest({ host, port: Number(port), method: req.method, path: req.url, headers: { ...req.headers, host: CLIENTS } }, (from) => {
      res.writeHead(from.statusCode ?? 502, from.headers);
      from.pipe(res);
    });
    up.on("error", () => (res.headersSent ? res.destroy() : res.writeHead(502).end()));
    return void req.pipe(up);
  }
  if (RESTARTABLE && path === "/__demo/restart" && req.method === "POST") {
    let body = "";
    for await (const part of req) body += part;
    const { app_version, env = {} } = JSON.parse(body || "{}");
    const more = hubSettings(env, "env");
    const at = { nodes: addr("nodes.addr"), clients: CLIENTS };
    const was = hub;
    was.removeAllListeners("exit");
    hubRestarting = true;
    await new Promise((done) => {
      was.once("exit", done);
      was.kill("SIGTERM");
    });
    await startHub(at, { ...(app_version ? { PILL_APP_VERSION: app_version } : {}), ...more });
    hubRestarting = false;
    // The Studio server lost its line with the old hub: it dials the new one.
    if (nodeOwed) {
      nodeOwed = false;
      startNode();
    }
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({ ok: true }));
  }
  // A hub update, as the hub does one (spec 19, 4.C layer 4): every screen is told `bye` with why `updating`, the
  // line closes, the hub is away while it swaps (dials refused, /healthz 503), then back serving `app_version`.
  if (RESTARTABLE && path === "/__demo/update" && req.method === "POST") {
    let body = "";
    for await (const part of req) body += part;
    const { app_version, to = "0.3.0", hold_ms = 1500 } = JSON.parse(body || "{}");
    swapping = true;
    for (const line of [...lines]) sayBye(line, "updating", `the hub is updating to ${to}`, to);
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ ok: true }));
    await new Promise((r) => setTimeout(r, hold_ms));
    const at = { nodes: addr("nodes.addr"), clients: CLIENTS };
    const was = hub;
    was.removeAllListeners("exit");
    hubRestarting = true;
    await new Promise((done) => {
      was.once("exit", done);
      was.kill("SIGTERM");
    });
    await startHub(at, app_version ? { PILL_APP_VERSION: app_version } : {});
    hubRestarting = false;
    swapping = false;
    if (nodeOwed) {
      nodeOwed = false;
      startNode();
    }
    return;
  }
  // The hub out of the screens' reach and back (`POST /__demo/hub-away {"away"}`): their lines cut and every dial refused
  // while the app's own files are still served, as a start with no network draws the app from what the device keeps.
  if (path === "/__demo/hub-away" && req.method === "POST") {
    let body = "";
    for await (const part of req) body += part;
    away = JSON.parse(body || "{}").away === true;
    if (away) for (const line of [...lines]) line.socket.destroy();
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({ ok: true, away }));
  }
  // The new hub's health, as the watchdog answers it while it swaps.
  if (path === "/healthz") {
    res.writeHead(swapping ? 503 : 200, { "content-type": "application/json", "cache-control": "no-store" });
    return res.end(JSON.stringify(swapping ? { ok: false, phase: "swapping", step: 0, total: 0, holding: true, crash_count: 0, last_exit: null } : { ok: true, phase: "healthy" }));
  }
  // What a node writes into a thread's transcript, said as it (`POST /__demo/say {"thread", "entries"}`): the tests put
  // a line's photo, or a message kept by an older node, in a thread this way. It comes in from outside the thread's
  // turns, so it joins the turn still being told there (`join`), never a turn of its own beside it whose end would end
  // the hub's; and it is answered once the node has sent it all (`wait`), so what the test does next comes after it. Sent,
  // not yet kept by the hub: a test still waits for it in the transcript. `every_ms` and `chunk`: its pace, for a test
  // that needs a reply slower than 8 characters every 20 ms. `turn`: the hub's turn it is for, by the id the node knows
  // it by (its `turn` op's, not the thread row's `trn_…`); one that has ended is not told, and that is a failure (500),
  // never a quiet `ok`. So is a `turn` that is no id (empty, or no string): never read as none given.
  if (path === "/__demo/say" && req.method === "POST") {
    const raw = await new Promise((done) => { let b = ""; req.on("data", (d) => (b += d)); req.on("end", () => done(b)); });
    try {
      // A body that is no JSON is refused as any other failure, never an unhandled rejection of the demo server.
      const body = JSON.parse(raw || "{}");
      if (body.turn !== undefined && !(typeof body.turn === "string" && body.turn.length > 0)) throw new Error(`not said: \`turn\` is no turn's id: ${JSON.stringify(body.turn)}`);
      const out = await ask("say", { thread: body.thread, turn: body.turn, entries: body.entries, every_ms: body.every_ms ?? 20, chunk: body.chunk ?? 8, join: true, wait: true });
      if (!out?.started) throw new Error(`not said: the turn ${body.turn} is not open in ${body.thread}`);
      res.writeHead(200, { "content-type": "application/json" });
      return res.end(JSON.stringify({ ok: true }));
    } catch (e) {
      res.writeHead(500, { "content-type": "application/json" });
      return res.end(JSON.stringify({ ok: false, error: String(e?.message ?? e) }));
    }
  }
  // A thread holding the Studio server's desktop, as computer use says it (`POST /__demo/cua-hold {"thread", "png_base64"
  // | "jpeg_base64", "width", "height", "every_ms"}`; no `thread`: it lets go). Only with PILL_STAND_IN_CUA=1 in the
  // demo's environment, which the stand-in node inherits: the tests of the computer use preview put a live hold this way.
  if (path === "/__demo/cua-hold" && req.method === "POST") {
    const raw = await new Promise((done) => { let b = ""; req.on("data", (d) => (b += d)); req.on("end", () => done(b)); });
    try {
      const body = JSON.parse(raw || "{}");
      const { thread, png_base64, jpeg_base64, width, height, every_ms } = body;
      const out = await ask("cua_hold", { thread, png_base64, jpeg_base64, width, height, every_ms });
      res.writeHead(200, { "content-type": "application/json" });
      return res.end(JSON.stringify({ ok: true, out }));
    } catch (e) {
      res.writeHead(500, { "content-type": "application/json" });
      return res.end(JSON.stringify({ ok: false, error: String(e?.message ?? e) }));
    }
  }
  // What a person did on the desktop they took over (`POST /__demo/cua-inputs`), in order, as the machine was told it.
  if (path === "/__demo/cua-inputs" && req.method === "POST") {
    try {
      const out = await ask("cua_inputs", {});
      res.writeHead(200, { "content-type": "application/json" });
      return res.end(JSON.stringify({ ok: true, ...out }));
    } catch (e) {
      res.writeHead(500, { "content-type": "application/json" });
      return res.end(JSON.stringify({ ok: false, error: String(e?.message ?? e) }));
    }
  }
  // One of a thread's tools called as its harness would (`POST /__demo/tool {"thread", "tool", "arguments"}`): the hub's
  // answer, or its refusal. How a shot spends a secret lease for real (`job_start`'s `secret_leases`).
  if (path === "/__demo/tool" && req.method === "POST") {
    const raw = await new Promise((done) => { let b = ""; req.on("data", (d) => (b += d)); req.on("end", () => done(b)); });
    try {
      const body = JSON.parse(raw || "{}");
      const out = await ask("tool", { thread: body.thread, tool: body.tool, arguments: body.arguments ?? {} });
      res.writeHead(200, { "content-type": "application/json" });
      return res.end(JSON.stringify({ ok: true, out }));
    } catch (e) {
      res.writeHead(500, { "content-type": "application/json" });
      return res.end(JSON.stringify({ ok: false, error: String(e?.message ?? e) }));
    }
  }
  // A cloud browser's live view as a test harness frames it (`GET /__demo/live-browser?site=…&readOnly=…&ui=…&fit=…`):
  // a stand-in for Browser Use's own viewer, which the harness cannot reach, served on this origin so the app's real
  // frame draws it (`SessionFixture.embedUrls`, `demo/sessionFixtures.ts`). The app's own `liveEmbedUrl` never takes it.
  if (path === "/__demo/live-browser" && req.method === "GET") {
    res.writeHead(200, { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" });
    return res.end(LIVE_BROWSER_PAGE);
  }
  // A Run Cloud simulator's live stream as a test harness frames it (`GET /__demo/live-device?platform=…&embed=1`): a
  // stand-in for Run Cloud's signed viewer, served on this origin, speaking its `postMessage` to the page that frames it.
  if (path === "/__demo/live-device" && req.method === "GET") {
    res.writeHead(200, { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" });
    return res.end(LIVE_DEVICE_PAGE);
  }
  // A cloud sandbox's screen as a test harness frames it (`GET /__demo/live-desktop?os=…`): a stand-in for its provider's
  // own viewer, served on this origin.
  if (path === "/__demo/live-desktop" && req.method === "GET") {
    res.writeHead(200, { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" });
    return res.end(LIVE_DESKTOP_PAGE);
  }
  if (path === "/__demo/usage-tick" && req.method === "POST") {
    await usageTick();
    res.writeHead(200, { "content-type": "application/json" });
    return res.end(JSON.stringify({ ok: true }));
  }
  if (path === "/pill.json") {
    // Gated, only localhost gives the hub, to a page opened from anywhere.
    if (GATE && !String(req.headers.host ?? "").startsWith("localhost:")) {
      if (!PAGES) return res.writeHead(404).end();
      res.writeHead(200, { "content-type": "text/html", ...headersFor(path) });
      return res.end(await readFile(join(DIST, "index.html")));
    }
    res.writeHead(200, { "content-type": "application/json", "cache-control": "no-store", ...(GATE ? { "access-control-allow-origin": "*" } : {}) });
    if (!device) return res.writeHead(404).end();
    return res.end(JSON.stringify({ url: "/feed", token: device.token }));
  }
  // What's New: an empty feed of the track the workspace follows (the hub's own word for it), the same every run: no
  // releases, whatever the hub fetched from releases.pill.dev, and no running release named, so nothing opens or is
  // marked seen on load and the tests drive that themselves. Read from any origin, as a hub's is. Not under --pages:
  // the static host has no feed of its own.
  if (path === "/whats-new.json" && !PAGES && (req.method === "GET" || req.method === "HEAD")) {
    const [host, port] = CLIENTS.split(":");
    const feed = await new Promise((done) => {
      const ask = httpRequest({ host, port: Number(port), path: "/whats-new.json", method: "GET" }, (a) => {
        let body = "";
        a.setEncoding("utf8");
        a.on("data", (part) => (body += part));
        a.on("end", () => done(a.statusCode === 200 ? body : null));
        a.on("error", () => done(null));
        a.on("close", () => done(null));
      });
      ask.setTimeout(5_000, () => ask.destroy());
      ask.on("error", () => done(null));
      ask.end();
    });
    let channel = null;
    try {
      channel = feed === null ? null : JSON.parse(feed).channel;
    } catch {
      channel = null;
    }
    if (typeof channel !== "string") return res.writeHead(502, { "cache-control": "no-store" }).end();
    res.writeHead(200, { "content-type": "application/json", "cache-control": "no-store", "access-control-allow-origin": "*" });
    return res.end(req.method === "HEAD" ? undefined : JSON.stringify({ schema: 1, channel, current_version: "", releases: [] }));
  }
  const pretty = prettyUrl(path);
  if (pretty !== null) {
    const query = (req.url ?? "").includes("?") ? (req.url ?? "").slice((req.url ?? "").indexOf("?")) : "";
    return res.writeHead(308, { location: pretty + query, ...headersFor(path) }).end();
  }
  let file = resolve(DIST, "." + path);
  if (file !== DIST && !file.startsWith(DIST + sep)) return res.writeHead(403).end();
  // Pages serves `/a` from `a.html` (the address `/a.html` redirects to).
  if (PAGES && path !== "/" && !extname(path) && existsSync(`${file}.html`)) file = `${file}.html`;
  else if (path === "/" || !extname(path)) file = join(DIST, "index.html");
  try {
    const body = await readFile(file);
    // As the hub answers (pill-hub, front.rs): hashed files kept for good, every other one never stored.
    const immutable = path.startsWith("/assets/");
    const cache = immutable ? { "cache-control": "public, max-age=31536000, immutable" } : { "cache-control": "no-store, no-cache, must-revalidate", pragma: "no-cache" };
    res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream", ...cache, ...headersFor(path) });
    res.end(body);
  } catch {
    if (!PAGES) return res.writeHead(404).end();
    // Pages has no 404 for a single-page app: any path it holds no file for is the app's index.html, a chunk of an
    // earlier build's included.
    res.writeHead(200, { "content-type": "text/html", ...headersFor(path) });
    res.end(await readFile(join(DIST, "index.html")));
  }
});
// The feed: the WebSocket upgrade is passed through to the hub as it is. While the hub swaps, nothing answers.
/** The screens' lines through here, so an update can say goodbye on each (`/__demo/update`). */
const lines = new Set();
let swapping = false;
/** The hub is out of the screens' reach (`/__demo/hub-away`). */
let away = false;
/**
 * The hub's goodbye on a line, as the hub writes one: its own line to the hub cut first, so nothing of the hub's is
 * mid-frame, then a binary frame (the frames' version, no flags, the JSON) and a close, unmasked as a server's are.
 */
function sayBye(line, why, reason, to) {
  lines.delete(line);
  line.up.unpipe(line.socket);
  line.socket.unpipe(line.up);
  line.up.destroy();
  const frame = (op, payload) => {
    const n = payload.length;
    const head = n < 126 ? Buffer.from([0x80 | op, n]) : Buffer.from([0x80 | op, 126, n >> 8, n & 0xff]);
    return Buffer.concat([head, payload]);
  };
  const json = Buffer.from(JSON.stringify({ t: "bye", why, reason, ...(to ? { to } : {}) }));
  line.socket.write(frame(0x2, Buffer.concat([Buffer.from([1, 0]), json])));
  line.socket.write(frame(0x8, Buffer.from([0x03, 0xe9])));
  setTimeout(() => line.socket.destroy(), 50);
}
server.on("upgrade", (req, socket, head) => {
  if (!req.url?.startsWith("/feed")) return socket.destroy();
  if (swapping || away) return socket.destroy();
  const [host, port] = CLIENTS.split(":");
  const up = connect(Number(port), host, () => {
    const lines = [`GET / HTTP/1.1`];
    for (let i = 0; i < req.rawHeaders.length; i += 2) {
      const k = req.rawHeaders[i];
      lines.push(`${k}: ${k.toLowerCase() === "host" ? CLIENTS : req.rawHeaders[i + 1]}`);
    }
    up.write(lines.join("\r\n") + "\r\n\r\n");
    if (head?.length) up.write(head);
    up.pipe(socket);
    socket.pipe(up);
  });
  const line = { socket, up };
  lines.add(line);
  const end = () => {
    lines.delete(line);
    up.destroy();
    socket.destroy();
  };
  socket.on("close", () => lines.delete(line));
  up.on("error", end);
  socket.on("error", end);
});
if (CONTAINER) console.log("container: ready");
else server.listen(PORT, "127.0.0.1", () => console.log(`app: http://127.0.0.1:${server.address().port}/`));

process.on("uncaughtException", (e) => {
  console.error(e);
  stop();
});
