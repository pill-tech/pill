import type { Row } from "@pill/sync";

const NEW_DEVICE = "new-device:";

/** The device the hub's notice says signed in, or null for any other notice. */
export function newDeviceOf(notice: Row | null | undefined): string | null {
  const from = notice?.from as Row | undefined;
  const key = notice?.key;
  return from?.kind === "hub" && typeof key === "string" && key.startsWith(NEW_DEVICE) ? key.slice(NEW_DEVICE.length) : null;
}

/** The device's name, or "" where it has none to be seen: blank, or of characters drawn as nothing. */
export function seenName(name: string): string {
  return /[^\s\p{C}\p{Default_Ignorable_Code_Point}]/u.test(name) ? name.trim() : "";
}

/**
 * Whether the hub refuses `self` (this screen's device) putting `notice` away, as the record weighs it
 * (`new_device_refused`): while a device paired before the new one is signed in, only such a one dismisses its notice.
 * False for any other notice, and while either device's row is not known here: the hub says then.
 */
export function cannotDismissNewDevice(notice: Row | null | undefined, self: string, devices: readonly Row[]): boolean {
  const id = newDeviceOf(notice);
  if (!id) return false;
  const signedIn = devices.filter((d) => d.revoked !== true && typeof d.created_rev === "number");
  const paired = (d: Row) => d.created_rev as number;
  const about = signedIn.find((d) => d.id === id);
  const me = signedIn.find((d) => d.id === self);
  if (!about || !me || paired(me) < paired(about)) return false;
  return signedIn.some((d) => paired(d) < paired(about));
}
