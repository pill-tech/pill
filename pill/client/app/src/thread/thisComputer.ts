// "This computer" as a live read (CU 8; Hive's ruling on P2-6): `isThisComputer` (`thread/cua.ts`, kept pure for its
// tests) fed by where the app runs, the frame and the hub's own machine. One hook for every place that asks it: the
// thread's computer use, the ask's computer use part and a machine's Places pages.

import type { Accessor } from "solid-js";
import { useRows } from "../sync";
import { phone } from "../route";
import { str } from "../ui";
import { hubIsThisComputer } from "../shell/link";
import { isThisComputer } from "./cua";

/**
 * Whether machine `node` is this computer: never on a phone and never in a browser, which runs no node; only in the
 * desktop app on the hub's own machine (`local_node`), when `node` is that machine; never while the app here is
 * connected to another device, whose machine that is. Where it is, a line names no machine:
 * "In System Settings, turn on Pill." for the CU lead (`accessLead`), which says nothing at all when the machine names
 * no app. Files' own lead (`leadLine`) still says where System Settings opens then ("System Settings opens on <name>."),
 * which a node never leaves it to: it always sends `permission_subject`.
 */
export function useThisComputer(node: () => string): Accessor<boolean> {
  const workspaces = useRows("workspace", () => ({ kind: "workspace" }));
  const desktop = typeof document === "undefined" ? false : hubIsThisComputer();
  return () => isThisComputer({ phone: phone(), desktop, node: node(), localNode: str(workspaces()[0]?.local_node) });
}
