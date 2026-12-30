// Whether a plugin of the member's own is let in by its machine when a call comes from elsewhere, and if not, why: its
// page, Approve's confirm, Add custom plugin (PluginDetail.tsx, AddPlugin.tsx) and an ask to add or approve one
// (`asks/PluginAsk.tsx`) all say it, so it stands apart from the page.

import { hostBlocked, hostConnected, nodeCapabilities, sandboxesIntegrations } from "./api";
import type { ShutWhy } from "./Detail";
import type { Machine, PluginRow } from "./types";

/** How long Check file waits for a machine to be heard from, just after the app opens (`hostSoon`). */
export const HOST_WAIT_MS = 10_000;

/**
 * Whether what the app says of its machines can be gone by: their list has come, and the workspace's health with it.
 * Until then every machine reads as not connected (`heard: false`), which is no reason to refuse one.
 */
export const machinesHeard = (machines: readonly Pick<Machine, "heard">[], loaded: boolean): boolean => loaded && machines.every((m) => m.heard !== false);

/**
 * The machine a file is read on, once there is one: at once where it is known, else waited for while the machines are
 * still to be heard from (`heard`), `most` at the longest. "" where none of them is connected, or none was heard in time.
 */
export async function hostSoon(host: () => string, heard: () => boolean, most = HOST_WAIT_MS): Promise<string> {
  // Monotonic: a wall clock set back mid-wait never stretches it, nor set forward cuts it short.
  const until = performance.now() + most;
  while (!host() && !heard() && performance.now() < until) await new Promise<void>((r) => setTimeout(r, Math.max(1, Math.min(25, until - performance.now()))));
  return host();
}

/**
 * Whether a call from elsewhere needs its machine to hold it in its own sandbox (Ruling 42), as the hub holds it: a
 * tool's run from another machine always is (`proxied`). An MCP server is not gated here: one its manifest keeps to its
 * own machine (Dia) runs unconfined for whoever its owner lets in, and the hub takes the owner's word on either.
 */
export const pluginNeedsSandbox = (p: Pick<PluginRow, "runs">): boolean => p.runs?.mode !== "stdio_mcp";

/**
 * Whether a call from elsewhere lets it in on its machine, as the hub decides it: a machine that is gone (no longer
 * listed, once the machines have come) never does, whatever its mode (m4); then a tool's waits on that machine's
 * sandbox (Ruling 42), and an MCP server's does not.
 */
export function pluginLetsIn(p: Pick<PluginRow, "runs">, node: string, machines: readonly Pick<Machine, "id">[], loaded: boolean, sandboxes: (node: string, offline: boolean) => boolean | undefined): boolean {
  if (loaded && !machines.some((m) => m.id === node)) return false;
  return !pluginNeedsSandbox(p) || sandboxes(node, p.runs?.offline === true) === true;
}

/** Why a call from elsewhere is let in on its machine by nothing the owner says (`pluginLetsIn`), or undefined where it is let in. */
export function pluginShut(p: Pick<PluginRow, "runs">, node: string, machines: readonly Machine[], loaded: boolean): ShutWhy | undefined {
  if (pluginLetsIn(p, node, machines, loaded, sandboxesIntegrations)) return undefined;
  const m = machines.find((x) => x.id === node);
  return !m && loaded ? "gone" : hostBlocked(nodeCapabilities(node), hostConnected(m));
}
