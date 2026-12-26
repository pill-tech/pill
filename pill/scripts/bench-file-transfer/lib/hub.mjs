// A throwaway pill-hub for one benchmark run: a fresh workspace in a temp folder (so a fresh master key and a fresh
// Ed25519 relay identity), its feed and node ports on 127.0.0.1:0, no gateway, no harnesses, no node, no tailnet, no
// release checks, and HOME / XDG folders of its own so nothing of the machine's own Pill is read or written. Stopped
// and its folder removed on `stop()`. Modelled on pill/client/sync/test/real.ts.

import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

/** The environment without anything of pill's (`PILL_*`), with `extra` on top. */
function clean(extra = {}) {
  const env = {};
  for (const [k, v] of Object.entries(process.env)) if (!k.startsWith("PILL_")) env[k] = v;
  return { ...env, ...extra };
}

async function until(test, ms, what) {
  const end = Date.now() + ms;
  for (;;) {
    if (await test()) return;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await new Promise((r) => setTimeout(r, 50));
  }
}

export class EphemeralHub {
  /** Starts a hub from the binary at `bin`. */
  static async start(bin, { keep = false } = {}) {
    const dir = mkdtempSync(join(tmpdir(), "pill-bench-hub-"));
    const home = join(dir, "home");
    mkdirSync(home, { recursive: true });
    const isolated = {
      HOME: home,
      XDG_CONFIG_HOME: join(home, ".config"),
      XDG_DATA_HOME: join(home, ".local/share"),
      XDG_CACHE_HOME: join(home, ".cache"),
      XDG_STATE_HOME: join(home, ".local/state"),
    };
    const data = join(dir, "hub");
    const made = JSON.parse(execFileSync(bin, ["init", "--workspace", "Bench workspace", "--owner", "Bench owner", "--timezone=UTC", "--data", data], { env: clean(isolated) }).toString());
    if (!made.owner) throw new Error(`pill-hub init: ${JSON.stringify(made)}`);
    const child = spawn(bin, ["run"], {
      env: clean({
        ...isolated,
        PILL_HUB_DATA: data,
        PILL_HUB_NODES: "127.0.0.1:0",
        PILL_HUB_GATEWAY: "off",
        PILL_HUB_HARNESSES: "off",
        // Else the hub starts a pill-node found beside it: CPU noise, and no transfer here uses a node.
        PILL_HUB_LOCAL_NODE: "off",
        PILL_HUB_CLIENTS: "127.0.0.1:0",
        PILL_HUB_TAILSCALE_URL: "off",
        PILL_HUB_RELEASE_CHECK_MS: "0",
        // The bench pairs several devices and points the hub at its relays from the command line, which a hub with a
        // device paired otherwise refuses (crates/hub/src/socket.rs). For demos and tests alone: no real hub sets it.
        PILL_HUB_DEMO_SEATS: "1",
        // A throwaway hub's node: no launchd coalition workers in the person's gui domain, no macOS privacy probes (sandboxd).
        PILL_MACOS_COALITION_POOL: "0",
        PILL_OS_PERMISSIONS_PROBE: "0",
      }),
      stdio: ["ignore", "ignore", "pipe"],
    });
    let log = "";
    child.stderr.on("data", (d) => {
      log += String(d);
      if (log.length > 200_000) log = log.slice(-100_000);
    });
    const read = (name) => (existsSync(join(data, name)) ? readFileSync(join(data, name), "utf8").trim() : "");
    try {
      await until(() => read("clients.addr").length > 0 && existsSync(join(data, "hub.sock")), 60_000, "the hub listening");
    } catch (e) {
      child.kill("SIGKILL");
      throw new Error(`${e.message}\n${log.slice(-3000)}`);
    }
    const hub = new EphemeralHub(bin, dir, data, child, read("clients.addr"), isolated, keep);
    hub.logTail = () => log.slice(-4000);
    return hub;
  }

  constructor(bin, dir, data, child, clientsAddr, env, keep) {
    this.bin = bin;
    this.dir = dir;
    this.data = data;
    this.child = child;
    /** `127.0.0.1:<port>`: the feed (`/`), `/e2e` and `/files/stream/…`. */
    this.clientsAddr = clientsAddr;
    this.env = env;
    this.keep = keep;
  }

  get feedUrl() {
    return `ws://${this.clientsAddr}/`;
  }

  cli(args) {
    return JSON.parse(execFileSync(this.bin, [...args, "--data", this.data], { env: clean(this.env), maxBuffer: 64 << 20 }).toString());
  }

  cmd(name, args) {
    const answer = this.cli(["cmd", name, JSON.stringify(args)]);
    if (answer.ok !== true) throw new Error(`${name}: ${JSON.stringify(answer)}`);
    return answer;
  }

  /** A newly paired device: `{ device, token }`. */
  device(name) {
    const paired = this.cli(["device", name]);
    if (paired.ok !== true) throw new Error(`pill-hub device: ${JSON.stringify(paired)}`);
    return { device: paired.device, token: paired.token };
  }

  /** Dial a relay (`url`) or none (`null`). */
  relay(url) {
    if (url) this.cmd("workspace.set_connection", { relay_url: url, relay: true });
    else this.cmd("workspace.set_connection", { relay: false });
  }

  async stop() {
    if (this.child.exitCode === null) {
      const ended = new Promise((r) => this.child.once("exit", r));
      this.child.kill("SIGTERM");
      const t = setTimeout(() => this.child.kill("SIGKILL"), 5000);
      await ended;
      clearTimeout(t);
    }
    if (!this.keep) rmSync(this.dir, { recursive: true, force: true });
  }
}
