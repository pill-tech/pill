// A project's Roles, as the hub this screen is on offers them: the ledger with a page for each role (RolesLedger.tsx), or
// Roles as it was (Roles.tsx), which knows no role's page. There, a role's address (`#/p/<project>/roles/<role>`, a link
// from elsewhere) is the list's own: the address is written over, so Back never has a step that goes nowhere.
//
// Until a page just opened has heard from its hub, Roles is as it was, and the address is left alone: the redesign writes
// to the hub, so what a hub said some other time is never taken for its word.

import { Show, createEffect } from "solid-js";
import type { JSX } from "@solidjs/web";
import { hasFeature } from "../features";
import { go, place } from "../route";
import { status } from "../sync";
import { Roles } from "./Roles";
import { RolesLedger } from "./RolesLedger";

export function RolesScreen(props: { project: string }): JSX.Element {
  createEffect(
    () => {
      const at = place();
      return !!status()?.features && !hasFeature("roles_ux_v2") && at.project === props.project && at.screen.kind === "roles" && !!at.screen.role;
    },
    (lost) => void (lost && go({ project: props.project, screen: { kind: "roles" } }, { replace: true })),
  );
  return (
    <Show when={hasFeature("roles_ux_v2")} fallback={<Roles project={props.project} />}>
      <RolesLedger project={props.project} />
    </Show>
  );
}
