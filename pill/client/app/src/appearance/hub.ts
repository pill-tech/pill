// Joins the Appearance choices (`store.ts`) to the member's hub: once, as the app's line starts.
//
// Read from the member's own row as it is predicted (`PREDICT["member.set_ui_prefs"]` in `@pill/sync` draws a change
// ahead of the hub's answer), so the choices drawn never fall behind the row. A refusal is an answer, not a rejection:
// it is thrown here, which takes the change back and tells whoever made it.

import { createEffect, createMemo, createRoot } from "solid-js";
import { resolveMemberUiPrefs } from "@pill/sync";
import { hasFeature } from "../features";
import { onHubSwitch } from "../shell/hubSwitch";
import { status, the, useRow } from "../sync";
import { connectAppearance, dropUnanswered, forgetAppearance } from "./store";

let joined = false;

export function joinAppearance(): void {
  if (joined) return;
  joined = true;
  createRoot(() => {
    const out = createMemo(() => !!status()?.signedOut);
    const mine = useRow("member", () => (out() ? null : (status()?.member ?? null)));
    connectAppearance({
      offered: () => (status()?.features ? hasFeature("appearance_customization") : null),
      // No row yet is undefined: what this device last knew stays. A row with no choices in it is every default.
      prefs: () => {
        const m = out() ? null : mine();
        return m ? (resolveMemberUiPrefs(m).appearance ?? null) : undefined;
      },
      save: async (patch) => {
        const a = await the().setMemberUiPrefs({ appearance: patch }).answer;
        if (!a.ok) throw new Error(String((a as { reason?: unknown }).reason ?? "refused"));
      },
    });
    onHubSwitch(dropUnanswered);
    // Signed out from elsewhere: the choices are the member's, and the next one's are not these.
    createEffect(out, (gone) => {
      if (gone) forgetAppearance();
    });
  });
}
