import type { Row } from "@pill/sync";

const NEW_DEVICE = "new-device:";
/** `device-key:{device}:{name}:{at}:{once}`, one for each time. */
const DEVICE_KEY = "device-key:";

/** The device the hub's notice says signed in, or null for any other notice. */
export function newDeviceOf(notice: Row | null | undefined): string | null {
  const from = notice?.from as Row | undefined;
  const key = notice?.key;
  return from?.kind === "hub" && typeof key === "string" && key.startsWith(NEW_DEVICE) ? key.slice(NEW_DEVICE.length) : null;
}

/** The device the hub's notice says has another key to sign in with, or null for any other notice. */
function keyReplacedOf(notice: Row | null | undefined): string | null {
  const from = notice?.from as Row | undefined;
  const key = notice?.key;
  return from?.kind === "hub" && typeof key === "string" && key.startsWith(DEVICE_KEY) ? key.slice(DEVICE_KEY.length).split(":")[0] || null : null;
}

/** Whether a notice is the hub's of a device's key replaced, and not of one that signed in. */
export const isKeyReplaced = (notice: Row | null | undefined): boolean => keyReplacedOf(notice) !== null;

/** The device a notice is about that not every device may dismiss: one that signed in, or whose key was replaced. */
export const heldNoticeDevice = (notice: Row | null | undefined): string | null => newDeviceOf(notice) ?? keyReplacedOf(notice);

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

/** What the hub calls a device whose name shows nothing, in its notice (`new_device_words`). */
export const UNNAMED = "Unnamed device";
/** How its words on a device signed in end, and on one signed out since. */
const SIGN_IT_OUT = " If you don't know it, sign it out.";
const SINCE_OUT = " It has since been signed out.";
/** The quote marks and brackets the hub's notice writes as `'`, `(` and `)` (`untrusted`, proto/src/assistant.rs). */
const QUOTES = /["`\u201C\u201D\u2018\u2019\u00AB\u00BB]/g;
const OPENS = /[[\uFF3B\u3010\u3014\u300C\u300E\u3016\u3018\u301A\u27E6\u2045\uFF62\uFE47\u298B\u298D\u298F]/g;
const CLOSES = /[\]\uFF3D\u3011\u3015\u300D\u300F\u3017\u3019\u301B\u27E7\u2046\uFF63\uFE48\u298C\u298E\u2990]/g;
const asHubWrites = (words: string): string => words.replace(QUOTES, "'").replace(OPENS, "(").replace(CLOSES, ")");

/**
 * The name the notice's own words (`said`, plain) give the device, where it has another now (`seen`): "" where they name
 * it as it is called, null where they cannot be read. A device may be renamed at any time, by itself too, and the hub
 * writes them anew only as it is signed out and its notice stays. Its system and app never change, so its name is all
 * that stands before them, the last time they are said: a name that says them too is read whole.
 */
export function cameInAs(said: string, seen: Row): string | null {
  const about = [seen.os, seen.client].filter(Boolean).join(", ");
  const then = `${about ? ` (${asHubWrites(about)})` : ""}${said.endsWith(SINCE_OUT) ? "" : " is"} signed in`;
  const at = Math.max(said.lastIndexOf(`${then} as `), said.lastIndexOf(`${then}.`));
  if (at <= 0) return null;
  const name = seenName(said.slice(0, at)) || UNNAMED;
  return name === asHubWrites((seen.name as string) || UNNAMED) ? "" : name;
}

/** The notice's own words less what they say to do, for a device signed out since, with nothing left to do about it. */
export const lessAdvice = (said: string): string => (said.endsWith(SIGN_IT_OUT) ? said.slice(0, -SIGN_IT_OUT.length) : said);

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

/** Whether `device` was let in by `by`, itself or through others it let in, those signed out too (`let_in_by`). */
function letInBy(devices: readonly Row[], device: Row, by: string): boolean {
  let at: Row | undefined = device;
  for (let n = 0; at && n < devices.length; n++) {
    const before: unknown = at.paired_by;
    if (!before) return false;
    if (before === by) return true;
    at = devices.find((d) => d.id === before);
  }
  return false;
}

/**
 * Why this screen may not dismiss a notice of a device that signed in, or whose key was replaced: it is another member's
 * device, or one that may is signed in: of a new device, one paired earlier; of a key replaced, another paired before the
 * notice, which may be one paired later than this.
 */
export type NewDeviceBlock = "other-member" | "earlier-device" | "another-device";

/**
 * Why the hub refuses `self` (this screen's device, signed in as `member`) putting `notice` away, as the record weighs
 * it (`device_notice_refused`); null where it does not. Only the member whose device it is about dismisses it, and while
 * a device of theirs to be trusted with it is signed in, only such a one, the one it is about signed out since or not. Of
 * a new device, those are the ones paired before it; of a key replaced, every other one paired by the time of the notice,
 * and of those, while there is one, only such as the device itself never let in. Null too for any other notice, and while
 * either device's row, or when the notice was written, is not known here: the hub says then.
 */
export function newDeviceDismissBlock(notice: Row | null | undefined, self: string, devices: readonly Row[], member?: string): NewDeviceBlock | null {
  const id = heldNoticeDevice(notice);
  if (!id) return null;
  const paired = (d: Row) => d.created_rev as number;
  const known = devices.filter((d) => typeof d.created_rev === "number");
  const about = known.find((d) => d.id === id);
  const signedIn = known.filter((d) => d.revoked !== true);
  const me = signedIn.find((d) => d.id === self);
  if (!about || !me) return null;
  if (!sameMember(about.member, member) || !sameMember(about.member, me.member)) return "other-member";
  const keyReplaced = isKeyReplaced(notice);
  const held = keyReplaced ? "another-device" : "earlier-device";
  const told = notice?.created_rev;
  if (keyReplaced && typeof told !== "number") return null;
  const before = (d: Row) => d.id !== id && (keyReplaced ? paired(d) <= (told as number) : paired(d) < paired(about));
  const apart = (d: Row) => !keyReplaced || !letInBy(devices, d, id);
  const theirs = signedIn.filter((d) => sameMember(about.member, d.member) && before(d));
  if (before(me)) return !apart(me) && theirs.some(apart) ? held : null;
  return theirs.length ? held : null;
}
