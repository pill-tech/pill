// Several sources at once (OpenCode, Pi) and the Add models sheet: a gated part of the app (`multi_source_harnesses`,
// features.ts). Everything of it waits on `sourcesOn`. Where the hub does not say it, what the workspace holds of several
// sources (`routing.harness_sources`) is not read either, so every screen, the pickers and the setup guide run each
// harness by its one auth, as before there were any, and no `harness.set_sources` is sent.

import type { Row } from "@pill/sync";
import { hasFeature } from "../features";

/** Whether the hub this screen is on offers several sources: read as it draws, so it follows the hub's next welcome. */
export const sourcesOn = (): boolean => hasFeature("multi_source_harnesses");

/** `workspace.routing` as the app reads it: its `harness_sources` left out where several sources are not offered. */
export function routingRead(routing: unknown, on: boolean = sourcesOn()): Row | null {
  const r = (routing ?? null) as Row | null;
  if (on || !r || r.harness_sources === undefined) return r;
  const { harness_sources: _, ...rest } = r;
  return rest as Row;
}
