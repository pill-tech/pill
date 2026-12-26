// The real hub (`pill-hub`) and a stand-in node
// (`pill/crates/sync/examples/stand_in_node.rs`) as processes the tests and
// the measurements start: the client dials the hub's own feed, and the node
// feeds a thread's turn through the hub as a real node would.

import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import type { ChildProcess, ChildProcessWithoutNullStreams } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";

import type { Row } from "../src/frames.js";
import { PILL, until } from "./hub.js";

export const HUB = resolve(PILL, "target/release/pill-hub");
export const NODE = resolve(PILL, "target/release/examples/stand_in_node");

/** The environment without anything of pill's, so only what is named here counts. */
function clean(extra: Record<string, string> = {}): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {};
  for (const [name, value] of Object.entries(process.env)) if (!name.startsWith("PILL_")) env[name] = value;
  return { ...env, ...extra };
}

export class RealHub {
  private constructor(
    readonly data: string,
    private child: ChildProcess,
    readonly url: string,
    readonly nodes: string,
  ) {}

  /** A new workspace in `dir`, and the hub running over it with its feed to clients on. */
  static async start(dir: string, env: Record<string, string> = {}): Promise<RealHub> {
    const data = join(dir, "hub");
    const made = JSON.parse(
      execFileSync(HUB, ["init", "--workspace", "A workspace", "--owner", "Its owner", "--timezone=UTC", "--data", data], { env: clean() }).toString(),
    );
    assert.ok(made.owner, JSON.stringify(made));
    const child = spawn(HUB, ["run"], {
      env: clean({
        PILL_HUB_DATA: data,
        PILL_HUB_NODES: "127.0.0.1:0",
        PILL_HUB_GATEWAY: "off",
        PILL_HUB_HARNESSES: "off",
        PILL_HUB_LOCAL_NODE: "off",
        PILL_HUB_CLIENTS: "127.0.0.1:0",
        // Never asks releases.pill.dev for a release.
        PILL_HUB_RELEASE_CHECK_MS: "0",
        // Several devices paired from the command line, which a hub otherwise takes for the first alone
        // (crates/hub/src/socket.rs). For demos and tests: no real hub sets it.
        PILL_HUB_DEMO_SEATS: "1",
        ...env,
      }),
      stdio: ["ignore", "ignore", "pipe"],
    });
    let log = "";
    child.stderr!.on("data", (d) => (log += String(d)));
    const file = (name: string) => join(data, name);
    const read = (name: string) => (existsSync(file(name)) ? readFileSync(file(name), "utf8").trim() : "");
    try {
      // The command socket too: the hub writes its addresses before it takes commands.
      await until(() => read("clients.addr").length > 0 && read("nodes.addr").length > 0 && existsSync(join(data, "hub.sock")), 30_000, "the hub listening");
    } catch (e) {
      child.kill("SIGKILL");
      throw new Error(`${(e as Error).message}\n${log.slice(-3000)}`);
    }
    return new RealHub(data, child, `ws://${read("clients.addr")}/`, read("nodes.addr"));
  }

  /** The hub's own program, as a person at a terminal runs it. */
  cli(args: string[]): any {
    return JSON.parse(execFileSync(HUB, [...args, "--data", this.data], { env: clean(), maxBuffer: 1 << 28 }).toString());
  }

  /** A command of the record, as the owner at the terminal. Throws if refused. */
  cmd(name: string, args: unknown): any {
    const answer = this.cli(["cmd", name, JSON.stringify(args)]);
    assert.equal(answer.ok, true, `${name}: ${JSON.stringify(answer)}`);
    return answer;
  }

  /** Every row of a kind, page by page. */
  rows(kind: string): Row[] {
    const all: Row[] = [];
    for (let after: string | null = null; ; ) {
      const answer: any = this.cli(["get", "rows", JSON.stringify({ kind, limit: 5000, ...(after !== null ? { after } : {}) })]);
      assert.equal(answer.ok, true, JSON.stringify(answer));
      for (const r of answer.result as Array<{ kind: string; row: Row }>) all.push(r.row);
      if (!answer.has_more) return all;
      after = answer.next_after as string;
    }
  }

  /** A device paired by the hub's program: its id and the token it shows. */
  device(name: string): { device: string; token: string } {
    const paired = this.cli(["device", name]);
    assert.equal(paired.ok, true, JSON.stringify(paired));
    return { device: paired.device, token: paired.token };
  }

  async stop(): Promise<void> {
    if (this.child.exitCode !== null) return;
    const ended = new Promise((r) => this.child.on("exit", r));
    this.child.kill("SIGTERM");
    const timer = setTimeout(() => this.child.kill("SIGKILL"), 5_000);
    await ended;
    clearTimeout(timer);
  }
}

/** A node that is not one: paired with the hub, it takes the turns the hub starts and streams what it is told. */
export class StandInNode {
  private waiting = new Map<number, { resolve: (v: any) => void; reject: (e: Error) => void }>();
  private n = 0;
  private constructor(private child: ChildProcessWithoutNullStreams) {}

  static start(hub: RealHub, name = "A machine"): Promise<StandInNode> {
    const paired = hub.cli(["pair", name]);
    assert.equal(paired.ok, true, JSON.stringify(paired));
    const child = spawn(NODE, ["--hub", hub.nodes, "--node", paired.node, "--key", paired.key], { stdio: ["pipe", "pipe", "pipe"] });
    child.stderr.on("data", (d) => process.stderr.write(`[node] ${d}`));
    const lines = createInterface({ input: child.stdout });
    return new Promise((resolveStart, rejectStart) => {
      let node: StandInNode | null = null;
      child.on("exit", (code) => {
        if (!node) rejectStart(new Error(`the stand-in node stopped: ${code}`));
        for (const w of node?.waiting.values() ?? []) w.reject(new Error("the stand-in node stopped"));
      });
      lines.on("line", (line) => {
        const message = JSON.parse(line) as any;
        if (message.ready) {
          node = new StandInNode(child);
          resolveStart(node);
          return;
        }
        const w = node?.waiting.get(message.id);
        if (!w) return;
        node!.waiting.delete(message.id);
        if (message.error !== undefined) w.reject(new Error(message.error));
        else w.resolve(message.ok);
      });
    });
  }

  ask(op: string, args: Record<string, unknown> = {}): Promise<any> {
    const id = ++this.n;
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve, reject });
      this.child.stdin.write(JSON.stringify({ id, op, ...args }) + "\n");
    });
  }

  async stop(): Promise<void> {
    if (this.child.exitCode !== null) return;
    const ended = new Promise((r) => this.child.on("exit", r));
    this.child.kill("SIGTERM");
    await ended;
  }
}
