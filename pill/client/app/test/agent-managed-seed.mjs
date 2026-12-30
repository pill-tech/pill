// Agent-Managed servers in a test's hub, made as an agent and the member make them: asked by a thread's seat
// (`agent_node.attach`, outbound join; PILL_HUB_DEMO_SEATS=1, which demo/run.mjs sets), the member's yes, then a stand-in
// node joining with the one-use token that gave. For amn3-visual-qa.mjs and exec-location-fit.test.mjs.
// Needs the release `pill-hub` and stand-in node.

import { execFileSync, spawn } from "node:child_process";
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HUB } from "./deliverables-seed.mjs";

const NODE = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/examples/stand_in_node");
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** A command as the member, or as a thread's seat. Its answer, or `{ ok: false, said }`. */
export function cmd(hub, name, args, thread) {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 30_000 }).toString());
  } catch (e) {
    const said = `${e.stdout ?? ""}${e.stderr ?? ""}`;
    try {
      return { ok: false, said, ...JSON.parse(String(e.stdout || "{}")) };
    } catch {
      return { ok: false, said };
    }
  }
}
export const outputOf = (o) => o?.result?.output ?? o?.output ?? null;
export const idIn = (v, prefix) => J(v).match(new RegExp(`"(${prefix}_[0-9A-HJKMNP-TV-Z]{26})"`))?.[1] ?? null;
export const rows = (hub, kind) => {
  const o = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub], { timeout: 20_000, maxBuffer: 64 * 1024 * 1024 }).toString());
  return (Array.isArray(o) ? o : (o?.result ?? [])).map((r) => r?.row ?? r);
};
const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const newNodeId = () => `nod_01JD${Array.from({ length: 22 }, () => CROCKFORD[Math.floor(Math.random() * 32)]).join("")}`;

/**
 * One server attached as an agent attaches it: asked by the thread, answered yes by the member, then joined by a
 * stand-in node with the token. Its node id, once its row says it is Agent-Managed. The stand-in goes in `kids`, for the
 * caller to stop; what it is asked (`op`, stand_in_node.rs) goes to its standard input, a JSON object a line.
 */
export async function attach(app, kids, thread, a) {
  const asked = cmd(app.hub, "agent_node.attach", { integration_id: a.integration, profile: "work", label: a.label, purpose: a.purpose, transport: "outbound_join", host_display: a.host, external_id: a.external, persistent: a.persistent }, thread);
  const ask = outputOf(asked)?.ask;
  let token = outputOf(asked)?.token ?? null;
  if (!token && ask?.id) {
    const part = ask.parts?.[0]?.id;
    const yes = cmd(app.hub, "ask.answer", { ask: ask.id, part, value: { kind: "yes" } });
    token = outputOf(yes)?.token ?? null;
    if (!token) throw new Error(`${a.label}: no token on yes: ${J(yes).slice(0, 600)}`);
  }
  if (!token) throw new Error(`${a.label}: not attached: ${J(asked).slice(0, 800)}`);
  const id = newNodeId();
  const key = `${"k".repeat(24)}${id.slice(-16)}`;
  const nodesAt = readFileSync(join(app.hub, "nodes.addr"), "utf8").trim();
  const kid = spawn(NODE, ["--hub", nodesAt, "--node", id, "--key", key, "--join", token, "--machine", a.machine, "--os", a.os], { stdio: ["pipe", "ignore", "ignore"] });
  kids.push(kid);
  for (let i = 0; i < 100; i++) {
    const n = rows(app.hub, "node").find((x) => x.agent_managed?.label === a.label && !x.revoked);
    if (n) return n.id;
    await wait(200);
  }
  throw new Error(`${a.label}: never joined`);
}
