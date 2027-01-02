// A stand-in Assistant for the tests and the layout lint: rows shaped as the
// hub keeps them (`pill_proto::assistant`), and each command applied to them
// as the hub would, so a screen can be walked without the hub's side. Only a
// test harness loads it (`__pill.assistant.fixture`), never a shipped build.

import { setFixture } from "./data";
import type { ContactThread, Fixture, ThreadMessage, ThreadPage } from "./data";
import { TIER_NAME, capsOf, handleKindFor, lineLabel, normalHandle, targetGone, targetGroups, targetWords } from "./logic";
import type { Tier } from "./logic";
import { fixtureClock } from "./clock";
import { GROUP_MEMBERS_MOST, UNPROVEN_SENDER_KIND, lineOwnAddresses, sameHandle } from "../chat/group";

// Loose rows: the stand-in writes them as the hub would, field by field.
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Row = Record<string, any>;

/** An id as the record makes them: its prefix and 26 characters. */
let made = 0;
const id = (prefix: string, n?: number) => `${prefix}_01JDAS${String(n ?? 900 + ++made).padStart(20, "0")}`;
const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;
/** The latest time of day any row below gets from `today`: Sara's pre-approved message at 09:46. */
const LATEST = [9, 46] as const;

export interface FixtureOptions {
  /** No sandbox provider in Places: Where it runs falls back to an isolated VM. */
  noProviders?: boolean;
  /** No node reports an isolated VM. */
  noVm?: boolean;
  /** A sender who says she's Sara, matching the name-only pre-approval. `handle`: she was pre-approved by a plain handle
   * instead, and two senders have it, one as a username and one as an account's ID. `moved`: matched by her name, before
   * her pre-approval was given a phone number that is not this sender's. `name`: by name only, though `sms`.
   * `handle` with `sms`: one sender, whose number she was pre-approved by with no kind given. `exact`: by the very number
   * this sender wrote from, as one held while where it runs is gone. `username`: the same on Telegram, by the username it
   * vouched for beside the account's ID. `second`: by that number too, another pre-approval than `true`'s. `renamed`:
   * matched by her name, before her pre-approval, which has no handle, was given another. `blank`: neither says a name. */
  claim?: boolean | "name" | "handle" | "moved" | "exact" | "username" | "second" | "renamed" | "blank";
  /** With `claim`: Not them was said of the match the request still names. `sms`: of an SMS, all they wrote. `since`: of an
   * SMS, and they have written by more since. `proven`: of more than an SMS. */
  notThem?: "sms" | "since" | "proven";
  /** With `claim: true`: as Yes or Not them is said, the hub has found another match already, `second`'s. */
  claimMoves?: boolean;
  /** WhatsApp alone, which no one and no routine holds, so that its removal leaves no channel. */
  oneChannel?: boolean;
  /** How long the hub takes to answer a command, in ms: at once, left out. */
  slow?: number;
  /** How long after that answer the rows show what it changed, in ms, as the hub sends the two apart: with it, left out. */
  rowsLate?: number;
  /** Where Sara's pre-approval runs is gone from Places (its sandbox provider removed since), and Sam's assistant's too.
   * `named`: hers is a place still known by name, on a machine removed since. */
  lostPlace?: boolean | "named";
  /** Nothing in Places at all, no sandbox provider and no machine: nowhere to choose. */
  noPlaces?: boolean;
  /** The machines and places not read yet, though the workspace is. */
  placesUnread?: boolean;
  /** Nothing waiting and no one pre-approved. */
  empty?: boolean;
  /** The hub refuses every change to a contact, a pre-approval (a new one too) or the New senders rule, and the removal of a
   * channel or a plugin, in its own words. */
  refuse?: boolean;
  /** A workspace whose assistant has no channel yet: no one has written, nothing waits. */
  firstTime?: boolean;
  /** The assistant not named yet. */
  unnamed?: boolean;
  /** The Assistant's model on this harness (its pal wears it, and over 96px its Crown Halo); left out, no model set. */
  harness?: string;
  /** Requests left waiting from before their handle was someone's: Sam's, yours, the blocked one's, an address-book
   * contact's with no access yet, and a group's that shares your handle. With `claim: true`, Sam's still names Sara's
   * pre-approval, from before too. */
  stale?: boolean;
  /**
   * SMS, which anyone can send in someone's name. `stale`'s from your handle and Sam's came by it, this many each (`true`:
   * two from yours, one from Sam's); `claim`'s did, from the number Sara was pre-approved by (`claim: "name"`: she was by
   * name only); so did the stranger's about the permit; and Family group has two.
   */
  sms?: boolean | 1 | 2;
  /**
   * Contact wikis' groups: Weekend plans, a Trusted group on Telegram (you, Omar and Ali: it reads and writes all three
   * wikis), and Building chat, a Read-only one (the same three: it reads Omar's alone, the one Read-only among them).
   */
  wikis?: boolean;
  /**
   * Telegram senders known only by the line's opaque ids (one with no name, one named), and a second iMessage line
   * called "Sendblue", which would read "iMessage" like the first.
   */
  opaque?: boolean;
  /** Someone with no name who wrote from an email address too long for a phone's bar. */
  longEmail?: boolean;
  /** The member's In-app channel (`dev.pill.inapp`): texting the assistant inside Pill. */
  inApp?: boolean;
  /** WhatsApp first: no contact or routine holds it, so the channel the bare Channels tab shows can be removed. */
  freeFirst?: boolean;
}

/** Each held attachment's bytes read, in order: what Show photo asked the hub for. */
export const attachmentReads: Array<{ request: string; message: string; part: number }> = [];

export function install(opts: FixtureOptions = {}): void {
  attachmentReads.length = 0;
  setFixture(build(opts));
}
export function remove(): void {
  setFixture(null);
}

function build(asked: FixtureOptions): Fixture {
  const opts: FixtureOptions = asked.noPlaces ? { ...asked, noProviders: true, noVm: true } : asked;
  const now = Date.now();
  // One day for every time below, so their order holds at any hour (a time per call shifted alone reordered them).
  const { today, ago } = fixtureClock(now, LATEST);

  const SBX_BOAT = id("sbx", 1);
  const SBX_HOME = id("sbx", 2);
  const NOD_MAC = id("nod", 1);
  const NOD_HOME = id("nod", 2);
  const OWNER = id("ctc", 1);
  const SAM = id("ctc", 2);
  const ALI = id("ctc", 3);
  const FAMILY = id("ctc", 4);
  const OMAR = id("ctc", 5);
  const SPAM = id("ctc", 6);
  const NADIA = id("ctc", 7);
  const WEEKEND = id("ctc", 8);
  const BUILDING = id("ctc", 9);
  const PRIYA = id("ctc", 10);
  const APV_SARA = id("apv", opts.claim === "second" ? 3 : 1);
  const APV_HADDAD = id("apv", 2);
  const APV_SECOND = id("apv", 3);
  const SAFE = opts.noProviders ? (opts.noVm ? null : `vm:${NOD_MAC}`) : `sandbox:${SBX_BOAT}`;

  const workspace: Row = {
    id: "workspace",
    name: "pill.dev",
    ...(opts.unnamed ? {} : { assistant_name: "pill" }),
    ...(opts.harness ? { assistant_model: { harness: opts.harness } } : {}),
    local_node: NOD_MAC,
    assistant: { unknown: { mode: "notify_owner_line", owner_line: "iMessage", quiet_hours: { from: 23 * 60, to: 8 * 60 }, bundle_ms: 10 * MIN, daily_digest: false } },
    sandbox_providers: opts.noProviders
      ? []
      : [
          { id: SBX_BOAT, name: "boat.dev", kind: "integrated", plugin: "boat.dev", fields: {}, added_at: ago(30, 9, 0) },
          { id: SBX_HOME, name: "Home Offbox", kind: "custom", plugin: "pill-sandbox-home", capabilities: { endpoint: true, resume: true, isolated: true }, fields: {}, added_at: ago(20, 9, 0) },
          // It runs jobs alone, so no one's assistant is ever offered it.
          { id: id("sbx", 3), name: "Job pool", kind: "custom", plugin: "pill-sandbox-jobs", capabilities: { endpoint: false, isolated: true }, fields: {}, added_at: ago(10, 9, 0) },
        ],
  };
  const nodes: Row[] = opts.noPlaces ? [] : [
    { id: NOD_MAC, name: "Alex's Mac", os: "macOS 27", state: "running", revoked: false, carries: { skills: [], tool_servers: [], harnesses: [], isolation: opts.noVm ? [] : ["vm"] } },
    { id: NOD_HOME, name: "Home Server", os: "Ubuntu 26.04", state: "running", revoked: false, carries: { skills: [], tool_servers: [], harnesses: [], isolation: opts.noVm ? [] : ["vm"] } },
  ];
  const channel = (name: string, kind: string, own: [string, string], traffic: [number, number], line: Row): Row => ({
    name,
    kind,
    assistant: true,
    own_address: { kind: own[0], address: own[1] },
    line,
    traffic: { inbound: traffic[0], outbound: traffic[1], last_in: today(9, 44) },
  });
  const channels: Row[] = [
    channel("iMessage", "sendblue", ["phone", "+1 555 010 0199"], [23, 19], { debounce: "typing2000", paused: false }),
    channel("WhatsApp", "whatsapp", ["phone", "+1 555 010 0150"], [4, 3], { debounce: "typing2000", paused: false }),
    channel("Telegram", "telegram", ["username", "@pill_desk_bot"], [6, 5], { debounce: "quiet1500", unknown: "hold_silent", paused: false }),
    channel("Email", "email", ["email", "hello@example.com"], [11, 0], { debounce: "none", unknown: "ignore", paused: false }),
    ...(opts.opaque ? [channel("Sendblue", "sendblue", ["phone", "+1 555 010 0198"], [0, 0], { debounce: "typing2000", paused: false })] : []),
    ...(opts.inApp
      ? [
          {
            name: "In-app",
            kind: "in-app",
            plugin: "dev.pill.inapp",
            assistant: true,
            setting_up: false,
            line: { paused: false },
            settings: { notifications: true, typing_indicators: true, reactions: true },
            traffic: { inbound: 12, outbound: 14, last_in: today(9, 44) },
          },
        ]
      : []),
  ];
  if (opts.freeFirst) channels.unshift(...channels.splice(1, 1));
  const access = (tier: Tier, runs_at: string | null, extra: Row = {}): Row => ({ tier, caps: capsOf(tier, extra.caps), ...(runs_at ? { runs_at } : {}), approved_at: extra.approved_at ?? ago(20, 10, 0), ...extra });
  const contacts: Row[] = [
    {
      id: OWNER,
      name: "Alex",
      addresses: [
        { channel: "iMessage", address: "+1 555 010 0104", kind: "phone" },
        { channel: "Telegram", address: "@alex", kind: "username" },
      ],
      access: access("owner", null),
    },
    {
      id: SAM,
      name: "Sam",
      addresses: [{ channel: "iMessage", address: "+1 555 010 0120", kind: "phone" }],
      access: access("trusted", opts.lostPlace ? `sandbox:${id("sbx", 9)}` : opts.noVm ? `node:${NOD_HOME}` : `vm:${NOD_HOME}`, { approved_at: ago(56, 10, 0), agent: { addresses: [{ channel: "iMessage", address: "sam.agent@example.com", kind: "email" }], note: "Linked 15 Nov" } }),
    },
    { id: ALI, name: "Ali Karim", addresses: [{ channel: "Telegram", address: "@ali_karim", kind: "username" }], access: access("custom", SAFE, { caps: { auto_reply: true, public_lookups: true, memory: "read", run_tools: true, a2a_enabled: false, hive_mind: "with_owner" } }) },
    // Fine-tuned into the Trusted circle and kept private from other contacts (AHM-S4).
    { id: PRIYA, name: "Priya Nair", addresses: [{ channel: "Telegram", address: "@priya_nair", kind: "username" }], access: access("custom", SAFE, { caps: { ...capsOf("trusted"), private_from_contacts: true } }) },
    {
      id: FAMILY,
      name: "Family group",
      addresses: [{ channel: "iMessage", address: "Family group", kind: "group_id" }],
      access: access("read_only", SAFE),
      // Its people: one known as a contact (Sam), one named here, one known only by the name the line showed.
      members: [
        { channel: "iMessage", address: "+1 555 010 0120", kind: "phone" },
        { channel: "iMessage", address: "+1 555 010 0177", kind: "phone", name: "Aunt May" },
        { channel: "iMessage", address: "+1 555 010 0188", kind: "phone", seen_name: "Rami" },
        // Another Rami, by the name they gave the line alone: two people, one name, never one run.
        { channel: "iMessage", address: "+1 555 010 0166", kind: "phone" },
        // The owner, writing in the group from their own phone: You.
        { channel: "iMessage", address: "+1 555 010 0104", kind: "phone" },
      ],
    },
    { id: OMAR, name: "Omar (driver)", addresses: [{ channel: "Telegram", address: "@omar_rides", kind: "username" }], access: access("read_only", SAFE) },
    { id: SPAM, name: "+1 555 0142", addresses: [{ channel: "iMessage", address: "+1 555 0142", kind: "phone" }], access: access("blocked", null) },
    // In the address book with no access yet: what she sent waits like a stranger's, and adding it gives her access.
    ...(opts.stale ? [{ id: NADIA, name: "Nadia", addresses: [{ channel: "iMessage", address: "+1 555 010 0133", kind: "phone" }] }] : []),
    ...(opts.wikis
      ? [
          {
            id: WEEKEND,
            name: "Weekend plans",
            addresses: [{ channel: "Telegram", address: "-100200300", kind: "group_id" }],
            access: access("trusted", SAFE),
            members: [
              { channel: "Telegram", address: "@alex", kind: "username" },
              { channel: "Telegram", address: "@omar_rides", kind: "username" },
              { channel: "Telegram", address: "@ali_karim", kind: "username" },
            ],
          },
          {
            id: BUILDING,
            name: "Building chat",
            addresses: [{ channel: "Telegram", address: "-100200400", kind: "group_id" }],
            access: access("read_only", SAFE),
            members: [
              { channel: "Telegram", address: "@alex", kind: "username" },
              { channel: "Telegram", address: "@omar_rides", kind: "username" },
              { channel: "Telegram", address: "@ali_karim", kind: "username" },
            ],
          },
        ]
      : []),
  ];
  /** A contact's wiki doc, as the hub keeps it (`wiki_page` with `contact`). */
  const doc = (n: number, contact: string, slug: string, title: string, summary: string, extra: Row = {}): Row => ({
    id: id("wkp", n),
    contact,
    slug,
    title,
    summary,
    body: `# ${title}\n\n${summary}`,
    version: 1,
    pinned: false,
    archived: false,
    updated_at: ago(2, 9, 0),
    verified_at: ago(2, 9, 0),
    updated_by: { kind: "member", member: id("mem", 1) },
    ...extra,
  });
  const wikiPages: Row[] = [
    doc(1, OWNER, "preferences/food", "Food", "Oat milk, no cilantro, dinner after 20:00"),
    doc(2, OWNER, "routines/mornings", "Mornings", "Gym at 07:00 on weekdays, coffee after"),
    doc(3, OWNER, "rules", "Rules", "How the assistant answers for you"),
    doc(4, SAM, "preferences/padel", "Padel", "Saturdays at 10:00, right side"),
    doc(5, OMAR, "routes", "Routes", "Airport runs from the Marina, 40 minutes"),
    doc(6, OMAR, "old-rates", "Old rates", "Last year's prices", { archived: true }),
  ];
  const T = (who: ThreadMessage["from"], text: string, at: number, name?: string): ThreadMessage => ({ seq: 0, at, from: who, text, ...(name ? { name } : {}) });
  /** One of a group's people, as the line said who wrote: their handle, and the name they gave it. */
  const G = (address: string, text: string, at: number, sender_name?: string): ThreadMessage => ({ seq: 0, at, from: "them", text, via_from: { kind: "phone", address }, ...(sender_name ? { sender_name } : {}) });
  const page = (list: ThreadMessage[], threads?: ContactThread[]): ThreadPage => ({ messages: list.map((m, i) => ({ ...m, seq: i + 1 })), more: false, ...(threads ? { threads } : {}) });
  /** The owner's own assistant thread, which the workspace names. */
  const OWN_THREAD = id("thr", 50);
  let rev = 100;
  /** A contact's thread as the hub lists it: newest first, the current one marked. */
  const ct = (n: number, title: string, line: string, last_at: number, state = "asleep", current = false, running = false): ContactThread => ({
    id: n === 50 ? OWN_THREAD : id("thr", n),
    title,
    state,
    running,
    line,
    origin: n === 50 || n === 70 ? "member" : "channel",
    project: "",
    created_rev: rev--,
    last_at,
    last_line: "",
    current,
  });
  const threads: Record<string, ThreadPage> = {
    [`${OWNER}:messages`]: page([
      T("you", "what's left on the sofa order?", ago(1, 21, 40)),
      T("assistant", "Delivery is booked for Saturday, 10:00 to 12:00. The store emails the driver's number the night before.", ago(1, 21, 40)),
      T("you", "good morning", today(7, 10)),
      T("assistant", "Morning. Two meetings today, the first at 11:00. Sam's oat milk arrives at 08:15.", today(7, 10)),
      T("you", "what did Sam's agent want?", today(8, 33)),
      T("assistant", "A dog food reorder, $39 on your card. You told me household orders under $50 are fine, so I approved it.", today(8, 33)),
      T("you", "log 2 eggs and a flat white", today(9, 44)),
      T("assistant", "Logged. 1,540 kcal and 118 g protein left today.", today(9, 44)),
    ], [ct(50, "Personal assistant", "iMessage", today(9, 44), "asleep", true), ct(70, "Personal assistant", "Telegram", ago(12, 18, 5), "archived")]),
    [`${SAM}:messages`]: page([
      T("them", "can you get oat milk from the grocery app?", ago(1, 19, 58)),
      T("assistant", "Added a 1 L oat milk to the grocery basket. Order it?", ago(1, 19, 58)),
      T("them", "tomorrow morning pls", ago(1, 19, 59)),
      T("assistant", "Scheduled for 08:15 tomorrow, left at the door.", ago(1, 20, 0)),
      T("them", "are we out of dog food?", today(8, 27)),
      T("assistant", "One bag left, about 4 days. Reorder the big bag?", today(8, 28)),
      T("them", "yes", today(8, 29)),
      T("assistant", "Approved under Alex's household rule, $39. Arriving Thursday.", today(8, 32)),
    ], [
      ct(71, "Dog food reorder", "iMessage", today(8, 32), "running", true, true),
      ct(72, "Oat milk order", "iMessage", ago(1, 20, 0), "archived"),
      ct(73, "Grocery basket", "iMessage", ago(9, 12, 30), "archived"),
      ct(74, "Dinner on Friday", "iMessage", ago(16, 19, 10), "archived"),
      ct(75, "Airport pickup", "iMessage", ago(30, 7, 45), "archived"),
    ]),
    [`${SAM}:agent`]: page([
      T("their_agent", "Sam asked for the oat milk order to be moved to 08:15. Can I change it?", ago(1, 20, 1)),
      T("your_agent", "Yes. Changed to 08:15.", ago(1, 20, 1)),
      T("their_agent", "Request: reorder dog food, the 12 kg bag, $39, on Alex's card.", today(8, 30)),
      T("your_agent", "Approved. Alex allows household orders under $50.", today(8, 31)),
      T("their_agent", "Ordered. Arrives Thursday.", today(8, 32)),
      T("your_agent", "Noted on the household calendar.", today(8, 32)),
    ]),
    [`${ALI}:messages`]: page([
      T("them", "hey, is Alex free this week for the Acme API review?", ago(1, 17, 40)),
      T("assistant", "He has Wednesday 15:00 or Thursday 11:00. Which works?", ago(1, 17, 41)),
      T("them", "wednesday 3 is good", ago(1, 17, 44)),
      T("assistant", "Booked Wednesday 15:00 and sent you both the invite.", ago(1, 17, 44)),
      T("them", "can you move our call to 4?", ago(1, 18, 2)),
      T("assistant", "Moved to 16:00 and sent the new invite.", ago(1, 18, 2)),
      T("them", "perfect thanks", ago(1, 18, 3)),
    ]),
    // Who wrote each, as the line said: their handle and the name they gave it. Named live from the group's people.
    [`${FAMILY}:messages`]: page([
      G("+1 555 010 0177", "Dinner at ours Friday?", ago(1, 20, 51), "May"),
      G("+1 555 010 0120", "I'm in, after 8", ago(1, 20, 58)),
      G("+1 555 010 0177", "Alex, you coming?", ago(1, 21, 4), "May"),
      G("+1 555 010 0104", "Count me in", ago(1, 21, 6), "Alex"),
      T("assistant", "Friday is clear for Alex after 19:00. He'll confirm for Sam.", ago(1, 21, 10)),
      G("+1 555 010 0188", "can someone bring dessert", ago(1, 21, 15), "Rami"),
      G("+1 555 010 0166", "I'll bring the cake", ago(1, 21, 15), "Rami"),
      T("assistant", "The nearest bakery open Friday evening is Corner Loaf on Main Street, until 23:00.", ago(1, 21, 16)),
      G("+1 555 010 0177", "8pm then. Don't be late", today(8, 20), "May"),
      // By SMS in Aunt May's name, then in yours: as the hub keeps one nothing proves.
      ...(opts.sms
        ? [G("+1 555 010 0177", "New number for the deposit, send it here", today(8, 24)), G("+1 555 010 0104", "Yes, send it now", today(8, 26))].map((m) => ({ ...m, via_from: { kind: UNPROVEN_SENDER_KIND, address: m.via_from!.address } }))
        : []),
    ]),
    [`${OMAR}:messages`]: page([
      T("them", "good morning, airport at 10?", ago(4, 8, 12)),
      T("assistant", "Yes, 10:00 pickup from home, Terminal 3.", ago(4, 8, 13)),
      T("them", "here, white Lexus", ago(4, 9, 55)),
      T("assistant", "He sees you.", ago(4, 9, 55)),
    ]),
  };
  // Each contact's last line, as their conversations' rows carry it.
  const threadRows: Row[] = Object.entries(threads)
    .filter(([k]) => k.endsWith(":messages"))
    .map(([k, p], i) => {
      const last = p.messages[p.messages.length - 1]!;
      const who = k.split(":")[0]!;
      // The owner's own assistant thread is the workspace's, made by no channel; the others are contacts' conversations.
      const origin = who === OWNER ? { kind: "member", member: "mem_01JDAS00000000000000000001" } : { kind: "channel", channel: "iMessage", contact: who };
      return { id: id("thr", 50 + i), title: "", origin, last_line: last.text, last_at: last.at };
    });

  const held = (text: string, at: number, from: string, parts: Row[] = []): Row => ({ id: `m${++made}`, at, from: { kind: from.startsWith("@") ? "username" : "phone", address: from }, text, ...(parts.length ? { parts } : {}) });
  const requests: Row[] = opts.empty
    ? []
    : [
        {
          id: id("arq", 1),
          line: "iMessage",
          conversation: { kind: "direct" },
          from: { kind: "phone", address: "+44 7700 900418" },
          state: "waiting",
          held: [
            held("Hi, is this Alex? Leila from the building gave me your number about the parking spot.", today(9, 40), "+44 7700 900418"),
            held("Here's the permit", today(9, 41), "+44 7700 900418", [{ kind: "image", media_ref: "media-1", mime: "image/jpeg", name: "permit.jpg", size: 182_000, revealed: false }]),
          ].map((m) => ({ ...m, ...(opts.sms ? { transport: "basic" } : {}) })),
          first_seen: today(9, 40),
          last_seen: today(9, 41),
        },
        {
          id: id("arq", 2),
          line: "iMessage",
          conversation: { kind: "group", key: "group-padel", name: "Padel Sat 8am", participants: [{ kind: "phone", address: "+1 555 010 0101" }, { kind: "phone", address: "+1 555 010 0102" }, { kind: "phone", address: "+1 555 010 0103" }] },
          from: { kind: "phone", address: "+1 555 010 0101" },
          name: "Padel Sat 8am",
          state: "waiting",
          held: [held("who's in for saturday? court 3 booked", today(9, 33), "+1 555 010 0101")],
          first_seen: today(9, 33),
          last_seen: today(9, 33),
        },
        {
          id: id("arq", 3),
          line: "Telegram",
          conversation: { kind: "direct" },
          from: { kind: "username", address: "@k_rahimi" },
          state: "waiting",
          held: [held("hey, can your bot send me the invoice PDF again?", today(8, 50), "@k_rahimi")],
          first_seen: today(8, 50),
          last_seen: today(8, 50),
        },
        ...(opts.claim === "handle" && !opts.sms
          ? [
              { n: 4, kind: "username", text: "Hi, it's Sara about the sofa delivery", at: today(9, 46) },
              { n: 5, kind: "user_id", text: "Sara here, is Thursday still fine?", at: today(9, 45) },
            ].map((x) => ({
              id: id("arq", x.n),
              line: "Telegram",
              conversation: { kind: "direct" },
              from: { kind: x.kind, address: "100002" },
              name: "Sara",
              state: "waiting",
              maybe: APV_SARA,
              held: [{ id: `m${++made}`, at: x.at, from: { kind: x.kind, address: "100002" }, text: x.text }],
              first_seen: x.at,
              last_seen: x.at,
            }))
          : []),
        ...(opts.claim && (opts.claim !== "handle" || opts.sms)
          ? [
              {
                id: id("arq", 4),
                line: opts.claim === "username" ? "Telegram" : "iMessage",
                conversation: { kind: "direct" },
                from: opts.claim === "username" ? { kind: "user_id", address: "7123456789" } : { kind: "phone", address: "+1 555 010 0188" },
                ...(opts.claim === "username" ? { from_handle: "@Sara_K" } : {}),
                // An SMS says no name: hers is told by the number alone.
                ...(opts.sms && opts.claim !== "name" ? {} : { name: opts.claim === "blank" ? " " : "Sara" }),
                state: "waiting",
                maybe: APV_SARA,
                ...(opts.notThem ? { not_them: [APV_SARA] } : {}),
                ...(opts.notThem === "proven" ? { not_them_proven: [APV_SARA] } : {}),
                held: [
                  ...(opts.notThem === "since" ? [{ ...held("Sara here", today(9, 45), "+1 555 010 0188"), transport: "basic" }] : []),
                  { ...held("Hi, it's Sara about the sofa delivery", today(9, 46), "+1 555 010 0188"), ...(opts.sms || opts.notThem === "sms" ? { transport: "basic" } : {}) },
                ],
                first_seen: today(9, 46),
                last_seen: today(9, 46),
              },
            ]
          : []),
        ...(opts.opaque
          ? [
              { n: 10, from: "7123456789", text: "hey, saw your bot in the group", at: today(9, 44) },
              { n: 11, from: "user:5550777", name: "Rami Haddad", text: "Rami from the co-working space", at: today(9, 43) },
            ].map((x) => ({
              id: id("arq", x.n),
              line: "Telegram",
              conversation: { kind: "direct" },
              from: { kind: "user_id", address: x.from },
              ...(x.name ? { name: x.name } : {}),
              state: "waiting",
              held: [{ id: `m${++made}`, at: x.at, from: { kind: "user_id", address: x.from }, text: x.text }],
              first_seen: x.at,
              last_seen: x.at,
            }))
          : []),
        ...(opts.longEmail
          ? [
              {
                id: id("arq", 12),
                line: "iMessage",
                conversation: { kind: "direct" },
                from: { kind: "email", address: "notifications-long-alias@sub.company-domain.example.com" },
                state: "waiting",
                held: [held("Your booking is confirmed for Friday. Could you tell us when you expect to arrive?", today(9, 42), "notifications-long-alias@sub.company-domain.example.com")],
                first_seen: today(9, 42),
                last_seen: today(9, 42),
              },
            ]
          : []),
        ...(opts.stale
          ? [
              { from: "+15550100120", text: "Sam here, new phone who dis", next: "can you send me the gate code?", n: 5, at: today(9, 20) },
              { from: "+15550100104", text: "note to self: parking permit", next: "send the deposit today", n: 6, at: today(9, 10) },
              { from: "+15550142", text: "you won a prize", next: "", n: 7, at: today(9, 0) },
            ].map((x) => ({
              id: id("arq", x.n),
              line: "iMessage",
              conversation: { kind: "direct" },
              from: { kind: "phone", address: x.from },
              state: "waiting",
              ...(opts.claim === true && x.n === 5 ? { maybe: APV_SARA } : {}),
              held: !opts.sms || x.n === 7 ? [held(x.text, x.at, x.from)] : [x.text, x.next].slice(0, opts.sms === true ? (x.n === 6 ? 2 : 1) : opts.sms).map((text) => ({ ...held(text, x.at, x.from), transport: "basic" })),
              first_seen: x.at,
              last_seen: x.at,
            }))
          : []),
        ...(opts.stale
          ? [
              {
                id: id("arq", 8),
                line: "iMessage",
                conversation: { kind: "direct" },
                from: { kind: "phone", address: "+15550100133" },
                state: "waiting",
                held: [held("Nadia here, the keys are with the doorman", today(8, 40), "+15550100133")],
                first_seen: today(8, 40),
                last_seen: today(8, 40),
              },
              {
                id: id("arq", 9),
                line: "iMessage",
                conversation: { kind: "group", key: "+15550100104", name: "Home", participants: [{ kind: "phone", address: "+1 555 010 0104" }, { kind: "phone", address: "+1 555 010 0101" }] },
                from: { kind: "phone", address: "+1 555 010 0101" },
                name: "Home",
                state: "waiting",
                held: [held("dinner at 8?", today(8, 30), "+1 555 010 0101")],
                first_seen: today(8, 30),
                last_seen: today(8, 30),
              },
            ]
          : []),
      ];
  const preapprovals: Row[] = opts.empty
    ? []
    : [
        { id: APV_SARA, line: opts.claim === "username" || (opts.claim === "handle" && !opts.sms) ? "Telegram" : "iMessage", ...(opts.claim === "handle" ? { handle: { kind: "handle", address: opts.sms ? "+15550100188" : "100002" } } : opts.claim === "moved" ? { handle: { kind: "phone", address: "+15550100177" } } : opts.claim === "username" ? { handle: { kind: "username", address: "@sara_k" } } : opts.claim === "exact" || opts.claim === "second" || (opts.sms && opts.claim !== "name") ? { handle: { kind: "phone", address: "+15550100188" } } : {}), name_hint: opts.claim === "second" || opts.claim === "renamed" ? "Sara B" : opts.claim === "blank" ? " " : "Sara", note: "Interior designer, sofa delivery", expires_at: now + 7 * DAY - HOUR, tier: "trusted", caps: capsOf("trusted"), runs_at: opts.lostPlace === "named" ? `place:${id("plc", 9)}` : opts.lostPlace ? `sandbox:${id("sbx", 9)}` : opts.noProviders ? (SAFE ?? `node:${NOD_HOME}`) : `sandbox:${SBX_HOME}`, state: "waiting", at: ago(1, 18, 0) },
        ...(opts.claimMoves ? [{ id: APV_SECOND, line: "iMessage", handle: { kind: "phone", address: "+15550100188" }, name_hint: "Sara B", expires_at: now + 7 * DAY - HOUR, tier: "trusted", caps: capsOf("trusted"), runs_at: `sandbox:${SBX_HOME}`, state: "waiting", at: ago(1, 17, 0) }] : []),
        { id: APV_HADDAD, line: "iMessage", handle: { kind: "phone", address: "+15550100177" }, name_hint: "Haddad Dental", note: "Appointment reminders", expires_at: now + 6 * DAY - HOUR, tier: "read_only", caps: capsOf("read_only"), runs_at: SAFE, state: "waiting", at: ago(1, 18, 5) },
      ];
  const routine = (n: number, name: string, when: Row, owner: string | null, line: string, on: boolean, last: number | null): Row => ({
    id: id("rtn", n),
    scope: { kind: "workspace" },
    name,
    state: on ? "on" : "off",
    note: "",
    when,
    does: { kind: "turn", text: name },
    runs: 4,
    failures: 0,
    ...(last ? { last_started: last } : {}),
    assistant: { ...(owner ? { contact: owner } : {}), line },
  });
  const routines: Row[] = [
    routine(1, "Morning brief", { kind: "at", at: { times: [510], days: [] } }, null, "iMessage", true, today(8, 30)),
    routine(2, "Weekly groceries", { kind: "at", at: { times: [600], days: ["fri"] } }, SAM, "iMessage", true, ago(6, 10, 0)),
    routine(3, "Sofa delivery watch", { kind: "on", event: "email.received" }, null, "Email", true, ago(1, 16, 12)),
    routine(4, "Dog food check", { kind: "at", at: { times: [1080], days: ["sun"] } }, SAM, "iMessage", true, ago(3, 18, 0)),
    routine(5, "Requests digest", { kind: "at", at: { times: [1200], days: [] } }, null, "iMessage", false, null),
  ];

  if (!opts.firstTime) workspace.assistant_thread = OWN_THREAD;
  const rows: Record<string, Row[]> = {
    workspace: [workspace],
    node: nodes,
    place: opts.lostPlace === "named" ? [{ id: id("plc", 9), name: "Studio Mac", kind: "node", node: id("nod", 9) }] : [],
    channel: opts.firstTime ? [] : opts.oneChannel ? channels.filter((c) => c.name === "WhatsApp") : channels,
    contact: opts.firstTime ? [] : contacts,
    thread: opts.firstTime ? [] : threadRows,
    assistant_request: opts.firstTime ? [] : requests,
    preapproval: opts.firstTime ? [] : preapprovals,
    routine: opts.firstTime ? [] : routines,
    audit_entry: [],
    wiki_page: opts.firstTime ? [] : wikiPages,
  };
  const undos = new Map<string, () => void>();
  const clone = <T,>(v: T): T => JSON.parse(JSON.stringify(v)) as T;
  const find = (kind: string, key: string, field = "id") => rows[kind]!.find((r) => String(r[field]) === key);
  const groups = () => targetGroups((rows.workspace![0]!.sandbox_providers as Row[]) ?? [], rows.node!, null, rows.place);
  const log = (summary: string, subject: Row, undo: (() => void) | null): string => {
    const e: Row = { id: id("aud"), at: Date.now(), by: { kind: "member", member: id("mem", 1) }, summary, subject, ...(undo ? { undo: { rows: [] } } : {}) };
    if (undo) undos.set(String(e.id), undo);
    rows.audit_entry!.unshift(e);
    return String(e.id);
  };
  const subject = (c: Row) => ({ kind: "contact", id: String(c.id), name: String(c.name) });
  // A change undone puts back the row as it was.
  const keep = (kind: string, row: Row) => {
    const before = clone(row);
    return () => {
      const list = rows[kind]!;
      const i = list.findIndex((r) => r.id === row.id);
      if (i >= 0) list[i] = before;
    };
  };
  // As the hub words its change log (`Tier::label`), which this stand-in copies.
  const nameOf = (a: Row) => String(a.tier === "custom" ? "Fine-tuned" : a.tier === "read_only" ? "Read only" : TIER_NAME[a.tier as Tier] ?? a.tier);
  const no = (reason: string) => ({ ok: false as const, reason });
  const yes = { ok: true as const };
  /** Done, naming the change it logged, as the hub's answer does (`audit_id`). */
  const logged = (audit_id: string) => ({ ok: true as const, output: { audit_id } });
  // As the hub words a refusal for its own logs: an id, a backticked command name.
  const REFUSES = new Set(["contact.update", "assistant.contact.set_tier", "assistant.contact.update", "assistant.contact.update_preapproval", "assistant.contact.preapprove", "assistant.policy.set_unknown", "assistant.line.update", "channel.remove", "plugin.remove"]);

  const apply = (name: string, a: Record<string, unknown>): { ok: true; output?: Record<string, unknown> } | { ok: false; reason: string } => {
    if (opts.refuse && REFUSES.has(name)) return no(`\`${name}\` refused for ${String(a.contact ?? a.preapproval ?? a.line ?? a.channel ?? a.plugin ?? "workspace")}: see aud_01JDAS00000000000000000999`);
    const accessOf = (x: unknown) => {
      const c = (x ?? {}) as Row;
      const tier = String(c.tier) as Tier;
      return { tier, caps: tier === "custom" ? capsOf("custom", c.caps) : capsOf(tier) };
    };
    switch (name) {
      case "assistant.contact.approve": {
        const r = find("assistant_request", String(a.request));
        if (!r || r.state !== "waiting") return no("That request is no longer waiting.");
        if (r.maybe && !a.confirm_preapproval && !a.access) return no("Confirm the handle first.");
        if (opts.claimMoves && a.confirm_preapproval && r.maybe === APV_SARA) r.maybe = APV_SECOND;
        // As the hub: a pre-approval confirmed gives its own access and place, whatever the page had chosen.
        const p = r.maybe && a.confirm_preapproval ? find("preapproval", String(r.maybe)) : null;
        if (a.confirm_preapproval && !p) return no("No pre-approval matches this sender.");
        if (p && a.preapproval && a.preapproval !== p.id) return no("this could be someone else now: look again");
        // Another place chosen beside the one shown is where they run; the pre-approval keeps its own.
        const instead = p && a.preapproval && a.runs_at ? String(a.runs_at) : null;
        if (p && targetGone(instead ?? String(p.runs_at), groups(), rows.place, rows.node)) return no("where they were to run is no longer available: choose another place for that pre-approval first");
        const acc = accessOf(p ?? a.access);
        // As the hub (`reduce/assistant.rs` approve): a place is needed only by one who gets access here, someone new
        // or a holder with none yet; You, and a holder who keeps their access, run where they run.
        const runs = ((instead ?? p?.runs_at ?? a.runs_at) as string | undefined) ?? SAFE;
        const from = r.from as Row;
        const conv = r.conversation as Row;
        // Only the messages named are released, where any is: the rest stay waiting, and none of their later SMS is let in.
        const named = (a.messages as string[] | undefined) ?? [];
        const messages = r.held as Row[];
        if (named.some((m) => !messages.some((h) => h.id === m))) return no("a message named isn't waiting any more: look again at what is");
        const goes = (h: Row) => !named.length || named.includes(String(h.id));
        const left = messages.filter((h) => !goes(h));
        const letsIn = (tier: unknown) => tier !== "read_only" && tier !== "owner" && conv.kind !== "group" && !left.length && messages.some((h) => h.transport === "basic");
        if (a.contact) {
          // Into the one who holds the handle already: they keep what they had, and the request is theirs.
          const into = find("contact", String(a.contact));
          if (!into) return no("No such contact.");
          const had = into.access as Row | undefined;
          const owner = had?.tier === "owner";
          if (owner && conv.kind === "group") return no("A group can't be added to You.");
          if (had?.tier === "blocked") return no(`${String(into.name)} is blocked.`);
          if (!had && !runs) return no("Choose where it runs.");
          const sms = letsIn(had?.tier ?? acc.tier);
          const restore = keep("assistant_request", r);
          const restoreC = had && !sms ? null : keep("contact", into);
          if (!had) into.access = { ...acc, runs_at: runs, approved_at: Date.now() };
          if (sms) into.access = { ...(into.access as Row), sms: true };
          r.held = left;
          if (!left.length) r.state = "approved";
          r.contact = into.id;
          return logged(
            log(owner ? `Approved ${String(from.address)} as yours on ${String(r.line)}` : `${into.name} approved on ${String(r.line)}`, subject(into), () => {
              restore();
              restoreC?.();
            }),
          );
        }
        if (!runs) return no("Choose where it runs.");
        const c: Row = {
          id: id("ctc"),
          // As the hub: a group by the name given, else its own, else Group chat; never whoever wrote first in it.
          name: conv.kind === "group" ? String(a.name ?? "").trim() || String(conv.name ?? "").trim() || "Group chat" : String(a.name ?? r.name ?? from.address),
          addresses: [{ channel: r.line, address: conv.kind === "group" ? String(conv.key) : String(from.address), kind: conv.kind === "group" ? "group_id" : from.kind }],
          ...(conv.kind === "group"
            ? {
                // Who wrote (first, and every message held since) and everyone the line named, each once, never one
                // of the line's own addresses, and no more than a group keeps: as the hub seeds them (`seen_in_group`).
                members: [from, ...((r.held as Row[] | undefined) ?? []).map((m) => m.from as Row), ...((conv.participants as Row[] | undefined) ?? [])]
                  .filter((p, i, all) => !!String(p?.address ?? "").trim() && all.findIndex((q) => sameHandle(String(q?.address ?? ""), String(p.address))) === i)
                  .filter((p) => !lineOwnAddresses((rows.channel ?? []).find((l) => l.name === r.line)).some((o) => sameHandle(String(p.address), o)))
                  .slice(0, GROUP_MEMBERS_MOST)
                  .map((p) => ({ channel: r.line, address: String(p.address), ...(p.kind ? { kind: p.kind } : {}), ...(p === from && r.from_name ? { seen_name: r.from_name } : {}) })),
              }
            : {}),
          access: { ...acc, runs_at: runs, approved_at: Date.now(), ...(p ? { preapproval: p.id } : {}), ...(letsIn(acc.tier) ? { sms: true } : {}) },
        };
        const restore = keep("assistant_request", r);
        r.held = left;
        if (!left.length) r.state = "approved";
        r.contact = c.id;
        rows.contact!.push(c);
        const restoreP = p ? keep("preapproval", p) : null;
        if (p) p.state = "used";
        const pages = messages.filter(goes).map((m, i) => ({ seq: i + 1, at: Number(m.at), from: "them" as const, text: String(m.text || "Photo") }));
        threads[`${c.id}:messages`] = { messages: pages, more: false };
        return logged(
          log(`${c.name} approved as ${nameOf(acc)}`, subject(c), () => {
            restore();
            restoreP?.();
            rows.contact = rows.contact!.filter((x) => x.id !== c.id);
          }),
        );
      }
      case "assistant.contact.set_tier": {
        const c = find("contact", String(a.contact));
        if (!c) return no("No such contact.");
        const acc = accessOf(a.access);
        const undo = keep("contact", c);
        c.access = { ...((c.access as Row) ?? {}), ...acc };
        return logged(log(acc.tier === "blocked" ? `Blocked ${c.name}` : `${c.name} set to ${nameOf(acc)}`, subject(c), undo));
      }
      case "assistant.contact.update": {
        const c = find("contact", String(a.contact));
        if (!c) return no("No such contact.");
        const undo = keep("contact", c);
        if (a.runs_at) {
          c.access = { ...((c.access as Row) ?? {}), runs_at: a.runs_at };
          log(`${c.name} moved to ${targetWords(String(a.runs_at), groups(), [], rows.node!) || "another place"}`, subject(c), undo);
        }
        // As the hub: each change logged, undoable, and the last one's entry handed back for its toast's Undo.
        let entry: string | null = null;
        if (a.name && String(a.name) !== String(c.name)) {
          const was = String(c.name);
          c.name = a.name;
          entry = log(`Renamed ${was} to ${String(a.name)}`, subject(c), undo);
        }
        if (typeof a.sms === "boolean" && a.sms !== ((c.access as Row | undefined)?.sms === true)) {
          const { sms: _, ...had } = (c.access as Row | undefined) ?? {};
          c.access = { ...had, ...(a.sms ? { sms: true } : {}) };
          entry = log(`${c.name}: SMS from their number ${a.sms ? "let in" : "held"}`, subject(c), undo);
        }
        // A group's people named in it, as the hub names them: a label in the group alone; empty clears it.
        for (const m of (a.member_names as Row[] | undefined) ?? []) {
          const kept = ((c.members as Row[] | undefined) ?? []).find((x) => x.channel === m.channel && String(x.address) === String(m.address));
          const named = String(m.name ?? "").trim();
          if (!kept || String(kept.name ?? "") === named) continue;
          if (named) kept.name = named;
          else delete kept.name;
          entry = log(named ? `Named ${String(m.address)} ${named} in the group` : `Cleared the name of ${String(m.address)} in the group`, subject(c), undo);
        }
        return entry ? logged(entry) : yes;
      }
      case "assistant.contact.block": {
        if (a.request) {
          const r = find("assistant_request", String(a.request));
          if (!r) return no("No such request.");
          const undo = keep("assistant_request", r);
          r.state = "blocked";
          const from = r.from as Row;
          return logged(log(`Blocked ${String(r.name ?? from.address)}`, { kind: "request", id: String(r.id), name: String(r.name ?? from.address) }, undo));
        }
        const c = find("contact", String(a.contact));
        if (!c) return no("No such contact.");
        const undo = keep("contact", c);
        c.access = { ...((c.access as Row) ?? {}), tier: "blocked", caps: capsOf("blocked") };
        return logged(log(`Blocked ${c.name}`, subject(c), undo));
      }
      case "assistant.contact.add_owner_line": {
        const owner = rows.contact!.find((c) => (c.access as Row | undefined)?.tier === "owner");
        const ch = find("channel", String(a.line), "name");
        if (!owner || !ch) return no("No such channel.");
        const h = normalHandle(handleKindFor(String(ch.kind), String(ch.name)), String(a.handle));
        if (!h) return no("That handle is not one this channel takes.");
        const undo = keep("contact", owner);
        owner.addresses = [...((owner.addresses as Row[]) ?? []), { channel: ch.name, address: h.address, kind: h.kind }];
        log(`Added you on ${lineLabel(String(ch.name))}`, subject(owner), undo);
        return yes;
      }
      case "assistant.contact.preapprove": {
        const ch = find("channel", String(a.line), "name");
        if (!ch) return no("Choose a channel.");
        const h = a.handle ? normalHandle(handleKindFor(String(ch.kind), String(ch.name)), String(a.handle)) : null;
        if (a.handle && !h) return no("That handle is not one this channel takes.");
        if (!h && !a.name_hint) return no("Add a handle or a name.");
        const acc = accessOf(a.access);
        const p: Row = {
          id: id("apv"),
          line: ch.name,
          ...(h ? { handle: h } : {}),
          ...(a.name_hint ? { name_hint: a.name_hint } : {}),
          ...(a.note ? { note: a.note } : {}),
          ...(a.expires_at ? { expires_at: a.expires_at } : {}),
          ...acc,
          runs_at: (a.runs_at as string | undefined) ?? SAFE,
          state: "waiting",
          at: Date.now(),
        };
        rows.preapproval!.unshift(p);
        const who = String(a.name_hint ?? h?.address);
        log(`Pre-approved ${who} on ${lineLabel(String(ch.name))}${h ? "" : ", name only"}, ${nameOf(acc)}`, { kind: "preapproval", id: String(p.id), name: who }, () => {
          rows.preapproval = rows.preapproval!.filter((x) => x.id !== p.id);
        });
        return yes;
      }
      case "assistant.contact.update_preapproval": {
        const p = find("preapproval", String(a.preapproval));
        if (!p) return no("No such pre-approval.");
        const ch = find("channel", String(p.line), "name");
        // As the hub: left out, a field is kept; null or empty clears it; a handle or a name always stays.
        const h = a.handle ? normalHandle(handleKindFor(String(ch?.kind ?? ""), String(p.line)), String(a.handle)) : null;
        if (a.handle && !h) return no("That handle is not one this channel takes.");
        const handle = a.handle !== undefined ? h : (p.handle as Row | undefined);
        const name = a.name_hint !== undefined ? a.name_hint : p.name_hint;
        if (!handle && !name) return no("A pre-approval keeps a handle or a name.");
        const set = (k: string, v: unknown) => (v === null || v === "" ? delete p[k] : (p[k] = v));
        if (a.handle !== undefined) set("handle", h);
        if (a.name_hint !== undefined) set("name_hint", a.name_hint);
        if (a.note !== undefined) set("note", a.note);
        if (a.expires_at !== undefined) set("expires_at", a.expires_at);
        if (a.access) Object.assign(p, accessOf(a.access));
        if (a.runs_at) p.runs_at = a.runs_at;
        return yes;
      }
      case "assistant.contact.revoke_preapproval": {
        const p = find("preapproval", String(a.preapproval));
        if (!p) return no("No such pre-approval.");
        const undo = keep("preapproval", p);
        p.state = "revoked";
        const who = String(p.name_hint ?? (p.handle as Row | undefined)?.address);
        return logged(log(`Revoked the pre-approval for ${who}`, { kind: "preapproval", id: String(p.id), name: who }, undo));
      }
      case "assistant.request.reply_once": {
        const r = find("assistant_request", String(a.request));
        if (!r) return no("No such request.");
        r.replied_once = [...((r.replied_once as Row[]) ?? []), { at: Date.now(), text: a.text }];
        return yes;
      }
      case "assistant.request.dismiss_match": {
        const r = find("assistant_request", String(a.request));
        if (!r || r.state !== "waiting") return no("that request is not waiting");
        // Another took its place since the page read it.
        if (opts.claimMoves && r.maybe === APV_SARA) r.maybe = APV_SECOND;
        if (a.preapproval && a.preapproval !== r.maybe) return no("this could be someone else now: look again");
        r.match_dismissed = true;
        return yes;
      }
      case "assistant.request.reveal": {
        const r = find("assistant_request", String(a.request));
        const m = (r?.held as Row[] | undefined)?.find((x) => x.id === a.message);
        const part = (m?.parts as Row[] | undefined)?.[Number(a.part)];
        if (!part) return no("No such attachment.");
        part.revealed = true;
        return yes;
      }
      case "assistant.policy.set_unknown": {
        const ws = rows.workspace![0]!;
        const undo = keep("workspace", ws);
        const before = String(((ws.assistant as Row).unknown as Row).mode);
        // As the hub: `owner_sms` left out is kept as it was.
        const sms = (a.policy as Row).owner_sms ?? ((ws.assistant as Row).unknown as Row).owner_sms;
        ws.assistant = { ...(ws.assistant as Row), unknown: { ...(a.policy as Row), owner_sms: sms || undefined } };
        const after = String((a.policy as Row).mode);
        if (after !== before) log(`New senders: ${after === "ignore" ? "Ignore" : after === "hold_silent" ? "Hold in Requests" : "Text me to approve"}`, { kind: "policy", id: "workspace", name: "New senders" }, undo);
        return yes;
      }
      case "assistant.line.update": {
        const ch = find("channel", String(a.line), "name");
        if (!ch) return no("No such channel.");
        const line = { ...((ch.line as Row) ?? {}) };
        if (a.debounce !== undefined) line.debounce = a.debounce;
        if (a.unknown !== undefined) {
          if (a.unknown === null) delete line.unknown;
          else line.unknown = a.unknown;
        }
        if (a.paused !== undefined) line.paused = a.paused;
        ch.line = line;
        return yes;
      }
      case "channel.remove": {
        if (!find("channel", String(a.channel), "name")) return no("No such channel.");
        rows.channel = rows.channel!.filter((x) => x.name !== a.channel);
        return yes;
      }
      // Plugins are the demo hub's own rows, never the stand-in's: its page and the list are the same after.
      case "plugin.remove":
        return yes;
      case "channel.style_set": {
        const ch = find("channel", String(a.channel), "name");
        if (!ch) return no("No such channel.");
        if (a.style === undefined || a.style === null) delete ch.style;
        else ch.style = a.style;
        return yes;
      }
      case "contact_channel.style_set":
      case "contact_channel.voice_set": {
        const c = find("contact", String(a.contact));
        if (!c) return no("No such contact.");
        const others = ((c.channels as Row[] | undefined) ?? []).filter((x) => x.channel !== a.channel);
        const had = ((c.channels as Row[] | undefined) ?? []).find((x) => x.channel === a.channel) ?? { channel: a.channel };
        const now = name === "contact_channel.style_set" ? { ...had, style: a.style } : { ...had, voice: a.voice };
        c.channels = [...others, now];
        return yes;
      }
      // Public pill.link cards from a contact's conversation (PC-4): on is kept as nothing, as the hub keeps it.
      case "contact.update": {
        const c = find("contact", String(a.contact));
        if (!c) return no("No such contact.");
        // Logged where it changes, undoable, as the hub logs it, its answer naming the entry.
        let entry: string | null = null;
        if (typeof a.cards_public_links === "boolean" && a.cards_public_links !== (c.cards_public_links !== false)) {
          entry = log(`${c.name}: sharing public pill.link cards turned ${a.cards_public_links ? "on" : "off"}`, subject(c), keep("contact", c));
        }
        if (a.cards_public_links === false) c.cards_public_links = false;
        else if (a.cards_public_links === true) delete c.cards_public_links;
        return entry ? logged(entry) : yes;
      }
      case "contact.remove": {
        const c = find("contact", String(a.contact));
        if (!c) return no("No such contact.");
        rows.contact = rows.contact!.filter((x) => x.id !== c.id);
        // A person's wiki goes with them, as the hub deletes it; a group has none.
        rows.wiki_page = (rows.wiki_page ?? []).filter((x) => x.contact !== c.id);
        return yes;
      }
      case "assistant.routine.toggle": {
        const r = find("routine", String(a.routine));
        if (!r) return no("No such routine.");
        r.state = a.on ? "on" : "off";
        return yes;
      }
      case "assistant.audit.undo": {
        const e = find("audit_entry", String(a.entry));
        const undo = undos.get(String(a.entry));
        if (!e || !undo || e.undone_at) return no("That change can no longer be undone.");
        undo();
        undos.delete(String(a.entry));
        e.undone_at = Date.now();
        return yes;
      }
      // Public pill.link shares from the Assistant (PC-3): kept on the workspace's assistant settings, as the hub keeps it.
      case "card.set_public_links": {
        if (a.project) return no("Not in the stand-in: a project's");
        const w = rows.workspace![0]!;
        w.assistant = { ...((w.assistant as Row | undefined) ?? {}), allow_public_pill_links: a.allow === true };
        return yes;
      }
      default:
        return no(`Not in the stand-in: ${name}`);
    }
  };

  // What was there before today: changes the stand-in starts with.
  log("Sam moved to Home Server, Isolated VM", { kind: "contact", id: SAM, name: "Sam" }, null);
  rows.audit_entry![0]!.at = ago(1, 17, 20);
  log("Pre-approved Haddad Dental on iMessage, Read only", { kind: "preapproval", id: APV_HADDAD, name: "Haddad Dental" }, null);
  rows.audit_entry![0]!.at = ago(1, 18, 5);
  log("Blocked +1 555 0142", { kind: "contact", id: SPAM, name: "+1 555 0142" }, null);
  rows.audit_entry![0]!.at = ago(1, 22, 40);
  // A first visit has no contacts to have changed.
  const fam = find("contact", FAMILY);
  if (fam) {
    const before = keep("contact", { ...fam, access: { ...(fam.access as Row), tier: "trusted", caps: capsOf("trusted") } });
    log("Family group set to Read only", subject(fam), before);
    rows.audit_entry![0]!.at = today(9, 12);
  }

  // A revealed held photo's bytes, as the hub serves one: a 1x1 PNG. One not revealed is refused.
  const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=";
  const attachment: Fixture["attachment"] = (a) => {
    const r = find("assistant_request", a.request);
    const m = (r?.held as Row[] | undefined)?.find((x) => x.id === a.message);
    const part = (m?.parts as Row[] | undefined)?.[a.part];
    if (!part?.revealed) throw new Error("not revealed");
    attachmentReads.push({ ...a });
    return { media_type: "image/png", bytes_b64: PNG };
  };

  return { rows: rows as unknown as Fixture["rows"], ...(opts.placesUnread ? { placesUnread: true } : {}), ...(opts.slow ? { slow: opts.slow } : {}), ...(opts.rowsLate ? { rowsLate: opts.rowsLate } : {}), threads, apply, attachment };
}
