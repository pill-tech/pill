// Lane 1: clean-room setup, every run. A brand-new empty folder each time:
//
//   A. bundled start: `pill-hub run` starting its own local `pill-node`
//      (PILL_HUB_LOCAL_NODE), both up and shown apart (the hub's status vs
//      `get nodes`.local). Skipped when the build has no pill-node.
//   B. explicit start: hub + a paired stand-in node, then the first-use path:
//      health, device pairing and its token, first project, first thread,
//      first live turn reaching the transcript.
//   C. hub mobility (Slice D): a second node attached, the default node
//      switched, the local node stopped, threads going to the remote node.
//      Reports skipped_pending_slice_d until the hub has the commands.

import { existsSync } from "node:fs";
import { join } from "node:path";
import { probeHub, pendingStatus } from "../lib/capabilities.mjs";
import { locateBinaries, missingBinariesHint, startHub, startStandInNode, waitNodeOnline } from "../lib/hub.mjs";
import { sleep } from "../lib/proc.mjs";
import { MOCK, createProject, createThread, seedMinimal, sendAndAwaitTurn } from "../lib/workspace.mjs";

export const id = 1;
export const name = "Clean-room setup & connection";

export function plan(ctx, lane) {
  lane.plan("binaries", "pill-hub, pill-node, stand_in_node under --bin-dir");
  lane.plan("bundled-start", "empty hub folder; pill-hub run starts its local pill-node; both up and listed apart");
  lane.plan("explicit-start", "empty hub folder; pill-hub run + paired stand-in node");
  lane.plan("health", "get status, get nodes: one node online");
  lane.plan("device-pairing", "harness, model and account set up first; pill-hub device; listed in get devices; token never stored; the local key adds no harness after it");
  lane.plan("first-project-thread-turn", "project.create, thread.create, thread.send; turn pieces reach the transcript");
  lane.plan("hub-mobility", "Slice D: second node, switch default node, stop local node (capability-gated)");
}

export async function run(ctx, lane) {
  const bins = ctx.bins ?? locateBinaries(ctx.plan.binDir ?? undefined);
  const hint = missingBinariesHint(bins);
  if (hint) {
    lane.fail("binaries", hint);
    return;
  }
  lane.pass("binaries", `hub ${bins.hub}${bins.node ? `, node ${bins.node}` : ""}${bins.standIn ? `, stand-in ${bins.standIn}` : ""}`);

  // ---------------------------------------------------------------- A. bundled
  if (bins.node) {
    const data = ctx.sandbox.dir("lane1-bundled", "hub");
    let hub = null;
    await lane.check("bundled-start", async () => {
      const t0 = Date.now();
      hub = await startHub(ctx.sandbox, { bins, data, bundledNode: true });
      if (!existsSync(join(data, "owner"))) throw new Error("init made no owner");
      // The local node dials the hub over its local socket; give it time to start its engine.
      const end = Date.now() + 90_000;
      let local = null;
      let nodes = null;
      while (Date.now() < end) {
        nodes = await hub.get("nodes");
        local = nodes?.result?.local ?? null;
        const list = nodes?.result?.nodes ?? [];
        if (local && list.some((n) => n.connected)) break;
        await sleep(500);
      }
      const list = nodes?.result?.nodes ?? [];
      lane.metric("bundledReadyMs", Date.now() - t0);
      if (!local) throw new Error(`the hub reports no local node: ${JSON.stringify(nodes).slice(0, 500)}`);
      if (!list.some((n) => n.connected)) throw new Error(`the local node never connected: ${JSON.stringify(nodes).slice(0, 500)}`);
      const status = await hub.get("status");
      return { detail: `hub up (rev ${status?.result?.revision}), local node connected (${list.filter((n) => n.connected).length} online)`, data: { local } };
    });
    if (hub) await hub.stop();
  } else {
    lane.skip("bundled-start", "skipped_no_pill_node_build", "pill-node is not in --bin-dir; the explicit start below covers the hub");
  }

  // ---------------------------------------------------------------- B. explicit
  let hub = null;
  let node = null;
  try {
    const ok = await lane.check("explicit-start", async () => {
      if (!bins.standIn) throw new Error("stand_in_node is not built (cargo build --release -p pill-sync --example stand_in_node)");
      const t0 = Date.now();
      hub = await startHub(ctx.sandbox, { bins, data: ctx.sandbox.hubData, bundledNode: false, extraEnv: { PILL_HUB_HARNESSES: "off" } });
      lane.metric("hubInitMs", hub.timings.initMs);
      lane.metric("hubReadyMs", hub.timings.readyMs);
      node = await startStandInNode(hub, { carries: MOCK.carries, auto: "6:15" });
      await waitNodeOnline(hub, node.id, 30_000);
      lane.metric("coldStartMs", Date.now() - t0);
      return `empty folder → hub + node online in ${Date.now() - t0} ms`;
    });
    if (ok.status !== "pass") return;
    ctx.capabilities = (await probeHub(hub)).caps;

    await lane.check("health", async () => {
      const status = await hub.get("status");
      if (!status.ok) throw new Error(JSON.stringify(status));
      const nodes = await hub.get("nodes");
      const list = nodes?.result?.nodes ?? [];
      const online = list.filter((n) => n.connected);
      if (online.length !== 1) throw new Error(`want 1 node online, have ${online.length}`);
      if (!status.result.clients_address) throw new Error("no client feed address");
      return { detail: `revision ${status.result.revision}, clients at ${status.result.clients_address}, ${online.length} node online`, data: { revision: status.result.revision } };
    });

    await lane.check("device-pairing", async () => {
      // What a person sets up on the hub's own machine before any device is paired: from then on adding a harness,
      // a model or an account is a signed-in device's to do, and the machine's local key is refused it.
      const seeded = await seedMinimal(hub);
      const refused = Object.entries(seeded).filter(([, v]) => !v.ok);
      if (refused.length) throw new Error(`seed refused: ${JSON.stringify(refused).slice(0, 600)}`);
      const d = await hub.device("E2E browser");
      if (!d.ok || !d.device || !d.token) throw new Error(`device pairing: ${JSON.stringify({ ok: d.ok, error: d.error })}`);
      if (!/^[0-9a-f]{64}$/.test(d.token)) throw new Error("the device token is not 32 random bytes in hex");
      const devices = await hub.get("devices");
      const text = JSON.stringify(devices);
      if (!text.includes(d.device)) throw new Error("the paired device is not listed");
      if (text.includes(d.token)) throw new Error("the hub shows the device's token itself, not its digest");
      ctx.device = { id: d.device };
      const late = await hub.cmd("harness.add", { name: "E2E after pairing", version: "1" });
      if (late.ok || late.rejected?.why !== "not_allowed") throw new Error(`with a device paired, the local key still adds a harness: ${JSON.stringify(late).slice(0, 400)}`);
      return `device ${d.device} paired; the hub keeps only its digest, and its local key adds no harness any more`;
    });

    await lane.check("first-project-thread-turn", async () => {
      const project = await createProject(hub, "First project");
      const thread = await createThread(hub, project, "First thread");
      const turn = await sendAndAwaitTurn(hub, thread, "Say hello in one sentence.", 60_000);
      lane.metric("firstTurnMs", turn.ms);
      ctx.firstProject = project;
      ctx.firstThread = thread;
      return `project ${project}, thread ${thread}: ${turn.entries} pieces in ${turn.ms} ms`;
    });

    // ------------------------------------------------------------ C. mobility
    const cap = ctx.capabilities?.mobility;
    if (!cap?.present) {
      lane.skip("hub-mobility", pendingStatus(cap ?? { slice: "d" }), `waiting for Slice D commands: ${(cap?.missing ?? []).join(", ")}`);
    } else {
      await lane.check("hub-mobility", () => mobility(ctx, hub, lane));
    }
  } finally {
    if (node) await node.stop();
    if (hub) await hub.stop();
  }
}

/** Slice D: runs once the hub has a default-node switch and a node stop. */
async function mobility(ctx, hub, lane) {
  const names = new Set((await hub.commandList()) ?? []);
  const pick = (...xs) => xs.find((x) => names.has(x));
  const second = await startStandInNode(hub, { name: "E2E remote node", carries: MOCK.carries, auto: "4:15" });
  try {
    await waitNodeOnline(hub, second.id, 30_000);
    const setDefault = pick("node.set_default", "workspace.set_default_node", "workspace.default_node");
    const r1 = await hub.cmd(setDefault, { node: second.id });
    if (!r1.ok) throw new Error(`${setDefault}: ${JSON.stringify(r1).slice(0, 400)}`);
    const stopCmd = pick("node.stop", "node.pause", "node.turn_off", "node.disable", "hub.local_node_stop", "workspace.local_node");
    const nodes = (await hub.get("nodes"))?.result?.nodes ?? [];
    const first = nodes.find((n) => n.id !== second.id && n.connected);
    if (first) {
      const r2 = await hub.cmd(stopCmd, { node: first.id });
      if (!r2.ok) throw new Error(`${stopCmd}: ${JSON.stringify(r2).slice(0, 400)}`);
    }
    const project = ctx.firstProject ?? (await createProject(hub, "Mobility"));
    const thread = await createThread(hub, project, "After the move");
    const turn = await sendAndAwaitTurn(hub, thread, "Still there?", 60_000);
    lane.metric("mobilityTurnMs", turn.ms);
    return `default node → ${second.id} (${setDefault}), first node stopped (${stopCmd}); a new turn ran in ${turn.ms} ms`;
  } finally {
    await second.stop();
  }
}
