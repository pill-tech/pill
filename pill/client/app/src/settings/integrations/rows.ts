// The integration rows the device holds, read off the sync store in one place. No catalog and no page here: the sidebar's
// Inbox count and the phone's widgets read these as the app starts, and the bundled roster (`api.ts`) is not for them.

import { createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import { hubIn } from "../../shell/hubRows";
import { onHubSwitch } from "../../shell/hubSwitch";
import { useRows, useRowsLoaded } from "../../sync";
import { shared } from "../shared";
import type { AccessPolicyRow, AccessRequestRow, ConnectionRow, ProfileRow, ThreadGrantRow } from "./types";

const rowsOf = <T,>(rows: Row[]): T[] => rows as unknown as T[];

/** The member's integration rows, each list kept current. A kind the hub does not serve yet is empty. */
export const integrationRows = shared(() => {
  const k = useRowsLoaded("integration_connection", () => ({ kind: "integration_connection" }));
  const p = useRowsLoaded("integration_profile", () => ({ kind: "integration_profile", order: [{ field: "name" }] }));
  const a = useRowsLoaded("integration_access", () => ({ kind: "integration_access" }));
  const g = useRows("integration_thread_grant", () => ({ kind: "integration_thread_grant" }));
  const r = useRows("integration_access_request", () => ({ kind: "integration_access_request", order: [{ field: "created_at", desc: true }] }));
  const legacy = useRowsLoaded("connection", () => ({ kind: "connection", order: [{ field: "name" }] }));
  return {
    connections: () => rowsOf<ConnectionRow>(k.rows()),
    loaded: k.loaded,
    profiles: () => rowsOf<ProfileRow>(p.rows()),
    /** Both the connections and the profiles have come: what a screen reads of them once is then true. */
    profilesLoaded: () => k.loaded() && p.loaded(),
    policies: () => rowsOf<AccessPolicyRow>(a.rows()),
    /** The access policies have come: a place's access read before then may only look empty. */
    policiesLoaded: a.loaded,
    grants: () => rowsOf<ThreadGrantRow>(g()),
    requests: () => rowsOf<AccessRequestRow>(r()),
    /** The custom connections made before Wave B (CLI, MCP, a reader): kept on the Connected table and their pages. */
    legacy: legacy.rows,
    legacyLoaded: legacy.loaded,
  };
});

/**
 * Whether rows have come once (`loaded`, `profilesLoaded` say), and so from then on, until the hub changes: for what a
 * page draws. A row added later is for a moment a key with no row, which `loaded` says no to again, and a page that hid
 * what it says until then would go blank for that moment. What takes something away reads `loaded` itself, which waits for
 * that row too.
 *
 * A hub that sends its core rows whole sends them as they last changed, not kind by kind (`Mirror::whole`), over as many
 * frames as they fill: a connection may come frames before its profiles, or after them. While that goes on the page is
 * shown none of it (`releaseHeld`), but a line that drops part way shows what came, a connection with no profile among
 * it. That is not told apart here: `loaded` is false from the moment the rows are emptied until all are in, so what
 * takes something away stays shut, and the page says there are none until the line is back rather than going blank.
 */
export function useCameOnce(loaded: Accessor<boolean>): Accessor<boolean> {
  const [came, setCame] = createSignal(false, { ownedWrite: true });
  const now = createMemo(loaded);
  // Kept as this hub's come (`hubIn`), never for rows that only stand: a hub switch is told before the last hub's go,
  // and those, still loaded, are not the next hub's. `now` itself covers the time between. Read by hub, not by `loaded`
  // alone: a switch, or a sign-out and return, may empty and fill them in one flush, and `loaded` is then never seen to
  // go. The same hub's copy gone back keeps it: its rows are its own all along.
  createEffect(
    () => (now() ? hubIn() : 0),
    (hub) => {
      if (hub) setCame(true);
    },
  );
  onCleanup(onHubSwitch((wentBack) => void (wentBack || setCame(false))));
  return () => came() || now();
}
