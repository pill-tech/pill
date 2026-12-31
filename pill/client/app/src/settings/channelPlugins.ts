// What the channel plugins declare and how they are listed, with no page: the built-in plugins' manifests for a hub
// whose plugin rows do not carry them, one entry a service and provider (every iMessage provider pill.dev ships side
// by side), the name a new channel is first given, the settings that must be filled in, and a plan's features in
// words; also whom a plugin reaches (a self-only line is never offered for a handle) and how a channel's address may
// be shown (a provider's opaque id never is). `Channels.tsx` and the Assistant's screens draw them.

import type { Row } from "@pill/sync";
import { str } from "../ui";
import { opaqueAddress } from "../chat/names";
import type { Catalog } from "./Channels";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { factComma } from "./commas";
import { shownLine, shownName } from "./shownText";

/** One field a channel plugin declares: a sign-in (pasted here, kept by the hub) or a setting, by its label. */
export interface Declared {
  name: string;
  label: string;
  kind: string;
  default?: string;
  /** A sign-in that may be left blank. */
  optional?: boolean;
  /** A setting that must be filled in before the channel is added (`required: true`); other settings may be left blank. */
  required?: boolean;
}

/**
 * What the built-in plugins declare in their manifests (`pill-plugin.json`), for a hub whose plugin rows do not carry
 * `auth` and `settings` yet. A row that carries them wins.
 */
export const BUILT_IN: Record<string, { auth: Declared[]; settings: Declared[]; setup_url?: string; setup_note?: string; description?: string }> = {
  "dev.pill.sendblue": {
    setup_url: "https://sendblue.com/dashboard",
    get setup_note() { return t("settings.channelPlugins.sendblueSetup"); },
    get description() { return t("settings.channelPlugins.imessageThroughSendblueLine"); },
    auth: [
      { name: "api_key_id", kind: "secret", get label() { return t("settings.channelPlugins.apiKeyId"); } },
      { name: "api_secret", kind: "secret", get label() { return t("settings.channelPlugins.apiSecretKey"); } },
    ],
    settings: [
      { name: "from_number", get label() { return t("settings.channelPlugins.lineSends"); }, kind: "phone" },
      { name: "base_url", get label() { return t("settings.channelPlugins.sendbluesAddress"); }, kind: "url", default: "https://api.sendblue.com" },
    ],
  },
  "dev.pill.linq": {
    setup_url: "https://dashboard.linqapp.com/api-tooling",
    get setup_note() { return t("settings.channelPlugins.linqSetup"); },
    get description() { return t("settings.channelPlugins.imessageThroughLinqLine"); },
    auth: [{ name: "api_token", kind: "secret", get label() { return t("settings.channelPlugins.apiBearerToken"); } }],
    settings: [
      { name: "from_number", get label() { return t("settings.channelPlugins.lineSends"); }, kind: "phone" },
      { name: "plan", get label() { return t("settings.channelPlugins.linqPlan"); }, kind: "text", default: "auto" },
      { name: "base_url", get label() { return t("settings.channelPlugins.linqsAddress"); }, kind: "url", default: "https://api.linqapp.com/api/partner/v3" },
    ],
  },
  "dev.pill.photon": {
    setup_url: "https://app.photon.codes/dashboard",
    get setup_note() { return t("settings.channelPlugins.photonSetup"); },
    get description() { return t("settings.channelPlugins.imessageThroughPhotonProject"); },
    auth: [{ name: "api_key", kind: "secret", get label() { return t("settings.channelPlugins.apiKeyProjectSecret"); } }],
    settings: [
      { name: "project_id", get label() { return t("settings.channelPlugins.projectId"); }, kind: "text", required: true },
      { name: "api_mode", get label() { return t("settings.channelPlugins.photonApi"); }, kind: "text", default: "auto" },
      { name: "from_number", get label() { return t("settings.channelPlugins.lineSends"); }, kind: "phone" },
      { name: "plan", get label() { return t("settings.channelPlugins.photonPlan"); }, kind: "text", default: "auto" },
      { name: "base_url", get label() { return t("settings.channelPlugins.photonsApiAddress"); }, kind: "url" },
    ],
  },
};

/**
 * Whom each built-in plugin reaches, as its manifest says (`capabilities.audience`), for a hub whose plugin rows and
 * catalog do not say: WhatsApp's agent line reaches only you.
 */
export const BUILT_IN_AUDIENCE: Record<string, string> = {
  "dev.pill.telegram": "groups",
  "dev.pill.whatsapp": "self_only",
  "dev.pill.sendblue": "contacts",
  "dev.pill.linq": "contacts",
  "dev.pill.photon": "contacts",
};

/** What a plugin row says it offers (`offers.audience`), read before the catalog answers. */
const offersOf = (plugin: Row): Row => (plugin.offers && typeof plugin.offers === "object" ? (plugin.offers as Row) : {});

/**
 * Whether a plugin reaches only you (WhatsApp's agent line): your account is learned from your first message. As the
 * hub's catalog says, else its row, else the built-in's own word.
 */
export function isSelfOnly(plugin: Row | undefined, catalog?: Catalog | null): boolean {
  if (!plugin) return false;
  const id = str(plugin.id);
  const cat = catalog?.plugins.find((p) => p.id === id);
  return (cat?.audience || str(plugin.audience) || str(offersOf(plugin).audience) || BUILT_IN_AUDIENCE[id]) === "self_only";
}

export { opaqueAddress };

/** A channel's address (`{kind, address}`) as it may be shown: "" for none, or for an opaque one. */
export const shownAddress = (a: { kind?: unknown; address?: unknown } | null | undefined) => (!a || opaqueAddress(a) ? "" : str(a.address).trim());

export const fieldsOf = (raw: unknown): Declared[] =>
  ((raw as Row[] | undefined) ?? [])
    .filter((f) => str(f.name))
    .map((f) => ({ name: str(f.name), label: shownLine(str(f.label)) || t("settings.channelPlugins.setting"), kind: str(f.kind), ...(f.default !== undefined ? { default: str(f.default) } : {}), ...(f.required === false ? { optional: true } : {}), ...(f.required === true ? { required: true } : {}) }));

/** A plugin's declared sign-ins and settings: from its row, else as its built-in manifest says, else none. */
export function declared(plugin: Row | undefined): { auth: Declared[]; settings: Declared[] } {
  if (!plugin) return { auth: [], settings: [] };
  const auth = fieldsOf(plugin.auth);
  const settings = fieldsOf(plugin.settings);
  if (auth.length || settings.length) return { auth, settings };
  return BUILT_IN[str(plugin.id)] ?? { auth: [], settings: [] };
}

/** Whether a plugin ships with pill.dev. */
export const builtIn = (plugin: Row | undefined) => !!plugin && (((plugin.source ?? {}) as Row).kind === "built_in" || plugin.built_in === true || !!BUILT_IN[str(plugin.id)]);
/** Whether a plugin ships with Pill, by its catalog entry or its row: either one saying so is enough. */
export const shipsWithPill = (entry: { builtIn?: boolean } | undefined, plugin: Row | undefined) => !!entry?.builtIn || builtIn(plugin);
/** Whether a plugin was attached by hand: known (by its entry or its row) and not one that ships with Pill. */
export const attachedByHand = (entry: { builtIn?: boolean } | undefined, plugin: Row | undefined) => (!!entry || !!plugin) && !shipsWithPill(entry, plugin);

/** A sign-in's name as words, for one its plugin gives no label: `api_key` reads "Api key". */
export const wordsOf = (name: string) => {
  const w = name.replace(/[_-]+/g, " ").trim();
  return w ? w[0]!.toUpperCase() + w.slice(1) : t("settings.channelPlugins.sign");
};

/**
 * A plugin's name as a channel is first called: "iMessage (Sendblue)" is offered as "iMessage". As it is shown
 * (`shownName`): a row kept from before names were checked may hold anything.
 */
export const channelNameOf = (plugin: Row) => shownName(str(plugin.name)).replace(/\s*\(.*\)\s*$/, "") || t("settings.channelPlugins.channel");

/** The provider a plugin goes through: "iMessage (Sendblue)" is by "Sendblue"; "" for one that names none. */
export const viaOf = (plugin: Row) => shownName(str(plugin.via)) || (/\(([^()]*)\)\s*$/.exec(shownName(str(plugin.name)))?.[1]?.trim() ?? "");

/** A service's name, with its provider when another plugin offers the same service: "iMessage (Linq)" beside "iMessage (Sendblue)". */
export const providerName = (service: string, via: string, shared: boolean) => (shared && via ? `${service} (${via})` : service);

/**
 * Channel plugins as one list, one a service and provider, as the hub's catalog folds them: every provider pill.dev
 * ships stays ("iMessage (Sendblue)", "iMessage (Linq)", "iMessage (Photon)"), and one installed by hand that
 * duplicates one of them (the same provider, or none named) is folded away unless a channel runs through it. Among
 * duplicates, the one a channel runs through wins, then the one named plainly. Each keeps its own id; its name is the
 * service's, with its provider when another plugin left offers the same service.
 */
export function oneEach(plugins: Row[], channels: Row[] = []): Row[] {
  const used = (p: Row) => channels.some((c) => c.plugin === p.id || c.kind === p.id);
  const plain = (p: Row) => channelNameOf(p) === shownName(str(p.name));
  const service = (p: Row) => channelNameOf(p).toLowerCase();
  const via = (p: Row) => viaOf(p).toLowerCase();
  const ranked = [...plugins].sort((a, b) => +builtIn(b) - +builtIn(a) || +used(b) - +used(a) || +plain(b) - +plain(a));
  const kept = new Set<Row>();
  for (const p of ranked) {
    const dup = [...kept].find((k) => service(k) === service(p) && (via(k) === via(p) || (!via(p) && !builtIn(p) && builtIn(k))));
    // A duplicate a channel runs through stays beside the one pill.dev ships, so that channel's plugin stays in sight.
    if (dup && (builtIn(p) || !used(p) || !builtIn(dup))) continue;
    kept.add(p);
  }
  const left = plugins.filter((p) => kept.has(p));
  const shared = (p: Row) => left.filter((o) => service(o) === service(p)).length > 1;
  return left.map((p) => ({ ...p, name: providerName(channelNameOf(p), viaOf(p), shared(p)), via: viaOf(p) }));
}

/**
 * The name a new channel is first given: its service's ("iMessage"), else with its provider when a channel already
 * has that name ("iMessage (Linq)"), else numbered ("iMessage (Linq) 2"), never one a channel already has.
 */
export function defaultChannelName(plugin: Row, channels: Row[] = []): string {
  const taken = new Set(channels.map((c) => str(c.name).trim().toLowerCase()));
  const free = (n: string) => !taken.has(n.toLowerCase());
  const base = channelNameOf(plugin);
  const qualified = providerName(base, viaOf(plugin), true);
  if (free(base)) return base;
  if (free(qualified)) return qualified;
  for (let n = 2; ; n++) if (free(`${qualified} ${n}`)) return `${qualified} ${n}`;
}

/** Whether every setting declared `required: true` has a value; the others may stay blank. */
export const requiredFilled = (settings: Declared[], valueOf: (f: Declared) => string) => settings.every((f) => !f.required || !!valueOf(f).trim());

/** A plan's features in words: the ones plugins report by key, else the key as words. */
export const FEATURE: Record<string, string> = {
  get direct_dm() { return t("settings.channelPlugins.directMessages"); },
  // Only a third-party plugin that takes webhooks reports this one; the built-in plugins take none.
  get webhooks() { return t("settings.channelPlugins.webhooks"); },
  get proactive_outbound() { return t("settings.channelPlugins.proactiveOutbound"); },
  get group_reply() { return t("settings.channelPlugins.groupReplies"); },
  get group_create() { return t("settings.channelPlugins.createOutboundGroupChats"); },
  get dedicated_line() { return t("settings.channelPlugins.dedicatedPhoneNumber"); },
  get verified_contacts() { return t("settings.channelPlugins.verifiedContacts"); },
  get media() { return t("settings.channelPlugins.mediaAttachments"); },
  get typing() { return t("settings.channelPlugins.typingIndicators"); },
  get voice_note() { return t("settings.channelPlugins.voiceNotes"); },
  get reaction() { return t("settings.channelPlugins.tapbackReactions"); },
  get reply_to() { return t("settings.channelPlugins.inlineReplies"); },
  get read_receipt() { return t("settings.channelPlugins.readReceipts"); },
  get edit() { return t("settings.channelPlugins.editMessages"); },
  get delete() { return t("settings.channelPlugins.unsendMessages"); },
  get sms_rcs_fallback() { return t("settings.channelPlugins.smsRcsFallback"); },
  get per_phone_routing() { return t("settings.channelPlugins.perLineRouting"); },
  get dedicated() { return t("settings.channelPlugins.dedicatedLine"); },
};
export const featureOf = (f: string) => FEATURE[f] ?? wordsOf(f);

// ------------------------------------------------------------ the channel row (R1, ruling 22)

/**
 * A channel row's one state word, the row's last thing (ruling 22; section 7.8 as of 13 December): "Finish setting up"
 * while `setting_up`; "Connected" while its health check is good (or none is kept: a channel is checked only once
 * something is wrong); "Needs attention" for any other check (`degraded` among them, ruling 21); "Off" while it is
 * switched off. "Needs attention" and "Finish setting up" take the name's weight (rulings 36, 37); "Needs attention"
 * alone is in the fault colour, on the word, with no icon before it (rulings 37, 46). One set to a place needs attention
 * whatever its last check said (`placedAway`).
 */
/** In the language the app speaks: "Connected", "Finish setting up", "Needs attention", "Off". */
export type ChannelWord = string;
export interface ChannelState {
  word: ChannelWord;
  /** In the name's weight: it waits on the member. */
  stands: boolean;
  /** In the fault colour, on the word. */
  fault: boolean;
}

/** A health check's state that is no trouble: the hub's `good`, and the proposed contract's `ok`. */
const FINE = new Set(["", "good", "ok"]);

/** Set to a place, on and set up: it does not run, as the hub alone runs channels and skips one set to any place. */
export const placedAway = (channel: Row): boolean => !!str(channel.place) && channel.setting_up !== true && ((channel.line ?? {}) as Row).paused !== true;

/** Whether it answers people now: set up, on, and run by the hub. */
export const channelReplies = (channel: Row): boolean => channel.setting_up !== true && ((channel.line ?? {}) as Row).paused !== true && !placedAway(channel);

export function channelState(channel: Row, check?: { state?: unknown } | null): ChannelState {
  if (channel.setting_up === true) return { word: t("settings.channelPlugins.finishSettingUp"), stands: true, fault: false };
  if (((channel.line ?? {}) as Row).paused === true) return { word: t("settingsInline.advancedWords.off"), stands: false, fault: false };
  if (placedAway(channel) || (check && !FINE.has(str(check.state)))) return { word: t("settings.vaultList.needsAttention"), stands: true, fault: true };
  return { word: t("settingsInline.devices.connected"), stands: false, fault: false };
}

/**
 * A count or a wait in a fault's words ("failed 17 times in a row", "reads resume in 42 s"), which moves while the fault
 * stays. Only a number with its unit: a phone number, an address or an id says which fault it is.
 */
const MOVING = /(?<![\w.+:-])\d+(?:\.\d+)?(?=\s*(?:times?|ms|milliseconds?|s|secs?|seconds?|m|mins?|minutes?|h|hrs?|hours?|d|days?)\b)/gi;

const still = (reason: unknown): string => str(reason).replace(MOVING, "#");

/**
 * What is wrong, in the words said last: a failed check's own, until the hub says the same with its count or wait moved
 * on. `heard`: the hub's words as that check was asked.
 */
export const faultWords = (check: { reason?: string; heard?: string } | null | undefined, hub: { reason?: unknown } | null | undefined): string => {
  const said = str(hub?.reason);
  if (check?.reason == null) return said;
  return said !== check.heard && still(said) === still(check.reason) ? said : check.reason;
};

/**
 * The fault the hub reports of a channel it runs, as one word that changes when another arrives; "" while there is none.
 * Its time of checking is left out, and what its words count: a check moves those, the same fault found again too.
 */
export const faultOf = (channel: Row, check?: { state?: unknown; since?: unknown; reason?: unknown } | null): string =>
  !placedAway(channel) && channelState(channel, check).fault ? [str(check?.state), String(check?.since ?? ""), still(check?.reason)].join("\n") : "";

/**
 * When the hub's last check found that fault, moved by each that finds it again; "" while there is none, once a check was
 * good (the hub keeps the fault until a second is), and from a hub that does not say.
 */
export const faultFoundAt = (channel: Row, check?: { state?: unknown; fault_at?: unknown } | null): string => (faultOf(channel, check) ? String(check?.fault_at ?? "") : "");

/**
 * A channel row's second line (ruling 22): "With {provider}" while it is being set up; then its account's label
 * (`account_label`, from the answer to `channel.check`, not the channel's row); else its own address as it may be
 * shown (never a provider's opaque id); else nothing. Never the provider's name again once it is set up.
 */
export function channelSecond(channel: Row, provider: string, accountLabel = ""): string {
  if (channel.setting_up === true) return provider ? t("settings.channelPlugins.with", { provider }) : "";
  return accountLabel.trim() || shownAddress(channel.own_address as Row | undefined);
}

/** A channel row's one name for a screen reader: "Telegram, @sams_helper_bot, Connected". */
export const channelRowName = (name: string, second: string, word: string) => [name, second, word].filter(Boolean).join(factComma());

/**
 * The line under a plugin's name in Settings, Channels: its version, its provider and how it waits, as the plugin
 * says it ("Waits 2s…"): never with a "waits " of the client's in front, which would read "waits Waits" (Delta 4).
 */
export const pluginAbout = (version: string, via: string, waits: string) => [version && t("settings.channelPlugins.version", { version }), via && t("settings.channelPlugins.through", { via }), waits].filter(Boolean).join(factComma());

/**
 * Whether a plugin's group offers "Remove" (Delta 4): only one attached by hand, and only while no channel runs
 * through it. A plugin that ships with pill.dev is never removed from here.
 */
export const removable = (plugin: Row | undefined, bundled: boolean, channels: number) => !!plugin && !bundled && !builtIn(plugin) && channels === 0;

// ------------------------------------------------------------ the Assistant's Channels: what an address opens (7.7, 7.8)

/** Where the wizard starts (`assistant/setup/ChannelSetup.tsx`): a service, a half-made channel, or a plugin's page. */
export type SetupStart = { kind: "add"; service?: string } | { kind: "resume"; channel: string } | { kind: "plugin"; plugin: string };

/**
 * What the Channels tab's open part is: the wizard, a channel's page, a plugin's page, "Attach a plugin", "Create a
 * plugin with an agent", or a routine. Read from the shipped address grammar (`#/assistant/lines/<sel>`, one part after
 * the tab, and `/add`), so nothing here needs the router to learn a second part: `setup:<channel>` resumes a half-made
 * channel, `add-<service>` opens the wizard at a service, `add:<plugin>` at a plugin, `plugin:<id>` a plugin's page.
 * The proposed two-part addresses (`plugins/<plugin>`, `plugins/attach`, `plugins/create`, `setup/<channel>`) read the
 * same, for the router once it passes them through.
 */
export type LinesTarget =
  | { kind: "setup"; start: SetupStart }
  | { kind: "channel"; name: string }
  | { kind: "plugin"; id: string }
  | { kind: "attach" }
  | { kind: "create" }
  | { kind: "routine"; id: string }
  | { kind: "none" };

export function linesTarget(sel: string | null | undefined, add = false): LinesTarget {
  if (add) return { kind: "setup", start: { kind: "add" } };
  const s = (sel ?? "").trim();
  if (!s) return { kind: "none" };
  if (s === "add") return { kind: "setup", start: { kind: "add" } };
  const two = /^([a-z]+)[:/](.+)$/i.exec(s);
  const [head, rest] = two ? [two[1]!.toLowerCase(), two[2]!] : ["", ""];
  if (/^add-./i.test(s)) return { kind: "setup", start: { kind: "add", service: s.slice(4).toLowerCase() } };
  if (head === "add") return { kind: "setup", start: { kind: "plugin", plugin: rest } };
  if (head === "setup") return { kind: "setup", start: { kind: "resume", channel: rest } };
  if (head === "line") return { kind: "channel", name: rest };
  if (head === "plugins" && rest === "attach") return { kind: "attach" };
  if (head === "plugins" && rest === "create") return { kind: "create" };
  if (head === "plugin" || head === "plugins") return { kind: "plugin", id: rest };
  return { kind: "routine", id: s };
}

/** The `sel` each Channels address is written with: the canonical slash forms where section 7.8 names one. */
export const LINES_SEL = {
  channel: (name: string) => `line:${name}`,
  // The canonical two-part addresses (section 7.8; U1-B1 passes the rest through as `sel`): `#/assistant/lines/setup/<channel>`,
  // `#/assistant/lines/plugins/<plugin>`, `/plugins/attach`, `/plugins/create`. `linesTarget` still reads the colon forms.
  resume: (channel: string) => `setup/${channel}`,
  addWith: (plugin: string) => `add:${plugin}`,
  plugin: (id: string) => `plugins/${id}`,
  attach: "plugins/attach",
  create: "plugins/create",
} as const;

/** Where a channel's row goes: a half-made channel resumes the wizard (ruling 1); any other opens its page (ruling 2). */
export const channelRowSel = (channel: Row) => (channel.setting_up === true ? LINES_SEL.resume(str(channel.name)) : LINES_SEL.channel(str(channel.name)));

/** A plugin row's end (7.8, Plugins): how many channels run on it, or "Not used". */
export const pluginUses = (n: number) => (n <= 0 ? t("settings.channelPlugins.notUsed") : n === 1 ? t("settings.channelPlugins.n1Channel") : t("settings.channelPlugins.channels", { n }));

/**
 * Why a plugin's page offers no "Remove plugin" (Delta 4; 7.8, Plugins): one Pill ships stays, and so does one that a
 * channel runs on. Empty when it can go.
 */
export function pluginStays(bundled: boolean, uses: number): string {
  if (bundled) return t("settings.channelPlugins.pillShipsPluginSoStays");
  if (uses > 0) return uses === 1 ? t("settings.channelPlugins.channelRunsSoStaysRemove") : t("settings.channelPlugins.channelsRunSoStaysRemove");
  return "";
}

/** A provider's dashboard link, as Delta 4 names it: "Linq dashboard", "Photon dashboard". */
export const dashboardName = (site: string) => (site.trim() ? t("settings.channelPlugins.dashboard", { site: site.trim() }) : t("settings.channelPlugins.dashboard2"));

// ------------------------------------------------------------ a channel at fault (7.8, A channel at fault)

const lower = (label: string) => {
  const l = label.trim();
  return /^[A-Z][a-z]/.test(l) ? l[0]!.toLowerCase() + l.slice(1) : l;
};

/** What mends a channel at fault: the one filled button's words, and the key or setting whose sheet it opens. */
export interface FaultAction {
  /** "Add bot token", "Change API key", "Change web address", or "Try again". No control ever reads "Fix" (ruling 2). */
  label: string;
  /** The field whose sheet the button opens; null for "Try again", which sends `channel.check`. */
  field: string | null;
  which: "key" | "setting" | null;
}

/**
 * The fault's button, named from the hub's `error_kind` (lab `assistant.js:1040-1058`): "Add" and the missing key or
 * setting for `missing_fields`; "Change" and the key for `auth_failed`, and for `conflict_in_use` when another channel
 * of the owner's holds the account; "Change" and the setting for `invalid_settings`; "Try again" for every other kind
 * and for none. Which field: as `channel.check` (sent with no secrets) names it in `missing` or `invalid`, else the
 * first the plugin declares of that kind.
 */
export function faultAction(
  kind: string | null | undefined,
  fields: { auth: Array<{ name: string; label: string }>; settings: Array<{ name: string; label: string; kind?: string }> },
  check?: { missing?: readonly string[] | null; invalid?: readonly string[] | null; conflict?: { kind?: string | null } | null } | null,
): FaultAction {
  const key = (n: string) => fields.auth.find((f) => f.name === n);
  const setting = (n: string) => fields.settings.find((f) => f.name === n);
  const retry: FaultAction = { label: t("settingsInline.settings.tryAgain"), field: null, which: null };
  // A web address reads "web address", as the wizard names it (`fieldWords`): lowered, "Sendblue's address" loses its capital.
  const words = (f: { label: string; kind?: string }) => (f.kind === "url" ? t("settings.channelPlugins.webAddress") : lower(f.label));
  const named = (verb: string, f: { name: string; label: string; kind?: string } | undefined, which: "key" | "setting"): FaultAction => (f ? { label: `${verb} ${words(f)}`, field: f.name, which } : retry);
  switch (kind) {
    case "missing_fields": {
      const n = (check?.missing ?? []).find((m) => key(m) || setting(m));
      if (n) return key(n) ? named(t("settingsInline.form.add"), key(n), "key") : named(t("settingsInline.form.add"), setting(n), "setting");
      return retry;
    }
    case "auth_failed":
      return named(t("settings.settings.change"), (check?.invalid ?? []).map(key).find(Boolean) ?? fields.auth[0], "key");
    case "conflict_in_use":
      return check?.conflict?.kind === "channel" ? named(t("settings.settings.change"), fields.auth[0], "key") : retry;
    case "invalid_settings": {
      const n = (check?.invalid ?? []).find((m) => setting(m) || key(m));
      if (!n) return retry;
      return setting(n) ? named(t("settings.settings.change"), setting(n), "setting") : named(t("settings.settings.change"), key(n), "key");
    }
    default:
      return retry;
  }
}

/** The state row's word on a channel's page: as its row reads, or "Checking" while `channel.check` is out (ruling 48). */
export const pageStateWord = (channel: Row, check: { state?: unknown } | null | undefined, checking: boolean): string => (checking ? t("settingsInline.updates.checking") : channelState(channel, check).word);

/** What holds a finished channel, so "Remove channel" shows them in place of a question whose answer is no. */
export function channelHolders(channel: string, routines: readonly Row[], contacts: readonly Row[]): { routines: string[]; people: string[] } {
  const on = (a: unknown) => str((a as Row | null)?.channel) === channel;
  return {
    routines: routines.filter((r) => str(((r.assistant ?? {}) as Row).line) === channel).map((r) => str(r.name) || t("settingsInline.detail.routine")),
    people: contacts
      .filter((c) => str(((c.access ?? {}) as Row).tier) !== "owner" && ((c.addresses as unknown[] | undefined) ?? []).some(on))
      .map((c) => str(c.name) || t("settings.channelPlugins.someone"))
      .sort((a, b) => a.localeCompare(b)),
  };
}

/**
 * A plugin's wait as the value of a row already named "Waits" (Delta 4): the hub's label without its own leading
 * "Waits" or "Wait", so the row never reads "Waits / Waits 1.5 s…". "Waits 1.5 s after the last message" reads
 * "1.5 s after the last message"; "Wait while typing (2 s …)" reads "While typing (2 s …)"; "Answers at once" stays.
 */
export function waitsValue(label: string): string {
  const rest = label.trim().replace(/^waits?\s+/i, "");
  return rest ? rest[0]!.toUpperCase() + rest.slice(1) : "";
}
