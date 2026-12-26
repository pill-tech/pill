// The question before this computer lets go of the other device it is connected to (the desktop app alone): asked by every
// way out of a pairing that still holds, in Settings, over a first sync that cannot reach it, and where its sign-in could
// not be read. It goes by the shell's own facts, so it stands with no hub behind it too.

import { createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Confirm } from "../kit/Sheet";
import { status } from "../sync";
import { otherKnown, otherNow } from "./OtherName";
import { leaveOther } from "./leave";
import { leaveWords } from "./workspace";

export function DisconnectOther(props: { open: boolean; onClose: () => void }): JSX.Element {
  // Letting go waits a few seconds on a device that is away: said on the button, and nothing else is taken meanwhile.
  const [busy, setBusy] = createSignal(false);
  const other = () => (otherKnown() ? otherNow() : "the other device");
  return (
    <Confirm
      open={props.open}
      title={`Disconnect from ${other()}?`}
      lead={leaveWords(other(), status()?.waiting ?? 0)}
      ok={busy() ? "Disconnecting" : "Disconnect"}
      danger
      busy={busy()}
      onCancel={() => !busy() && props.onClose()}
      onOk={() => {
        if (busy()) return;
        setBusy(true);
        void leaveOther();
      }}
    />
  );
}
