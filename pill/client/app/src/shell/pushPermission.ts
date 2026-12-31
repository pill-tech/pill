// The system's permission for pushes on this device, as this app last heard it: one place that reads and asks, so the one
// offer (`MobilePushPrompt.tsx`) and Settings' Notifications page say the same, and neither comes up over the other's ask.
// A leaf that imports none of the shell, as `pushRegistration.ts`, and comes with those two, never with the first screen.

import { createSignal } from "solid-js";
import { getPlatform } from "../platform";
import type { PermissionState } from "../platform/types";
import { refreshPushRegistration } from "./pushRegistration";

const [permission, setPermission] = createSignal<PermissionState | null>(null, { ownedWrite: true });
/** What the system last said; null before it was read. */
export const pushPermission = permission;

let asking = 0;
/** Counts each ask's start and end: a read under way across either says nothing, the ask's answer being newer. */
let asks = 0;
/** Whether the system is asking now, whoever had it ask. */
export const pushAsking = (): boolean => asking > 0;

/** Reads it again, with nothing asked of the member. */
export async function readPushPermission(): Promise<void> {
  const at = asks;
  const now = await getPlatform()
    .push.permission(false)
    .catch((): PermissionState => "denied");
  if (at === asks) setPermission(now);
}

/** Has the system ask. Allowed, this device registers for pushes at once. */
export async function askPushPermission(): Promise<PermissionState> {
  asks++;
  asking++;
  try {
    const now = await getPlatform().push.permission(true);
    setPermission(now);
    if (now === "granted") refreshPushRegistration();
    return now;
  } finally {
    asks++;
    asking--;
  }
}
