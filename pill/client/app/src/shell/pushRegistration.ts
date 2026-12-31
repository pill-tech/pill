// Whether this device takes pushes, and registering it for them again at once: a leaf that imports none of the shell, as
// `appLockState.ts`. The shell's runtime (`BridgeRuntime.tsx`) reaches Settings, so Settings' own Notifications page
// asking it directly would sit in an import cycle with it (`test/module-init-cycles.test.mjs`).

import type { Row } from "@pill/sync";
import { pushIdsFrom, pushIdsPending, pushWantedFrom } from "../platform/bridgeRuntime";
import { status, the } from "../sync";
import { selfDevice } from "./leave";
import { heldHub } from "./link";

/** The workspace's one row (`pill_proto::rows::WORKSPACE_KEY`), read only while watched; undefined until then. */
const workspaceRow = (): Row | null | undefined => the().row("workspace", "workspace");

/**
 * The hub's id and this device's (`pushIdsFrom`): kept with a pill.link pairing, said by the workspace's row to a device
 * paired directly. Null before both are known, and once signed out.
 */
export function pushIds(): { hub: string; device: string } | null {
  try {
    return pushIdsFrom(heldHub(), selfDevice(), workspaceRow());
  } catch {
    return null;
  }
}

/**
 * Whether this device takes pushes (`pushWantedFrom`): null until the member's row and this device's are both in the
 * copy, so the first registration (or letting go) never runs on rows not come yet. Null too while a device that wants
 * them waits on the workspace's row for the hub's id (`pushIdsPending`): one registered already is not let go meanwhile.
 */
export function pushWanted(): boolean | null {
  const p = the();
  const me = status()?.member;
  const device = selfDevice();
  if (!me || !device) return null;
  const member = p.row("member", me);
  const row = p.row("device", device);
  if (member === undefined || row === undefined) return null;
  if (!pushWantedFrom(member, device)) return false;
  return pushIdsPending(heldHub(), workspaceRow()) ? null : true;
}

let refresh: (() => void) | null = null;
/** The running shell's own way to register again, or null as it stops: `BridgeRuntime.tsx` alone sets it. */
export function setPushRefresh(fn: (() => void) | null): void {
  refresh = fn;
}

/**
 * Registers this device for pushes now: for whoever just had the system's permission granted. The system's own prompt
 * is no return to the app (iOS never puts the app in the back for it), so nothing else would register it until later.
 */
export function refreshPushRegistration(): void {
  refresh?.();
}
