// When the composer's sync (`composerSync.ts`) is fetched and started: once the hub offers a part of it, and the launch is
// over, ahead of everything else that comes then (`composerSyncFirst`, the first of App.tsx's `SOON`): until it starts, a
// draft another device left is not known here, and words typed meanwhile go over it. No launch asks for it. Its turn waits
// for a pause in the member's keys and presses, as every part's does (`shell/ahead.ts`): `QUIET_MOST` at most, and no
// longer once they reach past the first screen (`rush`). A hub that offers neither part never has it asked for; one that
// comes to offer one after that turn (updated while this page is open) has it then, typing or not. What was changed on
// this device meanwhile is told as it starts, as what was changed with no line is.

import { createEffect, createMemo, untrack } from "solid-js";
import { onDraftsWiped } from "./drafts";
import { hasFeature } from "./features";
import type { Part } from "./shell/ahead";

/** Fetches it (`load`) and starts it, once, the first time `offered` is called; one that did not come is fetched again the
 *  next time, so that is called only for a reason of its own (`syncSlot`), never over and over. After `wiped` (this device
 *  signed out, here or in another tab) it never starts, on its way or not: nothing of the hub's is put back on this
 *  device. */
export function startsOnce(load: () => Promise<{ startComposerSync: () => void }>): { offered: () => Promise<void>; wiped: () => void } {
  let asked = false;
  let over = false;
  return {
    offered: async () => {
      if (asked || over) return;
      asked = true;
      const m = await load().catch((err) => {
        asked = false;
        throw err;
      });
      if (!over) m.startComposerSync();
    },
    wiped: () => void (over = true),
  };
}

/**
 * Its place among the parts fetched after the launch, and the one `startsOnce` that place and the mounted component share.
 * `part`: its turn come, it is fetched and started where the hub offers it (`offered`), and the parts after it wait for
 * that; where the hub does not, nothing is fetched and none waits, and it comes when the hub does offer it. One that fails
 * to come is said in the console and holds up none, and is asked for again only once the hub offers it anew: each miss may
 * load an idle page again (main.tsx, `vite:preloadError`). `mount`: called as the app is drawn, so before any turn comes.
 * What was wiped before then (this page still the sign-in page) is not this sign-in's, and stops nothing.
 */
export function syncSlot(load: Parameters<typeof startsOnce>[0], offered: () => boolean): { part: Part; mount: () => void } {
  let launched = false;
  let sync: ReturnType<typeof startsOnce> | undefined;
  const ask = async () => sync?.offered().catch((err) => console.error("composer sync", err));
  return {
    part: {
      preload: async () => {
        launched = true;
        if (untrack(offered)) await ask();
      },
      here: () => launched,
    },
    mount: () => {
      sync = startsOnce(load);
      onDraftsWiped(sync.wiped);
      // As the hub comes to offer it after its turn; before then, its turn asks. A memo: an effect of its own would run
      // again with every status of the hub's, the same answer or not.
      createEffect(createMemo(offered), (is) => {
        if (is && launched) void ask();
      });
    },
  };
}

const slot = syncSlot(() => import("./composerSync"), () => hasFeature("synced_snippets") || hasFeature("synced_drafts"));
/** The first part after the launch (App.tsx, `SOON`). */
export const composerSyncFirst = slot.part;

/** Mounted once, in the main window; draws nothing. */
export function ComposerSyncLater(): null {
  slot.mount();
  return null;
}
