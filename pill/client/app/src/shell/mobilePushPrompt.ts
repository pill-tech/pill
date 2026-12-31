// The iOS / Android app's one offer to turn on notifications, on this device: when (`mobilePushPromptLogic.ts`), read from
// the app as it stands, for its sheet (`MobilePushPrompt.tsx`). Nothing runs in a browser or the desktop app.

import { createSignal } from "solid-js";
import { phase as dictation } from "../dictation/record";
import { getPlatform } from "../platform";
import { appLocked } from "./appLockState";
import { otaPrompt } from "./mobileOta";
import { NO_PUSH_PROMPT, PUSH_PROMPTED_KEY, makePushPrompter } from "./mobilePushPromptLogic";
import type { PushPrompt } from "./mobilePushPromptLogic";
import { refreshPushRegistration } from "./pushRegistration";
import { whatsNewHeld } from "./whatsNewState";

const [prompt, setPrompt] = createSignal<PushPrompt>(NO_PUSH_PROMPT, { ownedWrite: true });
/** Whether the sheet is up, and whether the system is asking. */
export const pushPrompt = prompt;

const prompter = makePushPrompter({
  kind: () => getPlatform().kind,
  takesUpdates: async () => (await getPlatform().otaGetState()).enabled === true,
  permission: (request) => getPlatform().push.permission(request),
  prompted: () => {
    try {
      return localStorage.getItem(PUSH_PROMPTED_KEY) !== null;
    } catch {
      // Nothing can be kept, so an answer could not be either: never offered, rather than at every start.
      return true;
    }
  },
  mark: () => {
    try {
      localStorage.setItem(PUSH_PROMPTED_KEY, "1");
    } catch {
      // Full: it is still over while this page lasts.
    }
  },
  // The app's own update goes first; it and any other window are open windows to `whatsNewHeld` too, once drawn.
  held: () => appLocked() || dictation() !== "idle" || whatsNewHeld() !== null || otaPrompt().staged !== null || document.visibilityState === "hidden",
  granted: refreshPushRegistration,
  changed: setPrompt,
  later: (fn, ms) => {
    const t = setTimeout(fn, ms);
    return () => clearTimeout(t);
  },
});

/** Whether the app is connected, synced and past its guide, with notifications wanted here: the sheet's host says. */
export const pushPromptReady = (on: boolean): void => prompter.ready(on);
export const dismissPushPrompt = (): void => prompter.dismiss();
export const turnOnPush = (): Promise<void> => prompter.turnOn();
export const stopPushPrompt = (): void => prompter.stop();
/** Puts the sheet up by hand, or takes it down, for the tests and the screenshots (`__pill.showMobilePushPrompt`). */
export const showMobilePushPrompt = (open: boolean): void => prompter.put(open);
