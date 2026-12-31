// "Sign out" on the hub's notice of a new device, behind the confirm Settings > Devices asks; and which notices this
// device may not dismiss.

import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { send, status, useRow, useRowsIn } from "../sync";
import { selfDevice } from "../shell/leave";
import { plainWords } from "../shell/refusals";
import { Confirm } from "../kit/Sheet";
import { toast } from "../kit/Toast";
import { str } from "../ui";
import { cannotDismissNewDevice, newDeviceOf, seenName } from "./newDevice";
import { isPastNotice } from "./noticeRow";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";

/**
 * Whether a notice is not this device's to dismiss: read live, as devices are paired and signed out. `unknown`: what a
 * new device's notice is told while the devices, or which one this is, are still on their way. A list says true, so
 * Clear all pressed as the page opens never takes with it a notice the hub would hand back.
 */
export function useNotDismissable(unknown = false): (notice: Row | null | undefined) => boolean {
  const { rows: devices, loaded } = useRowsIn("device", () => ({ kind: "device" }));
  const known = () => loaded() && (selfDevice() !== "" || !!status()?.caughtUp);
  return (notice) => newDeviceOf(notice) !== null && (known() ? cannotDismissNewDevice(notice, selfDevice(), devices()) : unknown);
}

export function SignOutNewDevice(props: { notice: Row | null | undefined; class: string; onDone: () => void }): JSX.Element {
  const device = useRow("device", () => newDeviceOf(props.notice));
  // Only the member who paired it can sign it out.
  const offered = () => {
    const d = device();
    return !!d && d.revoked !== true && str(d.id) !== selfDevice() && str(d.member) === str(status()?.member);
  };
  /** What it is called, as its notice says it: "Unnamed device" where its name is none. */
  const called = () => seenName(str(device()?.name)) || t("inbox.notice.unnamedDevice");
  const [asking, setAsking] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const signOut = async () => {
    const id = str(device()?.id);
    const name = called();
    const notice = str(props.notice?.id);
    setBusy(true);
    const failed = await send("device.revoke", { device: id }).answer.then(
      (a) => (a.ok ? "" : plainWords(a.reason, t("inbox.notice.notSignedOut"))),
      () => t("inbox.notice.notSignedOut"),
    );
    setBusy(false);
    setWhy(failed);
    if (failed) return;
    setAsking(false);
    toast(t("inbox.notice.signedOut", { name }));
    // The hub puts the notice away as the device is signed out; one from before it did is asked to.
    if (props.notice && !isPastNotice(props.notice)) send("notice.dismiss", { notice }).answer.catch(() => {});
    props.onDone();
  };
  return (
    <Show when={offered()}>
      <button type="button" class={props.class} onClick={() => (setWhy(""), setAsking(true))}>
        {t("inbox.notice.signOutDevice")}
      </button>
      <Confirm
        open={asking()}
        title={t("inbox.notice.signOutName", { name: called() })}
        lead={t("inbox.notice.signOutLead")}
        ok={t("inbox.notice.signOut")}
        danger
        busy={busy()}
        why={why()}
        onCancel={() => setAsking(false)}
        onOk={() => void signOut()}
      />
    </Show>
  );
}
