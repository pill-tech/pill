// A file open in place on the screen that brought it (an ask's or a notice's, in its column, Expanded or in Compare, or one
// in the Deliverable Overlay) has no address of its own: leaving that screen leaves the file too. Its close steps (an
// Office save) run first, wherever the file is drawn and whichever way it is left: Back by a key, a swipe or Android's, a
// link, a crumb. The steps are the file's own (`closeCheck`), whose yes stands for the move it was asked for
// (`DeliverableSurface`), so none asks twice. With nothing unsaved the screen is left at once.

import { untrack } from "solid-js";
import { beforeLeave } from "../route";
import type { DeliverableSaveCheck } from "./DeliverableSurface";

export interface InPlaceFile {
  /** Its save state: null when nothing in it is unsaved. */
  save: () => DeliverableSaveCheck | null;
  /** Its close steps: false keeps it open. */
  check: () => (() => Promise<boolean>) | null;
}

/** Holds the screen of a file open in place with unsaved work until its close steps say go on. Says how to stop. */
export function guardInPlace(file: InPlaceFile): () => void {
  return beforeLeave(() =>
    untrack(() => {
      const check = file.check();
      if (!check || (file.save()?.() ?? null) === null) return true;
      return check();
    }),
  );
}
