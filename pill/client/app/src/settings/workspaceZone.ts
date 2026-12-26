// The workspace's time zone, read only, for a screen whose times are read in it (a routine's "Set times").
// It is never a choice there: one zone, set in Settings, General.

import { createEffect, createSignal } from "solid-js";
import { useModel } from "../model";
import { the } from "../sync";
import { str } from "../ui";
import { AUTO_ZONE, hubZoneOf } from "./zoneList";

/** Its id ("Asia/Dubai"), the hub's machine's own on Auto-detect; empty until the hub has said which that is. `formatZone` says it. */
export function useWorkspaceZone(): () => string {
  const m = useModel();
  const set = () => (m.workspace() ? str(m.workspace()?.timezone) || AUTO_ZONE : "");
  const auto = () => set().toLowerCase() === AUTO_ZONE;
  const [hub, setHub] = createSignal("", { ownedWrite: true });
  createEffect(auto, (on) => {
    if (!on) return void setHub("");
    let live = true;
    try {
      the()
        .read<{ timezone?: { is_auto?: boolean; system?: string | null; in_use?: string } }>("settings.defaults", {})
        // An older hub has no such read, and a line that is down answers nothing: it stays empty.
        .then((got) => void (live && setHub(hubZoneOf(got.timezone))), () => {});
    } catch {
      // No hub yet.
    }
    return () => void (live = false);
  });
  return () => (auto() ? hub() : set());
}
