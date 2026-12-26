// The other computer's name, while the desktop app is connected to it: as its hub's own machine says it, and kept by the
// shell, so Settings names it at once at the next launch and while it is out of reach.

import { Show, createEffect, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { useRow, useRows } from "../sync";
import { str } from "../ui";
import { desktopWorkspace, otherName } from "./workspace";
import type { DesktopWorkspace } from "./workspace";

const [heard, setHeard] = createSignal("", { ownedWrite: true });
/** The other computer as it is named now: as last heard, never blank. */
export const otherNow = (): string => heard() || otherName(desktopWorkspace());
/** Whether any name of it was ever heard. */
export const otherKnown = (): boolean => !!(heard() || desktopWorkspace()?.name);

/** Follows it, in the main window; nothing anywhere else. */
export function OtherNameSync(): JSX.Element {
  const shell = desktopWorkspace();
  return <Show when={shell?.mode === "connected" ? shell : null}>{(w) => <Follow shell={w()} />}</Show>;
}

function Follow(props: { shell: DesktopWorkspace }): JSX.Element {
  const workspaces = useRows("workspace", () => ({ kind: "workspace" }));
  const node = useRow("node", () => str(workspaces()[0]?.local_node) || null);
  createEffect(
    () => str(node()?.name).trim(),
    (name) => {
      if (!name) return;
      setHeard(name);
      if (name !== props.shell.name) void props.shell.rename(name).catch(() => {});
    },
  );
  return null;
}
