// A file open in place over the screen that brought it (Expanded or in Compare in an ask or a notice, or in the Deliverable
// Overlay) has no address of its own: leaving the screen under it leaves the file too. Its close steps (an Office save)
// run first, whichever way it is left: Back by a key, a swipe or Android's, a link, a crumb. The steps are the file's own
// (`closeCheck`), whose yes stands for the move it was asked for (`DeliverableSurface`), so none asks twice.

import { untrack } from "solid-js";
import { beforeLeave } from "../route";
import type { DeliverableSaveCheck } from "./DeliverableSurface";

export interface InPlaceFile {
  /** Whether the file is open over its screen now. */
  open: () => boolean;
  /** Its save state: null when nothing in it is unsaved. */
  save: () => DeliverableSaveCheck | null;
  /** Its close steps: false keeps it open. */
  check: () => (() => Promise<boolean>) | null;
}

/** Holds the screen under a file open in place with unsaved work until its close steps say go on. Says how to stop. */
export function guardInPlace(file: InPlaceFile): () => void {
  return beforeLeave(() =>
    untrack(() => {
      const check = file.check();
      if (!check || !file.open() || (file.save()?.() ?? null) === null) return true;
      return check();
    }),
  );
}
