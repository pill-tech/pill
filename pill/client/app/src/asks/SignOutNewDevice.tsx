// "Sign out" on the hub's notice of a new device, behind the confirm Settings > Devices asks; and which notices this
// device may not dismiss, and why.

import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { send, status, useRow, useRowsIn } from "../sync";
import { hasFeature } from "../features";
import { deviceLineOf, runsOf } from "../settings/deviceState";
import { selfDevice } from "../shell/leave";
import { plainWords } from "../shell/refusals";
import { fieldId } from "../kit/Field";
import { Confirm } from "../kit/Sheet";
import { toast } from "../kit/Toast";
import { str } from "../ui";
import { heldNoticeDevice, newDeviceDismissBlock, newDeviceOf, sameMember, seenDevice, seenName } from "./newDevice";
import type { NewDeviceBlock } from "./newDevice";
import { isPastNotice } from "./noticeRow";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";

/** Why a notice is not this device's to dismiss, or null: read live, as devices are paired and signed out. `known`: whether that can be told yet. */
export function useDismissBlock(): { known: () => boolean; block: (notice: Row | null | undefined) => NewDeviceBlock | null } {
  const { rows: devices, loaded } = useRowsIn("device", () => ({ kind: "device" }));
  return {
    known: () => loaded() && (selfDevice() !== "" || !!status()?.caughtUp),
    block: (notice) => (heldNoticeDevice(notice) === null ? null : newDeviceDismissBlock(notice, selfDevice(), devices(), str(status()?.member))),
  };
}

/**
 * Whether a notice in a list is not this device's to dismiss (`useDismissBlock`). One of a device that signed in, or
 * whose key was replaced, is held back while the devices, or which one this is, are still on their way: Clear all
 * pressed as the page opens never takes with it a notice the hub would hand back.
 */
export function useNotDismissable(): (notice: Row | null | undefined) => boolean {
  const { known, block } = useDismissBlock();
  return (notice) => heldNoticeDevice(notice) !== null && (!known() || block(notice) !== null);
}

/** Said where Dismiss would stand. */
export const dismissBlockWords = (block: NewDeviceBlock): string => {
  if (block === "other-member") return t("inbox.notice.otherMember");
  return block === "another-device" ? t("inbox.notice.anotherDevice") : t("inbox.notice.earlierDevice");
};

/** Whether this screen may sign a device out: one signed in, not itself, and only the member who paired it; one that names no member, any (`device_revoke`). */
export function canSignOut(d: Row | null | undefined): boolean {
  return !!d && d.revoked !== true && str(d.id) !== selfDevice() && sameMember(d.member, status()?.member);
}

export function SignOutNewDevice(props: { notice: Row | null | undefined; class: string; onDone: () => void }): JSX.Element {
  const device = useRow("device", () => newDeviceOf(props.notice));
  const offered = () => canSignOut(device());
  /** What it is called, as its notice says it: "Unnamed device" where its name is none. */
  const called = () => seenName(str(device()?.name)) || t("inbox.notice.unnamedDevice");
  const id = fieldId("nd-so");
  /** Which one it is, as Settings asks of any (`signOutWhich`): what it runs and when it was last active. */
  const which = () => {
    const d = device() ? seenDevice(device()!) : null;
    if (!d) return "";
    return hasFeature("device_last_active") ? deviceLineOf(d, false, Date.now(), true) : runsOf(d);
  };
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
    // The hub puts the notice away as the device is signed out, or keeps it, saying so, where this device could not have
    // dismissed it. One from before it did either is asked to.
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
        lead=""
        describedBy={which() ? `${id}-which ${id}-undo` : `${id}-undo`}
        ok={t("inbox.notice.signOut")}
        danger
        busy={busy()}
        why={why()}
        onCancel={() => setAsking(false)}
        onOk={() => void signOut()}
      >
        <Show when={which()}>
          <p class="u-sheet-d" id={`${id}-which`}>
            <bdi>{which()}</bdi>
          </p>
        </Show>
        <p class="u-sheet-d" id={`${id}-undo`}>
          {t("inbox.notice.signOutLead")}
        </p>
      </Confirm>
    </Show>
  );
}
