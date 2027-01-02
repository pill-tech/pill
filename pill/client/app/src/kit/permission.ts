// The permission row's words (rulings 17 and 18; the Settings chapter's "The permission row"): one table keyed by
// `permission_kind`, owned by the shared row and read by Files, Settings and the computer use card. Files gets the
// full form (a sentence that names the machine and the program holding the grant, and the steps); Settings gets the
// short line. Pure, so the node tests read it with no page (test/kit-words.test.mjs).
//
// Never red: needing a permission is not a fault, so no word here carries the fault colour except "Can't be read" in
// Files, the one place it uses it (spec 7.6). A Linux or Windows machine never reads a macOS word.

import { t } from "../i18n/t";
import { wordsBy } from "./wordsBy";

export type PermissionKind = "macos_removable_volumes" | "macos_full_disk_access" | "macos_files_and_folders" | "os_denied" | "tccd_interrupted";
export type PlaceStatus = "ready" | "needs_permission" | "unreadable" | "unmounted";
export type PlaceKind = "home" | "internal" | "external" | "removable" | "network" | "folder";

/** What a row says, whatever it is named after. */
export interface PermissionSays {
  /** The state word, alone (ruling 18). */
  word: string;
  /** The word stands in the way: name weight in the text colour. Otherwise it is quiet (ruling 37). */
  stands: boolean;
  /** The row's one icon (a sprite id). Never in the fault colour. */
  icon: string;
  /** The short line under the name (Settings), one sentence, no full stop. */
  line: string;
  /** The full sentence (Files), with its full stop. "" where the row has none. */
  text: string;
  /** "How to allow it", in order. Empty off macOS and where there is nothing to turn on. */
  steps: string[];
  /** There is no switch to turn on (macOS 27.3): its steps are offered wherever it is drawn, and no lead says to turn it on. */
  byHand?: boolean;
  /** Only Files' "Can't be read": the word in the fault colour. */
  fault?: boolean;
  /** The pill at the row's end, when the member can act. */
  press?: Press;
}

/** A pill that answers a press (ruling 31): its label, its name for a screen reader, and what it says once pressed. */
export interface Press {
  label: string;
  name: string;
  /** Said for two seconds at the same width, then the label returns ("Opened", "Asked"). */
  after?: string;
  /** Said while the answer is out, disabled and busy, for at most 15 seconds ("Checking"). */
  busy?: string;
}

/** A machine as the row needs it: its name, its system, and whether it is the one this screen runs on. */
export interface Machine {
  name: string;
  os: string;
  here?: boolean;
  /** Its macOS, by number (`27.3`), and the app its permissions are listed under, as it reports them. */
  macos?: string;
  app?: string;
  /** Its Accessibility is allowed for some apps alone. */
  some?: boolean;
}

const isMac = (os: string) => /^mac/i.test(os.trim()) || os.trim().toLowerCase() === "darwin";
const isWindows = (os: string) => /^win/i.test(os.trim());
const leaf = (path: string) => path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
const listed = (names: string[]) => (names.length < 2 ? names.join("") : t("common.kit.listLast", { list: names.slice(0, -1).join(t("common.kit.listComma")), last: names[names.length - 1]! }));

/** The words of a place's state (ruling 18). */
export const PLACE_WORDS = wordsBy({ ready: "common.kit.perm.allowed", needs_permission: "common.kit.perm.needsAccess", unreadable: "common.kit.perm.cantRead", unmounted: "common.kit.perm.notConnected", checking: "common.kit.perm.checking", unasked: "common.kit.perm.notAsked" });
/** The words of a computer use permission (ruling 18). */
export const CUA_WORDS = wordsBy({ granted: "common.kit.perm.granted", needed: "common.kit.perm.needed", not_granted: "common.kit.perm.notGranted", checking: "common.kit.perm.checking", restart: "common.kit.perm.restart", signed_in: "common.kit.perm.signedIn", not_found: "common.kit.perm.notFound" });

/** A drive's or a folder's kind, as its row's second line says it while it can be read. */
export function placeKindWords(kind: PlaceKind | string | undefined, os: string): string {
  if (kind === "home") return t("common.kit.perm.home");
  if (kind === "internal") return isMac(os) ? t("common.kit.perm.macDisk") : isWindows(os) ? t("common.kit.perm.systemDrive") : t("common.kit.perm.systemDisk");
  if (kind === "removable") return t("common.kit.perm.usb");
  if (kind === "network") return t("common.kit.perm.network");
  if (kind === "folder") return t("common.kit.perm.canRead");
  return t("common.kit.perm.external");
}

/** The icon of a place by its kind: the house, a drive, a USB drive, a network drive, a folder. */
export function placeIcon(kind: PlaceKind | string | undefined): string {
  if (kind === "home") return "i-home";
  if (kind === "removable") return "i-usb";
  if (kind === "network") return "i-netdrive";
  if (kind === "folder") return "i-folder";
  return "i-drive";
}

/** A drive or a folder as the wire gives it (`files.volumes`, a `PathJump`, a `ReadFailure`). */
export interface Place {
  name: string;
  status: PlaceStatus | string;
  kind?: PlaceKind | string;
  path?: string;
  permission_kind?: PermissionKind | string | null;
  permission_subject?: string | null;
  hint?: string | null;
  denied?: ReadonlyArray<{ path: string; permission_kind?: string | null }> | null;
  /** "Check again" is out: the row reads "Checking". */
  busy?: boolean;
}

/**
 * What a drive's or a folder's row says (ruling 17): the word, the short line for Settings, the full sentence and
 * the steps for Files. `subject`: the program holding the grant, as the machine reports it; "pill-node" when none is.
 */
export function placeSays(p: Place, m: Machine): PermissionSays {
  const os = m.os ?? "";
  const mac = isMac(os);
  const app = (p.permission_subject ?? "").trim() || "pill-node";
  const icon = placeIcon(p.kind);
  const again: Press = { label: t("common.kit.perm.checkAgain"), name: t("common.kit.perm.checkAgainName", { name: p.name }), busy: PLACE_WORDS.checking };
  // Asked again, it keeps its steps: who follows them still has them, and they do not fold away under the press.
  if (p.busy) return { word: PLACE_WORDS.checking, stands: false, icon, line: placeKindWords(p.kind, os), text: "", steps: placeSays({ ...p, busy: false }, m).steps, press: again };
  if (p.status === "ready") return { word: PLACE_WORDS.ready, stands: false, icon, line: placeKindWords(p.kind, os), text: "", steps: [] };
  if (p.status === "unmounted")
    return { word: PLACE_WORDS.unmounted, stands: true, icon: "i-plug", line: t("common.kit.perm.gone", { name: p.name }), text: t("common.kit.perm.goneText", { machine: m.name }), steps: [], press: again };
  if (p.status === "unreadable") {
    const net = p.kind === "network";
    return {
      word: PLACE_WORDS.unreadable,
      stands: true,
      icon,
      line: net ? t("common.kit.perm.silent", { name: p.name }) : t("common.kit.perm.unread", { name: p.name }),
      text: net ? t("common.kit.perm.silentText", { name: p.name, machine: m.name }) : t("common.kit.perm.unreadText", { name: p.name }),
      steps: [],
      fault: true,
      press: again,
    };
  }
  // Needs access: a lock, never red.
  const first = t("common.kit.perm.openOn", { machine: m.name });
  const base = { word: PLACE_WORDS.needs_permission, stands: true, icon: "i-lock", press: again };
  const kind = p.permission_kind ?? "";
  if (mac && kind === "macos_removable_volumes")
    return { ...base, line: t("common.kit.perm.volumesLine"), text: t("common.kit.perm.volumesText", { app, machine: m.name }), steps: [first, t("common.kit.perm.goFolders"), t("common.kit.perm.volumesUnder", { app })] };
  if (mac && kind === "macos_files_and_folders") {
    const what = p.denied?.length ? listed(p.denied.map((d) => leaf(d.path))) : leaf(p.path || p.name);
    return { ...base, line: t("common.kit.perm.foldersLine", { what }), text: t("common.kit.perm.foldersText", { app, what, machine: m.name }), steps: [first, t("common.kit.perm.goFolders"), t("common.kit.perm.foldersUnder", { app, what })] };
  }
  if (mac && kind === "macos_full_disk_access") {
    const disk = { ...base, line: t("common.kit.perm.diskLine"), text: t("common.kit.perm.diskText", { app, machine: m.name }) };
    const go = [first, t("common.kit.perm.goDisk")];
    // From 27.3 the app is added with +: the setup guide's own steps, after the one that gets to its list.
    const [, ...add] = overrideSteps("full_disk_access", m.macos, app);
    return add.length ? { ...disk, steps: [...go, ...add], byHand: true } : { ...disk, steps: [...go, t("common.kit.perm.turnOn", { app })] };
  }
  // Ruling 17: "Needs access" in both places, though macOS has not answered.
  if (mac && kind === "tccd_interrupted") return { ...base, line: t("common.kit.perm.quietLine"), text: t("common.kit.perm.quietText", { machine: m.name }), steps: [] };
  if (isWindows(os)) return { ...base, line: t("common.kit.perm.accountLine"), text: t("common.kit.perm.windowsText", { name: p.name, machine: m.name }), steps: [] };
  // `os_denied`, a macOS kind on another system, or no kind at all: the account's own permissions.
  return { ...base, line: t("common.kit.perm.accountLine"), text: t("common.kit.perm.accountText", { machine: m.name, path: p.path || p.name }), steps: [] };
}

/** A computer use permission, as the machine reports it. */
export interface CuaPermission {
  id: string;
  state: "granted" | "denied" | "unknown" | "restart" | string;
}

/** The computer use permissions: their names, what each is for, and what the member does about one on a Mac. */
export const CUA_PERMISSIONS: Readonly<Record<string, { readonly name: string; readonly what: string; need?: boolean; press?: "open" | "allow"; readonly how?: string }>> = {
  accessibility: Object.assign(wordsBy({ name: "common.kit.perm.access.name", what: "common.kit.perm.access.what" }), { need: true, press: "open" as const }),
  screen_recording: Object.assign(wordsBy({ name: "common.kit.perm.screen.name", what: "common.kit.perm.screen.what" }), { need: true, press: "open" as const }),
  automation: Object.assign(wordsBy({ name: "common.kit.perm.automation.name", what: "common.kit.perm.automation.what" }), { press: "allow" as const }),
  full_disk_access: Object.assign(wordsBy({ name: "common.kit.perm.disk.name", what: "common.kit.perm.disk.what" }), { press: "open" as const }),
  desktop_session: Object.assign(wordsBy({ name: "common.kit.perm.desktop.name", what: "common.kit.perm.desktop.what", how: "common.kit.perm.desktop.how" }), { need: true }),
  administrator_apps: wordsBy({ name: "common.kit.perm.admin.name", what: "common.kit.perm.admin.what", how: "common.kit.perm.admin.how" }),
};

/**
 * What a computer use permission's row says (ruling 18): "Granted", "Needed", "Not granted", "Checking", "Restart
 * required"; on Windows "Signed in" and "Not found" for the desktop session. `on`: computer use is switched on.
 */
export function cuaSays(p: CuaPermission, m: Machine, on = true): PermissionSays | null {
  const k = CUA_PERMISSIONS[p.id];
  if (!k) return null;
  const win = isWindows(m.os ?? "");
  const mac = isMac(m.os ?? "");
  // Linux lists none of these; Windows has no macOS permission.
  if (!mac && !win) return null;
  if (win && k.press) return null;
  if (mac && !k.press) return null;
  const base = { line: k.what, text: "", steps: [] as string[] };
  if (p.state === "granted") return { ...base, word: win && p.id === "desktop_session" ? CUA_WORDS.signed_in : CUA_WORDS.granted, stands: false, icon: "i-check" };
  if (p.state === "restart") return { ...base, word: CUA_WORDS.restart, stands: true, icon: "i-lock" };
  const stands = !!k.need && on;
  if (win) return { ...base, line: k.how ?? k.what, word: p.id === "desktop_session" ? CUA_WORDS.not_found : k.need ? CUA_WORDS.needed : CUA_WORDS.not_granted, stands, icon: stands ? "i-lock" : "i-minus" };
  if (p.state === "unknown" && k.need) return { ...base, word: CUA_WORDS.checking, stands: false, icon: "i-minus" };
  const open = k.press === "open" || p.state !== "unknown";
  const press: Press = open ? { label: t("common.kit.perm.openSettings"), name: t("common.kit.perm.openSettingsFor", { name: k.name }), after: t("common.kit.perm.opened") } : { label: t("common.allow"), name: t("common.kit.perm.allowName", { name: k.name }), after: t("common.kit.perm.asked") };
  return { ...base, word: k.need ? CUA_WORDS.needed : CUA_WORDS.not_granted, stands, icon: stands ? "i-lock" : "i-minus", press };
}

/**
 * The line under a permission list's title while a row can be fixed in System Settings (macOS only): the program to
 * turn on, as the machine reports it, else where System Settings opens. "" off macOS.
 */
export function leadLine(m: Machine, subject?: string | null): string {
  if (!isMac(m.os ?? "")) return "";
  const name = (subject ?? "").trim();
  if (!name) return t("common.kit.perm.leadOpens", { machine: m.name });
  return m.here ? t("common.kit.perm.leadHere", { app: name }) : t("common.kit.perm.leadOn", { machine: m.name, app: name });
}

// ── What is pressed in System Settings, by macOS version ──

/** The permissions the setup guide's Permissions step lists, easiest first, broadest last. */
export type MacPermission = "notifications" | "screen_recording" | "accessibility" | "full_disk_access";

/** Each by what it lets Pill do: macOS has renamed Accessibility twice in a year, and what it does has not changed. */
export const MAC_PERMISSIONS: Readonly<Record<MacPermission, { readonly name: string; readonly line: string; icon: string }>> = {
  notifications: Object.assign(wordsBy({ name: "common.kit.perm.notify.does", line: "common.kit.perm.notify.why" }), { icon: "i-bubble" }),
  screen_recording: Object.assign(wordsBy({ name: "common.kit.perm.screen.does", line: "common.kit.perm.screen.why" }), { icon: "i-eye" }),
  accessibility: Object.assign(wordsBy({ name: "common.kit.perm.access.does", line: "common.kit.perm.access.why" }), { icon: "i-pick" }),
  full_disk_access: Object.assign(wordsBy({ name: "common.kit.perm.disk.does", line: "common.kit.perm.disk.why" }), { icon: "i-folder" }),
};

/**
 * Whether this macOS (`27.3`) gives Accessibility and Full Disk Access by adding the app with +, with no switch to turn
 * on (the node's `mac_rules::MacVersion::overrides`). By number, so 27.10 is after 27.3; one not known has the switch.
 */
export function addedByHand(macos: string | null | undefined): boolean {
  const m = /^(\d+)(?:\.(\d+))?(?:\.\d+)*$/.exec((macos ?? "").trim());
  if (!m) return false;
  const [major, minor] = [Number(m[1]), Number(m[2] ?? 0)];
  return major > 27 || (major === 27 && minor >= 3);
}

/** The steps in System Settings where there is no switch (macOS 27.3 and later), in order; none where there is one. */
export function overrideSteps(id: string, macos: string | null | undefined, app: string): string[] {
  if (!addedByHand(macos)) return [];
  const it = app.trim() || "Pill";
  if (id === "accessibility") return [t("common.kit.perm.plusThen", { app: it }), t("common.kit.perm.override"), t("common.kit.perm.overrideOk")];
  if (id === "full_disk_access") return [t("common.kit.perm.clickDisk"), t("common.kit.perm.plusChoose", { app: it }), t("common.kit.perm.bypass"), t("common.kit.perm.bypassOk")];
  return [];
}

/** What is left where Accessibility is allowed for some apps alone: the app is in macOS's list by then, so it is not added. */
export const allAppsLine = (app: string): string => t("common.kit.perm.allApps", { app: app.trim() || "Pill" });

/** What is left to do once a permission was asked for: one sentence, or the steps in order. `as`: macOS was answered no
 *  (`refused`), or allowed it for some apps alone (`some`). */
export function macHow(id: MacPermission, macos: string | null | undefined, app: string, as?: "refused" | "some"): string[] {
  const it = app.trim() || "Pill";
  if (as === "some") return [allAppsLine(app)];
  if (id === "notifications") return [as === "refused" ? t("common.kit.perm.notifyRefused", { app: it }) : t("common.kit.perm.notifyAnswer")];
  const steps = overrideSteps(id, macos, app);
  return steps.length ? steps : [t("common.kit.perm.leadHere", { app: it })];
}

/** Every word a permission row can say on a machine that is not a Mac must not name macOS: a check for the tests. */
export const MAC_WORDS = /\b(macOS|System Settings|Privacy & Security|Full Disk Access|Removable Volumes|Files and Folders|Device Control and Data Access|System & App Protection Override|Override System Protections|Bypass System Protections|Choose Apps)\b/;
