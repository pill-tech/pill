// The In-app channel (`dev.pill.inapp`): the member texting their assistant right inside Pill, as on a phone's
// messages app. Pure: what the hub's feed (`channel.in_app_feed`) says, laid out as the chat draws it. The member's own
// messages stand on the right in the accessible blue (`out`), the assistant's on the left (`in`). Consecutive
// messages of one side within `RUN_GAP_MS` stack as one run: tight corners between them, the tail on the last. A gap
// of `STAMP_GAP_MS` (or a new day) puts a centred stamp before the next message. Tapbacks are six named reactions,
// drawn as vector marks (`InAppChat.tsx`), never as emoji characters; an emoji the hub keeps is read as its name.

import { hm } from "../times";
import { localeNow } from "../i18n/current";
import { dayWords, timeWords } from "../i18n/timeWords";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/chat";
import { isCadImage, isPictureType } from "../deliverables/adapters/routing";
import { readFeedCard } from "./cards";
import type { FeedCard } from "./cards";

/** The built-in plugin the In-app channel runs on. */
export const IN_APP_PLUGIN = "dev.pill.inapp";

/** Whether a channel row runs on the In-app plugin. */
export const isInAppChannel = (row: { plugin?: unknown } | null | undefined): boolean => String(row?.plugin ?? "") === IN_APP_PLUGIN;

/** Whether an In-app channel row is one the member can text on: on, and not half made. */
export function inAppOn(row: Record<string, unknown> | null | undefined): boolean {
  if (!row || !isInAppChannel(row)) return false;
  if (row.setting_up === true) return false;
  const line = (row.line ?? {}) as Record<string, unknown>;
  return line.paused !== true && row.paused !== true;
}

/** A file a message carries, as the feed says it. */
export interface FeedFile {
  id: string;
  name: string;
  media_type: string;
  image: boolean;
  /** A picture drawn from this page (`data:` or `blob:`), never read from the hub: the stand-in's only. */
  src?: string;
}

/** One message of the conversation, as the feed says it. */
export interface FeedMessage {
  message_id: string;
  side: "out" | "in";
  text: string;
  attachments: FeedFile[];
  reply_to?: string;
  at: number;
  edited_text?: string;
  unsent?: boolean;
  read_at?: number;
  client_msg_id?: string;
  /** Sent from this device and not yet answered by the hub (an optimistic echo). Never from the hub. */
  pending?: boolean;
  /** Sent from this device and refused: the words stay, with Try again. Never from the hub. */
  failed?: string;
  /** Sent from this device while its spoken words were still being written down: goes once they are. Never from the hub. */
  transcribing?: boolean;
  /** Its spoken words failed (`failed` says why): Try again only while the recording is kept (`retryable`). */
  spokenFailed?: { retryable: boolean };
  /** A pill.link card the assistant sent: drawn by its id (`InAppCard.tsx`), its view as it is now. */
  card?: FeedCard;
}

export interface FeedReaction {
  emoji: string;
  by: "member" | "assistant";
  at: number;
}

/** `channel.in_app_feed`: the member's In-app conversation, oldest first. */
export interface Feed {
  rev: number;
  channel: string | null;
  thread: string | null;
  messages: FeedMessage[];
  reactions: Record<string, FeedReaction[]>;
  typing: boolean;
  /** The channel is paused: nothing is sent on it until it is turned on. */
  paused?: boolean;
  /** When the assistant's newest message came, whatever `after` and `limit` asked (none yet: null). */
  newest_in_at?: number | null;
  /** How far the member has read the chat, synced across his devices (`Member.in_app_read_at`); none kept: null. */
  in_app_read_at?: number | null;
  /** How many of the assistant's messages since he has not read, of the whole chat; an older hub says none: null. */
  unread_count?: number | null;
}

export const EMPTY_FEED: Feed = { rev: 0, channel: null, thread: null, messages: [], reactions: {}, typing: false };

/** The six tapbacks, in the order the bar offers them. */
export type Tapback = "love" | "like" | "dislike" | "laugh" | "emphasize" | "question";
export const TAPBACKS: readonly Tapback[] = ["love", "like", "dislike", "laugh", "emphasize", "question"];
export const TAPBACK_NAMES: Readonly<Record<Tapback, string>> = {
  get love() { return t("chat.tap.love"); },
  get like() { return t("chat.tap.like"); },
  get dislike() { return t("chat.tap.dislike"); },
  get laugh() { return t("chat.tap.laugh"); },
  get emphasize() { return t("chat.tap.emphasize"); },
  get question() { return t("chat.tap.question"); },
};

/** The emoji a reaction may be kept as, each read as its tapback. */
const EMOJI: ReadonlyArray<[Tapback, readonly string[]]> = [
  ["love", ["\u2764\ufe0f", "\u2764", "\u2665\ufe0f", "\u2665", "\ud83d\udc96", "\ud83d\ude0d", "heart"]],
  ["like", ["\ud83d\udc4d", "\ud83d\udc4d\ud83c\udffb", "\ud83d\udc4d\ud83c\udffc", "\ud83d\udc4d\ud83c\udffd", "\ud83d\udc4d\ud83c\udffe", "\ud83d\udc4d\ud83c\udfff", "thumbsup", "+1"]],
  ["dislike", ["\ud83d\udc4e", "thumbsdown", "-1"]],
  ["laugh", ["\ud83d\ude02", "\ud83e\udd23", "\ud83d\ude06", "haha", "ha"]],
  ["emphasize", ["\u203c\ufe0f", "\u203c", "\u2757", "!!", "!"]],
  ["question", ["\u2753", "\u2754", "?"]],
];

/** The tapback a kept reaction is: by its name, or by an emoji that means it. Null for one no tapback means. */
export function tapbackOf(emoji: string): Tapback | null {
  const e = emoji.trim().toLowerCase();
  if ((TAPBACKS as readonly string[]).includes(e)) return e as Tapback;
  for (const [t, all] of EMOJI) if (all.includes(e)) return t;
  return null;
}

/** A message's reactions as its corner draws them: each tapback once, the newest first, and whether the member gave it. */
export interface Badge {
  tapback: Tapback;
  mine: boolean;
  count: number;
}

/** What one message's reactions show, newest tapback first (the corner shows the first, the rest under it). */
export function badgesOf(reactions: readonly FeedReaction[] | undefined): Badge[] {
  const by = new Map<Tapback, { mine: boolean; count: number; at: number }>();
  for (const r of reactions ?? []) {
    const t = tapbackOf(r.emoji);
    if (!t) continue;
    const had = by.get(t) ?? { mine: false, count: 0, at: 0 };
    by.set(t, { mine: had.mine || r.by === "member", count: had.count + 1, at: Math.max(had.at, r.at) });
  }
  return [...by.entries()].sort((a, b) => b[1].at - a[1].at).map(([tapback, v]) => ({ tapback, mine: v.mine, count: v.count }));
}

/** The member's own tapback on a message, if any: pressing it again takes it off. */
export function mineOn(reactions: readonly FeedReaction[] | undefined): Tapback | null {
  const mine = [...(reactions ?? [])].filter((r) => r.by === "member").sort((a, b) => b.at - a.at)[0];
  return mine ? tapbackOf(mine.emoji) : null;
}

/** Messages of one side this close together stack as one run. */
export const RUN_GAP_MS = 2 * 60_000;
/** A quiet this long before a message puts a stamp over it. */
export const STAMP_GAP_MS = 15 * 60_000;

/** Where a bubble stands in its run: alone, first, between, last. The tail is on `solo` and `last`. */
export type Place = "solo" | "first" | "mid" | "last";

/** One bubble as drawn. */
export interface Bubble {
  key: string;
  message: FeedMessage;
  place: Place;
  tail: boolean;
  /** Reactions on it, a badge at its outer top corner: room is made above it. */
  badges: Badge[];
  /** The message it replies to, as its quote reads. */
  quote: { id: string; text: string } | null;
}

/** A run of one side's bubbles; `cue` under the run (the member's last message only): `Delivered` or `Read 09:43`. */
export interface Run {
  kind: "run";
  key: string;
  side: "out" | "in";
  bubbles: Bubble[];
  cue: string | null;
}
export type Line = { kind: "stamp"; key: string; text: string } | Run | { kind: "typing"; key: string };

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/** The day a stamp names: Today, Yesterday, a weekday within the week, else the date (with the year when not this one). */
export function dayWord(at: number, nowAt: number): string {
  const d = new Date(at);
  const n = new Date(nowAt);
  const start = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((start(n) - start(d)) / 86_400_000);
  if (days <= 0) return t("chat.today");
  if (days === 1) return t("chat.yesterday");
  const say = timeWords(localeNow());
  if (days < 7) return say ? say("weekdays").split(" ")[d.getDay()]! : DAYS[d.getDay()]!;
  if (say) return dayWords(say, d, d.getFullYear() !== n.getFullYear());
  return `${d.getDate()} ${MONTHS[d.getMonth()]}${d.getFullYear() === n.getFullYear() ? "" : ` ${d.getFullYear()}`}`;
}

/** A stamp's words: the day and the time, `Today 09:41`. */
export const stampWord = (at: number, nowAt: number): string => `${dayWord(at, nowAt)} ${hm(at)}`;

/** What a message says as its words: its edit, or "Unsent" for one taken back. */
export const wordsOf = (m: FeedMessage): string => (m.unsent ? "" : (m.edited_text ?? m.text));

/** A message with nothing to draw: no words (whitespace is none), no attachment, no card, not taken back, not refused,
 *  not still being written down. It has no bubble, so no empty group the keyboard would stop on (#41843 R-3). A refused
 *  one keeps its Try again and Delete. A card is its own message with no words (`InAppCard.tsx`): never blank, and
 *  counted unread as any other. */
export const blank = (m: FeedMessage): boolean => !m.unsent && !m.failed && !m.transcribing && !wordsOf(m).trim() && !m.attachments.length && !m.card;

/** The feed where cards are not drawn (`cardsOnHub`): a card's message says its title as words, as an app from before
 *  cards draws it, so it is no empty bubble and what is drawn is what is counted unread. The same feed when it holds none. */
export function withoutCards(feed: Feed): Feed {
  if (!feed.messages.some((m) => m.card)) return feed;
  const messages = feed.messages.map((m): FeedMessage => {
    if (!m.card) return m;
    const { card, ...rest } = m;
    return m.unsent || wordsOf(m).trim() ? rest : { ...rest, text: card.view?.title || card.title || t("chat.card") };
  });
  return { ...feed, messages };
}

/** A short quote of a message, for a reply: its words, else its file's name, else that it was a photo. */
export function quoteOf(m: FeedMessage | undefined): string {
  if (!m) return t("chat.notLoaded");
  if (m.unsent) return t("chat.unsentMessage");
  const w = wordsOf(m).trim().replace(/\s+/g, " ");
  if (w) return w.length > 120 ? `${w.slice(0, 119).trimEnd()}\u2026` : w;
  if (m.card) return m.card.view?.title || m.card.title || t("chat.card");
  const f = m.attachments[0];
  if (!f) return t("chat.aMessage");
  return f.image ? t("chat.photo") : f.name || t("chat.file");
}

/**
 * The cue under the member's last message: `Read 09:43` once the assistant's turn took it, else `Delivered` once the hub
 * has it. Nothing while it is on its way, or for one refused (it says so itself).
 */
export function cueOf(m: FeedMessage): string | null {
  if (m.side !== "out" || m.pending || m.failed) return null;
  return m.read_at ? t("chat.read", { time: hm(m.read_at) }) : t("chat.delivered");
}

/** The conversation laid out: stamps, runs of bubbles, and the assistant writing at the foot. */
export function layout(feed: Pick<Feed, "messages" | "reactions" | "typing">, nowAt: number, opts: { typing?: boolean } = {}): Line[] {
  const lines: Line[] = [];
  // A reply still quotes a blank message ("Message"); only its bubble is left out.
  const byId = new Map(feed.messages.map((m) => [m.message_id, m]));
  const shown = feed.messages.filter((m) => !blank(m));
  const lastOut = [...shown].reverse().find((m) => m.side === "out");
  let run: Run | null = null;
  let prev: FeedMessage | null = null;
  for (const m of shown) {
    const gap = prev ? m.at - prev.at : Infinity;
    const newDay = prev ? new Date(prev.at).toDateString() !== new Date(m.at).toDateString() : true;
    if (!prev || gap >= STAMP_GAP_MS || newDay) {
      lines.push({ kind: "stamp", key: `st-${m.client_msg_id ?? m.message_id}`, text: stampWord(m.at, nowAt) });
      run = null;
    }
    // A reply always starts a bubble of its own run: its quote stands over it.
    if (!run || run.side !== m.side || gap > RUN_GAP_MS || m.reply_to) {
      // Keyed as its first bubble is, so a run a send begins never draws again on the hub's answer (m4).
      run = { kind: "run", key: `run-${m.client_msg_id ?? m.message_id}`, side: m.side, bubbles: [], cue: null };
      lines.push(run);
    }
    const quoted = m.reply_to ? byId.get(m.reply_to) : undefined;
    run.bubbles.push({
      // One bubble from the echo drawn at once to the hub's copy: keyed by the id this device made, where it made one.
      key: m.client_msg_id ? `c-${m.client_msg_id}` : m.message_id,
      message: m,
      place: "solo",
      tail: false,
      badges: badgesOf(feed.reactions[m.message_id]),
      quote: m.reply_to ? { id: m.reply_to, text: quoteOf(quoted) } : null,
    });
    if (lastOut && m === lastOut) run.cue = cueOf(m);
    prev = m;
  }
  for (const line of lines) {
    if (line.kind !== "run") continue;
    const n = line.bubbles.length;
    line.bubbles.forEach((b, i) => {
      b.place = n === 1 ? "solo" : i === 0 ? "first" : i === n - 1 ? "last" : "mid";
      b.tail = i === n - 1;
    });
    // A cue belongs under the run that holds the member's last message only.
    if (line.cue && !line.bubbles.some((b) => b.message === lastOut)) line.cue = null;
  }
  if (opts.typing ?? feed.typing) lines.push({ kind: "typing", key: "typing" });
  return lines;
}

/** How many of the assistant's messages came after `seenAt` (the sidebar's count). */
export function unreadOf(messages: readonly FeedMessage[], seenAt: number): number {
  return messages.filter((m) => m.side === "in" && !m.unsent && !blank(m) && m.at > seenAt).length;
}

/** What the count's last read of the feed said: its messages (those after the mark it asked from), and the hub's count. */
export interface UnreadRead {
  messages: readonly FeedMessage[];
  /** The hub's `unread_count`, of the whole chat by its mark; null from an older hub. */
  count: number | null;
  /** The mark the hub counted from (`in_app_read_at`). */
  readAt: number | null;
}

/**
 * The member's unread count, as every screen of his shows it: the hub's (`unread_count`), unless this device has read
 * further than the hub had when it counted (the chat just opened here, its mark on its way): then the messages after
 * that mark, at once. No mark at all (never read, nothing delivered since In-app counts) and an older hub: none.
 */
export function unreadNow(got: UnreadRead | null, readAt: number | null): number {
  if (!got || got.count === null || readAt === null) return 0;
  if (got.readAt === null || readAt > got.readAt) return Math.min(got.count, unreadOf(got.messages, readAt));
  return got.count;
}

/** The newer of two marks, either of which may be none. */
export const laterMark = (a: number | null, b: number | null): number | null => (a === null ? b : b === null ? a : Math.max(a, b));

/** The number a badge draws: none at zero, `99+` past 99. */
export const badgeText = (n: number): string | null => (n > 0 ? (n > 99 ? "99+" : String(n)) : null);

/**
 * The feed with what this device sent and the hub has not answered yet put in, each once: an echo the hub's feed already
 * holds (by `client_msg_id`) is dropped, so a send never shows twice. Pending echoes stand after the hub's messages.
 */
export function withPending(feed: Feed, pending: readonly FeedMessage[]): Feed {
  if (!pending.length) return feed;
  const known = new Set(feed.messages.map((m) => m.client_msg_id).filter(Boolean));
  const ids = new Set(feed.messages.map((m) => m.message_id));
  const extra = pending.filter((p) => !(p.client_msg_id && known.has(p.client_msg_id)) && !ids.has(p.message_id));
  return extra.length ? { ...feed, messages: [...feed.messages, ...extra] } : feed;
}

/** A feed as the hub answered it, read defensively: anything missing is empty, never a throw. */
export function readFeed(raw: unknown): Feed {
  const a = (raw && typeof raw === "object" ? raw : {}) as Record<string, unknown>;
  const s = (v: unknown) => (typeof v === "string" ? v : "");
  const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : 0);
  const files = (v: unknown): FeedFile[] =>
    (Array.isArray(v) ? v : []).flatMap((f) => {
      const o = (f && typeof f === "object" ? f : {}) as Record<string, unknown>;
      const id = s(o.id);
      if (!id) return [];
      const media = s(o.media_type);
      const src = s(o.src);
      return [{ id, name: s(o.name), media_type: media, image: o.image === true ? !isCadImage(media) : o.image === undefined && isPictureType(media), ...(/^(data|blob):/.test(src) ? { src } : {}) }];
    });
  const messages: FeedMessage[] = (Array.isArray(a.messages) ? a.messages : []).flatMap((m) => {
    const o = (m && typeof m === "object" ? m : {}) as Record<string, unknown>;
    const id = s(o.message_id);
    if (!id) return [];
    return [
      {
        message_id: id,
        side: o.side === "out" ? "out" : "in",
        text: s(o.text),
        attachments: files(o.attachments),
        ...(s(o.reply_to) ? { reply_to: s(o.reply_to) } : {}),
        at: n(o.at),
        ...(typeof o.edited_text === "string" ? { edited_text: o.edited_text } : {}),
        ...(o.unsent === true ? { unsent: true } : {}),
        ...(n(o.read_at) ? { read_at: n(o.read_at) } : {}),
        ...(s(o.client_msg_id) ? { client_msg_id: s(o.client_msg_id) } : {}),
        ...(readFeedCard(o.card) ? { card: readFeedCard(o.card)! } : {}),
      } satisfies FeedMessage,
    ];
  });
  messages.sort((x, y) => x.at - y.at);
  const reactions: Record<string, FeedReaction[]> = {};
  const r = (a.reactions && typeof a.reactions === "object" ? a.reactions : {}) as Record<string, unknown>;
  for (const [id, list] of Object.entries(r)) {
    reactions[id] = (Array.isArray(list) ? list : []).flatMap((x) => {
      const o = (x && typeof x === "object" ? x : {}) as Record<string, unknown>;
      return s(o.emoji) ? [{ emoji: s(o.emoji), by: o.by === "member" ? ("member" as const) : ("assistant" as const), at: n(o.at) }] : [];
    });
  }
  return {
    rev: n(a.rev),
    channel: s(a.channel) || null,
    thread: s(a.thread) || null,
    messages,
    reactions,
    typing: a.typing === true,
    ...(a.paused === true ? { paused: true } : {}),
    newest_in_at: typeof a.newest_in_at === "number" && Number.isFinite(a.newest_in_at) ? a.newest_in_at : null,
    in_app_read_at: typeof a.in_app_read_at === "number" && Number.isFinite(a.in_app_read_at) ? a.in_app_read_at : null,
    unread_count: typeof a.unread_count === "number" && Number.isInteger(a.unread_count) && a.unread_count >= 0 ? a.unread_count : null,
  };
}

// ------------------------------------------------------------------ when to read the feed again

/**
 * What the open chat's feed is read again on: the In-app channel's row (its revision moves on every In-app change: a
 * send either way, a tapback, an edit, an unsend) and the assistant thread's state (its turn starting or ending: the
 * dots). Never the thread's own revision, which moves with every step of a turn's work. Null with no channel.
 */
export function feedKey(channel: { name?: unknown; rev?: unknown } | null | undefined, thread: { state?: unknown } | null | undefined): string | null {
  if (!channel) return null;
  return `${String(channel.name ?? "")}\u0001${String(channel.rev ?? "")}\u0001${String(thread?.state ?? "")}`;
}

/** What Home's count is read again on: the channel's revision, and the member's read mark. */
export function unreadKey(channel: { name?: unknown; rev?: unknown } | null | undefined, seen: number | null): string | null {
  if (!channel) return null;
  return `${String(channel.name ?? "")}\u0001${String(channel.rev ?? "")}\u0001${seen ?? "none"}`;
}

/**
 * A read asked only when its key moves on: `read(channel)` is called for a key it was not called for last, never
 * twice for the same one. Says whether it read.
 */
export function refetchOn<C, T>(key: (channel: C, thread: T) => string | null, read: (channel: C) => void): (channel: C, thread: T) => boolean {
  let last = "";
  return (channel, thread) => {
    const k = key(channel, thread);
    if (!k || k === last) return false;
    last = k;
    read(channel);
    return true;
  };
}

/** What the screen says of the In-app chat, for whether it is on screen and whether it is in use. */
export interface ChatScreen {
  /** The screen the address names (`place().screen.kind`). */
  screen: string;
  /** A phone with its root list up over the screen (`phone() && drawer()`): the chat is under it, not on screen. */
  covered: boolean;
  /** The App lock is up. */
  locked: boolean;
  /** This screen is in front and focused, as the runtime tells the hub (`BridgeRuntime.onFocus`). */
  focused: boolean;
  /** The app is in front (`isForeground`): its page shown, or a phone's app back in front while its page still says hidden. */
  visible: boolean;
}

/** The In-app chat is on screen: its screen, not under a phone's root list, not behind the App lock (the hub's focus surface). */
export const chatOnScreen = (s: ChatScreen): boolean => s.screen === "in-app" && !s.covered && !s.locked;

/**
 * The In-app chat is in use: on screen, and the app in front and focused. Only then is it read
 * (`member.mark_in_app_read`), which takes its notifications off every device of the member's.
 */
export const chatInUse = (s: ChatScreen): boolean => chatOnScreen(s) && s.focused && s.visible;

/** Reads the chat up to its newest assistant message when it is in use, and only then; says whether it did. */
export function markWhenInUse(inUse: boolean, newestIn: number, mark: (at: number) => void): boolean {
  if (!inUse || !(newestIn > 0)) return false;
  mark(newestIn);
  return true;
}

/**
 * Where a `pill://thread/<id>` link lands (a notification tapped, a deep link): the assistant's own thread opens the
 * In-app chat while In-app is on, as the reply it announces was said there (P2-2). Any other target, or In-app off or
 * paused: null, and the link opens as it always did.
 */
export function inAppLinkHash(target: { kind: string; id?: string }, assistantThread: string | null, on: boolean): string | null {
  if (!on || !assistantThread) return null;
  return (target.kind === "thread" || target.kind === "discussion") && target.id === assistantThread ? "#/in-app" : null;
}
