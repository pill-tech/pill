// The desktop app's Menu Bar companion, the main window's half: tells the tray how many threads run and how many asks
// wait, and takes the popover's "open this" to an address of the app (`pill/desktop/src/tray.rs`). Nothing outside a
// desktop shell with the companion. The popover itself (`TrayPopover.tsx`) is its own window's alone, loaded there.

import { Show, createEffect, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { makeModel } from "../model";
import { useRows } from "../sync";
import { go, parseHash } from "../route";
import { companionApi, validRoute } from "../shell/desktopCompanion";
import type { CompanionApi } from "../shell/desktopCompanion";

/**
 * In the main window of a desktop shell with the companion: tells the tray how many threads run and how many asks wait
 * (each change once), and takes the popover's "open this" to that address of the app. Nothing anywhere else.
 */
export function DesktopCompanionSync(): JSX.Element {
  const api = companionApi();
  return <Show when={api}>{(a) => <CompanionSync api={a()} />}</Show>;
}

/**
 * Follows the popover's "open this" always (light: one listener); counts threads and asks for the tray only while the
 * Menu Bar is on, so nothing more runs in the main window with it off.
 */
function CompanionSync(props: { api: CompanionApi }): JSX.Element {
  const [trayOn, setTrayOn] = createSignal(false);
  onSettled(() => {
    void props.api.getState().then((s) => setTrayOn(s.tray_enabled), () => {});
    const offState = props.api.onState((s) => setTrayOn(!!s?.tray_enabled));
    const offNavigate = props.api.onNavigate((route) => validRoute(route) && go(parseHash(route), { under: null }));
    return () => {
      offState();
      offNavigate();
    };
  });
  return (
    <Show when={trayOn()}>
      <Pulse api={props.api} />
    </Show>
  );
}

/** The counts the tray's tooltip and badge show, told once each changes. */
function Pulse(props: { api: CompanionApi }): JSX.Element {
  const m = makeModel();
  const running = useRows("thread", () => ({ kind: "thread", where: { state: "running" } }));
  createEffect(
    () => `${running().length}:${m.asks().length}`,
    (key) => {
      const [r, w] = key.split(":").map(Number);
      void props.api.setStatus({ running: r ?? 0, waiting: w ?? 0 }).catch(() => {});
    },
  );
  return null;
}
