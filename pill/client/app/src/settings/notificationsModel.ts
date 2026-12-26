// Settings, Notifications, apart from any page: the member's choices as the record keeps them on the member row
// (`notification_prefs`, `pill_proto::notifications::MemberNotificationPrefs`), what each says in words, and the patches
// each control sends (`member.set_notification_prefs`, `project.set_notifications`). Pure, tested with no page.

type Obj = Record<string, unknown>;
const obj = (v: unknown): Obj => (v && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : {});

/** What releases of Pill itself are named here: a section, a category and what search finds. */
export const PILL_UPDATES = "Pill updates";

/**
 * The categories, in the order the page lists them, each with its words. `on`: its default, as the record's
 * (`NotificationCategory::on_by_default`): on unless the member turned it off, or off unless he turned it on. A
 * project or a device follows the member's choice unless it chose for itself. `home`: Home's or the workspace's own,
 * never a project's (the hub never weighs a project's choice for it), so a project's page offers no override of it.
 */
export const CATEGORIES: ReadonlyArray<{ key: string; name: string; line: string; on: boolean; home?: boolean }> = [
  { key: "in_app_assistant", name: "In-app assistant", line: "Your assistant texts you in Pill.", on: true, home: true },
  { key: "inbox_asks_blocking", name: "Asks that hold up work", line: "An agent waits on your answer.", on: true },
  { key: "inbox_asks_nonblocking", name: "Other asks", line: "Answer when you have a moment.", on: false },
  { key: "inbox_notices", name: "Notices", line: "Deliverables and updates in your Inbox.", on: true },
  { key: "thread_done", name: "Threads done", line: "An agent finished its turn.", on: true },
  { key: "discussion_done", name: "Discussions done", line: "Your discussion got a reply.", on: true },
  { key: "agent_activity", name: "Agent activity", line: "Hive or an agent finished a background discussion.", on: false },
  { key: "task_done", name: "Tasks done", line: "A task was closed.", on: false },
  { key: "agent_pings", name: "Agent pings", line: "An agent asks for your attention.", on: true },
  { key: "updates", name: PILL_UPDATES, line: "A new Pill release is out.", on: false, home: true },
];
export const CATEGORY_KEYS: readonly string[] = CATEGORIES.map((c) => c.key);
/**
 * Updates' category: the push of a release found. A hub from before it refuses a patch that names it, so it is drawn,
 * and named in a patch, only where the hub offers `update_controls_v2` (the pages say, as `updates`).
 */
export const UPDATES = "updates";
/** The categories a project chooses for itself: every one but Home's and the workspace's own. */
export const PROJECT_CATEGORIES = CATEGORIES.filter((c) => !c.home);
export const PROJECT_CATEGORY_KEYS: readonly string[] = PROJECT_CATEGORIES.map((c) => c.key);
/** The In-app assistant's category: the assistant's messages in the app. */
export const ASSISTANT = "in_app_assistant";

/**
 * The categories as the page lists them, the assistant's named by its own name (the workspace's `assistant_name`, or
 * the app's default the caller passes): "Pill-E", "Pill-E texts you in Pill." (the owner's note: the assistant is its
 * name). A project's never hold it.
 */
export function categoriesFor(assistant: string): ReadonlyArray<{ key: string; name: string; line: string; on: boolean; home?: boolean }> {
  return CATEGORIES.map((c) => (c.key === ASSISTANT ? { ...c, name: assistant, line: `${assistant} texts you in Pill.` } : c));
}

/** The assistant's own sound's row, by its name: "Pill-E sound". */
export const assistantSoundName = (assistant: string): string => `${assistant} sound`;

/** Quiet hours letting the assistant's messages through, by its name: "Let Pill-E messages through". */
export const assistantThroughName = (assistant: string): string => `Let ${assistant} messages through`;

/** What the app's badge counts (`BadgeSource`). */
export type BadgeSource = "inbox_and_assistant" | "assistant_only" | "inbox_only";
/** What the badge may count, the assistant by its name: "Inbox + Pill-E", "Pill-E only", "Inbox only". */
export function badgeSources(assistant: string): ReadonlyArray<{ value: BadgeSource; name: string }> {
  return [
    { value: "inbox_and_assistant", name: `Inbox + ${assistant}` },
    { value: "assistant_only", name: `${assistant} only` },
    { value: "inbox_only", name: "Inbox only" },
  ];
}
/** The badge's choices by value alone (a value read from the record is checked against them). */
export const BADGE_SOURCES = badgeSources("Assistant");
/** What a lock screen shows (`PreviewPrivacy`). */
export type Preview = "full" | "private";
export const PREVIEWS: ReadonlyArray<{ value: Preview; name: string }> = [
  { value: "full", name: "Full" },
  { value: "private", name: "Private" },
];
/** A notification's sound (`NotificationSound`): the device's own is Standard on screen, never a bare "Default". */
export type Sound = "default" | "subtle" | "silent";
export const SOUNDS: ReadonlyArray<{ value: Sound; name: string }> = [
  { value: "default", name: "Standard" },
  { value: "subtle", name: "Subtle" },
  { value: "silent", name: "Silent" },
];
const oneOf = <T extends string>(list: ReadonlyArray<{ value: T }>, v: unknown): T | undefined => list.find((o) => o.value === v)?.value;

/** Quiet hours as the page draws them: never off as `start == end`, which the record reads as all day. */
export interface Quiet {
  enabled: boolean;
  start: number;
  end: number;
  timezone: string;
  allowBlocking: boolean;
  /** The assistant's In-app messages still come through. */
  allowAssistant: boolean;
}

/** Quiet hours never set: 22:00 to 07:00, blocking asks held too. */
export const QUIET_DEFAULT = { start: 22 * 60, end: 7 * 60 };

/** The member's choices, every one the record leaves out read as its default. */
export interface Prefs {
  enabled: boolean;
  categories: Record<string, boolean>;
  quiet: Quiet;
  suppressElsewhere: boolean;
  devices: Record<string, Override>;
  projects: Record<string, Override>;
  badgeSource: BadgeSource;
  preview: Preview;
  sound: Sound;
  /** A category's own sound, only where one is set. */
  sounds: Record<string, Sound>;
  /** The open app says a release found (`Update.tsx`): on unless turned off, whatever the push switches say. */
  updatesInApp: boolean;
}

/**
 * A device's or a project's own choices: `enabled` none for the member's; each category named only when set here.
 * A device's may also choose its badge, its lock screen and its sounds (a project's never does).
 */
export interface Override {
  enabled?: boolean;
  categories: Record<string, boolean>;
  badgeSource?: BadgeSource;
  preview?: Preview;
  sound?: Sound;
  sounds?: Record<string, Sound>;
}

function soundsOf(v: unknown): Record<string, Sound> {
  const out: Record<string, Sound> = {};
  for (const [k, s] of Object.entries(obj(v))) {
    const sound = oneOf(SOUNDS, s);
    if (CATEGORY_KEYS.includes(k) && sound) out[k] = sound;
  }
  return out;
}

function overridesOf(v: unknown, device: boolean): Record<string, Override> {
  const out: Record<string, Override> = {};
  const keys = device ? CATEGORY_KEYS : PROJECT_CATEGORY_KEYS;
  for (const [id, o] of Object.entries(obj(v))) {
    const r = obj(o);
    const cats: Record<string, boolean> = {};
    for (const [k, on] of Object.entries(obj(r.categories))) if (keys.includes(k) && typeof on === "boolean") cats[k] = on;
    const over: Override = { ...(typeof r.enabled === "boolean" ? { enabled: r.enabled } : {}), categories: cats };
    if (device) {
      // A value a later release keeps reads as none chosen here, as the record reads it.
      const badge = oneOf(BADGE_SOURCES, r.badge_source);
      const preview = oneOf(PREVIEWS, r.preview_privacy);
      const sound = oneOf(SOUNDS, r.sound);
      const sounds = soundsOf(r.category_sounds);
      if (badge) over.badgeSource = badge;
      if (preview) over.preview = preview;
      if (sound) over.sound = sound;
      if (Object.keys(sounds).length) over.sounds = sounds;
    }
    out[id] = over;
  }
  return out;
}

/** The member's choices from the member row (`notification_prefs`), `zone` the device's own for quiet hours never set. */
export function prefsOf(member: Obj | null | undefined, zone = ""): Prefs {
  const p = obj(member?.notification_prefs);
  const set = obj(p.categories);
  const categories: Record<string, boolean> = {};
  for (const c of CATEGORIES) categories[c.key] = typeof set[c.key] === "boolean" ? (set[c.key] as boolean) : c.on;
  const q = obj(p.quiet_hours);
  const has = typeof q.start_minute === "number" && typeof q.end_minute === "number";
  return {
    enabled: p.enabled !== false,
    categories,
    quiet: {
      enabled: has && q.enabled !== false,
      start: has ? (q.start_minute as number) : QUIET_DEFAULT.start,
      end: has ? (q.end_minute as number) : QUIET_DEFAULT.end,
      timezone: typeof q.timezone === "string" && q.timezone ? q.timezone : zone,
      allowBlocking: q.allow_blocking_asks === true,
      allowAssistant: q.allow_in_app_assistant === true,
    },
    suppressElsewhere: p.suppress_when_focused_elsewhere !== false,
    devices: overridesOf(p.device_overrides, true),
    projects: overridesOf(p.project_overrides, false),
    badgeSource: oneOf(BADGE_SOURCES, p.badge_source) ?? "inbox_and_assistant",
    preview: oneOf(PREVIEWS, p.preview_privacy) ?? "full",
    sound: oneOf(SOUNDS, p.sound) ?? "default",
    sounds: soundsOf(p.category_sounds),
    updatesInApp: p.updates_in_app !== false,
  };
}

/**
 * The patch for quiet hours: every field, always. Off is `enabled: false` with the hours kept beside it, never an
 * empty span (`start == end` is all day in the record). On with no span at all (the same minute twice) is refused
 * here: null.
 */
export function quietPatch(q: Quiet): Obj | null {
  const start = clampMinute(q.start);
  const end = clampMinute(q.end);
  if (q.enabled && start === end) return null;
  return {
    quiet_hours: {
      enabled: q.enabled,
      start_minute: start,
      end_minute: end,
      ...(q.timezone ? { timezone: q.timezone } : {}),
      allow_blocking_asks: q.allowBlocking,
      allow_in_app_assistant: q.allowAssistant === true,
    },
  };
}
const clampMinute = (m: number) => Math.min(1439, Math.max(0, Math.round(Number(m) || 0)));

/** "22:00", from minutes after midnight. */
export function minuteWords(m: number): string {
  const v = clampMinute(m);
  return `${String(Math.floor(v / 60)).padStart(2, "0")}:${String(v % 60).padStart(2, "0")}`;
}

/** Quiet hours' choices: every half hour, and a saved minute the list lacks in its place. */
export function minuteOptions(saved: number): Array<{ value: string; name: string }> {
  const at = new Set<number>();
  for (let m = 0; m < 1440; m += 30) at.add(m);
  at.add(clampMinute(saved));
  return [...at].sort((a, b) => a - b).map((m) => ({ value: String(m), name: minuteWords(m) }));
}

/** Whether an override keeps anything at all. */
export function overrideKept(o: Override | undefined): boolean {
  return !!o && (o.enabled !== undefined || Object.keys(o.categories).length > 0 || !!o.badgeSource || !!o.preview || !!o.sound || Object.keys(o.sounds ?? {}).length > 0);
}

/**
 * The patch that sets one override (a device's or a project's) whole, or lets it go when nothing is left in it. The
 * record takes an override whole, so a device's carries every choice it keeps (its badge, lock screen and sounds
 * too); a project's only its switches, never Home's own category.
 */
export function overridePatch(field: "device_overrides" | "project_overrides", id: string, next: Override): Obj {
  const device = field === "device_overrides";
  const categories = device ? { ...next.categories } : Object.fromEntries(Object.entries(next.categories).filter(([k]) => PROJECT_CATEGORY_KEYS.includes(k)));
  const kept: Override = device ? { ...next, categories } : { ...(next.enabled !== undefined ? { enabled: next.enabled } : {}), categories };
  if (!overrideKept(kept)) return { [field]: { [id]: null } };
  return {
    [field]: {
      [id]: {
        ...(kept.enabled !== undefined ? { enabled: kept.enabled } : {}),
        ...(Object.keys(categories).length ? { categories } : {}),
        ...(kept.badgeSource ? { badge_source: kept.badgeSource } : {}),
        ...(kept.preview ? { preview_privacy: kept.preview } : {}),
        ...(kept.sound ? { sound: kept.sound } : {}),
        ...(Object.keys(kept.sounds ?? {}).length ? { category_sounds: { ...kept.sounds } } : {}),
      },
    },
  };
}

/** A three-way choice's value for an override's field: `default`, `on` or `off`. */
export const triOf = (v: boolean | undefined): "default" | "on" | "off" => (v === undefined ? "default" : v ? "on" : "off");
/** And back. */
export const fromTri = (v: string): boolean | undefined => (v === "on" ? true : v === "off" ? false : undefined);

/** A copy of an override, every choice it keeps carried over. */
function copyOf(o: Override | undefined): Override {
  return {
    ...(o?.enabled !== undefined ? { enabled: o.enabled } : {}),
    categories: { ...(o?.categories ?? {}) },
    ...(o?.badgeSource ? { badgeSource: o.badgeSource } : {}),
    ...(o?.preview ? { preview: o.preview } : {}),
    ...(o?.sound ? { sound: o.sound } : {}),
    ...(Object.keys(o?.sounds ?? {}).length ? { sounds: { ...o!.sounds } } : {}),
  };
}

/** An override with one field changed: `enabled` (`key` null) or a category. Every other choice it keeps stays. */
export function withOverride(o: Override | undefined, key: string | null, v: boolean | undefined): Override {
  const next = copyOf(o);
  if (key === null) {
    if (v === undefined) delete next.enabled;
    else next.enabled = v;
  } else if (v === undefined) delete next.categories[key];
  else next.categories[key] = v;
  return next;
}

/** A device's override with its badge, its lock screen or its sound changed; `undefined` follows the member's. */
export function withDeviceChoice<K extends "badgeSource" | "preview" | "sound">(o: Override | undefined, key: K, v: Override[K] | undefined): Override {
  const next = copyOf(o);
  if (v === undefined) delete next[key];
  else next[key] = v;
  return next;
}

/** A device's override with one category's sound changed; `undefined` follows the device's own, then the member's. */
export function withDeviceSound(o: Override | undefined, key: string, v: Sound | undefined): Override {
  const next = copyOf(o);
  const sounds = { ...(next.sounds ?? {}) };
  if (v === undefined) delete sounds[key];
  else sounds[key] = v;
  if (Object.keys(sounds).length) next.sounds = sounds;
  else delete next.sounds;
  return next;
}

/**
 * The patch for one category's sound, the member's own: the member's sound for every category (`memberSound`) lets the
 * category's go (it then plays that sound); any other is kept for the category, Standard (`default`) too.
 */
export const categorySoundPatch = (key: string, v: Sound, memberSound: Sound = "default"): Obj => ({ category_sounds: { [key]: v === memberSound ? null : v } });

/** A category's sound as the member chose it: its own, else the member's. */
export const soundOf = (p: Prefs, key: string): Sound => p.sounds[key] ?? p.sound;

// ------------------------------------------------------------------ a device's presets

/**
 * A device's one-tap presets (`DevicePreset`): Standard (its choices let go: it does as the member chose), Messaging
 * mode, or Quiet. Never a bare "Default" on screen (layout-lint's copy floor).
 */
export type Preset = "default" | "messaging" | "quiet";
export const PRESETS: ReadonlyArray<{ value: Preset; name: string }> = [
  { value: "default", name: "Standard" },
  { value: "messaging", name: "Messaging mode" },
  { value: "quiet", name: "Quiet" },
];

/**
 * Only `on` of every category on: each named, as the record's `DevicePreset::choices` names them; Updates left out for
 * a hub from before it (`updates` false), which would refuse the whole patch.
 */
const only = (on: readonly string[], updates: boolean): Record<string, boolean> => Object.fromEntries(CATEGORY_KEYS.filter((k) => updates || k !== UPDATES).map((k) => [k, on.includes(k)]));

/**
 * The device's choices a preset stands for, whole, as the hub's twin (`DevicePreset::choices`) says them: Default
 * none (the device's choices let go); Messaging mode on, the assistant's messages alone and the badge counting them
 * alone; Quiet blocking asks and the assistant's messages alone, softly.
 */
export function presetChoices(p: Preset, updates = true): Override | undefined {
  if (p === "messaging") return { enabled: true, categories: only([ASSISTANT], updates), badgeSource: "assistant_only" };
  if (p === "quiet") return { categories: only(["inbox_asks_blocking", ASSISTANT], updates), sound: "subtle" };
  return undefined;
}

/** The patch that puts a device on a preset. */
export const presetPatch = (device: string, p: Preset, updates = true): Obj => overridePatch("device_overrides", device, presetChoices(p, updates) ?? { categories: {} });

/** The same keys with the same values, in whatever order (the hub keeps categories in its own order). */
const sameMap = (a: Record<string, unknown> = {}, b: Record<string, unknown> = {}): boolean => {
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((k) => Object.hasOwn(b, k) && a[k] === b[k]);
};
const sameOverride = (a: Override | undefined, b: Override | undefined): boolean =>
  a?.enabled === b?.enabled && sameMap(a?.categories, b?.categories) && a?.badgeSource === b?.badgeSource && a?.preview === b?.preview && a?.sound === b?.sound && sameMap(a?.sounds, b?.sounds);

/**
 * The preset a device's choices are exactly, or null when they are its own (Custom). One picked before Updates was a
 * category names no choice of it, so the device follows the member's (`memberUpdates`): still the preset while that is
 * off, as each preset has it.
 */
export function presetOf(o: Override | undefined, memberUpdates = false): Preset | null {
  if (!o || !overrideKept(o)) return "default";
  const full = UPDATES in o.categories ? o : { ...o, categories: { ...o.categories, [UPDATES]: memberUpdates } };
  for (const p of ["messaging", "quiet"] as const) if (sameOverride(full, presetChoices(p))) return p;
  return null;
}

// ------------------------------------------------------------------ the badge

/** What `device`'s badge counts: its own choice, else the member's (`badge_source_for`). */
export function badgeSourceFor(p: Prefs, device: string | null | undefined): BadgeSource {
  return (device ? p.devices[device]?.badgeSource : undefined) ?? p.badgeSource;
}

/** The badge a source counts, given the open asks and the unread messages (`BadgeSource::badge`). */
export function badgeOf(source: BadgeSource, openAsks: number, unread: number): number {
  const n = (v: number) => Math.max(0, Math.floor(Number(v) || 0));
  return (source === "assistant_only" ? 0 : n(openAsks)) + (source === "inbox_only" ? 0 : n(unread));
}

// ------------------------------------------------------------------ words

/** What Notifications says of itself on the list of areas: Off, Paused (every category off), Quiet hours, or On. */
export function notificationsSays(p: Prefs): string {
  if (!p.enabled) return "Off";
  if (!CATEGORY_KEYS.some((k) => p.categories[k])) return "Paused";
  if (p.quiet.enabled) return "Quiet hours";
  return "On";
}

/** What a device's row says: Off, a preset's name, Custom, or On (and nothing while it follows the member's choices). */
export function overrideSays(o: Override | undefined, memberUpdates = false): string {
  if (!o) return "";
  if (o.enabled === false) return "Off";
  const preset = presetOf(o, memberUpdates);
  if (preset === "messaging") return "Messaging mode";
  if (preset === "quiet") return "Quiet";
  if (overrideKept({ ...o, enabled: undefined })) return "Custom";
  return o.enabled === true ? "On" : "";
}

/** What the OS says of notifications here, in words. */
export function permissionWords(state: string): string {
  return state === "granted" ? "Allowed" : state === "denied" ? "Blocked" : "Not set";
}

/** A device's push, in words: how it is reached when Pill is closed. Never a token nor a key. */
export function pushWords(push: Obj | null | undefined): string {
  const p = obj(push);
  if (!p.provider) return "Not registered";
  if (p.enabled === false) return "Off";
  return "Registered";
}

/** This screen's own time zone, as the record takes one (an IANA name); empty when the browser names none. */
export function deviceZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone ?? "";
  } catch {
    return "";
  }
}
