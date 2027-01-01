// Which hub the rows on this device are of: a catch-up counts for the hub it was with, so the last hub's rows, still
// standing after a switch, are told apart from the next one's even when both come before the page draws once.

import { createSignal } from "solid-js";
import { onHubSwitch } from "./hubSwitch";

/** Counts the hubs: one more at each switch but the same hub's copy gone back, whose rows stay its own. */
let turn = 1;

const [hubIn, setHubIn] = createSignal(0, { ownedWrite: true });
/** The hub whose rows are in, as a number no other hub has had; 0 from a switch until the copy has caught up with the next. */
export { hubIn };

onHubSwitch((wentBack) => {
  if (wentBack) return;
  turn++;
  setHubIn(0);
});

interface HubStatus {
  hubKey?: string | null;
  caughtUp?: boolean;
  signedOut?: string;
}

/** The line whose catch-ups count: the last one started. */
let latest: object | null = null;

/** A line's catch-ups, watched from when it starts (after the switch its start is). One it replaced counts for nothing. */
export function rowsLine() {
  const line = (latest = {});
  /** The key of the hub this line last caught up with. */
  let caught: string | null = null;
  return {
    /** The copy caught up (`Pill.onCaughtUp`), with the hub `s` names. */
    caughtUp(s: HubStatus): void {
      if (line !== latest) return;
      caught = s.hubKey || null;
      setHubIn(turn);
    },
    /**
     * A status as the page is told it, after any switch it says. The catch-up with the hub it names came before it (by a
     * moment, or by as long as a resume held the status back), and so before that switch: it counts for this hub.
     */
    status(s: HubStatus): void {
      if (line !== latest) return;
      if (s.signedOut) caught = null;
      else if (s.caughtUp && caught !== null && caught === (s.hubKey || null)) setHubIn(turn);
    },
  };
}
