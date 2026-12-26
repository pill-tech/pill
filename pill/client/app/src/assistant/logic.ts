// The Assistant's words and rules, with nothing of Solid in them: access
// presets, memory, debounce, line handles, where it runs (from Places), the
// dates it writes, and the hygiene the screen keeps. The crate it mirrors is
// `pill_proto::assistant`; the tests load this file with the pure modules it
// imports, nothing of a page.

import { wordsAndFiles } from "../chat/files";
import { isGroup, membersOfRow, sameHandle, senderOf } from "../chat/group";
import type { ChannelAddress } from "../chat/group";
import { machineLabel, placeLabel } from "../settings/placesWords";
import { LOST_TARGET } from "../thread/lostTarget";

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
  owner: "Owner",
  trusted: "Trusted",
  read_only: "Read only",
  custom: "Fine-tuned",
  blocked: "Blocked",
};
export const TIER_ICON: Readonly<Record<Tier, string>> = {
  owner: "i-key",
  trusted: "i-bolt",
  read_only: "i-bubble",
  custom: "i-gear",
  blocked: "i-x",
};

/** The three cards, in order. Read-only and Trusted say what they allow; Fine-tune opens its own list. */
export const ACCESS_CHOICES: ReadonlyArray<{ tier: Choice; name: string; icon: string; can?: string[]; cant?: string[]; lead?: string }> = [
  { tier: "read_only", name: "Read only", icon: "i-bubble", can: ["Chats and answers", "Public lookups"], cant: ["No tools, no memory"] },
  { tier: "trusted", name: "Trusted", icon: "i-bolt", can: ["Everything in Read only", "Runs tools and tasks where it runs", "Reads and stores past sessions", "Agent-to-agent communication"] },
  { tier: "custom", name: "Fine-tune", icon: "i-gear", lead: "Choose each capability yourself" },
];

export const MEMORY_OPTIONS: ReadonlyArray<readonly [Memory, string]> = [
  ["off", "Off"],
  ["read", "Read past memory"],
  ["store", "Store sessions"],
  ["read_store", "Read and store"],
];

/** The contact wiki choices under Fine-tune, in the owner's words. */
export const WIKI_MODE_OPTIONS: ReadonlyArray<readonly [ContactWikiMode, string]> = [
  ["off", "Off"],
  ["own", "Own wiki"],
  ["all_read_own_write", "Read trusted, edit own"],
  ["all_read_write", "Read & edit trusted"],
];

/** The hive mind choices under Fine-tune, as the hub labels them (`AssistantHiveMindMode::label`). */
export const HIVE_MIND_OPTIONS: ReadonlyArray<readonly [HiveMind, string]> = [
  ["off", "Off"],
  ["with_owner", "With you"],
  ["trusted_circle", "Trusted circle"],
];

export type CapKey = keyof Caps;
/** What one capability is set to: on or off, a memory, a contact wiki or a hive mind choice. */
export type CapValue = boolean | Memory | ContactWikiMode | HiveMind;
export const CAPS_META: ReadonlyArray<{ key: CapKey; name: string; sub?: string }> = [
  { key: "auto_reply", name: "Auto-reply" },
  { key: "public_lookups", name: "Public lookups", sub: "Web, places, general questions" },
  { key: "memory", name: "Memory", sub: "Sessions tagged by contact" },
  { key: "run_tools", name: "Run tools and tasks", sub: "Orders, bookings, calendar" },
  { key: "a2a_enabled", name: "Agent-to-agent communication", sub: "Spends and approvals go to your agent, which approves or asks you" },
  { key: "wiki", name: "Contact wiki", sub: "What it keeps about people" },
  { key: "hive_mind", name: "Hive mind", sub: "Whose live chats it continues" },
  { key: "private_from_contacts", name: "Keep private from other contacts", sub: "Chats, memory, wiki and notes stay between you and them" },
];
/** Under Keep private, while they still read others: what they still see. */
export const PRIVATE_STILL_SEES = "They still see what is shared with them";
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
export const hiveMindWords = (m: HiveMind): string => HIVE_MIND_OPTIONS.find(([k]) => k === m)?.[1] ?? "Off";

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
  return mode === "own" ? "Uses read-only members’ wikis (read-only)." : "Uses members’ wikis (read & write).";
}

/** A wiki's count as the contact's row says it: "No docs yet", "1 doc", "4 docs". */
export const docsWords = (n: number): string => (n <= 0 ? "No docs yet" : n === 1 ? "1 doc" : `${n} docs`);

/** The Wiki row's count: its live docs once the contact's pages are in; nothing before, never a flash of "No docs yet". */
export const docsLine = (d: { live: number; loaded: boolean }): string => (d.loaded ? docsWords(d.live) : "");

/**
 * What Remove says it does (Review 2, m4): a person's wiki goes with them, a group's people keep theirs. `docs`: how
 * many docs the person's wiki holds.
 */
export function removeWords(name: string, group: boolean, docs: number): string {
  if (group) return `Removes ${name} from your assistant.`;
  if (docs <= 0) return `Removes ${name} and permanently deletes their wiki.`;
  return `Removes ${name} and permanently deletes their ${docs === 1 ? "1 wiki doc" : `${docs} wiki docs`}.`;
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
  return tier === "trusted" ? "No longer private from other contacts" : "Chats still private from other contacts";
}

/** The switch's name on a contact's page: whether their conversation may share public pill.link cards. */
export const PUBLIC_CARDS_NAME = "Share public pill.link cards";
/** Under it, while it is on: the hub raises no ask for a card a contact's conversation shares. */
export const publicCardsNote = (group: boolean): string => (group ? "For anyone in the group, without asking you" : "Without asking you");
/** Whether a contact's conversation may share public cards (`Contact::may_share_public_cards`): on unless turned off. */
export const publicCardsOn = (contact: Bag | null | undefined): boolean => contact?.cards_public_links !== false;
/**
 * Whether a contact has that choice at all: only one whose conversation makes cards (the hub's `contact_may`: its access
 * replies and runs tools). Never the owner's page, a Read only contact's or a blocked one's.
 */
export const publicCardsOffered = (tier: Tier, caps: Caps): boolean => (tier === "trusted" || tier === "custom") && caps.auto_reply && caps.run_tools;
/** What turning it on or off sends (`contact.update`): that field alone. */
export const publicCardsArgs = (contact: string, on: boolean): { contact: string; cards_public_links: boolean } => ({ contact, cards_public_links: on });

/** How a press ended: kept, at the hub's revision (`rev`; none on the stand-in), or refused. */
export type PressEnd = { ok: true; rev?: number } | { ok: false; reason: string };
export interface PressSaver {
  /** What a contact's switch shows: the press on its way, else what its row says (`hub`, a row at `rev`). */
  shown(contact: string, hub: boolean, rev: number): boolean;
  /** `name`: the contact's, for a refusal that comes with another's page open. */
  press(contact: string, on: boolean, name: string): void;
  /** The hub changed, or was restored (`onHubSwitch`): its revisions are counted anew, so no row is waited for. */
  forget(): void;
}
/**
 * Presses of one switch, kept for each contact whatever page is open (PC-4b Review 1). A press shows at once, and until
 * the contact's row is at the revision the hub answered with: a row from before it, or from a press since overtaken, is
 * never drawn. Presses are sent one at a time, the last one made while another is out after it. A refusal goes back to
 * what the hub last had, and is said (`refused`) only when the press it refused is still the one shown. A press out
 * across a `forget` keeps its place, and marks nothing when it answers.
 */
export function pressSaver(send: (contact: string, on: boolean) => Promise<PressEnd>, refused: (name: string, reason: string) => void, changed: () => void = () => {}): PressSaver {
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
    while (h.want !== h.was) {
      const on = h.want;
      const was = session;
      const end = await send(contact, on).catch((e: unknown): PressEnd => ({ ok: false, reason: String(e) }));
      if (end.ok) {
        h.was = on;
        if (was === session) h.rev = end.rev ?? h.rev;
      } else {
        if (h.want === on) why = end.reason;
        h.want = h.was;
      }
    }
    h.out = false;
    changed();
    if (why !== null) refused(h.name, why);
  };
  return {
    shown: (contact, hub, rev) => {
      const h = held.get(contact);
      return h && (h.out || rev < h.rev) ? h.want : hub;
    },
    press: (contact, on, name) => {
      const had = held.get(contact);
      if (had?.out) had.want = on;
      else {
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
export const POLICY_MODES: ReadonlyArray<{ mode: UnknownMode; name: string; sub: string }> = [
  { mode: "notify_owner_line", name: "Text me to approve", sub: "Holds the message and texts you with reply options." },
  { mode: "hold_silent", name: "Hold in Requests", sub: "Waits here. No text to you." },
  { mode: "ignore", name: "Ignore", sub: "Dropped and logged." },
];
export const modeName = (m: unknown): string => POLICY_MODES.find((p) => p.mode === m)?.name ?? POLICY_MODES[0]!.name;

export const DEBOUNCE_OPTIONS: ReadonlyArray<readonly [string, string]> = [
  ["none", "None"],
  ["quiet1500", "1.5s"],
  ["typing2000", "2s, waits while typing"],
  ["quiet5000", "5s"],
];

/** Bundling windows a person picks from, in milliseconds. */
export const BUNDLE_OPTIONS: ReadonlyArray<readonly [number, string]> = [
  [0, "Off"],
  [5 * 60_000, "5 min"],
  [10 * 60_000, "10 min"],
  [30 * 60_000, "30 min"],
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
const BARE_LINE: Readonly<Record<string, string>> = { imessage: "iMessage", sendblue: "iMessage", telegram: "Telegram", whatsapp: "WhatsApp", sms: "SMS", email: "Email", mail: "Email" };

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
  phone_or_apple_id: { label: "Phone number or Apple ID", placeholder: "+1 202 555 0100 or Apple ID", type: "text", inputmode: "text", autocomplete: "off" },
  phone: { label: "Phone number", placeholder: "+1 202 555 0100", type: "tel", inputmode: "tel", autocomplete: "tel" },
  username: { label: "Telegram username", placeholder: "@username", type: "text", inputmode: "text", autocomplete: "off" },
  email: { label: "Email address", placeholder: "name@domain.com", type: "email", inputmode: "email", autocomplete: "email" },
  any: { label: "Handle", placeholder: "", type: "text", inputmode: "text", autocomplete: "off" },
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
    phone_or_apple_id: "Enter a phone number with its country code, or an Apple ID.",
    phone: "Enter a phone number with its country code.",
    username: "Enter a Telegram username, like @username.",
    email: "Enter an email address.",
    any: "Enter a handle.",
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

/**
 * Every target Places offers, in its three classes: sandbox providers, isolated VMs on machines that report one, and
 * machines direct ("Machines (direct)", as the hub's `TargetKind::group_name`). A class with nothing in it is left out.
 * The hub's own machine (`localNode`) named by its container reads "Pill hub", as Places says it (`machineLabel`).
 */
export function targetGroups(providers: readonly Bag[], nodes: readonly Bag[], localNode?: string | null): TargetGroup[] {
  // Machines only, as `isMachine` (@pill/sync) reads them: not revoked, not a provider's sandbox, not an Agent-Managed
  // server (those are a project's own, never a place to pick).
  const live = nodes.filter((n) => !n.revoked && !s(n.sandbox) && !n.agent_managed && s(n.id));
  const named = (n: Bag) => machineLabel(s(n.name), !!localNode && s(n.id) === localNode);
  const groups: TargetGroup[] = [
    {
      cls: "sandbox",
      name: "Sandbox providers",
      items: providers
        .filter((p) => s(p.id))
        .map((p) => ({ value: `sandbox:${s(p.id)}`, cls: "sandbox" as const, name: s(p.name) || "Sandbox", sub: s(p.kind) === "custom" ? "Custom plugin" : "Sandbox provider", icon: s(p.kind) === "custom" ? "i-plug" : "i-layers", full: s(p.name) || "Sandbox" })),
    },
    {
      cls: "vm",
      name: "Isolated VMs on machines",
      items: live.filter(nodeHasVm).map((n) => ({ value: `vm:${s(n.id)}`, cls: "vm" as const, name: named(n), sub: "Isolated VM", icon: "i-box", full: `${named(n)}, Isolated VM` })),
    },
    {
      cls: "node",
      name: "Machines (direct)",
      items: live.map((n) => ({ value: `node:${s(n.id)}`, cls: "node" as const, name: named(n), sub: "Direct on machine", icon: /mac|book|laptop/i.test(s(n.name) + s(n.os)) ? "i-laptop" : "i-server", full: named(n) })),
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
    if (name) return on[1] === "vm" ? `${name}, Isolated VM` : name;
  }
  return "";
}

/**
 * A saved `RunsAt` the targets no longer offer, as a select's kept option: its place's or node's name where known, else
 * {@link LOST_TARGET}. Undefined for nothing saved or one still offered.
 */
export function missingTarget(value: string | null | undefined, groups: readonly TargetGroup[], places: readonly Bag[] = [], nodes: readonly Bag[] = [], localNode?: string | null): { value: string; name: string } | undefined {
  if (!value || groups.some((g) => g.items.some((t) => t.value === value))) return undefined;
  return { value, name: targetWords(value, groups, places, nodes, localNode) || LOST_TARGET };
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
  if (days === 1) return "Yesterday";
  if (days < 7) return WEEKDAYS[new Date(at).getDay()]!;
  return dayMonth(at);
}
/** `3 Oct`. */
export function dayMonth(at: number): string {
  const d = new Date(at);
  return `${d.getDate()} ${MONTHS[d.getMonth()]}`;
}
/** A day heading in a thread: `Today`, `Yesterday`, `Mon`, `3 Oct`. */
export function dayHeading(at: number, now = Date.now()): string {
  const days = Math.round((startOfDay(now) - startOfDay(at)) / DAY);
  return days <= 0 ? "Today" : days === 1 ? "Yesterday" : days < 7 ? WEEKDAYS[new Date(at).getDay()]! : dayMonth(at);
}
/** A change's time: `09:12`, `Yesterday 22:40`, `3 Oct 22:40`. */
export function stamp(at: number, now = Date.now()): string {
  const w = when(at, now);
  return w.includes(":") ? w : `${w} ${hhmm(at)}`;
}
/** What is left before an expiry: `6 d left`, `5 h left`; `No expiry` with none. */
export function left(expires: number | null | undefined, now = Date.now()): string {
  if (!expires) return "No expiry";
  const ms = expires - now;
  if (ms <= 0) return "Expired";
  if (ms < 3_600_000) return `${Math.max(1, Math.round(ms / 60_000))} min left`;
  if (ms < DAY) return `${Math.round(ms / 3_600_000)} h left`;
  return `${Math.round(ms / DAY)} d left`;
}
export const EXPIRY_OPTIONS: ReadonlyArray<readonly [string, string, number | null]> = [
  ["48h", "48 hours", 2 * DAY],
  ["7d", "7 days", 7 * DAY],
  ["none", "No expiry", null],
];

const DAYS_FULL: Readonly<Record<string, string>> = { mon: "Mondays", tue: "Tuesdays", wed: "Wednesdays", thu: "Thursdays", fri: "Fridays", sat: "Saturdays", sun: "Sundays" };
/** A routine's schedule in words: `Daily 08:30`, `Fridays 10:00`, `Every 2 h`, `On new email`. */
export function scheduleWords(w: unknown): string {
  const x = (w && typeof w === "object" ? w : {}) as Bag;
  const kind = s(x.kind);
  if (kind === "every") {
    const ms = Number(x.interval ?? 0);
    if (ms >= DAY && ms % DAY === 0) return ms === DAY ? "Daily" : `Every ${ms / DAY} d`;
    if (ms >= 3_600_000) return `Every ${Math.round(ms / 3_600_000)} h`;
    return `Every ${Math.max(1, Math.round(ms / 60_000))} min`;
  }
  if (kind === "at") {
    const at = (x.at ?? {}) as Bag;
    const times = ((at.times as number[] | undefined) ?? []).map(hm).join(", ");
    const days = ((at.days as string[] | undefined) ?? []).map((d) => DAYS_FULL[s(d).toLowerCase()] ?? s(d));
    return `${days.length ? days.join(", ") : "Daily"}${times ? ` ${times}` : ""}`;
  }
  if (kind === "on") {
    // An event name is the record's (`email.received`): its words, never its dots.
    const words = s(x.event).replace(/[._:-]+/g, " ").trim().toLowerCase();
    return words ? `On ${words}` : "On an event";
  }
  return "By hand";
}

// -------------------------------------------------------------- hygiene

/** Words and marks the Assistant never shows (owner review, 2026-11-28). */
export const BANNED_COPY: readonly RegExp[] = [
  /Agent tools/i,
  /Who can run this/i,
  /Held message/i,
  /Not answered/i,
  /Texted you at/i,
  /Full control/i,
  /Can act for you/i,
  /Answers only/i,
  /Expected \(pre-approved/i,
  /Number on file/i,
  /All lines/i,
  // "All channels" is the spec's own word now (7.8, Approved's filter row): no longer banned.
];
/** An internal id (`ctc_…`), a place target string (`sandbox:…`) or a tool's dotted name. */
export const INTERNAL: readonly RegExp[] = [
  /\b(?:prj|out|itm|thg|ask|ntc|rul|rol|thr|wak|plc|job|pag|not|mem|ctc|dev|nod|rtn|run|con|res|hld|pbk|gac|prl|trn|rcl|bch|bpo|cmp|enr|sbx|prq|arq|apv|aud|aam|asb|att)_[0-9A-HJKMNP-TV-Z]{6,}/,
  /\b(?:sandbox|vm|node|place):[a-z]{3}_/,
  /\bassistant\.[a-z_]+/,
  /\b(?:recall|threads|places|sandboxes|hub)\.[a-z_]{3,}/,
];
/** A command's own name (`add_owner_line`), a backticked name, or a row reference (`contact/ctc_…`). */
export const RPC: readonly RegExp[] = [
  /`[^`\n]+`/,
  /\b(?:add_owner_line|remove_owner_line|set_tier|reply_once|dismiss_match|update_preapproval|revoke_preapproval|set_unknown|confirm_preapproval|runs_at|audit_id)\b/,
  /\bRowRef\b/,
  /\b[a-z_]+\/[a-z]{3}_[0-9A-HJKMNP-TV-Z]{6,}/,
];
/** What is wrong with text a person can read here; empty when nothing is. */
export function hygiene(text: string): string[] {
  const out: string[] = [];
  if (text.includes("·")) out.push("a mid-dot");
  if (text.includes("•")) out.push("a bullet");
  if (/&(?:middot|bull|#183|#8226);/.test(text)) out.push("an escaped mid-dot");
  for (const re of RPC) {
    const m = re.exec(text);
    if (m) out.push(`command name ${m[0]}`);
  }
  for (const re of BANNED_COPY) if (re.test(text)) out.push(`banned copy ${re}`);
  for (const re of INTERNAL) {
    const m = re.exec(text);
    if (m) out.push(`internal name ${m[0]}`);
  }
  return out;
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
 * whose cursor is no longer the one asked keeps its own.
 */
export function withEarlier(page: ThreadPage, older: ThreadPage, asked?: Readonly<Record<string, number>>): ThreadPage {
  const moved = asked ? Object.entries(page.cursors ?? {}).filter(([id, seq]) => asked[id] !== seq) : [];
  return {
    ...page,
    messages: mergedMessages(older.messages, page.messages),
    more: older.more || moved.length > 0,
    cursors: { ...older.cursors, ...Object.fromEntries(moved) },
  };
}

/**
 * A page with its threads' newest messages, just read, put in: every earlier one read in stays, each once (as just read),
 * in the order they were said, and the threads as they are now. Earlier messages goes on from where each thread had got
 * to, never again for one read to its start; a thread new to the page starts at its own cursor, and so does one the new
 * read does not reach back into (a device long asleep): what came between is then still to be read, never skipped.
 */
export function withLatest(current: ThreadPage, latest: ThreadPage): ThreadPage {
  // One the same as before stays the very message it was, so its line is not drawn again.
  const held = new Map(current.messages.map((m) => [messageKey(m), m]));
  const fresh = latest.messages.map((m) => {
    const was = held.get(messageKey(m));
    return was && JSON.stringify(was) === JSON.stringify(m) ? was : m;
  });
  const messages = mergedMessages(fresh, current.messages);
  const threads = latest.threads ?? current.threads;
  // A flat list (no threads named) says no cursor: where it stands is as it was.
  if (!latest.cursors) return { ...current, messages, ...(threads ? { threads } : {}) };
  const known = new Set([...(current.threads ?? []).map((t) => t.id), ...Object.keys(current.cursors ?? {}), ...Object.keys(current.newest ?? {})]);
  const cursors: Record<string, number> = { ...current.cursors };
  for (const [id, seq] of Object.entries(latest.cursors)) {
    const skips = !!current.newest && seq > (current.newest[id] ?? 0) + 1;
    if (!known.has(id) || skips) cursors[id] = seq;
  }
  return { ...current, messages, more: Object.keys(cursors).length > 0, cursors, newest: { ...current.newest, ...latest.newest }, ...(threads ? { threads } : {}) };
}

/**
 * A contact's threads as one value that moves when something may have been said in them: a message, a send, a turn, a
 * thread begun or settled. The ones the hub reads for `view` (`assistant::contact_threads`): with the person, their
 * conversations on a channel, those tagged for them and, for the owner, his own assistant thread (`own`), with the
 * helpers those began, whose sends are read as theirs; with their agent, its sessions alone. Never a routine's run. A
 * contact's own row (a member named) moves nothing here. A thread listed twice counts once.
 */
export function contactThreadStamp(threads: readonly Bag[], contact: string, view: "messages" | "agent", own?: string | null): string {
  const agent = view === "agent";
  const rows = new Map<string, Bag>();
  for (const t of threads) if (s(t.id) && s((t.origin as Bag | undefined)?.kind) !== "routine") rows.set(s(t.id), t);
  const theirs = new Set<string>();
  const under = new Map<string, string[]>();
  for (const [id, t] of rows) {
    const origin = (t.origin ?? {}) as Bag;
    const tag = t.assistant as Bag | null | undefined;
    const mine = !agent && !!own && id === own;
    if (mine || (tag ? s(tag.contact_id) === contact && (tag.agent === true) === agent : !agent && s(origin.kind) === "channel" && s(origin.contact) === contact)) theirs.add(id);
    const starter = s((t.parent as Bag | null | undefined)?.thread) || (s(origin.kind) === "thread" ? s(origin.thread) : "");
    if (starter && !mine && !t.project && tag?.agent !== true) under.set(starter, [...(under.get(starter) ?? []), id]);
  }
  // What they began, and those began in turn: each once, so a loop ends.
  if (!agent) for (const id of theirs) for (const kid of under.get(id) ?? []) theirs.add(kid);
  return [...theirs]
    .sort()
    .map((id) => {
      const t = rows.get(id)!;
      const running = s(t.state) === "running" || (!!t.turn && s(t.state) !== "queued");
      return [id, num(t.rev), num(t.last_at), num(t.last_seq), s(t.state), running ? 1 : 0].join(":");
    })
    .join("\n");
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
  const files = Array.isArray(x.attachments) ? (x.attachments as unknown[]).map(s).filter(Boolean).map((f) => (f === "Attachment" ? "Sent attachment" : f)) : [];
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
  const text = s(e.text) || files.join(", ");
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
 * The hub's `assistant.contact.thread` answer as one page, newest last. The hub gives each of the contact's threads
 * with its transcript `pieces`; a flat `messages` list (as the stand-in gives) is read as it is.
 */
export function threadFromAnswer(got: unknown, view: "messages" | "agent", limit = 200, who?: ChatWho): ThreadPage {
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
    for (const t of g.threads as Bag[]) {
      if (s(t.origin) === "routine") continue;
      const id = s(t.thread ?? t.id);
      const pieces = Array.isArray(t.pieces) ? (t.pieces as Bag[]) : [];
      const has = typeof t.more === "boolean" ? t.more : pieces.length >= limit;
      const oldest = t.oldest_seq ?? pieces[0]?.seq;
      if (has && id && oldest !== undefined && oldest !== null) {
        more = true;
        cursors[id] = num(oldest);
      }
      if (id && pieces.length) newest[id] = num(pieces[pieces.length - 1]!.seq);
      for (const p of pieces) {
        const m = saidOnChannel(p, person);
        if (m) out.push(id ? { ...m, thread: id } : m);
      }
      // A send is an event, numbered apart from the transcript's pieces: kept apart by its own key.
      for (const x of Array.isArray(t.sent) ? (t.sent as Bag[]) : []) {
        const m = sentMessage(x, person);
        if (m) out.push({ ...m, thread: `${id}:sent` });
      }
    }
    out.sort((a, b) => a.at - b.at || (a.thread ?? "").localeCompare(b.thread ?? "") || a.seq - b.seq);
    return { messages: out, more, threads: contactThreads(g.threads), cursors, newest };
  }
  if (Array.isArray(g.threads)) {
    const out: ThreadMessage[] = [];
    let more = false;
    const cursors: Record<string, number> = {};
    const newest: Record<string, number> = {};
    for (const t of g.threads as Bag[]) {
      if (s(t.origin) === "routine") continue;
      const id = s(t.thread ?? t.id);
      const pieces = Array.isArray(t.pieces) ? (t.pieces as Bag[]) : [];
      const has = typeof t.more === "boolean" ? t.more : pieces.length >= limit;
      const oldest = t.oldest_seq ?? pieces[0]?.seq;
      if (has && id && oldest !== undefined && oldest !== null) {
        more = true;
        cursors[id] = num(oldest);
      }
      if (id && pieces.length) newest[id] = num(pieces[pieces.length - 1]!.seq);
      for (const p of pieces) {
        const m = pieceMessage(p, agent);
        if (m) out.push(id ? { ...m, thread: id } : m);
      }
    }
    out.sort((a, b) => a.at - b.at || (a.thread ?? "").localeCompare(b.thread ?? "") || a.seq - b.seq);
    return { messages: out, more, threads: contactThreads(g.threads), cursors, newest };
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

// ---------------------------------------------------------- what a refusal says

/** Refusals the hub words for its own logs, in the owner's words. First match wins. */
const REFUSALS: ReadonlyArray<readonly [RegExp, string]> = [
  [/add_owner_line|never approved as a sender|never made the owner|added to you with|owner on every line/i, "You're added from your own channels, not approved as a sender."],
  [/is the owner's|owner's alone|members? only|not allowed/i, "Only you can change this."],
  [/request is not waiting|no longer waiting/i, "Someone already dealt with this request."],
  [/pre-?approval (?:has expired|is used|was revoked)|used or revoked/i, "That pre-approval has expired or was revoked."],
  [/changed again since/i, "Undo the later change first."],
  [/cannot be undone|can no longer be undone/i, "That change can't be undone."],
  [/no answer from the hub|not reached|unreachable|timed? ?out|network/i, "Couldn't reach your hub. Try again."],
  [/signed out/i, "You're signed out. Sign in again."],
  [/choose where it runs/i, "Choose where it runs."],
];

/** A hub refusal as a person reads it: never an id, a command's name or a row reference. */
export function humanError(reason: unknown): string {
  const raw = s(reason).trim();
  if (!raw) return "That didn't go through. Try again.";
  for (const [re, words] of REFUSALS) if (re.test(raw)) return words;
  if (hygiene(raw).length || /[{}<>]|::|=>/.test(raw)) return "That didn't go through. Try again.";
  // The hub's own sentence, made one: a capital, `: ` as a stop, a full stop.
  const said = raw.replace(/:\s+/g, ". ").replace(/\s+/g, " ");
  const sentences = said.split(/(?<=\.)\s+/).map((x) => x.charAt(0).toUpperCase() + x.slice(1));
  const out = sentences.join(" ");
  return /[.!?]$/.test(out) ? out : `${out}.`;
}
