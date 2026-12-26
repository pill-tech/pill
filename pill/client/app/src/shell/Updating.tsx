// The hub swaps its binary (spec 19, decision 6): it says so before it goes
// (a `bye` with why `updating`), and for the second or three it is away the
// app stays as it is, in memory, under a quiet "Updating the hub…". The
// composer keeps what was typed and sends nothing until the hub is back.
// Back serving another app, the page reloads to it once its waiting commands
// are answered, and the draft, kept on the device, comes back with it (`drafts.ts`); unless
// something on screen holds it (`holdNow`: words not kept, an upload under way,
// a recording, a window open): then the app carries on and "Update ready"
// offers the reload. Back serving the same
// one, the app just carries on.
//
// Where it stands (UNIFIED_SPEC 7.1, slice S10): on the desktop at the top of the window, as shipped; on the phone with
// the dock up, a row of its own 12px over the dock, where the other update notices stand, so nothing covers a page's
// last row (`sync.css`, `data-at="dock"`); not while a flow's foot has put the dock away (K20, `dockOn.ts`), nor over a
// list only peeked at under a swipe back: it never moves under the finger.

import { Show, createEffect, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { status } from "../sync";
import { elapsed } from "../fleet/progress";
import { plainVersion } from "../fleet/words";
import { stampReload } from "./WhatsNew";
import { dockSettled } from "./dockOn";
import { freshReload } from "./freshReload";
import { holdNow } from "./Update";
import { screensComeWithApp } from "../platform";

/** The longest a reload waits for commands sent before the update to be answered; past it, the banner offers it. */
const SETTLE_MS = 5_000;

/** The overlay put up by hand, for the tests and the layout lint (`__pill.showUpdating`). */
const [shown, setShown] = createSignal<string | null>(null, { ownedWrite: true });
export function showUpdating(to: string | null): void {
  setShown(to);
}

/** The hub is swapping its binary and has not welcomed this screen again: nothing is sent meanwhile. */
export const hubUpdating = (): boolean => shown() !== null || !!status()?.updating;

/** The release the hub said it updates to, as released ("0.3.0"); empty when it named none. */
export const updatingTo = (): string => plainVersion(shown() ?? status()?.updating?.to ?? "");

/** The overlay's title: the version when the hub named one. */
export const updatingTitle = (to: string): string => (to ? `Updating the hub to ${to}…` : "Updating the hub…");

/**
 * The phase beside the title, by how long the hub has been away: restarting at first, then waiting on it to answer
 * again (a schema migration or a slow machine), so a long wait never reads as stuck on the first word.
 */
export const updatingPhase = (ms: number): string => (ms < 5_000 ? "Restarting" : "Waiting for the hub");

export function UpdatingHub(): JSX.Element {
  // How long the hub has been away: counted from when the overlay went up, a tick a second only while it is up.
  const [since, setSince] = createSignal(0, { ownedWrite: true });
  const [now, setNow] = createSignal(Date.now(), { ownedWrite: true });
  createEffect(hubUpdating, (on) => {
    if (!on) return;
    setSince(Date.now());
    setNow(Date.now());
    const tick = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(tick);
  });
  const away = () => Math.max(0, now() - since());
  // The hub said it updates; when it welcomes this screen again serving another app, the page takes it.
  let saw = false;
  let back = 0;
  createEffect(
    () => {
      const s = status();
      return s ? { updating: !!s.updating, open: s.line === "open", next: s.updateAvailable, waiting: s.waiting } : null;
    },
    (s) => {
      if (!s) return;
      if (s.updating) {
        saw = true;
        back = 0;
        return;
      }
      if (saw && s.open) {
        saw = false;
        if (s.next) back = Date.now();
      }
      if (!back) return;
      if (!s.open || !s.next) return void (back = 0);
      // Commands sent before the update are still out: reload once they are answered.
      if (s.waiting > 0 && Date.now() - back < SETTLE_MS) return;
      back = 0;
      // What holds a reload on coming back holds this one too (`holdNow`): words not kept, an upload, a recording, a
      // window open. Not the tab's loop guard, nor a field with the focus: the hub went and came back on its own.
      // Never in the iOS / Android app: its screens are bundled, so a reload loads the same ones again.
      if (s.waiting === 0 && !screensComeWithApp() && !holdNow(s.next, { guard: false, focus: false })) {
        stampReload();
        void freshReload();
      }
    },
  );
  return (
    <div class="uphr" role="status" aria-live="polite" data-at={dockSettled() ? "dock" : undefined}>
      <Show when={hubUpdating()}>
        <div class="uph" data-updating>
          <div class="uphc">
            <span class="uphs" aria-hidden="true" />
            <span class="uphw">
              <span class="upht">{updatingTitle(updatingTo())}</span>
              {/* Read out once, with the title: the phase and the clock tick quietly, never announced each second. */}
              <span class="uphd" aria-hidden="true">
                <span data-phase>{updatingPhase(away())}</span>
                <span class="num" data-away>{elapsed(away())}</span>
              </span>
            </span>
          </div>
        </div>
      </Show>
    </div>
  );
}
