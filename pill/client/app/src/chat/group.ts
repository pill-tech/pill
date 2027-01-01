// A group contact, as the app draws it: whether a contact is one, what it is called (never one of its people), how
// many people it has, and who each of them is, told apart live from the rows the device holds. Who wrote a message in
// a group is resolved the way the hub resolves it (`pill_proto::assistant::resolve_group_sender`): the owner's own
// name for them in the group, then You, then a 1:1 contact they are known as, then the name the line showed, then
// their handle. Read from the contact's `members` each time, a name given to someone shows on every message of
// theirs at once. Pure, so it is tested with no page.

import { messageSender } from "../../../sync/src/frames";
import type { ChannelAddress, GroupMember, MessageSender, ResolvedGroupMember } from "../../../sync/src/frames";
import { GROUP_CHAT, SOMEONE, opaqueAddress } from "./names";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/assistant";
import { sentenceGap } from "../i18n/join";

export type { ChannelAddress, GroupMember, MessageSender, ResolvedGroupMember };

type Bag = Record<string, unknown>;
const s = (v: unknown): string => (typeof v === "string" ? v : "");
const list = (v: unknown): Bag[] => (Array.isArray(v) ? (v.filter((x) => x && typeof x === "object") as Bag[]) : []);

/** The most people a group keeps (`GROUP_MEMBERS_MOST`): one past it is never added. */
export const GROUP_MEMBERS_MOST = 256;
/** The most characters of a name kept for a group's person (`GROUP_MEMBER_NAME_MOST`). */
export const GROUP_MEMBER_NAME_MOST = 120;

/** Who sent a transcript message on its channel, as its entry says (the sync package's reader). */
export const senderOf = messageSender;

/** A phone number in E.164, as the hub matches one (`normal_phone`): spaces, dashes, brackets and dots taken out. */
function phone(text: string): string | null {
  const d = text.replace(/[ \-().]/g, "");
  const rest = d.startsWith("+") ? d.slice(1) : null;
  return rest !== null && rest.length >= 8 && rest.length <= 15 && /^\d+$/.test(rest) ? `+${rest}` : null;
}

/** ASCII letters folded to lower case, nothing else (Rust's `eq_ignore_ascii_case`). */
const asciiLower = (t: string): string => t.replace(/[A-Z]/g, (c) => c.toLowerCase());

/** Whether two addresses are one person's on a line (`same_handle`): phone numbers by their digits, else in any ASCII case. */
export function sameHandle(a: string, b: string): boolean {
  const [x, y] = [phone(a), phone(b)];
  if (x && y) return x === y;
  return asciiLower(a.trim()) === asciiLower(b.trim());
}

/** One sender's key, the same however their handle is written: what tells two people's messages apart. */
export function senderKey(from: ChannelAddress | null | undefined): string {
  const at = s(from?.address).trim();
  if (!at) return "";
  const key = phone(at) ?? asciiLower(at);
  return unproven(from) ? `${UNPROVEN_SENDER_KIND}:${key}` : key;
}

/**
 * The kind of a sender's address where the message came by SMS and nothing proves they sent it
 * (`UNPROVEN_SENDER_KIND`): anyone can send one in someone's name, so it is never You or a contact.
 */
export const UNPROVEN_SENDER_KIND = "unproven_sms";
const unproven = (from: ChannelAddress | null | undefined): boolean => from?.kind === UNPROVEN_SENDER_KIND;
/** What follows the name over such a message, in the hub's own words (`GroupSender::unproven`). */
const UNPROVEN_MARK = "(SMS, unverified)";

/** Whether a contact is a group: reached at a group's id, and only there (`Contact::is_group`). */
export function isGroup(contact: Bag | null | undefined): boolean {
  const at = list(contact?.addresses);
  return at.length > 0 && at.every((a) => s(a.kind) === "group_id");
}

/** A group's name as it is shown: its own, else Group chat. Never a person's handle. */
export function groupName(contact: Bag | null | undefined): string {
  return s(contact?.name).trim() || GROUP_CHAT();
}

/** How many people, in words: none says nothing. */
export function peopleWords(n: number): string {
  const count = Number.isFinite(n) && n > 0 ? Math.floor(n) : 0;
  if (count === 0) return "";
  return count === 1 ? t("assistant.person.one") : t("assistant.person.many", { n: count });
}

/**
 * A group's badge: Group, and how many people it has when it knows (`Group, 3 people`). A comma, as this app sets
 * every such pair: never a mid-dot (`hygiene`).
 */
export function groupBadge(n: number): string {
  const people = peopleWords(n);
  return people ? t("assistant.groupOf", { people }) : t("assistant.group");
}

/**
 * A line's own addresses, never one of a group's people (`line_own_addresses`): the address it sends from, and the
 * number its settings pick (`from_number`).
 */
export function lineOwnAddresses(line: Bag | null | undefined): string[] {
  const own = s((line?.own_address as Bag | undefined)?.address).trim();
  const number = s((line?.settings as Bag | undefined)?.from_number).trim();
  return [own, number].filter(Boolean);
}

/**
 * How many people a waiting group has, as the hub will keep them once it is approved: who wrote (first, and every
 * message held since) and everyone the line named, each once, never one of the line's own addresses
 * (`line.own_address`, `from_number`), and no more than a group keeps (`GROUP_MEMBERS_MOST`).
 */
export function waitingGroupPeople(request: Bag, line: Bag | null | undefined): number {
  const own = lineOwnAddresses(line);
  const conversation = (request.conversation ?? {}) as Bag;
  const held = list(request.held).map((m) => m.from);
  const all = [request.from, ...held, ...list(conversation.participants)].map((p) => s((p as Bag | undefined)?.address).trim()).filter(Boolean);
  const people: string[] = [];
  for (const at of all) {
    if (people.length >= GROUP_MEMBERS_MOST) break;
    if (!own.some((o) => sameHandle(at, o)) && !people.some((p) => sameHandle(p, at))) people.push(at);
  }
  return people.length;
}

/** A group's people as its row keeps them: each a line and an address, nothing else read. */
export function membersOfRow(contact: Bag | null | undefined): GroupMember[] {
  return list(contact?.members)
    .map((m): GroupMember | null => {
      const channel = s(m.channel);
      const address = s(m.address).trim();
      if (!channel || !address) return null;
      const out: GroupMember = { channel, address };
      if (s(m.kind)) out.kind = s(m.kind);
      if (s(m.name).trim()) out.name = s(m.name).trim();
      if (s(m.seen_name).trim()) out.seen_name = s(m.seen_name).trim();
      return out;
    })
    .filter((m): m is GroupMember => !!m);
}

/**
 * Where a group sender's name came from: the owner's own name for them in the group, the owner, a known contact, the
 * name they gave the line themselves (never vouched for: anyone can call themselves anything), or their address. `sms`:
 * whatever the number is known by, by an SMS that nothing proves (`GroupSender::unproven`).
 */
export type SenderSource = "member_name" | "owner" | "contact" | "provider" | "address" | "sms";

/** Who wrote in a group, as told apart (`GroupSender`), and where that name came from. */
export interface GroupSender {
  display_name: string;
  is_owner: boolean;
  contact_id: string | null;
  contact_name: string | null;
  source: SenderSource;
}

const tierOf = (c: Bag): string => s((c.access as Bag | undefined)?.tier) || "read_only";
const named = (v: unknown): string | null => s(v).trim() || null;

/** A contact let in with no name of their own is kept under their address (`Contact::name_told`): no name of theirs. */
const namedByAddress = (c: Bag): boolean => list(c.addresses).some((a) => !!s(a.address).trim() && sameHandle(s(c.name), s(a.address)));

/**
 * Who wrote `from` on `channel` in `group`, by the first that names them (`resolve_group_sender`): the owner's own
 * name for them in the group, You (the owner contact's handle there, or the line's member address), a known 1:1
 * contact reached there, the name the line showed (`providerName`, else the one last seen), else their address.
 */
export function resolveSender(group: Bag | null | undefined, contacts: readonly Bag[], line: Bag | null | undefined, channel: string, from: ChannelAddress, providerName?: string | null): GroupSender {
  const reaches = (c: Bag) => list(c.addresses).some((a) => s(a.channel) === channel && s(a.kind) !== "group_id" && sameHandle(s(a.address), from.address));
  const member = membersOfRow(group).find((m) => m.channel === channel && sameHandle(m.address, from.address));
  const owner = contacts.find((c) => tierOf(c) === "owner" && reaches(c));
  const me = (line?.member_address ?? null) as Bag | null;
  const isOwner = !!owner || (!!me && !!s(me.address).trim() && sameHandle(s(me.address), from.address));
  const groupId = s(group?.id);
  const known = contacts.find((c) => s(c.id) !== groupId && tierOf(c) !== "owner" && !isGroup(c) && reaches(c));
  const said = named(providerName) ?? named(member?.seen_name);
  const [display, source]: [string, SenderSource] = named(member?.name)
    ? [named(member?.name)!, "member_name"]
    : isOwner
      ? [t("assistant.w.you"), "owner"]
      : known && named(known.name) && !namedByAddress(known)
        ? [named(known.name)!, "contact"]
        : said
          ? [said, "provider"]
          : [from.address, "address"];
  if (unproven(from)) return { display_name: `${isOwner ? from.address : display} ${UNPROVEN_MARK}`, is_owner: false, contact_id: null, contact_name: null, source: "sms" };
  const contact = isOwner ? owner : known;
  return { display_name: display, is_owner: isOwner, contact_id: contact ? s(contact.id) : null, contact_name: contact ? s(contact.name) : null, source };
}

/**
 * A group's people, each as told apart in it. One the hub already resolved (`assistant.contact.get`'s `members`, with
 * `display_name`) keeps the hub's words; one from the device's row is resolved here, live.
 */
export function resolvedMembers(group: Bag | null | undefined, contacts: readonly Bag[], lines: readonly Bag[]): ResolvedGroupMember[] {
  const fromHub = list(group?.members).filter((m) => typeof m.display_name === "string");
  if (fromHub.length) {
    return fromHub.map((m) => ({
      ...(membersOfRow({ members: [m] })[0] ?? { channel: s(m.channel), address: s(m.address) }),
      display_name: s(m.display_name) || s(m.address),
      is_owner: m.is_owner === true,
      contact_id: named(m.contact_id),
      contact_name: named(m.contact_name),
    }));
  }
  return membersOfRow(group).map((m) => {
    const line = lines.find((l) => s(l.name) === m.channel);
    const who = resolveSender(group, contacts, line, m.channel, { kind: m.kind ?? "", address: m.address });
    return { ...m, ...who };
  });
}

/** Who a group message is from, as its bubble's header says them. */
export interface SenderLabel {
  /** Tells two people apart even when they are called the same. */
  key: string;
  /** Their name as told apart now. */
  name: string;
  /** What the header shows: a name they gave themselves is marked `~` (never vouched for). */
  shown: string;
  /**
   * Their handle, for a hover and a screen reader beside a name they gave themselves: "" for a provider's own id
   * (`opaqueAddress`), never shown.
   */
  handle: string;
  is_owner: boolean;
  source: SenderSource;
  /** Nothing names them and their address is a provider's own id: the header can only say Someone. */
  nameless: boolean;
  /**
   * Who a name given to them is saved for (`memberNameArgs`): the group's row's own way of writing them, else as they
   * wrote. Only ever sent: its address may be a provider's own id, so it is never shown, on hover or to a screen reader.
   */
  target: GroupMember;
}

/**
 * Who a group message is from, for its bubble's header: the name resolved live, marked when it is only the one they
 * gave the line (so no one is taken for You or a known contact by calling themselves so). None for a message that
 * does not say who sent it. A provider's own id for them (Telegram's numeric `user_id`, WhatsApp's `user:…`) is never
 * in it: nothing else naming them, they are Someone, as the group's People has them (`memberShown`). Only `key` keeps
 * it, to tell two of them apart, and `target`, to name them.
 */
export function senderLabel(group: Bag | null | undefined, contacts: readonly Bag[], line: Bag | null | undefined, channel: string, sender: MessageSender): SenderLabel | null {
  const from = sender.via_from;
  if (!from || !senderKey(from)) return null;
  const who = resolveSender(group, contacts, line, channel, from, sender.sender_name);
  // The kind they wrote from, else the one the group's row keeps them by.
  const member = membersOfRow(group).find((m) => m.channel === channel && sameHandle(m.address, from.address));
  const kind = from.kind || member?.kind;
  const opaque = opaqueAddress({ kind, address: from.address });
  const said = who.display_name || from.address;
  // A line that gives the id itself as their name names no one.
  const nameless = opaque && sameHandle(said, from.address);
  const name = nameless ? SOMEONE() : said;
  const source = nameless ? "address" : who.source;
  const target: GroupMember = { channel, address: member?.address ?? from.address, ...(kind ? { kind } : {}) };
  return { key: senderKey(from), name, shown: source === "provider" ? `~${name}` : name, handle: opaque ? "" : from.address, is_owner: who.is_owner, source, nameless, target };
}

/**
 * What a header shows, in two: the name, cut where it is too long for its line, and the mark on an SMS nothing proves,
 * which never is. The sender may choose the name, and a long one would push the mark out of sight.
 */
export const senderParts = (l: SenderLabel): [name: string, mark: string] => (l.source === "sms" ? [l.shown.slice(0, -UNPROVEN_MARK.length).trimEnd(), t("assistant.unproven")] : [l.shown, ""]);

/** What a screen reader hears after a name they gave themselves: unverified, and their handle where it may be shown. */
export const senderAside = (l: SenderLabel): string => (l.source !== "provider" ? "" : `${sentenceGap()}${l.handle ? t("assistant.asideHandle", { handle: l.handle }) : t("assistant.aside")}`);

/** What a header says on hover: the handle beside a name they gave themselves, where it may be shown; else nothing. */
export const senderHover = (l: SenderLabel | null | undefined): string | undefined => (l?.source === "provider" && l.handle ? l.handle : undefined);

/** A group sender's header as a screen reader says it: a name they gave themselves, with their handle. */
export const senderWords = (l: SenderLabel): string => `${l.name}${senderAside(l)}`;

/** What renaming a contact or group sends (`assistant.contact.update`), or nothing: empty, or the name it has. */
export function renameArgs(contact: string, typed: string, current: string): { contact: string; name: string } | null {
  const name = typed.trim();
  if (!contact || !name || name === current.trim()) return null;
  return { contact, name };
}

/**
 * What naming one of a group's people sends (`assistant.contact.update`'s `member_names`), or nothing when it says
 * what they are called already. Empty clears the name given, back to how they are told apart otherwise.
 */
export function memberNameArgs(contact: string, member: GroupMember, typed: string): { contact: string; member_names: Array<{ channel: string; address: string; kind?: string; name: string | null }> } | null {
  const name = typed.trim() || null;
  if (!contact || (member.name ?? null) === name) return null;
  return { contact, member_names: [{ channel: member.channel, address: member.address, ...(member.kind ? { kind: member.kind } : {}), name }] };
}
