// The Assistant's words and rules, with nothing of Solid in them: access
// presets, memory, debounce, line handles, where it runs (from Places), the
// dates it writes, and the hygiene the screen keeps. The crate it mirrors is
// `pill_proto::assistant`; the tests load this file with the pure modules it
// imports, nothing of a page.

import { wordsAndFiles } from "../chat/files";
import { isGroup, membersOfRow, sameHandle, senderOf } from "../chat/group";
import type { ChannelAddress } from "../chat/group";
import { machineLabel, placeLabel } from "../settings/placesWords";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/chat";
import "../i18n/catalogs/en/assistant";
import { localeNow } from "../i18n/current";
import { dayWords, timeWords } from "../i18n/timeWords";
import { joinList } from "../i18n/join";
export { BANNED_COPY, INTERNAL, RPC, humanError, hygiene } from "./humanError";

export type Tier = "owner" | "trusted" | "read_only" | "custom" | "blocked";
export type Memory = "off" | "read" | "store" | "read_store";
/**
 * What a contact's conversation may do with contact wikis (`pill_proto::assistant::ContactWikiMode`): none; its own
 * (a group: its read-only people's, read only); every non-blocked contact's read and its own written (a group: its
 * people's written); every one read and written.
 */
export type ContactWikiMode = "off" | "own" | "all_read_own_write" | "all_read_write";
/**
 * Whose live conversations a contact's assistant shares one mind with (`pill_proto::assistant::AssistantHiveMindMode`):
 * its own alone; the owner's and its own; the owner's and every Trusted circle contact's and group's not kept private.
 */
export type HiveMind = "off" | "with_owner" | "trusted_circle";
export interface Caps {
  auto_reply: boolean;
  public_lookups: boolean;
  memory: Memory;
  run_tools: boolean;
  a2a_enabled: boolean;
  wiki: ContactWikiMode;
  hive_mind: HiveMind;
  /** Its conversations, memory, wiki and notes the owner's and its own alone: a Fine-tune choice, never a preset's. */
  private_from_contacts: boolean;
}
/** The three access choices a person makes; `custom` is Fine-tune. */
export type Choice = "read_only" | "trusted" | "custom";

type Bag = Record<string, unknown>;
const s = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

// ------------------------------------------------------------------ access

export const PRESETS: Readonly<Record<"read_only" | "trusted", Caps>> = {
  read_only: { auto_reply: true, public_lookups: true, memory: "off", run_tools: false, a2a_enabled: false, wiki: "own", hive_mind: "off", private_from_contacts: false },
  trusted: { auto_reply: true, public_lookups: true, memory: "read_store", run_tools: true, a2a_enabled: true, wiki: "all_read_own_write", hive_mind: "trusted_circle", private_from_contacts: false },
};

export const TIER_NAME: Readonly<Record<Tier, string>> = {
  get owner() { return t("assistant.tier.owner"); },
  get trusted() { return t("assistant.tier.trusted"); },
  get read_only() { return t("assistant.tier.readOnly"); },
  get custom() { return t("assistant.tier.tuned"); },
  get blocked() { return t("assistant.tier.blocked"); },
};
export const TIER_ICON: Readonly<Record<Tier, string>> = {
  owner: "i-key",
  trusted: "i-bolt",
  read_only: "i-bubble",
  custom: "i-gear",
  blocked: "i-x",
};

/** The three cards, in order. Read-only and Trusted say what they allow; Fine-tune opens its own list. */
export const ACCESS_CHOICES = (): ReadonlyArray<{ tier: Choice; name: string; icon: string; can?: string[]; cant?: string[]; lead?: string }> => [
  { tier: "read_only", name: t("assistant.tier.readOnly"), icon: "i-bubble", can: [t("assistant.cap.chats"), t("assistant.cap.lookups")], cant: [t("assistant.cap.noTools")] },
  { tier: "trusted", name: t("assistant.tier.trusted"), icon: "i-bolt", can: [t("assistant.cap.allReadOnly"), t("assistant.cap.runsTools"), t("assistant.cap.readsStores"), t("assistant.cap.a2a")] },
  { tier: "custom", name: t("assistant.cap.tune"), icon: "i-gear", lead: t("assistant.cap.tuneHow") },
];

export const MEMORY_OPTIONS = (): ReadonlyArray<readonly [Memory, string]> => [
  ["off", t("assistant.off")],
  ["read", t("assistant.memory.read")],
  ["store", t("assistant.memory.store")],
  ["read_store", t("assistant.memory.both")],
];

/** The contact wiki choices under Fine-tune, in the owner's words. */
export const WIKI_MODE_OPTIONS = (): ReadonlyArray<readonly [ContactWikiMode, string]> => [
  ["off", t("assistant.off")],
  ["own", t("assistant.wikis.own")],
  ["all_read_own_write", t("assistant.wikis.trusted")],
  ["all_read_write", t("assistant.wikis.all")],
];

/** The hive mind choices under Fine-tune, as the hub labels them (`AssistantHiveMindMode::label`). */
export const HIVE_MIND_OPTIONS = (): ReadonlyArray<readonly [HiveMind, string]> => [
  ["off", t("assistant.off")],
  ["with_owner", t("assistant.hive.you")],
  ["trusted_circle", t("assistant.hive.circle")],
];

export type CapKey = keyof Caps;
/** What one capability is set to: on or off, a memory, a contact wiki or a hive mind choice. */
export type CapValue = boolean | Memory | ContactWikiMode | HiveMind;
export const CAPS_META = (): ReadonlyArray<{ key: CapKey; name: string; sub?: string }> => [
  { key: "auto_reply", name: t("assistant.cap.autoReply") },
  { key: "public_lookups", name: t("assistant.cap.lookups"), sub: t("assistant.cap.lookupsHow") },
  { key: "memory", name: t("assistant.cap.memory"), sub: t("assistant.cap.memoryHow") },
  { key: "run_tools", name: t("assistant.cap.tools"), sub: t("assistant.cap.toolsHow") },
  { key: "a2a_enabled", name: t("assistant.cap.a2a"), sub: t("assistant.cap.a2aHow") },
  { key: "wiki", name: t("assistant.cap.wiki"), sub: t("assistant.cap.wikiHow") },
  { key: "hive_mind", name: t("assistant.cap.hive"), sub: t("assistant.cap.hiveHow") },
  { key: "private_from_contacts", name: t("assistant.cap.private"), sub: t("assistant.cap.privateHow") },
];
/** Under Keep private, while they still read others: what they still see. */
export const PRIVATE_STILL_SEES = (): string => t("assistant.cap.stillSees");
/**
 * Whether a contact kept private still reads what others share (Review 1, m1): privacy walls their own conversations
 * off, never what reaches them. They do while their hive mind shares, or while their contact wiki reads other
 * contacts' (`all_read_own_write`, `all_read_write`: `record/src/wiki.rs` `reads_other`, a hive mind of Off included).
 */
export const stillSees = (caps: Caps): boolean => caps.private_from_contacts && (caps.hive_mind !== "off" || caps.wiki === "all_read_own_write" || caps.wiki === "all_read_write");

const MEMORIES: readonly string[] = ["off", "read", "store", "read_store"];
const WIKI_MODES: readonly string[] = ["off", "own", "all_read_own_write", "all_read_write"];
const HIVE_MINDS: readonly string[] = ["off", "with_owner", "trusted_circle"];
/** A hive mind as sent and kept: one the hub knows, else Off (what a Fine-tuned contact reads with until chosen). */
const hiveMindFrom = (v: unknown): HiveMind => (HIVE_MINDS.includes(s(v)) ? (s(v) as HiveMind) : "off");
/**
 * A row's capabilities, every key there (a missing one is off). Contact wiki, missing on a row kept before contact
 * wikis, is Own: what the hub reads it as for a Fine-tuned contact (`ContactWikiMode::preset(Custom)`); a hive mind,
 * missing on a row kept before it, is Off (`AssistantHiveMindMode::preset(Custom)`), and not kept private.
 */
export function capsFrom(v: unknown): Caps {
  const c = (v && typeof v === "object" ? v : {}) as Bag;
  const memory = MEMORIES.includes(s(c.memory)) ? (s(c.memory) as Memory) : "off";
  const wiki = WIKI_MODES.includes(s(c.wiki)) ? (s(c.wiki) as ContactWikiMode) : "own";
  return { auto_reply: !!c.auto_reply, public_lookups: !!c.public_lookups, memory, run_tools: !!c.run_tools, a2a_enabled: !!c.a2a_enabled, wiki, hive_mind: hiveMindFrom(c.hive_mind), private_from_contacts: c.private_from_contacts === true };
}

/** What a tier allows: its preset, or (Fine-tuned) its own capabilities. The owner reads and edits every wiki. */
export function capsOf(tier: Tier, caps?: unknown): Caps {
  if (tier === "owner") return { ...PRESETS.trusted, wiki: "all_read_write" };
  if (tier === "trusted") return { ...PRESETS.trusted };
  if (tier === "read_only") return { ...PRESETS.read_only };
  if (tier === "custom") return capsFrom(caps ?? PRESETS.read_only);
  return { auto_reply: false, public_lookups: false, memory: "off", run_tools: false, a2a_enabled: false, wiki: "off", hive_mind: "off", private_from_contacts: false };
}

/**
 * What a contact's conversation does with contact wikis, as the hub reads it (`Contact::wiki_mode`): off when blocked;
 * else what its capabilities say; else its tier's preset (a contact kept before contact wikis).
 */
export function wikiModeOf(contact: Bag | null | undefined): ContactWikiMode {
  const tier = tierOf(contact);
  if (tier === "blocked") return "off";
  const set = s(((contact?.access as Bag | undefined)?.caps as Bag | undefined)?.wiki);
  if (WIKI_MODES.includes(set)) return set as ContactWikiMode;
  return tier === "owner" ? "all_read_write" : tier === "trusted" ? "all_read_own_write" : "own";
}

/**
 * Whose live conversations a contact's own shares one mind with, as the hub reads it (`Contact::hive_mind_mode`): off
 * when Read only or blocked; else what its capabilities say; else its tier's preset (the owner and a Trusted contact
 * the Trusted circle, a Fine-tuned one Off).
 */
export function hiveMindOf(contact: Bag | null | undefined): HiveMind {
  const tier = tierOf(contact);
  if (tier === "blocked" || tier === "read_only") return "off";
  const set = s(((contact?.access as Bag | undefined)?.caps as Bag | undefined)?.hive_mind);
  if (HIVE_MINDS.includes(set)) return set as HiveMind;
  return tier === "custom" ? "off" : "trusted_circle";
}

/** Whether a contact is kept private from other contacts (`Contact::is_private_from_contacts`): never the owner. */
export function privateOf(contact: Bag | null | undefined): boolean {
  return tierOf(contact) !== "owner" && ((contact?.access as Bag | undefined)?.caps as Bag | undefined)?.private_from_contacts === true;
}

/** Whether other contacts' conversations are walled off from a contact (`Contact::walled_from_contacts`). */
export function walledOf(contact: Bag | null | undefined): boolean {
  const tier = tierOf(contact);
  return tier === "read_only" || tier === "blocked" || privateOf(contact);
}

/** A hive mind as a person reads it: "Off", "With you", "Trusted circle". */
export const hiveMindWords = (m: HiveMind): string => HIVE_MIND_OPTIONS().find(([k]) => k === m)?.[1] ?? t("assistant.off");

/** A person whose contact wiki a group reaches: their id and name, and whether they are the owner. */
export interface MemberWiki {
  id: string;
  name: string;
  owner: boolean;
}

/**
 * The contacts whose wikis a group reaches, as the hub resolves them (`resolve_group_member_contacts`): each of its
 * people matched on their line to a contact that is no group (the owner by the line's own `member_address`, else by one
 * of the owner's addresses there), none blocked, each once, the owner first, then by name. A read-only group (`own`)
 * reaches only its Read-only people's; any other, never one walled off from other contacts (Read only, or kept
 * private), whose wiki is the owner's and theirs alone; one whose wiki is off, none. `memberAddress`: a line's own address for the
 * owner in its groups, when it keeps one.
 */
export function memberWikis(group: Bag, contacts: readonly Bag[], memberAddress: (channel: string) => string = () => ""): MemberWiki[] {
  const mode = wikiModeOf(group);
  // A group as the hub tells one (`Contact::is_group`, `chat/group.ts` `isGroup`): every address a group's id.
  if (mode === "off" || !isGroup(group)) return [];
  const people = contacts.filter((c) => s(c.id) !== s(group.id) && !isGroup(c));
  const owner = people.find((c) => tierOf(c) === "owner");
  const reaches = (c: Bag, channel: string, address: string) =>
    ((c.addresses as Bag[] | undefined) ?? []).some((at) => s(at.channel) === channel && s(at.kind) !== "group_id" && sameHandle(s(at.address), address));
  const out: Bag[] = [];
  for (const m of membersOfRow(group)) {
    const me = memberAddress(m.channel);
    const found = (owner && me && sameHandle(me, m.address) ? owner : undefined) ?? people.find((c) => reaches(c, m.channel, m.address));
    if (!found || tierOf(found) === "blocked" || out.some((c) => s(c.id) === s(found.id))) continue;
    // A read-only group reads its read-only people's wikis alone: never the owner's, a Trusted or a Fine-tuned one's.
    if (mode === "own" && tierOf(found) !== "read_only") continue;
    // Any other reads (and writes) its people's beyond its read-only people's: never a walled one's (S1's wall).
    if (mode !== "own" && tierOf(found) !== "owner" && walledOf(found)) continue;
    out.push(found);
  }
  const key = (c: Bag) => [tierOf(c) === "owner" ? 0 : 1, s(c.name).toLowerCase(), s(c.id)] as const;
  out.sort((a, b) => {
    const [x, y] = [key(a), key(b)];
    return x[0] - y[0] || (x[1] < y[1] ? -1 : x[1] > y[1] ? 1 : 0) || (x[2] < y[2] ? -1 : x[2] > y[2] ? 1 : 0);
  });
  return out.map((c) => ({ id: s(c.id), name: s(c.name), owner: tierOf(c) === "owner" }));
}

/** How a group uses its people's wikis, in one line: Trusted ones read and write them; a read-only one only reads. */
export function memberWikisLine(mode: ContactWikiMode): string {
  return mode === "own" ? t("assistant.wikis.usesOwn") : t("assistant.wikis.uses");
}

/** A wiki's count as the contact's row says it: "No docs yet", "1 doc", "4 docs". */
export const docsWords = (n: number): string => (n <= 0 ? t("assistant.docs.none") : n === 1 ? t("assistant.docs.one") : t("assistant.docs.many", { n }));

/** The Wiki row's count: its live docs once the contact's pages are in; nothing before, never a flash of "No docs yet". */
export const docsLine = (d: { live: number; loaded: boolean }): string => (d.loaded ? docsWords(d.live) : "");

/**
 * What Remove says it does (Review 2, m4): a person's wiki goes with them, a group's people keep theirs. `docs`: how
 * many docs the person's wiki holds.
 */
export function removeWords(name: string, group: boolean, docs: number): string {
  if (group) return t("assistant.remove.group", { name });
  if (docs <= 0) return t("assistant.remove.person", { name });
  return docs === 1 ? t("assistant.remove.doc", { name }) : t("assistant.remove.docs", { name, n: docs });
}

/** Switching to Fine-tune starts from where it was: the preset it came from, or its own. */
export function seedFineTune(from: Tier, caps?: unknown): Caps {
  return capsOf(from === "custom" ? "custom" : from, caps);
}

/**
 * The access a command takes (`AccessChoice`): a preset alone (never kept private: the hub refuses it under a preset),
 * or Fine-tune with its capabilities, its hive mind always said. A Fine-tune choice with no `hive_mind` is read as one
 * from a client that knows none, and keeps what was kept, a private contact's privacy too (`keeps_hive_mind`): so
 * turning Keep private off is only heard with the hive mind beside it.
 */
export function accessArg(tier: Choice, caps: Caps | null): { tier: Choice; caps?: Caps } {
  if (tier !== "custom") return { tier };
  const c = caps ?? PRESETS.read_only;
  return { tier, caps: { ...c, hive_mind: hiveMindFrom(c.hive_mind), private_from_contacts: c.private_from_contacts === true } };
}

/**
 * Fine-tune saves to one contact or pre-approval, one at a time (AHM-S4 Review 1, P2-1). Every save says every
 * capability (N4), so one built from the hub's row while an earlier save is still on its way would send that row's old
 * values back and undo it (Keep private turned on, then a hive mind picked, ending not private). Each edit is kept
 * over the hub's capabilities until its save is answered; a save is built when it is sent, from the hub's capabilities
 * then and every edit not yet settled, and sent once the one before it is answered. A refused save, or one that could
 * not be built (`hub()` threw: its row is gone), drops the edits still waiting with it (theirs were built on it), and
 * what is shown goes back to what the hub last took: the last save's edits until its row is here, then the hub's row.
 *
 * The hub's answer comes before the row it changed: the edits are kept over a row (`rev()`, its revision) until it is at
 * the last save's own, so what shows never goes back for a moment, nor is the next save built on a row from before it.
 */
export interface CapsSaver {
  /** What a capability shows: the hub's, under the edits not yet settled. */
  shown(hub: Caps): Caps;
  /** An edit: saved after those before it, built from `hub()` when it is sent. False when refused or dropped. */
  edit(hub: () => Caps, key: CapKey, value: CapValue): Promise<boolean>;
  /** The hub changed, or was restored (`onHubSwitch`): its revisions are counted anew, so no row is waited for. */
  forget(): void;
}
export function capsSaver(send: (caps: Caps) => Promise<{ ok: boolean; rev?: number }>, changed: () => void = () => {}, rev: () => number = () => Infinity): CapsSaver {
  let overlay: Partial<Caps> = {};
  // The edits the last save the hub took was sent with: what a refusal goes back to while its row is not here.
  let saved: Partial<Caps> = {};
  let waiting = 0;
  // The last save's revision, which the row is waited for at; `session`, bumped by `forget`.
  let until = 0;
  let session = 0;
  const kept = (): Partial<Caps> => (waiting > 0 || rev() < until ? overlay : {});
  const refusedTo = (): Partial<Caps> => {
    try {
      return rev() < until ? saved : {};
    } catch {
      // `rev()` reads the row `hub()` does: gone, there is none to wait for.
      return {};
    }
  };
  // Bumped by a refusal: a save queued before it, built on what was refused, is dropped.
  let epoch = 0;
  let chain: Promise<unknown> = Promise.resolve();
  return {
    shown: (hub) => ({ ...hub, ...kept() }),
    edit(hub, key, value) {
      overlay = { ...kept(), [key]: value };
      waiting++;
      changed();
      const mine = epoch;
      const settle = () => {
        waiting--;
        changed();
      };
      const run = chain.then(async () => {
        if (mine !== epoch) return false;
        const was = session;
        const sent = overlay;
        let end: { ok: boolean; rev?: number };
        try {
          end = await send({ ...hub(), ...sent });
        } catch {
          end = { ok: false };
        }
        if (!end.ok) {
          epoch++;
          overlay = refusedTo();
        } else if (was === session) {
          saved = sent;
          until = end.rev ?? until;
        }
        return end.ok;
      });
      // The next save waits for this one's answer and its settling, whatever it was.
      chain = run.then(settle, settle);
      return chain.then(
        () => run,
        () => false,
      );
    },
    forget() {
      session++;
      until = 0;
      saved = {};
      changed();
    },
  };
}

/**
 * What a preset did to someone kept private, said under "Priya set to Trusted" (Review 1, m5): a preset clears Keep
 * private, so one tap never drops it unsaid. As Trusted, other contacts reach them again; as Read only they do not,
 * whose chats the hub walls off by the preset itself (`walled_from_contacts`). Nothing for anyone else.
 */
export function privacyNote(tier: Choice, wasPrivate: boolean): string | undefined {
  if (!wasPrivate || tier === "custom") return undefined;
  return tier === "trusted" ? t("assistant.private.gone") : t("assistant.private.stays");
}

/** The switch's name on a contact's page: whether their conversation may share public pill.link cards. */
export const PUBLIC_CARDS_NAME = (): string => t("assistant.cards.name");
/** Under it, while it is on: the hub raises no ask for a card a contact's conversation shares. */
export const publicCardsNote = (group: boolean): string => (group ? t("assistant.cards.group") : t("assistant.cards.one"));
/** Whether a contact's conversation may share public cards (`Contact::may_share_public_cards`): on unless turned off. */
export const publicCardsOn = (contact: Bag | null | undefined): boolean => contact?.cards_public_links !== false;
/**
 * Whether a contact has that choice at all: only one whose conversation makes cards (the hub's `contact_may`: its access
 * replies and runs tools). Never the owner's page, a Read only contact's or a blocked one's.
 */
export const publicCardsOffered = (tier: Tier, caps: Caps): boolean => (tier === "trusted" || tier === "custom") && caps.auto_reply && caps.run_tools;
/** The toast once the hub has it, whichever contact is open by then. */
export const publicCardsSaid = (name: string, on: boolean): string => (on ? t("assistant.cards.turnedOn", { name }) : t("assistant.cards.turnedOff", { name }));
/** What turning it on or off sends (`contact.update`): that field alone. */
export const publicCardsArgs = (contact: string, on: boolean): { contact: string; cards_public_links: boolean } => ({ contact, cards_public_links: on });

/** How a press ended: kept, at the hub's revision (`rev`; none on the stand-in), in the change `entry` undoes; or refused. */
export type PressEnd = { ok: true; rev?: number; entry?: string } | { ok: false; reason: string };
export interface PressSaver {
  /** What a contact's switch shows: the press on its way, else what its row says (`hub`, a row at `rev`). */
  shown(contact: string, hub: boolean, rev: number): boolean;
  /** `name`: the contact's, as last pressed, for what is said with another's page open. */
  press(contact: string, on: boolean, name: string): void;
  /** The hub changed, or was restored (`onHubSwitch`): its revisions are counted anew, so no row is waited for. */
  forget(): void;
}
/**
 * Presses of one switch, kept for each contact whatever page is open (PC-4b Review 1). A press shows at once, and until
 * the contact's row is at the revision the hub answered with: a row from before it, or from a press since overtaken, is
 * never drawn. Presses are sent one at a time, the last one made while another is out after it. A refusal goes back to
 * what the hub last had, and is said (`refused`) only when the press it refused is still the one shown. Kept, the last
 * press alone is said (`kept`), once nothing is out: never one overtaken. A press out across a `forget` keeps its place,
 * and marks nothing when it answers: nor is it said, kept or refused, nor one kept before it, whose `entry` is the old
 * hub's.
 */
export function pressSaver(
  send: (contact: string, on: boolean) => Promise<PressEnd>,
  refused: (name: string, reason: string) => void,
  changed: () => void = () => {},
  kept: (name: string, on: boolean, entry?: string) => void = () => {},
): PressSaver {
  /** `was`: what the hub last had. `rev`: the row to wait for once nothing is out. */
  interface Held {
    want: boolean;
    was: boolean;
    rev: number;
    out: boolean;
    name: string;
  }
  const held = new Map<string, Held>();
  let session = 0;
  const run = async (contact: string, h: Held) => {
    let why: string | null = null;
    let done: { on: boolean; entry?: string; session: number } | null = null;
    while (h.want !== h.was) {
      const on = h.want;
      const was = session;
      const end = await send(contact, on).catch((e: unknown): PressEnd => ({ ok: false, reason: String(e) }));
      if (end.ok) {
        h.was = on;
        if (was === session) h.rev = end.rev ?? h.rev;
        done = was === session ? { on, entry: end.entry, session: was } : null;
      } else {
        if (h.want === on && was === session) why = end.reason;
        h.want = h.was;
      }
    }
    h.out = false;
    changed();
    if (why !== null) refused(h.name, why);
    else if (done && done.session === session) kept(h.name, done.on, done.entry);
  };
  return {
    shown: (contact, hub, rev) => {
      const h = held.get(contact);
      return h && (h.out || rev < h.rev) ? h.want : hub;
    },
    press: (contact, on, name) => {
      const had = held.get(contact);
      if (had?.out) {
        had.want = on;
        had.name = name;
      } else {
        const h = { want: on, was: !on, rev: had?.rev ?? 0, out: true, name };
        held.set(contact, h);
        void run(contact, h);
      }
      changed();
    },
    forget: () => {
      session++;
      for (const h of held.values()) h.rev = 0;
      changed();
    },
  };
}

/** A contact's tier: one made before tiers is Read-only until the owner chooses. */
export function tierOf(contact: Bag | null | undefined): Tier {
  const t = s((contact?.access as Bag | undefined)?.tier);
  return (["owner", "trusted", "read_only", "custom", "blocked"].includes(t) ? t : "read_only") as Tier;
}

// --------------------------------------------------------------- policy

export type UnknownMode = "notify_owner_line" | "hold_silent" | "ignore";
export const POLICY_MODES = (): ReadonlyArray<{ mode: UnknownMode; name: string; sub: string }> => [
  { mode: "notify_owner_line", name: t("assistant.policy.text"), sub: t("assistant.policy.textHow") },
  { mode: "hold_silent", name: t("assistant.policy.hold"), sub: t("assistant.policy.holdHow") },
  { mode: "ignore", name: t("assistant.policy.ignore"), sub: t("assistant.policy.ignoreHow") },
];
export const modeName = (m: unknown): string => POLICY_MODES().find((p) => p.mode === m)?.name ?? POLICY_MODES()[0]!.name;

export const DEBOUNCE_OPTIONS = (): ReadonlyArray<readonly [string, string]> => [
  ["none", t("assistant.none")],
  ["quiet1500", "1.5s"],
  ["typing2000", t("assistant.debounce.s2")],
  ["quiet5000", "5s"],
];

/** Bundling windows a person picks from, in milliseconds. */
export const BUNDLE_OPTIONS = (): ReadonlyArray<readonly [number, string]> => [
  [0, t("assistant.off")],
  [5 * 60_000, t("assistant.bundle.m5")],
  [10 * 60_000, t("assistant.bundle.m10")],
  [30 * 60_000, t("assistant.bundle.m30")],
];

/** Minutes after midnight as `23:00`. */
export function hm(minutes: number): string {
  const m = ((Math.round(minutes) % 1440) + 1440) % 1440;
  return `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`;
}
/** `23:00` as minutes after midnight, or null. */
export function minutesOf(text: string): number | null {
  const m = /^(\d{1,2}):(\d{2})$/.exec(text.trim());
  if (!m) return null;
  const h = Number(m[1]);
  const mm = Number(m[2]);
  return h < 24 && mm < 60 ? h * 60 + mm : null;
}

// ---------------------------------------------------------------- lines

/** A bare service or provider word as a person reads it: "sendblue" is "iMessage". */
const BARE_LINE: Readonly<Record<string, string>> = { imessage: "iMessage", sendblue: "iMessage", telegram: "Telegram", whatsapp: "WhatsApp", sms: "SMS", get email() { return t("assistant.line.email"); }, get mail() { return t("assistant.line.email"); } };

/**
 * A line's name as a person reads it: a bare service or provider word in its usual spelling ("imessage", "Sendblue"
 * read "iMessage"), any other name as it is, so two lines of one service ("iMessage (Sendblue)", "iMessage (Linq)")
 * never read the same. Memory's line filter keeps its own folding (`pill_proto::assistant::line_label`).
 */
export function lineLabel(line: string): string {
  const name = line.trim();
  return BARE_LINE[name.toLowerCase()] ?? name;
}

/**
 * A line's name among the lines there are (`names`): `lineLabel`, unless another of them reads the same (a bare
 * "iMessage" line beside a "Sendblue" one), when the line's own name is kept beside it, "iMessage (Sendblue)", so no two
 * rows, choices or toasts name two lines alike. A name that is its label already stays as it is, and a bare word reads
 * its usual spelling ("imessage" beside "Sendblue" reads "iMessage") unless another line is that word spelled otherwise.
 */
export function lineLabelAmong(line: string, names: readonly string[]): string {
  const name = line.trim();
  const label = lineLabel(name);
  if (label === name || !names.some((n) => n.trim() !== name && lineLabel(n) === label)) return label;
  // A bare word ("imessage" beside "Sendblue") reads its usual spelling, unless that spelling is another line's name too
  // ("imessage" beside "iMessage"), when it keeps its own: never "iMessage (imessage)".
  const lower = name.toLowerCase();
  if (label.toLowerCase() === lower) return names.some((n) => n.trim() !== name && n.trim().toLowerCase() === lower) ? name : label;
  // Never the name of another line there is ("iMessage (Sendblue)" beside a "Sendblue"): then the name alone.
  const both = `${label} (${name})`;
  return names.some((n) => n.trim() === both) ? name : both;
}

export type HandleKind = "phone_or_apple_id" | "phone" | "username" | "email" | "any";

/** The handle a line of a plugin pill.dev ships takes, by the plugin's id, whatever its line is called. */
const SHIPPED_PLUGIN_HANDLE: ReadonlyMap<string, HandleKind> = new Map<string, HandleKind>([
  ["dev.pill.sendblue", "phone_or_apple_id"],
  ["dev.pill.linq", "phone_or_apple_id"],
  ["dev.pill.photon", "phone_or_apple_id"],
  ["dev.pill.whatsapp", "phone"],
  ["dev.pill.telegram", "username"],
]);

/**
 * The kind of handle a line takes (`handle_kind_for`): by its plugin's id first when pill.dev ships that plugin (`kind`
 * holds the id among its words, as a channel's `kind` and `plugin` read together), else from the words of its kind and
 * name, any case.
 */
export function handleKindFor(kind: string, name: string): HandleKind {
  for (const id of kind.toLowerCase().split(/\s+/)) {
    const shipped = SHIPPED_PLUGIN_HANDLE.get(id);
    if (shipped) return shipped;
  }
  const w = `${kind} ${name}`.toLowerCase();
  if (w.includes("sendblue") || w.includes("linq") || w.includes("photon") || w.includes("imessage")) return "phone_or_apple_id";
  if (w.includes("whatsapp") || w.includes("sms")) return "phone";
  if (w.includes("telegram")) return "username";
  if (w.includes("email") || w.includes("mail")) return "email";
  return "any";
}

/** A channel's plugin words as `handleKindFor` reads them: its `kind` and its `plugin`. */
export function channelKind(c: { kind?: unknown; plugin?: unknown } | null | undefined): string {
  return [c?.kind, c?.plugin].filter((v): v is string => typeof v === "string" && v !== "").join(" ");
}

/** A channel's drawing, by the handle it takes: an envelope for email, a paper plane for Telegram, else a bubble. */
export function lineIcon(kind: string, name: string): string {
  const h = handleKindFor(kind, name);
  return h === "email" ? "i-mail" : h === "username" ? "i-send" : "i-bubble";
}

export const HANDLE_FIELD: Readonly<Record<HandleKind, { label: string; placeholder: string; type: string; inputmode: string; autocomplete: string }>> = {
  phone_or_apple_id: { get label() { return t("assistant.handle.apple"); }, get placeholder() { return t("assistant.handle.appleHint"); }, type: "text", inputmode: "text", autocomplete: "off" },
  phone: { get label() { return t("assistant.handle.phone"); }, placeholder: "+1 202 555 0100", type: "tel", inputmode: "tel", autocomplete: "tel" },
  username: { get label() { return t("assistant.handle.telegram"); }, placeholder: "@username", type: "text", inputmode: "text", autocomplete: "off" },
  email: { get label() { return t("assistant.handle.email"); }, placeholder: "name@domain.com", type: "email", inputmode: "email", autocomplete: "email" },
  any: { get label() { return t("assistant.handle.any"); }, placeholder: "", type: "text", inputmode: "text", autocomplete: "off" },
};

export function normalPhone(text: string): string | null {
  const d = text.replace(/[\s\-().]/g, "");
  const rest = d.startsWith("+") ? d.slice(1) : null;
  return rest !== null && rest.length >= 8 && rest.length <= 15 && /^\d+$/.test(rest) ? `+${rest}` : null;
}
export function normalEmail(text: string): string | null {
  const t = text.trim().toLowerCase();
  const at = t.indexOf("@");
  if (at <= 0 || t.indexOf("@", at + 1) !== -1 || /\s/.test(t)) return null;
  const domain = t.slice(at + 1);
  return domain.includes(".") && !domain.startsWith(".") && !domain.endsWith(".") ? t : null;
}
export function normalUsername(text: string): string | null {
  const t = text.trim();
  if (!t.startsWith("@")) return null;
  const name = t.slice(1);
  return name.length >= 5 && name.length <= 32 && /^[A-Za-z0-9_]+$/.test(name) ? `@${name.toLowerCase()}` : null;
}

/** A handle checked against what its line takes, made canonical; null when it is not one. */
export function normalHandle(kind: HandleKind, text: string): { kind: string; address: string } | null {
  const phone = () => {
    const p = normalPhone(text);
    return p ? { kind: "phone", address: p } : null;
  };
  const email = () => {
    const e = normalEmail(text);
    return e ? { kind: "email", address: e } : null;
  };
  if (kind === "phone_or_apple_id") return phone() ?? email();
  if (kind === "phone") return phone();
  if (kind === "email") return email();
  if (kind === "username") {
    const u = normalUsername(text.trim().startsWith("@") ? text : `@${text.trim()}`);
    return u ? { kind: "username", address: u } : null;
  }
  const t = text.trim();
  return t ? (phone() ?? email() ?? { kind: "handle", address: t }) : null;
}

/** Why a handle is refused, in the line's words. */
export function handleRefusal(kind: HandleKind): string {
  return {
    phone_or_apple_id: t("assistant.handle.needApple"),
    phone: t("assistant.handle.needPhone"),
    username: t("assistant.handle.needTelegram"),
    email: t("assistant.handle.needEmail"),
    any: t("assistant.handle.need"),
  }[kind];
}

// --------------------------------------------------------- where it runs

export type TargetClass = "sandbox" | "vm" | "node";
export interface Target {
  /** The `RunsAt` string sent: never shown. */
  value: string;
  cls: TargetClass;
  name: string;
  sub: string;
  icon: string;
  /** Its name in a sentence: `Home Server, Isolated VM`. */
  full: string;
}
export interface TargetGroup {
  cls: TargetClass;
  name: string;
  items: Target[];
}

/** Whether a node offers an isolated VM beside its host: its Isolated VM report (`microvm`), or what it says it carries (`carries.isolation`). */
export function nodeHasVm(n: Bag): boolean {
  if ((n.microvm as Bag | null | undefined)?.available === true) return true;
  const iso = ((n.carries as Bag | undefined)?.isolation ?? []) as unknown;
  return Array.isArray(iso) && iso.includes("vm");
}

/** The integrated providers whose sandboxes run a contact's thread (crates/proto/src/places.rs `integrated_capabilities`,
 * those with `endpoint` and `isolated`). */
const INTEGRATED_ISOLATED: ReadonlySet<string> = new Set(["boat.dev", "instabox.sh", "daytona.io", "e2b.dev"]);

/**
 * Whether a sandbox provider runs a contact's thread, as the hub decides it (`targets_in`, reduce/assistant.rs): in a
 * sandbox of its own with none of the account's environment (`supports_isolated_threads`), or at a place of its own from
 * before. Never one that only runs jobs.
 */
function providerTakesContacts(p: Bag, places: readonly Bag[]): boolean {
  const caps = p.capabilities as Bag | null | undefined;
  if (s(p.kind) === "integrated" ? INTEGRATED_ISOLATED.has(s(p.plugin)) : caps?.endpoint === true && caps.isolated === true) return true;
  return places.some((x) => s(x.provider) === s(p.id) && s(x.kind) !== "hub" && s(x.state) === "on");
}

/**
 * Every target Places offers, in its three classes: sandbox providers that run threads, isolated VMs on machines that report one, and
 * machines direct ("Machines (direct)", as the hub's `TargetKind::group_name`). A class with nothing in it is left out.
 * The hub's own machine (`localNode`) named by its container reads "Pill hub", as Places says it (`machineLabel`).
 */
export function targetGroups(providers: readonly Bag[], nodes: readonly Bag[], localNode?: string | null, places: readonly Bag[] = []): TargetGroup[] {
  // Machines only, as `isMachine` (@pill/sync) reads them: not revoked, not a provider's sandbox, not an Agent-Managed
  // server (those are a project's own, never a place to pick).
  const live = nodes.filter((n) => !n.revoked && !s(n.sandbox) && !n.agent_managed && s(n.id));
  const named = (n: Bag) => machineLabel(s(n.name), !!localNode && s(n.id) === localNode);
  const groups: TargetGroup[] = [
    {
      cls: "sandbox",
      name: t("assistant.target.sandboxes"),
      items: providers
        .filter((p) => s(p.id) && providerTakesContacts(p, places))
        .map((p) => ({ value: `sandbox:${s(p.id)}`, cls: "sandbox" as const, name: s(p.name) || t("assistant.target.sandbox"), sub: s(p.kind) === "custom" ? t("assistant.target.custom") : t("assistant.target.provider"), icon: s(p.kind) === "custom" ? "i-plug" : "i-layers", full: s(p.name) || t("assistant.target.sandbox") })),
    },
    {
      cls: "vm",
      name: t("assistant.target.vms"),
      items: live.filter(nodeHasVm).map((n) => ({ value: `vm:${s(n.id)}`, cls: "vm" as const, name: named(n), sub: t("assistant.target.vm"), icon: "i-box", full: t("assistant.target.vmOn", { name: named(n) }) })),
    },
    {
      cls: "node",
      name: t("assistant.target.machines"),
      items: live.map((n) => ({ value: `node:${s(n.id)}`, cls: "node" as const, name: named(n), sub: t("assistant.target.direct"), icon: /mac|book|laptop/i.test(s(n.name) + s(n.os)) ? "i-laptop" : "i-server", full: named(n) })),
    },
  ];
  return groups.filter((g) => g.items.length > 0);
}

/** The safest target: a sandbox provider, else an isolated VM (this machine's first). None: the owner must choose. */
export function defaultTarget(groups: readonly TargetGroup[], localNode?: string | null): string | null {
  const sandbox = groups.find((g) => g.cls === "sandbox")?.items[0];
  if (sandbox) return sandbox.value;
  const vms = groups.find((g) => g.cls === "vm")?.items ?? [];
  const local = localNode ? vms.find((v) => v.value === `vm:${localNode}`) : undefined;
  return (local ?? vms[0])?.value ?? null;
}

/**
 * A `RunsAt` in words, from the targets, places and nodes known; empty when it names nothing known (never the raw id).
 * `nodes`: a target set before on a node Places no longer offers (a provider's sandbox, an Agent-Managed server) is
 * still said by that node's name while the node stands; a revoked or unknown one has no words. The hub's own machine
 * (`localNode`), or a place on it, named by its container reads "Pill hub" (`machineLabel`, `placeLabel`).
 */
export function targetWords(value: string | null | undefined, groups: readonly TargetGroup[], places: readonly Bag[] = [], nodes: readonly Bag[] = [], localNode?: string | null): string {
  if (!value) return "";
  for (const g of groups) for (const t of g.items) if (t.value === value) return t.full;
  if (value.startsWith("place:")) return placeLabel(places.find((x) => s(x.id) === value.slice(6)), nodes, localNode);
  const on = /^(node|vm):(.+)$/.exec(value);
  if (on) {
    const n = nodes.find((x) => s(x.id) === on[2]);
    const name = n && !n.revoked ? machineLabel(s(n.name), !!localNode && s(n.id) === localNode) : "";
    if (name) return on[1] === "vm" ? t("assistant.target.vmOn", { name }) : name;
  }
  return "";
}

/**
 * Whether where someone was to run is no longer there: its sandbox provider, machine or place removed since. Told as the
 * hub tells it (`target_gone`, reduce/assistant.rs), which lets no one in there: a place on a removed machine is gone
 * too, as is one on a server only its own project's threads run on. One only switched off is not, nor an Isolated VM its
 * machine cannot run for now.
 */
export function targetGone(value: string | null | undefined, groups: readonly TargetGroup[], places: readonly Bag[] = [], nodes: readonly Bag[] = []): boolean {
  if (!value || groups.some((g) => g.items.some((t) => t.value === value))) return false;
  const [cls, id] = [value.slice(0, value.indexOf(":")), value.slice(value.indexOf(":") + 1)];
  const node = (key: string) => nodes.find((n) => s(n.id) === key && !n.revoked && !n.agent_managed);
  if (cls === "place") {
    const p = places.find((x) => s(x.id) === id);
    return !p || s(p.kind) === "hub" || (!!s(p.node) && !node(s(p.node)));
  }
  return !((cls === "node" || cls === "vm") && node(id));
}

/**
 * A saved `RunsAt` the targets no longer offer, as a select's kept option: its place's or node's name where known, else
 * "No longer available". Undefined for nothing saved or one still offered.
 */
export function missingTarget(value: string | null | undefined, groups: readonly TargetGroup[], places: readonly Bag[] = [], nodes: readonly Bag[] = [], localNode?: string | null): { value: string; name: string } | undefined {
  if (!value || groups.some((g) => g.items.some((t) => t.value === value))) return undefined;
  return { value, name: targetWords(value, groups, places, nodes, localNode) || t("assistant.where.lost") };
}

// ---------------------------------------------------------------- dates

const DAY = 86_400_000;
const WEEKDAYS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const startOfDay = (at: number) => {
  const d = new Date(at);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
};
const hhmm = (at: number) => {
  const d = new Date(at);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
};
/** The time of day: `09:41`. */
export const clockOf = (at: number): string => hhmm(at);
/** A day as a list shows it: `09:41` today, `Yesterday`, `Mon` this week, else `3 Oct`. */
export function when(at: number | null | undefined, now = Date.now()): string {
  if (!at) return "";
  const days = Math.round((startOfDay(now) - startOfDay(at)) / DAY);
  if (days <= 0) return hhmm(at);
  if (days === 1) return t("chat.yesterday");
  if (days < 7) return weekday(at);
  return dayMonth(at);
}
/** `Mon`, in Chinese `周一`. */
function weekday(at: number): string {
  const day = new Date(at).getDay();
  return timeWords(localeNow())?.("weekdays").split(" ")[day] ?? WEEKDAYS[day]!;
}
/** `3 Oct`, in Chinese `10月3日`. */
export function dayMonth(at: number): string {
  const d = new Date(at);
  const say = timeWords(localeNow());
  if (say) return dayWords(say, d, false);
  return `${d.getDate()} ${MONTHS[d.getMonth()]}`;
}
/** A day heading in a thread: `Today`, `Yesterday`, `Mon`, `3 Oct`. */
export function dayHeading(at: number, now = Date.now()): string {
  const days = Math.round((startOfDay(now) - startOfDay(at)) / DAY);
  return days <= 0 ? t("chat.today") : days === 1 ? t("chat.yesterday") : days < 7 ? weekday(at) : dayMonth(at);
}
/** A change's time: `09:12`, `Yesterday 22:40`, `3 Oct 22:40`. */
export function stamp(at: number, now = Date.now()): string {
  const w = when(at, now);
  return w.includes(":") ? w : `${w} ${hhmm(at)}`;
}
/** What is left before an expiry: `6 d left`, `5 h left`; `No expiry` with none. */
export function left(expires: number | null | undefined, now = Date.now()): string {
  if (!expires) return t("chat.link.noExpiry");
  const ms = expires - now;
  if (ms <= 0) return t("chat.link.expired");
  if (ms < 3_600_000) return t("assistant.left.min", { n: Math.max(1, Math.round(ms / 60_000)) });
  if (ms < DAY) return t("assistant.left.hours", { n: Math.round(ms / 3_600_000) });
  return t("assistant.left.days", { n: Math.round(ms / DAY) });
}
export const EXPIRY_OPTIONS = (): ReadonlyArray<readonly [string, string, number | null]> => [
  ["48h", t("assistant.expiry.h48"), 2 * DAY],
  ["7d", t("assistant.expiry.d7"), 7 * DAY],
  ["none", t("chat.link.noExpiry"), null],
];

const DAYS_FULL: Readonly<Record<string, string>> = { get mon() { return t("assistant.every.mon"); }, get tue() { return t("assistant.every.tue"); }, get wed() { return t("assistant.every.wed"); }, get thu() { return t("assistant.every.thu"); }, get fri() { return t("assistant.every.fri"); }, get sat() { return t("assistant.every.sat"); }, get sun() { return t("assistant.every.sun"); } };
/** A routine's schedule in words: `Daily 08:30`, `Fridays 10:00`, `Every 2 h`, `On new email`. */
export function scheduleWords(w: unknown): string {
  const x = (w && typeof w === "object" ? w : {}) as Bag;
  const kind = s(x.kind);
  if (kind === "every") {
    const ms = Number(x.interval ?? 0);
    if (ms >= DAY && ms % DAY === 0) return ms === DAY ? t("assistant.every.day") : t("assistant.every.days", { n: ms / DAY });
    if (ms >= 3_600_000) return t("assistant.every.hours", { n: Math.round(ms / 3_600_000) });
    return t("assistant.every.min", { n: Math.max(1, Math.round(ms / 60_000)) });
  }
  if (kind === "at") {
    const at = (x.at ?? {}) as Bag;
    const times = ((at.times as number[] | undefined) ?? []).map(hm);
    const days = ((at.days as string[] | undefined) ?? []).map((d) => DAYS_FULL[s(d).toLowerCase()] ?? s(d));
    return `${days.length ? joinList(days) : t("assistant.every.day")}${times.length ? ` ${joinList(times)}` : ""}`;
  }
  if (kind === "on") {
    // An event name is the record's (`email.received`): its words, never its dots.
    const words = s(x.event).replace(/[._:-]+/g, " ").trim().toLowerCase();
    return words ? t("assistant.every.on", { event: words }) : t("assistant.every.event");
  }
  return t("assistant.every.hand");
}

// ----------------------------------------------------------- the full thread

/** One message in a contact's full thread. `from`: `them`, `you` (the owner), `assistant`, or either side's agent. */
export interface ThreadMessage {
  seq: number;
  at: number;
  from: "them" | "you" | "assistant" | "their_agent" | "your_agent";
  name?: string;
  text: string;
  /** The thread it was said in: a message's `seq` counts within its own thread only. */
  thread?: string;
  /** The channel it was said on, by its name: none where that is not known (a message from before it was kept). */
  via?: string;
  /** Files it carried, by name. */
  files?: string[];
  /** Who sent it on its channel: in a group, which of its people (resolved to a name when it is drawn). */
  via_from?: ChannelAddress;
  /** What the hub called who sent it when it came in: the name resolved live wins. */
  sender_name?: string;
}
export interface ThreadPage {
  messages: ThreadMessage[];
  more: boolean;
  /** The contact's threads, newest first, the current ones marked: left out where the answer names none. */
  threads?: ContactThread[];
  /** Where Earlier messages reads from, per thread that has more: its oldest piece's number. */
  cursors?: Record<string, number>;
  /** The newest piece read of each thread, said here or not: what tells a page read later from one that skips some. */
  newest?: Record<string, number>;
  /** What this read holds of each thread it read, whole: a message not in it there is gone. A thread not read has none. */
  covers?: Record<string, ThreadCover>;
}
/** From where on a read holds everything of a thread (0: from its start): its pieces by number, its sends by time. */
export interface ThreadCover {
  seq: number;
  /** Null where the read does not say. */
  sentAt: number | null;
}

/** One of a contact's threads with the Assistant, as its list shows it. */
export interface ContactThread {
  id: string;
  title: string;
  state: string;
  running: boolean;
  /** The channel it is on, by its name: none for the owner's own thread before it had a line. */
  line: string;
  /** Where it came from: `channel`, `member`, ... */
  origin: string;
  /** The project a channel's rule routed it into: it opens there. */
  project: string;
  created_rev: number;
  last_at: number;
  last_line: string;
  /**
   * Where the conversation goes on, as the hub routes the next message: the owner's assistant thread unless settled,
   * else on each line the newest unsettled conversation. None when all are settled.
   */
  current: boolean;
}

/**
 * The hub's list of a contact's threads, newest first, each once, with the hub's `current` mark. A routine's run is
 * the routine's, never one of these. An answer from a hub that marks none: the newest unsettled one.
 */
export function contactThreads(list: unknown): ContactThread[] {
  if (!Array.isArray(list)) return [];
  const seen = new Set<string>();
  const out: ContactThread[] = [];
  const marked = (list as Bag[]).some((t) => typeof t?.current === "boolean");
  for (const t of list as Bag[]) {
    const id = s(t.thread ?? t.id);
    if (!id || seen.has(id) || s(t.origin) === "routine") continue;
    seen.add(id);
    out.push({
      id,
      title: s(t.title),
      state: s(t.state),
      running: t.running === true,
      line: s(t.line),
      origin: s(t.origin),
      project: s(t.project),
      created_rev: num(t.created_rev),
      last_at: num(t.last_at),
      last_line: s(t.last_line),
      current: t.current === true,
    });
  }
  out.sort((a, b) => b.created_rev - a.created_rev);
  if (!marked) {
    const open = out.find((t) => t.state !== "archived");
    if (open) open.current = true;
  }
  return out;
}

const messageKey = (m: ThreadMessage) => `${m.thread ?? ""}:${m.seq}`;

/** Two reads' messages as one list: each once (by its thread and number), the first read's kept, in the order they were said. */
function mergedMessages(first: readonly ThreadMessage[], second: readonly ThreadMessage[]): ThreadMessage[] {
  const seen = new Set<string>();
  return [...first, ...second]
    .filter((m) => !seen.has(messageKey(m)) && !!seen.add(messageKey(m)))
    .sort((a, b) => a.at - b.at || (a.thread ?? "").localeCompare(b.thread ?? "") || a.seq - b.seq);
}

/**
 * Earlier messages added to a page: each message once (by its thread and number), in the order they were said. `asked`:
 * the cursors they were read from, where the page may have moved on meanwhile (`withLatest`, another press): a thread
 * whose cursor is no longer the one asked keeps its own, or none where it was read to its start: the page holds all
 * there is of that one, so what was read of it before then is left out. A thread no longer theirs (`page.threads`)
 * brings nothing back.
 */
export function withEarlier(page: ThreadPage, older: ThreadPage, asked?: Readonly<Record<string, number>>): ThreadPage {
  const listed = page.threads ? new Set(page.threads.map((t) => t.id)) : null;
  const theirs = (id: string | undefined) => !id || !listed || listed.has(id);
  const settled = (id: string | undefined) => !!id && !!asked && id in asked && !(id in (page.cursors ?? {}));
  const moved = asked ? Object.entries(page.cursors ?? {}).filter(([id, seq]) => asked[id] !== seq) : [];
  const read = Object.entries(older.cursors ?? {}).filter(([id]) => theirs(id) && (!asked || !(id in asked) || page.cursors?.[id] === asked[id]));
  const cursors = Object.fromEntries([...read, ...moved]);
  return {
    ...page,
    messages: mergedMessages(older.messages.filter((m) => theirs(threadOf(m)) && !settled(threadOf(m))), page.messages),
    more: older.cursors ? Object.keys(cursors).length > 0 : older.more || moved.length > 0,
    cursors,
  };
}

const SENT = ":sent";
/** The thread a message is of, its own or one of its sends. */
const threadOf = (m: ThreadMessage) => (m.thread?.endsWith(SENT) ? m.thread.slice(0, -SENT.length) : m.thread);

/** Whether a message read before is gone: from a thread no longer theirs, or from what `latest` holds whole without it. */
function goneFrom(m: ThreadMessage, latest: ThreadPage, listed: ReadonlySet<string> | null): boolean {
  const id = threadOf(m);
  if (!id) return false;
  if (listed && !listed.has(id)) return true;
  const cover = latest.covers?.[id];
  if (!cover) return false;
  return id !== m.thread ? cover.sentAt !== null && m.at >= cover.sentAt : m.seq >= cover.seq;
}

/**
 * A page with its threads' newest messages, just read, put in: every earlier one read in stays, each once (as just read),
 * in the order they were said, and the threads as they are now. One gone from what was just read (`covers`) goes, and so
 * do those of a thread no longer theirs. Earlier messages goes on from where each thread had got to, never again for one
 * read to its start; a thread new to the page starts at its own cursor, and so does one the new read does not reach back
 * into (`skippedThreads`): what came between is then still to be read, never skipped.
 */
export function withLatest(current: ThreadPage, latest: ThreadPage): ThreadPage {
  // One the same as before stays the very message it was, so its line is not drawn again.
  const held = new Map(current.messages.map((m) => [messageKey(m), m]));
  const fresh = latest.messages.map((m) => {
    const was = held.get(messageKey(m));
    return was && JSON.stringify(was) === JSON.stringify(m) ? was : m;
  });
  const listed = latest.cursors && latest.threads ? new Set(latest.threads.map((t) => t.id)) : null;
  // What was just read is put first, so the same message in both is kept as it is now, whatever `goneFrom` says of it.
  const messages = mergedMessages(fresh, current.messages.filter((m) => !goneFrom(m, latest, listed)));
  const threads = latest.threads ?? current.threads;
  // A flat list (no threads named) says no cursor: where it stands is as it was.
  if (!latest.cursors) return { ...current, messages, ...(threads ? { threads } : {}) };
  const known = new Set([...(current.threads ?? []).map((t) => t.id), ...Object.keys(current.cursors ?? {}), ...Object.keys(current.newest ?? {})]);
  const cursors: Record<string, number> = { ...current.cursors };
  const skipped = new Set(skippedThreads(current, latest));
  for (const [id, seq] of Object.entries(latest.cursors)) if (!known.has(id) || skipped.has(id)) cursors[id] = seq;
  const newest: Record<string, number> = { ...current.newest, ...latest.newest };
  // Read to its start just now: nothing earlier is left of it, nor anything it no longer holds.
  for (const [id, cover] of Object.entries(latest.covers ?? {})) {
    if (cover.seq > 0) continue;
    delete cursors[id];
    if (latest.newest?.[id] === undefined) delete newest[id];
  }
  if (listed) for (const held of [cursors, newest]) for (const id of Object.keys(held)) if (!listed.has(id)) delete held[id];
  return { ...current, messages, more: Object.keys(cursors).length > 0, cursors, newest, ...(threads ? { threads } : {}) };
}

/**
 * The threads `latest` does not reach back in to what `current` has of them, so that some of what came in between may be
 * in neither. It reaches back only where it holds a piece `current` has too: with one that begins at the very next, a
 * send made between the two is in neither. One begun since, not read to its start, is one: `current` has nothing of it.
 */
export function skippedThreads(current: ThreadPage, latest: ThreadPage): string[] {
  const { newest } = current;
  if (!newest) return [];
  return Object.entries(latest.cursors ?? {}).flatMap(([id, seq]) => (seq > (newest[id] ?? 0) ? [id] : []));
}

/** A read with nothing of these threads but how they are now (`threads`): put in a page, it leaves its place in them. */
function withoutThreads(page: ThreadPage, ids: readonly string[]): ThreadPage {
  const rest = <T>(of: Record<string, T> | undefined) => Object.fromEntries(Object.entries(of ?? {}).filter(([id]) => !ids.includes(id)));
  const cursors = rest(page.cursors);
  const messages = page.messages.filter((m) => !ids.includes(threadOf(m) ?? ""));
  return { ...page, messages, more: Object.keys(cursors).length > 0, cursors, newest: rest(page.newest), covers: rest(page.covers) };
}

/**
 * The newest of a chat's threads (`only`, or all: null), to put in the page `held` now: `LIVE_LIMIT` of each, and where
 * that skips some of what came in (a thread at work writes that many in a few seconds, and a read may fail or the line
 * drop for as long), `THREAD_LIMIT` of those threads instead, read once. The others are `put` in the page meanwhile, and
 * stay there if that read fails; the page's place in the skipped ones is as it was, so the next read finds them skipped
 * again. `held`: null once another chat is open.
 */
export async function latestUnskipped(o: { only: readonly string[] | null; read: (only: readonly string[] | null, limit: number) => Promise<ThreadPage>; held: () => ThreadPage | null; put: (page: ThreadPage) => void }): Promise<ThreadPage> {
  const latest = await o.read(o.only, LIVE_LIMIT);
  const held = o.held();
  const skipped = held ? skippedThreads(held, latest) : [];
  if (!skipped.length) return latest;
  o.put(withoutThreads(latest, skipped));
  return o.read(skipped, THREAD_LIMIT);
}

/**
 * A contact's threads as one value that moves when something may have been said in them: a message, a send, a turn, a
 * thread begun or settled. The ones the hub reads for `view` (`assistant::contact_threads`): with the person, their
 * conversations on a channel, those tagged for them and, for the owner, his own assistant thread (`own`), with the
 * helpers those began, whose sends are read as theirs; with their agent, its sessions alone. Never a routine's run. A
 * contact's own row (a member named) moves nothing here. A thread listed twice counts once.
 */
export function contactThreadStamp(threads: readonly Bag[], contact: string, view: "messages" | "agent", own?: string | null): string {
  return stampOf(contactThreadMoves(threads, contact, view, own));
}

/** One of the threads that move a contact's chat: its stamp, and the conversation the hub reads it in. */
export interface ThreadMove {
  id: string;
  stamp: string;
  /** Itself, or for one a conversation began, however far down, that conversation. Null where what began it is not held. */
  root: string | null;
}
/** Those threads as one value (`contactThreadStamp`). */
export const stampOf = (moves: readonly ThreadMove[]): string => moves.map((m) => m.stamp).join("\n");

/** `contactThreadStamp`, thread by thread, in the order of their ids. */
export function contactThreadMoves(threads: readonly Bag[], contact: string, view: "messages" | "agent", own?: string | null): ThreadMove[] {
  const agent = view === "agent";
  const rows = new Map<string, Bag>();
  for (const t of threads) if (s(t.id) && s((t.origin as Bag | undefined)?.kind) !== "routine") rows.set(s(t.id), t);
  const theirs = new Set<string>();
  const under = new Map<string, string[]>();
  const starterOf = (t: Bag) => s((t.parent as Bag | null | undefined)?.thread) || (s((t.origin as Bag | undefined)?.kind) === "thread" ? s((t.origin as Bag).thread) : "");
  for (const [id, t] of rows) {
    const origin = (t.origin ?? {}) as Bag;
    const tag = t.assistant as Bag | null | undefined;
    const mine = !agent && !!own && id === own;
    if (mine || (tag ? s(tag.contact_id) === contact && (tag.agent === true) === agent : !agent && s(origin.kind) === "channel" && s(origin.contact) === contact)) theirs.add(id);
    const starter = starterOf(t);
    if (starter && !mine && !t.project && tag?.agent !== true) under.set(starter, [...(under.get(starter) ?? []), id]);
  }
  // What they began, and those began in turn: each once, so a loop ends.
  if (!agent) for (const id of theirs) for (const kid of under.get(id) ?? []) theirs.add(kid);
  // The hub lists no thread that another began, tagged for them or not, but the owner's own: it is read in the one it
  // comes of. One whose way up is not held, or goes round, has none.
  const rootOf = (id: string): string | null => {
    const been = new Set<string>();
    for (let at = id; !been.has(at); ) {
      been.add(at);
      const t = rows.get(at);
      if (!t) return null;
      const starter = !agent && !!own && at === own ? "" : starterOf(t);
      if (!starter) return theirs.has(at) ? at : null;
      at = starter;
    }
    return null;
  };
  return [...theirs]
    .sort()
    .map((id) => {
      const t = rows.get(id)!;
      const running = s(t.state) === "running" || (!!t.turn && s(t.state) !== "queued");
      return { id, stamp: [id, num(t.rev), num(t.last_at), num(t.last_seq), s(t.state), running ? 1 : 0].join(":"), root: rootOf(id) };
    });
}

/**
 * The conversations to read again as a contact's threads moved from `was` to `now`; null for all of them: a thread came
 * or went, or one moved whose conversation is not known.
 */
export function movedRoots(was: readonly ThreadMove[], now: readonly ThreadMove[]): ReadonlySet<string> | null {
  const before = new Map(was.map((m) => [m.id, m.stamp]));
  if (before.size !== now.length || now.some((m) => !before.has(m.id))) return null;
  const roots = new Set<string>();
  for (const m of now) {
    if (before.get(m.id) === m.stamp) continue;
    if (m.root === null) return null;
    roots.add(m.root);
  }
  return roots;
}

/** How many pieces of each thread are read as a chat opens, and for Earlier messages; and as it is read again while open. */
export const THREAD_LIMIT = 200;
export const LIVE_LIMIT = 50;
/** How long (ms) after one of a contact's threads moves their chat is read again: what comes together is read once. */
export const LIVE_MS = 250;
/** How long (ms) after each failed read in a row the chat is read again; after the last, only a move or the line back reads. */
export const LIVE_RETRY_MS: readonly number[] = [1_000, 2_000, 4_000, 8_000];

/** When a contact's open chat is read (`liveReads`). */
export interface LiveReads {
  /** Another chat: read at once. What was under way for the one before is dropped. */
  open(): void;
  /** Its threads moved: read again, `LIVE_MS` on, these conversations (`movedRoots`), or all of them (null). */
  moved(roots: ReadonlySet<string> | null): void;
  /** The line is open again: read again where the last read failed. */
  lineBack(): void;
  /** Which opening this is: what was asked in an earlier one is dropped. */
  opening(): number;
  close(): void;
}

/**
 * Reads a contact's open chat: as it opens, and again as its threads move. One read at a time, the next `LIVE_MS` after a
 * move: a thread at work moves about once a second, and a slow read is never dropped for the next one. What moves
 * meanwhile is added up. A read that failed is asked again of every thread, a few times ever further apart
 * (`LIVE_RETRY_MS`) and never while the line is down (`online`), then as the line comes back.
 */
export function liveReads<P>(o: { read: (only: readonly string[] | null) => Promise<P>; took: (page: P) => void; failed: (e: unknown) => void; online: () => boolean }): LiveReads {
  let opening = 0;
  let reading = false;
  // What the next read is for: these conversations, or all of them (null).
  let due: Set<string> | null = null;
  let moved = false;
  let owed = false;
  let tries = 0;
  let soon: ReturnType<typeof setTimeout> | undefined;
  let again: ReturnType<typeof setTimeout> | undefined;
  const still = () => {
    clearTimeout(soon);
    clearTimeout(again);
    soon = again = undefined;
  };
  const readSoon = () => {
    if (reading || soon !== undefined) return;
    still();
    soon = setTimeout(readNow, LIVE_MS);
  };
  const retry = () => {
    const wait = LIVE_RETRY_MS[tries];
    if (wait === undefined || !o.online()) return;
    tries++;
    again = setTimeout(() => {
      again = undefined;
      // The line went meanwhile: read as it comes back (`lineBack`).
      if (o.online()) readNow();
    }, wait);
  };
  const readNow = () => {
    still();
    const mine = opening;
    const only = due && [...due];
    due = new Set();
    moved = false;
    reading = true;
    o.read(only)
      .then(
        (page) => {
          if (mine !== opening) return;
          owed = false;
          tries = 0;
          o.took(page);
        },
        (e: unknown) => {
          if (mine !== opening) return;
          owed = true;
          due = null;
          o.failed(e);
        },
      )
      .finally(() => {
        if (mine !== opening) return;
        reading = false;
        if (moved) readSoon();
        else if (owed) retry();
      });
  };
  const close = () => {
    opening++;
    still();
    reading = moved = owed = false;
    tries = 0;
    due = null;
  };
  return {
    open() {
      close();
      readNow();
    },
    moved(roots) {
      if (roots === null) due = null;
      else if (due) for (const id of roots) due.add(id);
      moved = true;
      // Something new to read: it has its own tries.
      tries = 0;
      readSoon();
    },
    lineBack() {
      if (!owed) return;
      tries = 0;
      readSoon();
    },
    opening: () => opening,
    close,
  };
}

const FROM: readonly string[] = ["them", "you", "assistant", "their_agent", "your_agent"];
const num = (v: unknown) => (typeof v === "number" ? v : Number(v ?? 0) || 0);

/** Whose chat a page is: the person, by contact id, and whether they are the owner. */
export interface ChatWho {
  contact: string;
  owner: boolean;
}

/**
 * A transcript piece as a message the person sent on a channel, for the chat: never one typed in the app, never the
 * member steering anyone else's thread. One kept before where it came from was said stays (no `via`, not `in_app`).
 */
function saidOnChannel(p: Bag, who: ChatWho): ThreadMessage | null {
  const e = (p.entry ?? null) as Bag | null;
  if (!e || e.kind !== "message" || e.in_app === true) return null;
  // Its words, and the names of its files (those its entry keeps, then any its words still name): never the hub's
  // descriptors of them.
  const { words: text, files } = wordsAndFiles(e.files, s(e.text));
  if (!text && !files.length) return null;
  const from = (e.from ?? {}) as Bag;
  const by = s(from.kind);
  const via = s(e.via);
  if (who.owner) {
    if (by !== "member") return null;
  } else if (by === "member") return null;
  else if (by === "contact" ? !!who.contact && s(from.contact) !== who.contact : !via) return null;
  return { seq: num(p.seq), at: num(p.at), from: who.owner ? "you" : "them", text, ...(via ? { via } : {}), ...(files.length ? { files } : {}), ...senderOf(e) };
}

/** A `channel.send` the thread made, as the assistant's message in the chat: only one to this person, with something in it. */
function sentMessage(x: Bag, who: ChatWho): ThreadMessage | null {
  const messages = Array.isArray(x.messages) ? (x.messages as unknown[]).map(s).filter(Boolean) : [];
  const files = Array.isArray(x.attachments) ? (x.attachments as unknown[]).map(s).filter(Boolean).map((f) => (f === "Attachment" ? t("assistant.sentFile") : f)) : [];
  if (!messages.length && !files.length) return null;
  const contact = s(x.contact);
  const theirs = who.owner ? x.member === true || !contact || contact === who.contact : !!contact && contact === who.contact;
  if (!theirs) return null;
  const via = s(x.channel);
  return { seq: num(x.seq), at: num(x.at), from: "assistant", text: messages.join("\n"), ...(via ? { via } : {}), ...(files.length ? { files } : {}) };
}

/** A transcript piece (`EntryFrame`) as a message: a contact's or the owner's message, or the assistant's words. */
function pieceMessage(p: Bag, agent: boolean): ThreadMessage | null {
  const e = (p.entry ?? null) as Bag | null;
  if (!e) return null;
  // A message of files alone (a line's photo) is said by its files' names, never dropped.
  const files = e.kind === "message" && Array.isArray(e.files) ? (e.files as Bag[]).map((f) => s(f?.name).trim()).filter(Boolean) : [];
  const text = s(e.text) || joinList(files);
  if (!text) return null;
  const at = num(p.at);
  const seq = num(p.seq);
  if (e.kind === "text") return { seq, at, from: agent ? "your_agent" : "assistant", text };
  if (e.kind === "message") {
    const by = s((e.from as Bag | undefined)?.kind);
    if (by === "member") return { seq, at, from: "you", text };
    return { seq, at, from: agent ? "their_agent" : "them", text, ...(agent ? {} : senderOf(e)) };
  }
  return null;
}

/**
 * What an answer holds whole of a thread it read (`has`: it has older pieces still, `oldest` its first here). Its sends
 * come from the time it says on (`sent_from`; a hub from before that, its first piece's), or every one of them where
 * there are no older pieces.
 */
function coverOf(t: Bag, pieces: readonly Bag[], has: boolean, oldest: unknown): ThreadCover | null {
  const sent = Array.isArray(t.sent);
  if (!has) return { seq: 0, sentAt: sent ? 0 : null };
  if (oldest === undefined || oldest === null) return null;
  const at = typeof t.sent_from === "number" ? t.sent_from : pieces[0]?.at;
  return { seq: num(oldest), sentAt: sent && typeof at === "number" ? at : null };
}

/**
 * The hub's `assistant.contact.thread` answer as one page, newest last. The hub gives each of the contact's threads
 * with its transcript `pieces`; a flat `messages` list (as the stand-in gives) is read as it is. `only`: the threads it
 * was asked to read, where not all. It lists the others too, with no pieces (and, from an older hub, every send they
 * ever made): of those only how they are now (`threads`) is taken. None of those asked for still there: that alone.
 */
export function threadFromAnswer(got: unknown, view: "messages" | "agent", limit = THREAD_LIMIT, who?: ChatWho, only?: readonly string[]): ThreadPage {
  const g = (got && typeof got === "object" ? got : {}) as Bag;
  const agent = view === "agent";
  // The chat: what was said on a channel, both ways, where the hub gives what each thread sent. Never the thread's
  // own words, steps or a message typed in the app: those are the full thread's.
  const chat = !agent && Array.isArray(g.threads) && (g.threads as Bag[]).some((t) => Array.isArray(t?.sent));
  if (chat) {
    const person: ChatWho = who ?? { contact: s(g.contact), owner: false };
    const out: ThreadMessage[] = [];
    let more = false;
    const cursors: Record<string, number> = {};
    const newest: Record<string, number> = {};
    const covers: Record<string, ThreadCover> = {};
    for (const t of g.threads as Bag[]) {
      if (s(t.origin) === "routine") continue;
      const id = s(t.thread ?? t.id);
      if (only && !only.includes(id)) continue;
      const pieces = Array.isArray(t.pieces) ? (t.pieces as Bag[]) : [];
      const has = typeof t.more === "boolean" ? t.more : pieces.length >= limit;
      const oldest = t.oldest_seq ?? pieces[0]?.seq;
      if (has && id && oldest !== undefined && oldest !== null) {
        more = true;
        cursors[id] = num(oldest);
      }
      if (id && pieces.length) newest[id] = num(pieces[pieces.length - 1]!.seq);
      const cover = id ? coverOf(t, pieces, has, oldest) : null;
      if (cover) covers[id] = cover;
      for (const p of pieces) {
        const m = saidOnChannel(p, person);
        if (m) out.push(id ? { ...m, thread: id } : m);
      }
      // A send is an event, numbered apart from the transcript's pieces: kept apart by its own key.
      for (const x of Array.isArray(t.sent) ? (t.sent as Bag[]) : []) {
        const m = sentMessage(x, person);
        if (m) out.push({ ...m, thread: `${id}${SENT}` });
      }
    }
    out.sort((a, b) => a.at - b.at || (a.thread ?? "").localeCompare(b.thread ?? "") || a.seq - b.seq);
    return { messages: out, more, threads: contactThreads(g.threads), cursors, newest, covers };
  }
  if (Array.isArray(g.threads)) {
    const out: ThreadMessage[] = [];
    let more = false;
    const cursors: Record<string, number> = {};
    const newest: Record<string, number> = {};
    const covers: Record<string, ThreadCover> = {};
    for (const t of g.threads as Bag[]) {
      if (s(t.origin) === "routine") continue;
      const id = s(t.thread ?? t.id);
      if (only && !only.includes(id)) continue;
      const pieces = Array.isArray(t.pieces) ? (t.pieces as Bag[]) : [];
      const has = typeof t.more === "boolean" ? t.more : pieces.length >= limit;
      const oldest = t.oldest_seq ?? pieces[0]?.seq;
      if (has && id && oldest !== undefined && oldest !== null) {
        more = true;
        cursors[id] = num(oldest);
      }
      if (id && pieces.length) newest[id] = num(pieces[pieces.length - 1]!.seq);
      const cover = id ? coverOf(t, pieces, has, oldest) : null;
      if (cover) covers[id] = cover;
      for (const p of pieces) {
        const m = pieceMessage(p, agent);
        if (m) out.push(id ? { ...m, thread: id } : m);
      }
    }
    out.sort((a, b) => a.at - b.at || (a.thread ?? "").localeCompare(b.thread ?? "") || a.seq - b.seq);
    return { messages: out, more, threads: contactThreads(g.threads), cursors, newest, covers };
  }
  const list = (Array.isArray(g.messages) ? g.messages : Array.isArray(g.pieces) ? g.pieces : []) as Bag[];
  const messages = list
    .map((m, i): ThreadMessage | null => {
      if (m.entry) return pieceMessage(m, agent);
      const raw = s(m.from ?? m.who);
      const from = (FROM.includes(raw) ? raw : raw === "owner" || raw === "member" ? "you" : raw === "agent" ? "assistant" : "them") as ThreadMessage["from"];
      const name = s(m.name);
      const text = s(m.text);
      // A stand-in's message says who sent it as a transcript's does.
      const sender = senderOf({ ...m, kind: "message" });
      return text ? { seq: num(m.seq ?? i), at: num(m.at), from, ...(name ? { name } : {}), text, ...sender } : null;
    })
    .filter((m): m is ThreadMessage => !!m);
  return { messages, more: !!g.more };
}
