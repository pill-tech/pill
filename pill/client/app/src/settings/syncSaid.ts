// What `@pill/sync` says of the vault (`vault.ts`: a grant, a source's health and errors, when it synced, a field's name, what
// is wrong with one), in the language the app speaks. That package is the wire's and has no language, so each is known by
// its English there, as `secret-form/say.ts` does for the form. In English every one is as that package wrote it.

import { localeNow } from "../i18n/current";
import type { Key } from "../i18n/types";
import { t } from "../i18n/t";
import { timeWords } from "../i18n/timeWords";
import "../i18n/catalogs/en/settingsInline";
import { factComma } from "./commas";

/** Each by its English. One said in two senses there has one word here for both. */
export const SYNC_SAYS = {
  // How a grant reads (`ACCESS_WORDS`).
  "Ask each time": "settingsInline.sync.askEachTime",
  "Always allow": "settingsInline.sync.alwaysAllow",
  // An item's kind (`KIND_NAMES`), and what an earlier version of one names (`toldOf`).
  Secret: "settingsInline.sync.secret",
  "API key": "settingsInline.sync.apiKey",
  Password: "settingsInline.sync.password",
  "One-time code": "settingsInline.sync.totp",
  Card: "settingsInline.sync.card",
  Custom: "settingsInline.sync.custom",
  Name: "settingsInline.sync.name",
  Issuer: "settingsInline.sync.issuer",
  Username: "settingsInline.sync.username",
  Account: "settingsInline.sync.account",
  Websites: "settingsInline.sync.websites",
  Fields: "settingsInline.sync.fields",
  // A source's health, and an item's state (`HEALTH_WORDS`, `SYNC_STATE_WORDS`).
  Conflicts: "settingsInline.sync.conflicts",
  "Sending changes": "settingsInline.sync.sending",
  Synced: "settingsInline.sync.synced",
  "Not synced yet": "settingsInline.sync.notSynced",
  Behind: "settingsInline.sync.behind",
  "Action needed": "settingsInline.sync.actionNeeded",
  "Mass removal held": "settingsInline.sync.massHeld",
  "Pill Vault can't be read": "settingsInline.sync.vaultUnread",
  Paused: "settingsInline.sync.paused",
  Retrying: "settingsInline.sync.retrying",
  Pending: "settingsInline.sync.pending",
  Conflict: "settingsInline.sync.conflict",
  "No longer in source": "settingsInline.sync.gone",
  Failed: "settingsInline.sync.failed",
  "Can't be read": "settingsInline.sync.unread",
  // Which way a login goes, and when a source syncs next (`loginDirection`, `nextSyncWords`).
  "Pull only": "settingsInline.sync.pullOnly",
  "Two-way": "settingsInline.sync.twoWay",
  "Deletes only": "settingsInline.sync.deletesOnly",
  Never: "settingsInline.sync.never",
  "On hold": "settingsInline.sync.onHold",
  Soon: "settingsInline.sync.soon",
  "When online": "settingsInline.sync.whenOnline",
  Manual: "settingsInline.sync.manual",
  "Every 6h": "settingsInline.sync.every6h",
  Daily: "settingsInline.sync.daily",
  // A sync's error (`SYNC_ERROR_WORDS`, `sourceErrorWords`).
  "Sign-in refused": "settingsInline.sync.err.signIn",
  "Permission needed": "settingsInline.sync.err.permission",
  "Not supported yet": "settingsInline.sync.err.unsupported",
  "Key missing": "settingsInline.sync.err.keyMissing",
  "Credential missing": "settingsInline.sync.err.credentialMissing",
  "Credential incomplete": "settingsInline.sync.err.credentialIncomplete",
  "Machine offline": "settingsInline.sync.err.machineOffline",
  "Machine went offline": "settingsInline.sync.err.machineWent",
  "Manager locked": "settingsInline.sync.err.managerLocked",
  "Manager not found": "settingsInline.sync.err.managerMissing",
  "Manager not reachable": "settingsInline.sync.err.managerAway",
  "Manager error": "settingsInline.sync.err.manager",
  "No longer supported": "settingsInline.sync.err.dropped",
  "Check its settings": "settingsInline.sync.err.settings",
  "Not found": "settingsInline.sync.err.notFound",
  "Read only": "settingsInline.sync.err.readOnly",
  "Timed out": "settingsInline.sync.err.timedOut",
  "Wrong place to sync": "settingsInline.sync.err.place",
  "Already syncing": "settingsInline.sync.err.already",
  "Rate limited": "settingsInline.sync.err.rate",
  "Network error": "settingsInline.sync.err.network",
  "Server not reachable": "settingsInline.sync.err.server",
  "Server URL must use HTTPS": "settingsInline.sync.err.https",
  "Database could not be saved safely": "settingsInline.sync.err.database",
  "Edit could remove a passkey": "settingsInline.sync.err.passkey",
  "Only passwords sync back": "settingsInline.sync.err.onlyPasswords",
  "Notes can't sync back": "settingsInline.sync.err.notes",
  "Passwords and notes can't sync back": "settingsInline.sync.err.passwordsNotes",
  "Removing websites can't sync back": "settingsInline.sync.err.websites",
  "Website addresses can't contain commas": "settingsInline.sync.err.commas",
  "Vault access changed": "settingsInline.sync.err.access",
  "Duplicate login ID": "settingsInline.sync.err.duplicate",
  "Not every login could be read": "settingsInline.sync.err.incomplete",
  "Sync error": "settingsInline.sync.err.other",
  "Only syncs in the cloud": "settingsInline.sync.err.cloudOnly",
  "Only syncs on a Mac": "settingsInline.sync.err.macOnly",
  "Only syncs on a machine": "settingsInline.sync.err.machineOnly",
  // What a manager keeps its logins in, and what connects it (`SCOPE_FIELDS`, `CREDENTIAL_FIELDS`, `BITWARDEN_SERVERS`).
  Vaults: "settingsInline.sync.vaults",
  "Vault name": "settingsInline.sync.vaultName",
  Folders: "settingsInline.sync.folders",
  "Folder or collection": "settingsInline.sync.folderHint",
  Projects: "settingsInline.sync.projects",
  "Project name": "settingsInline.sync.projectName",
  "Shared folders": "settingsInline.sync.sharedFolders",
  "Shared Folder UID": "settingsInline.sync.sharedHint",
  Categories: "settingsInline.sync.categories",
  "Category name": "settingsInline.sync.categoryName",
  Groups: "settingsInline.sync.groups",
  "Service account token": "settingsInline.sync.serviceToken",
  "Paste the ops_… token": "settingsInline.sync.serviceHint",
  "Client ID": "settingsInline.sync.clientId",
  "Client secret": "settingsInline.sync.clientSecret",
  "Master password": "settingsInline.sync.master",
  "Access token": "settingsInline.sync.accessToken",
  "Personal access token": "settingsInline.sync.personalToken",
  "Base64 KSM config": "settingsInline.sync.ksm",
  "Paste the config, eyJ…": "settingsInline.sync.ksmHint",
  "Service Device Key": "settingsInline.sync.deviceKey",
  "Paste the dls_… value only": "settingsInline.sync.deviceHint",
  "Self-hosted": "settingsInline.sync.selfHosted",
  "New and archived logins sync back. Edits stay in 1Password to protect passkeys.": "settingsInline.sync.twoWay1p",
  "New and deleted logins sync back. Passwords stay in Proton Pass. New ones need a one-vault token.": "settingsInline.sync.twoWayProton",
  // Whether a manager is ready where it would sync (`PROBE_WORDS`, `readyWords`).
  Ready: "settingsInline.sync.ready",
  "Cloud 24/7": "settingsInline.sync.cloud",
  "Needs unlock": "settingsInline.sync.needsUnlock",
  "Needs permission": "settingsInline.sync.needsPermission",
  "Needs setup": "settingsInline.sync.needsSetup",
  "Not reachable": "settingsInline.sync.notReachable",
  "Not available yet": "settingsInline.sync.notAvailable",
  // What is wrong with a field (`buildSourceAdd`, `buildCredential`, `buildLoginEdit`, `scopeNameProblem`, `totpProblem`).
  Required: "settingsInline.sync.p.required",
  "Too long": "settingsInline.sync.p.tooLong",
  "That is a one-time token. Paste the config": "settingsInline.sync.p.oneTime",
  "A password or a key file": "settingsInline.sync.p.passwordOrKey",
  "Use an https:// address": "settingsInline.sync.p.https",
  "A .kdbx file": "settingsInline.sync.p.kdbx",
  "Pick a machine": "settingsInline.sync.p.machine",
  "Use the folder's UID, not its name": "settingsInline.sync.p.folderUid",
  "At most 32": "settingsInline.sync.p.most32",
  "Use a Base32 key": "settingsInline.sync.p.base32",
  "Check the otpauth link": "settingsInline.sync.p.otpauth",
} as const satisfies Record<string, Key>;

const UNITS = { m: "minutes", h: "hours", d: "daysAgo" } as const;
/** `5h` as a length of time, and `5h ago` as how long ago (`spanShort`, `agoShort`). */
function spanSaid(n: string, unit: string, ago: boolean): string {
  const say = timeWords(localeNow());
  if (!say) return `${n}${unit}${ago ? " ago" : ""}`;
  if (ago) return say(unit === "m" ? "minutesAgo" : unit === "h" ? "hoursAgo" : "daysAgo", { n });
  // A length of days is how long ago it is, less its "ago": `2天前` is `2天`.
  return say(UNITS[unit as keyof typeof UNITS], { n }).replace(/前$/, "");
}

/** Those with a value of their own in them. */
const FILLED: ReadonlyArray<readonly [RegExp, (m: RegExpExecArray) => string]> = [
  [/^(\d+)([mhd]) ago$/, (m) => spanSaid(m[1]!, m[2]!, true)],
  [/^(?:now|just now)$/i, () => timeWords(localeNow())?.("justNow") ?? ""],
  [/^Behind (\d+)([mhd])$/, (m) => t("settingsInline.sync.behindFor", { span: spanSaid(m[1]!, m[2]!, false) })],
  [/^In (\d+)([mhd])$/, (m) => t("settingsInline.sync.inSpan", { span: spanSaid(m[1]!, m[2]!, false) })],
  [/^(\d+) conflicts?$/, (m) => t("settingsInline.sync.conflictCount", { n: m[1]! })],
  [/^(\d+) changes? not sent$/, (m) => t("settingsInline.sync.notSentCount", { n: m[1]! })],
  [/^(\d+) logins? can't be read$/, (m) => t("settingsInline.sync.unreadCount", { n: m[1]! })],
  [/^(\d+) logins?$/, (m) => t("settingsInline.sync.loginCount", { n: m[1]! })],
  [/^(\d+) pulled$/, (m) => t("settingsInline.sync.pulledCount", { n: m[1]! })],
  [/^(\d+) removed$/, (m) => t("settingsInline.sync.removedCount", { n: m[1]! })],
  [/^(\d+) pushed$/, (m) => t("settingsInline.sync.pushedCount", { n: m[1]! })],
  [/^(\d+) not sent$/, (m) => t("settingsInline.sync.unsentCount", { n: m[1]! })],
  [/^Only (\d+)$/, (m) => t("settingsInline.sync.onlyCount", { n: m[1]! })],
  [/^Never (\d+)$/, (m) => t("settingsInline.sync.neverCount", { n: m[1]! })],
  [/^Ready on (.+)$/s, (m) => t("settingsInline.sync.readyOn", { name: m[1]! })],
  [/^Not a domain: (.+)$/s, (m) => t("settingsInline.sync.p.domain", { domain: m[1]! })],
  [/^Check (?!the |its )(.+)$/s, (m) => t("settingsInline.sync.p.check", { value: m[1]! })],
];

/** One of those as the app says it. One it does not know (a name a person gave, a newer package's word) is as it is. */
export function syncSaid(words: string): string {
  if (localeNow() === "en") return words;
  if (Object.hasOwn(SYNC_SAYS, words)) return t(SYNC_SAYS[words as keyof typeof SYNC_SAYS]);
  for (const [says, said] of FILLED) {
    const m = says.exec(words);
    if (m) return said(m);
  }
  return words;
}

/** What a sync came to (`syncedWords`: `12 pulled, 3 removed`), or a website filter does (`websiteFilterWords`: `Only 2, Never 1`): each part by itself. */
export const syncedSaid = (words: string): string => (localeNow() === "en" ? words : words.split(", ").map(syncSaid).join(factComma()));
