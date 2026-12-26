// "Connected to", in the desktop app: whose Pill this computer shows, and the way to change it. The same row in General
// and in Devices, whichever it is. It is drawn from the shell's own facts, so it is there, and works, while the other
// device is out of reach or signed this one out.

import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Btn } from "../kit/Button";
import { Row as KitRow } from "../kit/Row";
import { joinOffered } from "../onboarding/flow/offered";
import { openOnboarding } from "../onboarding/parts";
import { DisconnectOther } from "../shell/DisconnectOther";
import { otherNow } from "../shell/OtherName";
import { capital, desktopWorkspace, thisWord } from "../shell/workspace";
import { LRow } from "./DetailParts";

export const CONNECTED_TO = "Connected to";
/** What a person might type for it in the search of Settings. */
export const CONNECTED_FINDS = { name: CONNECTED_TO, words: "connect another device computer change switch reset start over choose again sign out disconnect log out", path: [] as string[] };

/** Whether the row is drawn: always while connected to another device, and while Pill runs here where that is offered. */
export const connectedToDrawn = (): boolean => desktopWorkspace()?.mode === "connected" || (desktopWorkspace()?.mode === "local" && joinOffered());

/** `kit`: as a row of Devices' lists; else of General's. */
export function ConnectedTo(props: { kit?: boolean }): JSX.Element {
  const [asking, setAsking] = createSignal(false);
  const connected = () => desktopWorkspace()?.mode === "connected";
  const value = () => (connected() ? otherNow() : capital(thisWord()));
  const change = () => (connected() ? setAsking(true) : openOnboarding("join"));
  const Change = () => (
    <Btn class="sys-change" aria-label="Change device" onClick={change}>
      Change
    </Btn>
  );
  return (
    <Show when={connectedToDrawn()}>
      <Show when={props.kit} fallback={<LRow name={CONNECTED_TO} value={value()} end={<Change />} data={{ "data-connected-to": "" }} />}>
        <li data-connected-to="">
          <KitRow
            name={CONNECTED_TO}
            trail={
              <>
                <span class="u-set-v">{value()}</span>
                <Change />
              </>
            }
          />
        </li>
      </Show>
      <DisconnectOther open={asking()} onClose={() => setAsking(false)} />
    </Show>
  );
}
