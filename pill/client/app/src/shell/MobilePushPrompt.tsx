// "Turn on notifications" in the iOS / Android app: offered once on a device, after it has connected and synced, before the
// system asks (`mobilePushPromptLogic.ts` says when). A sheet from the foot on the phone, a centred window on a tablet, as
// the app's own update (`MobileOtaModal.tsx`). Turn on has the system ask; Not now, or putting it away, leaves it to
// Settings; the member gone elsewhere with it up, it comes back at the next start.

import { createEffect, createMemo, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import "../i18n/catalogs/en/panels";
import { t } from "../i18n/t";
import { Btn, Sheet } from "../kit";
import { guideDecided } from "../onboarding/host";
import { getPlatform } from "../platform";
import { place } from "../route";
import { status, useRow } from "../sync";
import { syncSettled, useSteady, useSync } from "./hub";
import { selfDevice } from "./leave";
import { dismissPushPrompt, leavePushPrompt, pushPrompt, pushPromptReady, stopPushPrompt, turnOnPush } from "./mobilePushPrompt";
import { connected, mayOffer } from "./mobilePushPromptLogic";
import { pushIds, pushWanted } from "./pushRegistration";
import "./MobilePushPrompt.css";

/** An address that changes, or a press beside the sheet, this soon after it came up was meant for what it came up over. */
const SETTLING_MS = 3_000;

/** Mounted once, in the app's frame. */
export function MobilePushPromptHost(): JSX.Element {
  const phoneApp = ["ios", "android"].includes(getPlatform().kind);
  const sync = useSync();
  const member = () => status()?.member ?? null;
  const settled = useSteady(() => phoneApp && connected({ synced: syncSettled(), gate: sync().gate, member: !!member(), signedOut: !!status()?.signedOut }));
  // Watched, so `pushWanted` is read again as either comes or changes.
  const me = useRow("member", () => (phoneApp ? member() : null));
  const device = useRow("device", () => (phoneApp ? selfDevice() : null));
  // The workspace's says the hub's id to a phone paired directly, and may come last (`pushIds`).
  const workspace = useRow("workspace", () => (phoneApp ? "workspace" : null));
  const ready = createMemo(() => {
    me();
    device();
    workspace();
    return mayOffer({ settled, guideDecided, onboarding: () => place().screen.kind === "onboarding", wanted: pushWanted, registers: () => pushIds() !== null });
  });
  createEffect(ready, (on) => pushPromptReady(on));
  onSettled(() => stopPushPrompt);

  const asking = () => pushPrompt().asking;
  // Alone, so what follows it runs as the sheet comes up or goes, never as the system starts asking.
  const open = createMemo(() => pushPrompt().up);
  let openedAt = 0;
  /** The last press was beside the sheet, on what dims the page. */
  let beside = false;
  createEffect(
    open,
    (up) => {
      if (!up) return;
      openedAt = Date.now();
      beside = false;
      const pressed = (e: Event) => void (beside = e.type === "pointerdown" && e.target instanceof Element && e.target.matches(".u-scrim"));
      for (const type of ["pointerdown", "keydown"]) document.addEventListener(type, pressed, { capture: true, passive: true });
      return () => {
        for (const type of ["pointerdown", "keydown"]) document.removeEventListener(type, pressed, { capture: true });
      };
    },
  );
  const settling = () => Date.now() - openedAt <= SETTLING_MS;
  return (
    <Sheet
      open={open()}
      title={t("panels.push.title")}
      class="mpp"
      describedBy="mpp-why"
      // Turn on and Not now are the only two. An Enter meant for something else, as this comes up by itself, lands on the
      // one that asks nothing of the system.
      canClose={() => false}
      initialFocus=".mpp-no"
      canDrag={() => !asking()}
      onClose={() => !(beside && settling()) && dismissPushPrompt()}
      // Gone elsewhere (a notification, a share, a Shortcut) is no answer.
      onAway={() => !settling() && leavePushPrompt()}
      foot={
        <>
          <Btn class="mpp-no" aria-disabled={asking() ? "true" : undefined} onClick={dismissPushPrompt}>
            {t("panels.push.notNow")}
          </Btn>
          <Btn kind="pri" class="mpp-go" aria-disabled={asking() ? "true" : undefined} aria-busy={asking() ? "true" : undefined} onClick={() => void turnOnPush()}>
            {t("panels.push.turnOn")}
          </Btn>
        </>
      }
    >
      <p class="u-sheet-d" id="mpp-why">
        {t("panels.push.why")}
      </p>
    </Sheet>
  );
}
