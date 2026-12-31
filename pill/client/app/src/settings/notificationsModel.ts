// Settings, Notifications, apart from any page: the member's choices as the record keeps them on the member row
// (`notification_prefs`, `pill_proto::notifications::MemberNotificationPrefs`), what each says in words, and the patches
// each control sends (`member.set_notification_prefs`, `project.set_notifications`). Pure, tested with no page.

import "../i18n/catalogs/en/fleet";
import { t } from "../i18n/t";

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
  { key: "in_app_assistant", get name() { return t("fleet.notificationsModel.appAssistant"); }, get line() { return t("fleet.notificationsModel.assistantTextsPill"); }, on: true, home: true },
  { key: "inbox_asks_blocking", get name() { return t("fleet.notificationsModel.asksHoldUpWork"); }, get line() { return t("fleet.notificationsModel.agentWaitsAnswer"); }, on: true },
  { key: "inbox_asks_nonblocking", get name() { return t("fleet.notificationsModel.otherAsks"); }, get line() { return t("fleet.notificationsModel.answerWhenHaveMoment"); }, on: false },
  { key: "inbox_notices", get name() { return t("fleet.notificationsModel.notices"); }, get line() { return t("fleet.notificationsModel.deliverablesUpdatesInbox"); }, on: true },
  { key: "thread_done", get name() { return t("fleet.notificationsModel.threadsDone"); }, get line() { return t("fleet.notificationsModel.agentFinishedTurn"); }, on: true },
  { key: "discussion_done", get name() { return t("fleet.notificationsModel.discussionsDone"); }, get line() { return t("fleet.notificationsModel.discussionGotReply"); }, on: true },
  { key: "agent_activity", get name() { return t("fleet.notificationsModel.agentActivity"); }, get line() { return t("fleet.notificationsModel.hiveAgentFinishedBackgroundDiscussion"); }, on: false },
  { key: "task_done", get name() { return t("fleet.notificationsModel.tasksDone"); }, get line() { return t("fleet.notificationsModel.taskWasClosed"); }, on: false },
  { key: "agent_pings", get name() { return t("fleet.notificationsModel.agentPings"); }, get line() { return t("fleet.notificationsModel.agentAsksAttention"); }, on: true },
  { key: "updates", get name() { return t("fleet.notificationsModel.pillUpdates"); }, get line() { return t("fleet.notificationsModel.newPillReleaseOut"); }, on: false, home: true },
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

// ------------------------------------------------------------------ in-app and push apart

/** The two ways a notification reaches a device (`NotificationChannel`): a toast in the app, or the system's own. */
export type ChannelKey = "push" | "in_app";
/** As the switcher lists them: Push first (the record's defaults as before), then In-app. */
export const CHANNELS: ReadonlyArray<{ value: ChannelKey; name: string }> = [
  { value: "push", get name() { return t("fleet.notificationsModel.push"); } },
  { value: "in_app", get name() { return t("fleet.notificationsModel.inApp"); } },
];
/** What each channel is, in the few words the switcher has room for on one line of a phone. */
export const CHANNEL_HINTS: Record<ChannelKey, string> = {
  get push() { return t("fleet.notificationsModel.pushHint"); },
  get in_app() { return t("fleet.notificationsModel.inAppHint"); },
};
/** What each channel is, said once under its own switch. */
export const CHANNEL_LINES: Record<ChannelKey, string> = {
  get push() { return t("fleet.notificationsModel.pushLine"); },
  get in_app() { return t("fleet.notificationsModel.inAppLine"); },
};
/** In the app only these are on unless chosen (`NotificationCategory::on_by_default_for(InApp)`): calmer than a push. */
export const IN_APP_ON_BY_DEFAULT: readonly string[] = ["inbox_asks_blocking", "agent_pings"];
/** Whether a category is on for a channel when nothing is chosen (`on_by_default_for`). */
export const onByDefaultFor = (key: string, ch: ChannelKey): boolean => (ch === "in_app" ? IN_APP_ON_BY_DEFAULT.includes(key) : CATEGORIES.find((c) => c.key === key)?.on === true);

/** One channel's own choices, the member's or a device's: its switch (none: as the next one out) and its categories. */
export interface Channel {
  enabled?: boolean;
  categories: Record<string, boolean>;
}

/**
 * The categories as the page lists them, the assistant's named by its own name (the workspace's `assistant_name`, or
 * the app's default the caller passes): "Pill-E", "Pill-E texts you in Pill." (the owner's note: the assistant is its
 * name). A project's never hold it.
 */
export function categoriesFor(assistant: string): ReadonlyArray<{ key: string; name: string; line: string; on: boolean; home?: boolean }> {
  return CATEGORIES.map((c) => (c.key === ASSISTANT ? { ...c, name: assistant, line: t("fleet.notificationsModel.textsPill", { assistant }) } : c));
}

/** The assistant's own sound's row, by its name: "Pill-E sound". */
export const assistantSoundName = (assistant: string): string => t("fleet.notificationsModel.sound", { assistant });

/** Quiet hours letting the assistant's messages through, by its name: "Let Pill-E messages through". */
export const assistantThroughName = (assistant: string): string => t("fleet.notificationsModel.letMessagesThrough", { assistant });

/** What the app's badge counts (`BadgeSource`). */
export type BadgeSource = "inbox_and_assistant" | "assistant_only" | "inbox_only";
/** What the badge may count, the assistant by its name: "Inbox + Pill-E", "Pill-E only", "Inbox only". */
export function badgeSources(assistant: string): ReadonlyArray<{ value: BadgeSource; name: string }> {
  return [
    { value: "inbox_and_assistant", name: t("fleet.notificationsModel.inbox", { assistant }) },
    { value: "assistant_only", name: t("fleet.notificationsModel.only", { assistant }) },
    { value: "inbox_only", name: t("fleet.notificationsModel.inboxOnly") },
  ];
}
/** The badge's choices by value alone (a value read from the record is checked against them). */
export const BADGE_SOURCES: ReadonlyArray<{ value: BadgeSource }> = [{ value: "inbox_and_assistant" }, { value: "assistant_only" }, { value: "inbox_only" }];
/** What a lock screen shows (`PreviewPrivacy`). */
export type Preview = "full" | "private";
export const PREVIEWS: ReadonlyArray<{ value: Preview; name: string }> = [
  { value: "full", get name() { return t("fleet.notificationsModel.full"); } },
  { value: "private", get name() { return t("fleet.notificationsModel.private"); } },
];
/** A notification's sound (`NotificationSound`): the device's own is Standard on screen, never a bare "Default". */
export type Sound = "default" | "subtle" | "silent";
export const SOUNDS: ReadonlyArray<{ value: Sound; name: string }> = [
  { value: "default", get name() { return t("fleet.notificationsModel.standard"); } },
  { value: "subtle", get name() { return t("fleet.notificationsModel.subtle"); } },
  { value: "silent", get name() { return t("fleet.notificationsModel.silent"); } },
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
  /** The categories the member set for every channel, only where set (under each channel's own). */
  shared: Record<string, boolean>;
  /** Each channel's own choices, the member's: empty where none. */
  channels: Record<ChannelKey, Channel>;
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
  /** A device's own choices for a channel, only where it has some. */
  channels?: Partial<Record<ChannelKey, Channel>>;
}

/** A channel's choices as kept (`ChannelNotificationPrefs`); undefined where none (or none this build reads). */
function channelOf(v: unknown): Channel | undefined {
  const r = obj(v);
  const categories: Record<string, boolean> = {};
  for (const [k, on] of Object.entries(obj(r.categories))) if (CATEGORY_KEYS.includes(k) && typeof on === "boolean") categories[k] = on;
  const c: Channel = { ...(typeof r.enabled === "boolean" ? { enabled: r.enabled } : {}), categories };
  return channelKept(c) ? c : undefined;
}
const channelKept = (c: Channel | undefined): boolean => !!c && (c.enabled !== undefined || Object.keys(c.categories).length > 0);
const KEYS_OF_CHANNELS = CHANNELS.map((c) => c.value);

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
      const channels: Partial<Record<ChannelKey, Channel>> = {};
      for (const ch of KEYS_OF_CHANNELS) {
        const c = channelOf(r[ch]);
        if (c) channels[ch] = c;
      }
      if (Object.keys(channels).length) over.channels = channels;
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
    shared: Object.fromEntries(Object.entries(set).filter(([k, on]) => CATEGORY_KEYS.includes(k) && typeof on === "boolean")) as Record<string, boolean>,
    channels: { push: channelOf(p.push) ?? { categories: {} }, in_app: channelOf(p.in_app) ?? { categories: {} } },
  };
}

/** Whether `ch` is on for `device` (none: the member's own): the device's switch for it, else the member's, else on. */
export function channelOnFor(p: Prefs, device: string | null | undefined, ch: ChannelKey): boolean {
  return (device ? p.devices[device]?.channels?.[ch]?.enabled : undefined) ?? p.channels[ch]?.enabled ?? true;
}

/**
 * Whether a category is on for `ch` on `device` in `project`, as the hub's `category_on_for` reads it: the device's for
 * the channel, the device's, the project's, the member's for the channel, the member's, the channel's default. A release
 * is never an in-app notification: the open app says it itself (`updatesInApp`).
 */
export function categoryOnFor(p: Prefs, device: string | null | undefined, project: string | null | undefined, ch: ChannelKey, key: string): boolean {
  if (ch === "in_app" && key === UPDATES) return false;
  const d = device ? p.devices[device] : undefined;
  const pr = project ? p.projects[project] : undefined;
  return d?.channels?.[ch]?.categories[key] ?? d?.categories[key] ?? pr?.categories[key] ?? p.channels[ch]?.categories[key] ?? p.shared[key] ?? onByDefaultFor(key, ch);
}

/**
 * Whether a project's switch for a category reads On: the project's own choice, which reaches both ways; with none, that
 * the member's lets it through by a way that is itself on (a category pushed only reads Off while Push is off).
 */
export const projectCategoryOn = (p: Prefs, project: string, key: string): boolean =>
  p.projects[project]?.categories[key] ?? KEYS_OF_CHANNELS.some((ch) => channelOnFor(p, null, ch) && categoryOnFor(p, null, null, ch, key));

/** How many of the categories a page lists (`listed`) are on for `ch` on `device` (none: the member's own): the 2 of "2 of 9 on". */
export const onCount = (p: Prefs, device: string | null | undefined, ch: ChannelKey, listed: ReadonlyArray<{ key: string }>): number => listed.filter((c) => categoryOnFor(p, device, null, ch, c.key)).length;

/** The patch for the member's own choice for a channel: its switch (`key` null) or a category; undefined lets it go. */
export function channelPatch(ch: ChannelKey, key: string | null, v: boolean | undefined): Obj {
  return { [ch]: key === null ? { enabled: v ?? null } : { categories: { [key]: v ?? null } } };
}

/** The patch for the member's own switch of a channel: on is the default, so on lets the choice go. */
export const channelSwitchPatch = (ch: ChannelKey, on: boolean): Obj => channelPatch(ch, null, on ? undefined : false);

// A hub that does not offer the two ways apart (its welcome lacks `feat:notification_channels`): it weighs neither
// `in_app` nor `push`, and one from before them refuses a device's. The page then draws and writes the one list both share.

/** The choices with no way's own among them, the member's or a device's: what such a hub weighs, so what is shown. */
export function withoutChannels(p: Prefs): Prefs {
  const devices = Object.fromEntries(
    Object.entries(p.devices).map(([id, o]) => {
      const next = { ...o };
      delete next.channels;
      return [id, next];
    }),
  );
  return { ...p, devices, channels: { push: { categories: {} }, in_app: { categories: {} } } };
}

/** The patch for a category of the member's own: for the way tuned, or (`apart` false) the one switch both ways share. */
export const memberCategoryPatch = (apart: boolean, ch: ChannelKey, key: string, on: boolean): Obj => (apart ? channelPatch(ch, key, on) : { categories: { [key]: on } });

/** A device's override with a category changed: for the way tuned, or (`apart` false) for both ways at once. */
export const deviceCategory = (apart: boolean, o: Override | undefined, ch: ChannelKey, key: string, on: boolean): Override => (apart ? withChannel(o, ch, key, on) : withOverride(o, key, on));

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
  return (
    !!o &&
    (o.enabled !== undefined ||
      Object.keys(o.categories).length > 0 ||
      !!o.badgeSource ||
      !!o.preview ||
      !!o.sound ||
      Object.keys(o.sounds ?? {}).length > 0 ||
      KEYS_OF_CHANNELS.some((ch) => channelKept(o.channels?.[ch])))
  );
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
        ...(device ? channelsWire(kept.channels) : {}),
      },
    },
  };
}

/** A device's channels as the record takes them, whole: each kept one by its wire name. */
function channelsWire(channels: Override["channels"]): Obj {
  const out: Obj = {};
  for (const ch of KEYS_OF_CHANNELS) {
    const c = channels?.[ch];
    if (!channelKept(c)) continue;
    out[ch] = { ...(c!.enabled !== undefined ? { enabled: c!.enabled } : {}), ...(Object.keys(c!.categories).length ? { categories: { ...c!.categories } } : {}) };
  }
  return out;
}

/** A copy of an override, every choice it keeps carried over. */
function copyOf(o: Override | undefined): Override {
  return {
    ...(o?.enabled !== undefined ? { enabled: o.enabled } : {}),
    categories: { ...(o?.categories ?? {}) },
    ...(o?.badgeSource ? { badgeSource: o.badgeSource } : {}),
    ...(o?.preview ? { preview: o.preview } : {}),
    ...(o?.sound ? { sound: o.sound } : {}),
    ...(Object.keys(o?.sounds ?? {}).length ? { sounds: { ...o!.sounds } } : {}),
    ...(o?.channels && KEYS_OF_CHANNELS.some((ch) => channelKept(o.channels?.[ch]))
      ? { channels: Object.fromEntries(KEYS_OF_CHANNELS.filter((ch) => channelKept(o.channels?.[ch])).map((ch) => [ch, { ...o.channels![ch]!, categories: { ...o.channels![ch]!.categories } }])) }
      : {}),
  };
}

/** A device's override with one channel's choice changed: its switch (`key` null) or a category; undefined lets it go. */
export function withChannel(o: Override | undefined, ch: ChannelKey, key: string | null, v: boolean | undefined): Override {
  const next = copyOf(o);
  const c: Channel = { ...(next.channels?.[ch] ?? { categories: {} }) };
  c.categories = { ...c.categories };
  if (key === null) {
    if (v === undefined) delete c.enabled;
    else c.enabled = v;
  } else if (v === undefined) delete c.categories[key];
  else c.categories[key] = v;
  const channels = { ...(next.channels ?? {}) };
  if (channelKept(c)) channels[ch] = c;
  else delete channels[ch];
  if (Object.keys(channels).length) next.channels = channels;
  else delete next.channels;
  return next;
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
export type Preset = "default" | "messaging" | "quiet" | "off";
export const PRESETS: ReadonlyArray<{ value: Preset; name: string }> = [
  { value: "default", get name() { return t("fleet.notificationsModel.standard"); } },
  { value: "messaging", get name() { return t("fleet.notificationsModel.messagingMode"); } },
  { value: "quiet", get name() { return t("fleet.notificationsModel.quiet"); } },
  { value: "off", get name() { return t("fleet.placesWords.off"); } },
];

/**
 * Only `on` of every category on: each named, as the record's `DevicePreset::choices` names them; Updates left out for
 * a hub from before it (`updates` false), which would refuse the whole patch.
 */
const only = (on: readonly string[], updates: boolean): Record<string, boolean> => Object.fromEntries(CATEGORY_KEYS.filter((k) => updates || k !== UPDATES).map((k) => [k, on.includes(k)]));

/**
 * The device's choices a preset stands for, whole, as the hub's twin (`DevicePreset::choices`) says them: Default
 * none (the device's choices let go); Messaging mode on, the assistant's messages alone and the badge counting them
 * alone; Quiet blocking asks and the assistant's messages alone, softly; Off nothing at all.
 */
export function presetChoices(p: Preset, updates = true): Override | undefined {
  if (p === "messaging") return { enabled: true, categories: only([ASSISTANT], updates), badgeSource: "assistant_only" };
  if (p === "quiet") return { categories: only(["inbox_asks_blocking", ASSISTANT], updates), sound: "subtle" };
  // Off: the device's switch off, every other choice of its let go (`DevicePreset::Off`).
  if (p === "off") return { enabled: false, categories: {} };
  return undefined;
}

/** The patch that puts a device on a preset. */
export const presetPatch = (device: string, p: Preset, updates = true): Obj => overridePatch("device_overrides", device, presetChoices(p, updates) ?? { categories: {} });

/** The same keys with the same values, in whatever order (the hub keeps categories in its own order). */
const sameMap = (a: Record<string, unknown> = {}, b: Record<string, unknown> = {}): boolean => {
  const keys = Object.keys(a);
  return keys.length === Object.keys(b).length && keys.every((k) => Object.hasOwn(b, k) && a[k] === b[k]);
};
const sameChannel = (a: Channel | undefined, b: Channel | undefined): boolean => (!channelKept(a) && !channelKept(b)) || (a?.enabled === b?.enabled && sameMap(a?.categories, b?.categories));
const sameOverride = (a: Override | undefined, b: Override | undefined): boolean =>
  a?.enabled === b?.enabled &&
  sameMap(a?.categories, b?.categories) &&
  a?.badgeSource === b?.badgeSource &&
  a?.preview === b?.preview &&
  a?.sound === b?.sound &&
  sameMap(a?.sounds, b?.sounds) &&
  KEYS_OF_CHANNELS.every((ch) => sameChannel(a?.channels?.[ch], b?.channels?.[ch]));

/**
 * The preset a device's choices are exactly, or null when they are its own (Custom). Its switch off is Off whatever
 * else it keeps (choices made before Off let them go): nothing reaches it. One picked before Updates was a category
 * names no choice of it, so the device follows the member's (`memberUpdates`): still the preset while that is off, as
 * each preset has it.
 */
export function presetOf(o: Override | undefined, memberUpdates = false): Preset | null {
  if (!o || !overrideKept(o)) return "default";
  if (o.enabled === false) return "off";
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

/** What Notifications says of itself on the list of areas: Off, Paused (nothing on either way), Quiet hours, or On. */
export function notificationsSays(p: Prefs): string {
  if (!p.enabled) return t("fleet.placesWords.off");
  const anyOn = (ch: ChannelKey) => channelOnFor(p, null, ch) && CATEGORY_KEYS.some((k) => categoryOnFor(p, null, null, ch, k));
  if (!anyOn("push") && !anyOn("in_app")) return t("fleet.progress.paused");
  if (p.quiet.enabled) return t("fleet.notificationsModel.quietHours");
  return t("fleet.notificationsModel.on");
}

/** Whether a device's push registration is switched off by its own switch: no push reaches it, whatever is chosen over it. */
export const registrationOff = (push: Obj | null | undefined): boolean => !!obj(push).provider && obj(push).enabled === false;

/**
 * What a device's row says, one token: Off (its switch, or both ways off), a preset's name, Push off or In-app off
 * (one way switched off), Custom where it keeps other choices of its own, On where it is only switched on; nothing
 * while it follows the member's choices. `push`: the device's push registration, whose own switch off reads as Push
 * off too, a choice over it saying on or not. `apart`: on a hub that tunes the two ways apart it reads so over Messaging
 * mode and Quiet too, as its Push switch does; elsewhere the preset keeps its name.
 */
export function overrideSays(o: Override | undefined, memberUpdates = false, push?: Obj | null, apart = true): string {
  const pushOff = registrationOff(push) || o?.channels?.push?.enabled === false;
  if (!o) return pushOff ? t("fleet.notificationsModel.pushOff") : "";
  if (o.enabled === false) return t("fleet.placesWords.off");
  const preset = pushOff && apart ? null : presetOf(o, memberUpdates);
  if (preset === "messaging") return t("fleet.notificationsModel.messagingMode");
  if (preset === "quiet") return t("fleet.notificationsModel.quiet");
  const inAppOff = o.channels?.in_app?.enabled === false;
  if (pushOff && inAppOff) return t("fleet.placesWords.off");
  if (pushOff) return t("fleet.notificationsModel.pushOff");
  if (inAppOff) return t("fleet.notificationsModel.inAppOff");
  if (overrideKept({ ...o, enabled: undefined })) return t("fleet.notificationsModel.custom");
  return o.enabled === true ? t("fleet.notificationsModel.on") : "";
}

/** What the OS says of notifications here, in words. */
export function permissionWords(state: string): string {
  return state === "granted" ? t("fleet.notificationsModel.allowed") : state === "denied" ? t("fleet.notificationsModel.blocked") : t("fleet.vaultLock.notSet");
}

/** A device's push, in words: how it is reached when Pill is closed. Never a token nor a key. */
export function pushWords(push: Obj | null | undefined): string {
  const p = obj(push);
  if (!p.provider) return t("fleet.notificationsModel.notRegistered");
  if (p.enabled === false) return t("fleet.placesWords.off");
  return t("fleet.notificationsModel.registered");
}

/** This screen's own time zone, as the record takes one (an IANA name); empty when the browser names none. */
export function deviceZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone ?? "";
  } catch {
    return "";
  }
}
