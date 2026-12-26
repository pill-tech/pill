// What the workspace falls back to where nothing is set, as the hub says it: shared by the pages of Settings that show
// it (General's Time zone, Updates' schedule).

import { createSignal } from "solid-js";
import { lineDown, the } from "../sync";

/** What a workspace falls back to where nothing is set (R4C `settings.defaults`). */
interface SettingsDefaults {
  timezone?: { auto: string; set: string; is_auto: boolean; system: string | null; in_use: string };
}
const [defaults, setDefaults] = createSignal<SettingsDefaults | null>(null, { ownedWrite: true });
/**
 * Whether `settings.defaults` has had its answer on a line that is up: read, or refused by the hub itself (an older
 * hub that has no such read), never by a line still down. General waits on it so Time zone's line is drawn with it.
 */
const [defaultsSettled, setDefaultsSettled] = createSignal(false, { ownedWrite: true });
let defaultsAsked = 0;
let defaultsShown = 0;
/** Reads `settings.defaults` again; a late answer never replaces a newer one. An older hub leaves it unread. */
export function readDefaults(): void {
  const n = ++defaultsAsked;
  let p: ReturnType<typeof the>;
  try {
    p = the();
  } catch {
    return;
  }
  p.read<SettingsDefaults>("settings.defaults", {})
    .then((got) => {
      if (n > defaultsShown) (defaultsShown = n, setDefaults(() => got));
      setDefaultsSettled(true);
    })
    .catch((e) => {
      if (!lineDown(e)) setDefaultsSettled(true);
    });
}

export { defaults, defaultsSettled };
