// This device let go of the Pill it is signed in to: from Settings, the health panel, a first sync that cannot reach it,
// or for another device's. One way, whoever asks.

import { forgetAppearance } from "../appearance/store";
import { clearAllDrafts } from "../drafts";
import { forgetPictures } from "../pictures";
import { getPlatform } from "../platform";
import { clearAllFrecency } from "../search/frecency";
import { send, status, stopForSignOut } from "../sync";
import { keptCopyName, signOutHere } from "./link";
import { changed, desktopWorkspace } from "./workspace";

/** The device this screen is: as the hub's welcome named it, else as kept with the hub's config when it paired by a link. */
export function selfDevice(): string {
  const welcomed = status()?.device;
  if (welcomed) return welcomed;
  try {
    const device: unknown = (JSON.parse(localStorage.getItem("pill.hub") ?? "{}") as { device?: unknown }).device;
    return typeof device === "string" ? device : "";
  } catch {
    return "";
  }
}

/**
 * Signs this device out: the hub asked to revoke it (best effort; `told`: it has said so already), then everything
 * kept here of it let go of (`signOutHere`): its token, its copy and outbox, the drafts, the pictures, the palette's
 * Recent and the member's Appearance choices, so a pairing after starts from nothing. Then `reload` (told whether another tab signed this device in elsewhere
 * meanwhile), or the page again.
 */
export function signOutThisDevice(opts: { told?: boolean; reload?: (another: boolean) => void } = {}): Promise<void> {
  const device = opts.told ? "" : selfDevice();
  return signOutHere({
    revoke: device ? () => send("device.revoke", { device }).answer : null,
    device: getPlatform(),
    copy: () => {
      const running = stopForSignOut();
      // No engine was started (its sign-in could not be read): the copy is still the kept config's.
      return running.name ? running : keptCopyName();
    },
    clearDrafts: clearAllDrafts,
    clearCaches: forgetPictures,
    clearFrecency: clearAllFrecency,
    clearLook: forgetAppearance,
    ...(opts.reload ? { reload: opts.reload } : {}),
  });
}

/**
 * In the desktop app, connected to another device: disconnected from it, and asked again which to use. It goes by the
 * shell alone: whether the other device answers changes nothing here.
 */
export async function leaveOther(): Promise<void> {
  await signOutThisDevice({
    reload: () =>
      void changed(desktopWorkspace()?.disconnect()).then((done) => {
        if (!done.ok) location.reload();
      }),
  });
}
