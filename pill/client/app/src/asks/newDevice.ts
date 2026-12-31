import type { Row } from "@pill/sync";

const NEW_DEVICE = "new-device:";

/** The device the hub's notice says signed in, or null for any other notice. */
export function newDeviceOf(notice: Row | null | undefined): string | null {
  const from = notice?.from as Row | undefined;
  const key = notice?.key;
  return from?.kind === "hub" && typeof key === "string" && key.startsWith(NEW_DEVICE) ? key.slice(NEW_DEVICE.length) : null;
}

/** The most characters of a device's name shown, as in the hub's own notice. */
const NAME_MOST = 80;
/** Drawn as a space: a control character, or the blank Braille pattern, which is no white space to Unicode. */
const AS_SPACE = /[\u0000-\u001F\u007F-\u009F\u2800]/g;
/**
 * Drawn as nothing, though it may hide words or turn their order: zero-width and direction marks, fillers, tags. Never
 * the two joiners (U+200C, U+200D), which the hub's notice keeps too: a joined emoji and Persian are spelled with them.
 */
const DROPPED = /[\u00AD\u034F\u061C\u115F\u1160\u180E\u200B\u200E\u200F\u202A-\u202E\u2060-\u2069\u3164\uFEFF\uFFA0\uFFF9-\uFFFB\u{E0000}-\u{E007F}]/gu;

/** A device's name as it is safe to show in one line, or "" where nothing of it would be seen. Whoever paired it chose it. */
export function seenName(name: string): string {
  const said = name.replace(AS_SPACE, " ").replace(DROPPED, "").replace(/\s+/gu, " ").trim();
  if (!/[^\s\p{C}\p{Default_Ignorable_Code_Point}]/u.test(said)) return "";
  return [...said].slice(0, NAME_MOST).join("").trimEnd();
}

/**
 * A device with all that whoever paired it chose of it (its name, its system, what it runs in) as it is safe to show: the
 * one row a new device's card, its line in a list and its sign-out question are drawn from. Empty where nothing is said.
 */
export function seenDevice(device: Row): Row {
  const seen = (said: unknown) => (typeof said === "string" ? seenName(said) : "");
  return { ...device, name: seen(device.name), os: seen(device.os), client: seen(device.client) };
}

/**
 * Whether the notice's own words (`said`, plain) name the device as it is called now. The hub wrote them as it signed in
 * and never again until it is signed out, and a device may be renamed at any time, by itself too.
 */
export const namedAsNow = (said: string, seen: Row): boolean => said.startsWith((seen.name as string) || "Unnamed device");

/** How a new device stands, as its notice says it: signed out since, this very screen, on the line now, or signed in. */
export type NewDeviceState = "signed-out" | "here" | "active" | "signed-in";

/** `self`: this screen's device. `kept`: whether the hub says who is on the line (`device_last_active`, deviceState.ts). */
export function newDeviceState(device: Row, self: string, kept: boolean): NewDeviceState {
  if (device.revoked === true) return "signed-out";
  if (device.id === self) return "here";
  return kept && device.connected === true ? "active" : "signed-in";
}

/** Whether two devices, or a device and a member, are one member's: one that names no member may be anyone's (`same_member`). */
export function sameMember(a: unknown, b: unknown): boolean {
  return !a || !b || a === b;
}

/** Why this screen may not dismiss a new device's notice: it is another member's device, or one paired before it is signed in. */
export type NewDeviceBlock = "other-member" | "earlier-device";

/**
 * Why the hub refuses `self` (this screen's device, signed in as `member`) putting `notice` away, as the record weighs
 * it (`new_device_refused`); null where it does not. Only the new device's own member dismisses its notice; and while a
 * device of theirs paired before it is signed in, only such a one, the new one signed out since or not. Null too for any
 * other notice, and while either device's row is not known here: the hub says then.
 */
export function newDeviceDismissBlock(notice: Row | null | undefined, self: string, devices: readonly Row[], member?: string): NewDeviceBlock | null {
  const id = newDeviceOf(notice);
  if (!id) return null;
  const paired = (d: Row) => d.created_rev as number;
  const known = devices.filter((d) => typeof d.created_rev === "number");
  const about = known.find((d) => d.id === id);
  const signedIn = known.filter((d) => d.revoked !== true);
  const me = signedIn.find((d) => d.id === self);
  if (!about || !me) return null;
  if (!sameMember(about.member, member) || !sameMember(about.member, me.member)) return "other-member";
  if (paired(me) < paired(about)) return null;
  return signedIn.some((d) => d.id !== id && sameMember(about.member, d.member) && paired(d) < paired(about)) ? "earlier-device" : null;
}
