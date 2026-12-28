// A harness put on the API provider just added, from wherever it was added: the screen that asked may be gone by the
// answer, so nothing here hangs on one. On several sources the provider joins them; on one it takes that one's place.

import { send } from "../sync";
import { readAccounts } from "./accountsRead";
import { wayInCommand } from "./harnessAuth";
import type { HarnessSources } from "./harnessAuth";

/** Whether the hub took it. `sources`: what the harness is on, where it may be on several. */
export async function connectProvider(harness: string, provider: string, sources: HarnessSources | undefined): Promise<boolean> {
  const way = wayInCommand(harness, "api", sources, provider);
  if (!way) return false;
  try {
    return (await send(way.name, way.args).answer).ok;
  } catch {
    return false;
  } finally {
    void readAccounts();
  }
}
