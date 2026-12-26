// Settings → Integrations: the one way any screen opens the sign-in sheet (Surface B) and the area's pages.
//
// The sheet is drawn once, by `<SetupHost />` (SetupSheet.tsx), mounted by the area and by a thread. A screen asks for
// it with `openSetup(...)`: the Connect on a catalog page, "Sign in again" on a profile, "Pair another browser", and a
// thread's setup card (8.1), which opens it in place over the thread, scoped to the thread's project.

import { createSignal } from "solid-js";
import { go, settingsAt } from "../../route";
import type { Level } from "./types";

export interface SetupRequest {
  /** The catalog id. */
  integration: string;
  /** Sign in again, or pair again: the profile's id. */
  again?: string;
  /** The level to sign in at: a raise signs in at the level asked for, not the one the profile has (7.2). */
  level?: Level;
  /** One of several ways in, chosen before the sheet opens. */
  provider?: string;
  /** The project a thread's card is for: the new profile's first access is that project's (open point 4). */
  project?: string;
  /** The thread whose card opened it. */
  thread?: string;
  /**
   * The thread runs on another machine or in a sandbox (Ruling 36): an entry a machine runs shows the "Other machines
   * and sandboxes" switch on the first half, on by default, for the owner to turn off.
   */
  remote?: boolean;
  /** Its machine is the thread's: where the thread runs, when that machine can keep it. */
  node?: string;
  /** Start straight at the live setup (`working`), as "Pair another browser" does. */
  stage?: "idle" | "working";
  /** A review build only (`kit/pieces.ts`): shown as connected by this account, a moment after it opens. Nothing is made. */
  sample?: string;
  /**
   * Said once the sheet is done: the connection's and the profile's ids, the account that answered, and the
   * integration they are rows of (`dia` where Your Browser's sheet connected Dia).
   */
  onDone?: (made: { connection?: string; profile?: string; account?: string; name: string; integration?: string }) => void;
  /** Said when the member closed it without finishing. */
  onCancel?: () => void;
}

const [request, setRequest] = createSignal<SetupRequest | null>(null);

/** The sheet's request, read by `<SetupHost />`. */
export const setupRequest = request;

/** Opens the sign-in sheet. One at a time: a second request replaces the first. */
export function openSetup(r: SetupRequest): void {
  setRequest(() => r);
}

/** Closes it (the host calls this; so may a screen that is taken down). */
export function closeSetup(): void {
  setRequest(null);
}

/** The area's pages, from anywhere in the app: `[]` the area, `[id]`, `[id, profile]`, `["plugins", id]`. */
export function openIntegrations(...path: string[]): void {
  go(settingsAt("integrations", ...path));
}

/** The same, in place of the address on show (`…/all/<category>` takes no place of its own in the history). */
export function replaceIntegrations(...path: string[]): void {
  go(settingsAt("integrations", ...path), { replace: true });
}
