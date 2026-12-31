// When the iOS / Android app offers to turn on notifications, with no page and no bridge: tested in
// `mobilePushPromptLogic.test.mjs`. `mobilePushPrompt.ts` runs it on the device; `MobilePushPrompt.tsx` draws it.
//
// Once ever on a device: a system asks for the permission a single time, so the app says first what it is for. Offered
// only once the app is connected and synced, only where the system has not been asked yet, and never over something the
// member is in the middle of. Any answer, "Not now" too, is the last: it is noted before anything else happens, so an app
// closed while the system asks never offers it again. After that it is Settings' (`settings/Notifications.tsx`).

import type { PermissionState, PlatformKind } from "../platform/types";

/** Kept on the device, never synced, and through signing out and pairing again. */
export const PUSH_PROMPTED_KEY = "pill.mobilePushPrompted";
/** How often an offer that waits for the member (typing, dictating, another window open) is tried again. */
export const PUSH_PROMPT_RETRY_MS = 1_000;

/** What the sheet shows: whether it is up, and whether the system is asking now. */
export interface PushPrompt {
  up: boolean;
  asking: boolean;
}
export const NO_PUSH_PROMPT: PushPrompt = { up: false, asking: false };

export interface PushPromptDeps {
  kind(): PlatformKind;
  /**
   * Whether the app takes signed UI updates. On Android that tells a build with Google's push service from one without
   * (F-Droid's has neither), which could be granted the permission and never get a push.
   */
  takesUpdates(): Promise<boolean>;
  /** The system's permission; `request` has it ask, and registers the device once granted. */
  permission(request: boolean): Promise<PermissionState>;
  /** Whether it was answered on this device before, and noting that it is. */
  prompted(): boolean;
  mark(): void;
  /** Whether the member is in the middle of something the sheet would interrupt. */
  held(): boolean;
  changed(prompt: PushPrompt): void;
  /** Runs `fn` after `ms`; undone by what it returns. */
  later(fn: () => void, ms: number): () => void;
}

export interface PushPrompter {
  /** Whether the app is connected, synced and past its setup guide, with notifications wanted on this device. */
  ready(on: boolean): void;
  /** Not now, however it is said. */
  dismiss(): void;
  /** The member went elsewhere with it up, and never answered: gone while this page lasts, offered again at the next start. */
  leave(): void;
  /** Turn on: the system asks. */
  turnOn(): Promise<void>;
  /** Up or down by hand, whatever the gates say (`__pill.showMobilePushPrompt`). */
  put(up: boolean): void;
  stop(): void;
}

/** What the sheet's host reads of the app, each asked only once those before it hold. */
export interface PushPromptGates {
  /** Connected and synced for a moment, a member signed in (`connected`). */
  settled(): boolean;
  /** The setup guide has opened by itself, or never will. */
  guideDecided(): boolean;
  onboarding(): boolean;
  /** Whether notifications are on for this device: null until its rows are in the copy. */
  wanted(): boolean | null;
  /** Whether the hub's id is known, without which nothing registers. */
  registers(): boolean;
}
export const connected = (s: { synced: boolean; gate: boolean; member: boolean; signedOut: boolean }): boolean => s.synced && !s.gate && s.member && !s.signedOut;
export const mayOffer = (g: PushPromptGates): boolean => g.settled() && g.guideDecided() && !g.onboarding() && g.wanted() === true && g.registers();

/** Whether this device could be asked at all: a phone's app that gets pushes, whose system was never asked. */
export async function mayPrompt(deps: Pick<PushPromptDeps, "kind" | "takesUpdates" | "permission">): Promise<boolean> {
  const kind = deps.kind();
  if (kind !== "ios" && kind !== "android") return false;
  if (kind === "android" && !(await deps.takesUpdates())) return false;
  return (await deps.permission(false)) === "prompt";
}

export function makePushPrompter(deps: PushPromptDeps): PushPrompter {
  let ready = false;
  let up = false;
  let asking = false;
  /** Nothing more to offer while this page lasts: answered, or a device that is not to be asked. */
  let over = false;
  let cancel: (() => void) | null = null;
  /** Which look at the device is the newest: an older one's answer says nothing. */
  let looks = 0;

  const say = () => deps.changed({ up, asking });
  const rest = () => {
    looks++;
    cancel?.();
    cancel = null;
  };
  const wait = () => {
    cancel = deps.later(() => void offer(), PUSH_PROMPT_RETRY_MS);
  };
  const offer = async (): Promise<void> => {
    rest();
    if (!ready || up || over) return;
    if (deps.prompted()) return void (over = true);
    if (deps.held()) return wait();
    const look = looks;
    // Read again at every try: it may have been granted in Settings while this waited.
    const may = await mayPrompt(deps).catch(() => false);
    if (look !== looks) return;
    if (!may) return void (over = true);
    // The member may have started on something while the device answered.
    if (deps.held()) return wait();
    up = true;
    say();
  };
  const answered = () => {
    rest();
    over = true;
    deps.mark();
  };

  return {
    ready(on) {
      if (on === ready) return;
      ready = on;
      if (on) return void offer();
      rest();
      // Signed out, or notifications turned off elsewhere, under it: taken down with no answer given.
      if (!up || asking) return;
      up = false;
      say();
    },
    dismiss() {
      if (!up || asking) return;
      answered();
      up = false;
      say();
    },
    leave() {
      if (!up || asking) return;
      rest();
      over = true;
      up = false;
      say();
    },
    async turnOn() {
      if (!up || asking) return;
      answered();
      asking = true;
      say();
      await Promise.resolve()
        .then(() => deps.permission(true))
        .catch(() => undefined);
      up = false;
      asking = false;
      say();
    },
    put(on) {
      rest();
      up = on;
      asking = false;
      say();
    },
    stop() {
      ready = false;
      rest();
    },
  };
}
