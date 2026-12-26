// A channel conversation (section 7.8, The chat): one contact, or one group, on one channel, and only what was said
// there. Their messages that came in on the channel, and what the assistant sent them (each `channel.send` the record
// kept, `channel.sent`), every thread of theirs stitched oldest first into one transcript that opens at its foot. What
// the thread did to get there (its words, steps, asks, a message typed in the app) is the full thread's: "Full thread"
// in the foot opens it, and each thread in the contact column opens its own.
//
// The screen is read, never written in: the foot is one line, "Read only. Your assistant answers here.", and the way
// to the full thread, with no field and no send button anywhere. The bar has Back to the contact's page on both
// frames, the name with "On {channel}" under it ("{channel} group, {people}" for a group), the pencil that renames the
// contact in place, and, while the contact column is not shown, "About this contact". The transcript is one centred
// reading column of 760px; from 880px of the pane itself (measured here, never the window) a contact column of 288px
// stands at its end, and under that it is a sheet. Runs stand on the reader's side (`part.side`): what the reader's
// side sent at the end, the rest at the start; the assistant's are a line with no ground, theirs on the panel's ground. In a group each member's run is named once, over its first bubble, by the
// name worked out as it is drawn (`senderLabel`, as the hub tells senders apart), so a new name shows on every past run
// at once; a name they gave the line themselves is marked `~`, their handle on hover.
//
// What the record does not say is not drawn: when a message was read, a voice note's sound, a message that did not go
// (gap G16), a file's size (gap G17). A member's own name in a group and the name a channel sent with a message are gap
// G44: read when the hub sends them, and left out cleanly when it does not.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row, SentOnChannel } from "@pill/sync";
import { goBack, openThread, phone, previousPlace } from "../route";
import type { Place } from "../route";
import { detailBack } from "../shell/wideBack";
import { liveNames, placeLabel } from "../shell/backLabel";
import { link, status, the, usePage, useRow, useRows, useThread, warm } from "../sync";
import { hubExhaustion } from "../paging";
import { FOOT_PX, PAGE_SETTLE_MS, handScroll, keepScroll, rowsLanded } from "./chatScroll";
import type { Keeper } from "./chatScroll";
import { Ic, Stamp, fullTime, str } from "../ui";
import { read } from "../thread/blocks";
import { Btn, Empty, Facts, Fail, IconBtn, List, Row as KitRow, Sec, Sheet, Skeleton } from "../kit";
import type { Fact } from "../kit";
import { TIER_NAME, tierOf } from "../assistant/logic";
import { act, auditOf } from "../assistant/data";
import { AssistantAvatar, useAssistantPicture } from "../assistant/AssistantAvatar";
import type { Acted } from "../assistant/data";
import { toast } from "../kit/Toast";
import { CHAT_WORDS, MAX_AUTO_PAGES, autoPaging, chatSub, chatTitle, effectiveRunning, emptyLine, feedReady, isConversationThread, isGroup, memberNamesOf, memberShown, membersOf, namesMembers, namesSender, noChatText, partsOf, startedRev, stitch } from "./parts";
import type { ChatOf, Member, Naming, Part, Side } from "./parts";
import { REMOVED, addressOn, channelMark, isContactId, originOf, ownOn, presetName, styleFor } from "./chat";
import { SelectionMenu } from "../thread/SelectionMenu";
import { shownAddress } from "../settings/channelPlugins";
import { memberNameArgs, renameArgs, senderHover, senderLabel, senderParts, senderWords } from "./group";
import type { SenderLabel } from "./group";
import { SenderName, namedAt, senderNaming } from "./SenderName";
import type { SenderNaming } from "./SenderName";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";
import { FindBar, FindButton } from "../thread/search/FindBar";
import { useThreadSearch } from "../thread/search/useThreadSearch";
import { matchesIn, searchableThread } from "../thread/search/model";
import type { FindHit } from "../thread/search/model";

/** A change done, said in a toast with Undo where the hub logged one; a refusal is handed back for the field to say. */
function done(out: Acted, words: string): Acted {
  if (!out.ok) return out;
  const entry = auditOf(out);
  toast(
    words,
    entry
      ? {
          label: "Undo",
          run: () => void act("assistant.audit.undo", { entry }).then((r) => toast(r.ok ? "Undone" : r.reason)),
        }
      : undefined,
  );
  return out;
}

/** Threads shown at first, and how many more each load of older ones adds. */
const SHOWN = 3;

const day = (at: number) => {
  const d = new Date(at);
  const today = new Date();
  const yesterday = new Date(today.getTime() - 86_400_000);
  const same = (a: Date, b: Date) => a.toDateString() === b.toDateString();
  if (same(d, today)) return "Today";
  if (same(d, yesterday)) return "Yesterday";
  return d.toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short" });
};
const hhmm = (at: number) => new Date(at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
/** A thread in the contact column: today's by the word, this week's by its day, older by its date. */
const when = (at: number) => {
  if (!at) return "";
  const d = day(at);
  if (d === "Today" || d === "Yesterday") return d;
  return Date.now() - at < 6 * 86_400_000 ? new Date(at).toLocaleDateString("en-GB", { weekday: "short" }) : new Date(at).toLocaleDateString("en-GB", { day: "numeric", month: "short" });
};
const titleOf = (t: Row | null | undefined) => str(t?.title) || "Thread";
/** Whether two parts are one speaker's, back to back: both said, by the same one, on the same side (in a group, the same member). */
const sameSpeaker = (a: Part, b: Part): boolean =>
  a.kind === "msg" && b.kind === "msg" && a.who === b.who && a.side === b.side && (a.sender ?? a.from ?? "") === (b.sender ?? b.from ?? "");

/** Where a feed's transcript stands, for reading earlier as the chat is scrolled up: whether older pieces can be read, whether a page is out, and the way to read one. */
export type Pager = { more: () => void; hasMore: boolean; loading: boolean };

/**
 * One of the chat's threads, drawn by the sheet: what was said in it on the channel, handed up as it changes. Its
 * transcript and its sends are its own reads; the sheet stitches every thread's into one conversation. A window that
 * holds nothing said on the channel reads back older pieces by itself (`autoPaging`), at most `MAX_AUTO_PAGES`; where
 * its transcript stands is handed up too (`onPager`), for the chat to read on as it nears its top. Exported for its test
 * (test/channel-chat-feed.test.mjs), which runs it under Solid's browser builds: it draws nothing itself.
 */
export function ThreadFeed(props: {
  thread: Row;
  chat: ChatOf;
  report: (thread: string, parts: Part[] | null) => void;
  onPager?: (thread: string, pager: Pager | null) => void;
  /** The newest rev of the threads it began that the copy holds (`startedRev`): their sends are its own too. */
  startedRev?: number;
}): JSX.Element {
  // Through a memo: the row changes with every move of its thread, its id never.
  const id = createMemo(() => str(props.thread.id));
  const { window, more } = useThread(id);
  const pieces = () => window()?.pieces ?? [];
  // A session divider (its context cleared or rotated) or a handoff is the thread's own, never said on the channel.
  const turns = createMemo(() => read(pieces()).filter((t) => t.kind !== "divider" && t.kind !== "handoff"));
  // Through a memo: the status says much more than whether the line is open, and changes far more often.
  const lineOpen = createMemo(() => status()?.line === "open");
  const rowRev = () => Number(props.thread.rev ?? 0);
  // The turn the transcript last ended, by its part and end, once the transcript has come (null before): its reply
  // was sent before the end mark, which can come ahead of the row's move, so its sends are asked for again then too.
  const lastEnded = createMemo((): string | null => {
    const w = window();
    if (!w || (w.loading && w.pieces.length === 0)) return null;
    const last = turns()[turns().length - 1];
    return last?.kind === "ag" && last.how !== null ? `${last.key}:${last.end}` : "";
  });
  // The one the transcript came with asks nothing more: the ask made on opening, before it came, covers it.
  const openedOn = createMemo<string | null>((was) => was ?? lastEnded());
  const endedSince = () => {
    const e = lastEnded();
    return e === null || e === openedOn() ? "" : e;
  };
  // What it sent on the channel, asked for once the line is open and again whenever its row moves (a send writes to
  // it), a thread it began moves (`startedRev`: a helper's send to the member writes no row at all, so this follows the
  // helper's own row, which moves with its progress about once a second while it runs and at its turn's end) or a turn
  // ends, the newest answer kept. `sentSettled`: an answer (or a failure) has come; `sentPending`: the
  // newest ask is out; `sentTriedRev`: the row's rev the newest settled ask was made at.
  const [sent, setSent] = createSignal<{ rev: number; sent: SentOnChannel[] }>({ rev: -1, sent: [] });
  const [sentSettled, setSentSettled] = createSignal(false);
  const [sentPending, setSentPending] = createSignal(false, { ownedWrite: true });
  const [sentTriedRev, setSentTriedRev] = createSignal(-1);
  let sentReq = 0;
  // Through a memo: an effect runs whenever what it reads moves, a memo only when its value does.
  const sentKey = createMemo(() => (lineOpen() ? `${id()}\u0001${rowRev()}\u0001${endedSince()}\u0001${Number(props.startedRev ?? 0)}` : null));
  createEffect(
    sentKey,
    // The thread and rev asked at come in the key: read here, outside the compute, they would not be tracked.
    (key) => {
      if (!key) return;
      const [thread = "", at = "0"] = key.split("\u0001");
      const rev = Number(at);
      const seq = ++sentReq;
      setSentPending(true);
      the()
        .channelSent(thread)
        .then((g) => {
          if (g.thread === thread) setSent((was) => (g.rev >= was.rev ? { rev: g.rev, sent: g.sent } : was));
        })
        .catch(() => undefined)
        .finally(() => {
          setSentSettled(true);
          // Only the newest ask says where the sends stand: an older one settling late never clears a newer one.
          if (seq !== sentReq) return;
          setSentPending(false);
          setSentTriedRev((was) => Math.max(was, rev));
        });
    },
  );
  // Drawn only beside the transcript: none before its pieces have come, and, where the window starts after the
  // thread's start, none older than its first piece held, so they never gather above the first message drawn.
  const shownSent = createMemo(() => {
    const held = pieces();
    if (held.length === 0) return [];
    // The first piece held is its block's first said (`firstAt`): text that joined since keeps when it began.
    const head = held[0]!;
    const from = (window()?.after ?? 0) > 0 ? Number(head.firstAt ?? head.at ?? 0) : -Infinity;
    return sent().sent.filter((s) => s.at >= from);
  });
  const rowRunning = () => str(props.thread.state) === "running";
  // Once its row has said running here, it settles only when its sends have caught up with the row's newest rev: the
  // row can stop and move in one push, before the ask for the reply it sent has gone out.
  const catchingUp = () => lineOpen() && (sentPending() || sentTriedRev() < rowRev());
  const settlingAfterRun = createMemo<boolean>((was) => rowRunning() || (!!was && catchingUp()));
  // Through a memo: each ask going out and coming back moves what it reads, seldom whether it runs.
  const running = createMemo(() =>
    effectiveRunning({ rowRunning: rowRunning(), settlingAfterRun: settlingAfterRun(), lineOpen: lineOpen(), sentPending: sentPending(), sentTriedRev: sentTriedRev(), rowRev: rowRev() }),
  );
  // The newest of every send fetched, before any is left out (by when, channel or person): a turn's end mark says the
  // newest send of the thread, so a second send that is not drawn here still says the turn's sends are all in.
  const sentMaxSeq = createMemo(() => sent().sent.reduce((m, s) => Math.max(m, s.seq), 0));
  const parts = createMemo(() => partsOf(turns(), props.chat, shownSent(), running(), sentMaxSeq(), pieces()));
  const msgs = createMemo(() => parts().filter((p) => p.kind === "msg").length);
  // A window holding nothing said here reads back older pieces by itself: each page asked once, at the window's start
  // (`after`) it was asked at, once its sends have answered, at most `MAX_AUTO_PAGES` as it opens. Each load of
  // older ones (`stepMore`) reads on the same way: up to `MAX_AUTO_PAGES` more, until one more message said here has come.
  // `autoPaged`: how many were asked; `askedAt`: the start the newest was asked at, until the window moves past it;
  // `targetMsgs`: the messages it reads back for; `burstLimit`: how many pages it may have asked by then.
  const [autoPaged, setAutoPaged] = createSignal(0, { ownedWrite: true });
  const [askedAt, setAskedAt] = createSignal<number | null>(null, { ownedWrite: true });
  const [targetMsgs, setTargetMsgs] = createSignal(1, { ownedWrite: true });
  const [burstLimit, setBurstLimit] = createSignal(MAX_AUTO_PAGES, { ownedWrite: true });
  const paging = createMemo(() =>
    autoPaging({ window: window(), msgs: msgs(), lineOpen: lineOpen(), paged: autoPaged(), askedAt: askedAt(), targetMsgs: targetMsgs(), limit: burstLimit() }),
  );
  const pageAt = createMemo(() => {
    const w = window();
    if (!w || w.loading || !paging() || !sentSettled()) return null;
    return `${id()}\u0001${w.after ?? 0}`;
  });
  // Mirrors of the signals for the effects' callbacks, which read no signal.
  let pagedN = 0;
  let limitN = MAX_AUTO_PAGES;
  let askedN: number | null = null;
  const pagedAt = new Set<string>();
  createEffect(pageAt, (key) => {
    if (!key) return;
    if (pagedAt.has(key) || pagedN >= limitN) return;
    pagedAt.add(key);
    pagedN += 1;
    askedN = Number(key.slice(key.lastIndexOf("\u0001") + 1));
    setAutoPaged(pagedN);
    setAskedAt(askedN);
    more();
  });
  // A page that came back with nothing (its window still starts where it was asked): asked once more, then reading
  // back stops there, the feed says what it holds, and the next load asks again.
  const loadMark = createMemo(() => {
    const w = window();
    return w ? `${w.loading ? 1 : 0}\u0001${id()}\u0001${w.after ?? 0}` : "";
  });
  let wasLoading = false;
  let retried = "";
  createEffect(loadMark, (mark) => {
    const loading = mark.startsWith("1");
    // The page's key, as `pageAt` makes it: the thread and the window's start.
    const key = mark.slice(mark.indexOf("\u0001") + 1);
    const after = Number(key.slice(key.lastIndexOf("\u0001") + 1));
    if (wasLoading && !loading && askedN !== null && askedN === after) {
      if (retried !== key) {
        // Once more, at once: a page that failed, or a line that blinked, comes back with nothing too.
        retried = key;
        pagedN += 1;
        limitN = Math.max(limitN, pagedN);
        setAutoPaged(pagedN);
        setBurstLimit(limitN);
        more();
      } else {
        askedN = null;
        limitN = pagedN;
        setBurstLimit(limitN);
        setAskedAt(null);
      }
    }
    wasLoading = loading;
  });
  /** A load of older ones: up to `MAX_AUTO_PAGES` more, stopping once one more message said here has come; never mid-read. */
  const stepMore = (): void => {
    const w = window();
    if (!w?.more || w.failed || w.detached) return;
    // Its own read back under way (pages left to ask, or one out at this start): the press waits for it.
    if (paging() && msgs() < targetMsgs() && (autoPaged() < burstLimit() || askedAt() === (w.after ?? 0))) return;
    retried = "";
    pagedAt.delete(`${id()}\u0001${w.after ?? 0}`);
    limitN = pagedN + MAX_AUTO_PAGES;
    askedN = null;
    setAskedAt(null);
    setBurstLimit(limitN);
    setTargetMsgs(msgs() + 1);
  };
  // Handed up once it knows what it holds (`feedReady`): until then the sheet does not know it holds nothing, and says
  // nothing rather than the empty-chat line. Only its messages count: a lone "Writing" waits for its sends as well, and
  // a window reading back older pieces by itself waits for them. Once handed up, its sends are not waited for again
  // (the line opening after it showed offline blanks nothing).
  const ready = createMemo<boolean>((was) =>
    feedReady({ window: window(), parts: msgs(), lineOpen: lineOpen(), sentSettled: sentSettled(), shown: !!was, autoPaging: paging() }),
  );
  // Keyed by its thread too: a piece's number counts within its own thread only.
  const handed = createMemo(() => {
    const thread = id();
    const keyed = (key: string) => `${thread}:${key}`;
    return { thread, parts: ready() ? parts().map((part): Part => (part.kind === "msg" ? { ...part, key: keyed(part.key), keys: (part.keys ?? [part.key]).map(keyed) } : { ...part, key: keyed(part.key) })) : null };
  });
  // A block body: whatever an effect's callback returns, Solid keeps as its cleanup.
  createEffect(handed, (h) => {
    props.report(h.thread, h.parts);
  });
  // Where its transcript stands, for reading earlier: keyed by its thread, moved only when either changes.
  const pager = createMemo(
    () => {
      const w = window();
      // A read back under way counts as loading, page to page: the chat stays loading, and a second load waits.
      return { thread: id(), on: !!w, hasMore: !!w?.more && !w.failed && !w.detached, loading: !!w?.loading || paging() };
    },
    { equals: (a, b) => a.thread === b.thread && a.on === b.on && a.hasMore === b.hasMore && a.loading === b.loading },
  );
  createEffect(pager, (p) => {
    props.onPager?.(p.thread, p.on ? { more: stepMore, hasMore: p.hasMore, loading: p.loading } : null);
  });
  onCleanup(() => {
    props.report(id(), null);
    props.onPager?.(id(), null);
  });
  return null;
}

/** A visual cluster's place for one bubble: alone, or first, between, or last of a speaker's back-to-back bubbles. */
type Pos = "solo" | "first" | "mid" | "last";
const posOf = (first: boolean, last: boolean): Pos => (first && last ? "solo" : first ? "first" : last ? "last" : "mid");

/** The tail at a cluster's last bubble: the In-app chat's own (InAppChat.tsx `Tail`), in its bubble's ground. */
function Tail(): JSX.Element {
  return (
    <svg class="cctail" viewBox="0 0 11 16" aria-hidden="true">
      <path fill="currentColor" d="M0 0h5c0 7 2 11 6 14-5 1-8.5-.5-11-3.5V0z" />
    </svg>
  );
}

/**
 * One run of bubbles: what one sender wrote without a break. In a group, a member's run is named once, over its first
 * bubble. Its side is the reader's (`part.side`, `sides`): on the owner's own conversation what the owner sent is at the
 * end side and the assistant's at the start, as on a phone; on anyone else's, the assistant's is at the end. Its ground
 * is its side's: the reader's own in blue, the other side in the quiet in-tone, as Pill's own In-app chat draws them.
 * Runs of one speaker back to back (`head`: it starts the cluster; `foot`: it ends it) read as one cluster: tight
 * between their bubbles, the inner corners closed, the tail and the time only under its last.
 */
function Bubbles(props: { part: Extract<Part, { kind: "msg" }>; label: string; by: SenderLabel | null; naming: SenderNaming | null; id: string; head: boolean; foot: boolean }): JSX.Element {
  const picture = useAssistantPicture();
  const count = () => props.part.texts.length + props.part.files.length;
  const pos = (k: number) => posOf(props.head && k === 0, props.foot && k === count() - 1);
  return (
    <div
      class="rn"
      data-key={props.part.key}
      data-from={props.part.who === "assistant" ? "assistant" : "them"}
      data-side={props.part.side}
      data-cont={props.head ? undefined : ""}
      role="group"
      aria-label={props.by ? undefined : props.label}
      aria-labelledby={props.by ? `${props.id}-by` : undefined}
    >
      {/* A name they gave the line themselves is marked `~`, their handle on hover and said beside it (never a
          provider's own id): never taken for You or a known contact. The owner's own run is set apart. A run that goes
          on a cluster keeps it for a reader only. One nothing names is named from here (`naming`), on the header that
          is seen alone: the run is still called by who they are, never by the button's words. */}
      <Show when={props.by}>
        {(w) => (
          <Show
            when={props.head ? props.naming : null}
            fallback={
              <p class={{ by: true, own: w().is_owner, named: w().source === "member_name" || w().source === "contact", prov: w().source === "provider", sms: w().source === "sms" }} id={`${props.id}-by`} title={senderHover(w())}>
                <span aria-hidden="true">{senderParts(w())[0]}</span>
                <Show when={senderParts(w())[1]}>{(mark) => <span aria-hidden="true">{mark()}</span>}</Show>
                <span class="sr">{senderWords(w())}</span>
              </p>
            }
          >
            {(naming) => (
              <div class="by by-sn">
                <span class="sr" id={`${props.id}-by`}>
                  {senderWords(w())}
                </span>
                <SenderName naming={naming()} at={props.part.key} keys={props.part.keys} who={w()} />
              </div>
            )}
          </Show>
        )}
      </Show>
      {/* Each message says when it came on hover; under the cluster, its last one's time, quietly. */}
      <For each={props.part.texts}>
        {(t, i) => (
          <p class="bu" data-at={props.part.ats[i()]} data-pos={pos(i())} title={fullTime(props.part.ats[i()])}>
            {t}
            <Show when={pos(i()) === "solo" || pos(i()) === "last"}>
              <Tail />
            </Show>
          </p>
        )}
      </For>
      <For each={props.part.files}>
        {(f, i) => (
          <p class="bu fl" data-pos={pos(props.part.texts.length + i())} title={fullTime(props.part.fileAts[i()] ?? props.part.end)}>
            <Ic i="i-clip" />
            <span>{f}</span>
            <Show when={pos(props.part.texts.length + i()) === "solo" || pos(props.part.texts.length + i()) === "last"}>
              <Tail />
            </Show>
          </p>
        )}
      </For>
      {/* The assistant's own picture, where one is set, under its cluster beside the time: never over the bubbles, so
          a phone's keep their width. With none, the time alone, as before. */}
      <Show when={props.foot}>
        <Show when={props.part.who === "assistant" && picture()} fallback={<Stamp at={props.part.end} class="chts" />}>
          <div class="rn-aav">
            <AssistantAvatar size={20} />
            <Stamp at={props.part.end} class="chts" />
          </div>
        </Show>
      </Show>
    </div>
  );
}

/** The assistant writing, on its side for the reader (`part.side`): the start side on the owner's own conversation. */
function Writing(props: { side: Side }): JSX.Element {
  return (
    <div class="rn" data-from="assistant" data-side={props.side} role="group" aria-label="Your assistant, writing">
      <p class="bu wt" data-pos="solo">
        <span class="ty" aria-hidden="true">
          <i />
          <i />
          <i />
        </span>
        <span class="sr">Writing</span>
        <Tail />
      </p>
    </div>
  );
}

/** A line's reply rule, as a person reads it: the known ones in words, a plain sentence as it is, anything else not at all. */
const REPLY: Record<string, string> = {
  auto: "Replies by itself",
  auto_reply: "Replies by itself",
  draft: "Drafts replies for you",
  drafts: "Drafts replies for you",
  ask: "Asks you before replying",
  ask_first: "Asks you before replying",
  never: "Doesn't reply",
  off: "Doesn't reply",
  silent: "Doesn't reply",
};
function replyWords(raw: string): string {
  const v = raw.trim();
  if (!v) return "";
  const known = REPLY[v.toLowerCase()];
  if (known) return known;
  // Free text the member wrote: kept when it reads as words, never an enum or a code.
  if (/[_{}<>`=]|^[a-z]+[A-Z]/.test(v) || !/\s/.test(v)) return "";
  return v.charAt(0).toUpperCase() + v.slice(1);
}

/** The pane's width from which the contact column stands beside the transcript; under it, a sheet (R5). */
export const BESIDE_FROM = 880;

/** A name as typed, as it is saved: its spaces at the ends gone, every run of spaces one. */
const tidy = (text: string) => text.trim().replace(/\s+/g, " ");

/**
 * A name renamed in place (section 7.8, Names and groups): pressed, the name gives its place to a field holding the
 * same words. Enter saves; Escape, or the close button named "Cancel", leaves the name as it was. A refused save keeps
 * the field and its words and says the hub's reason under it.
 */
function Renamer(props: { label: string; value: string; hold?: string; why: string; onSave: (text: string) => void; onCancel: () => void }): JSX.Element {
  let input: HTMLInputElement | undefined;
  return (
    <span class="ccrn">
      <input
        ref={(el) => {
          input = el;
          queueMicrotask(() => (input?.focus(), input?.select()));
        }}
        class="u-input"
        type="text"
        value={props.value}
        aria-label={props.label}
        aria-invalid={props.why ? "true" : undefined}
        placeholder={props.hold ?? ""}
        enterkeyhint="done"
        autocomplete="off"
        autocorrect="off"
        spellcheck="false"
        onKeyDown={(e) => {
          if (e.key === "Enter") (e.preventDefault(), props.onSave(e.currentTarget.value));
          else if (e.key === "Escape") (e.preventDefault(), e.stopPropagation(), props.onCancel());
        }}
      />
    </span>
  );
}

export function ChannelChat(props: { channel: string; contact: string }): JSX.Element {
  const contact = useRow("contact", () => props.contact);
  const channel = useRow("channel", () => props.channel);
  const contacts = useRows("contact", () => ({ kind: "contact" }));
  const all = useRows("thread", () => ({ kind: "thread", where: { "origin.kind": "channel", "origin.channel": props.channel, "origin.contact": props.contact } }));
  // On a working set (Wave S3b) Home holds only its first listed threads when it is not the place the device opened on,
  // and none settled. A hub that narrows pages (Wave S3c, `threadsPageFilters`) is asked for this contact's own
  // conversations (`contactPage`, below); an older one (S3a/S3b) is read through Home's pages as the chat opens (two of
  // each), then the chat reads on as it is scrolled up, once every thread held is shown.
  const filtered = () => status()?.threadsPageFilters === true;
  const homeListed = usePage("threads", () => (filtered() ? null : { homeOnly: true, bucket: "listed" as const }), { pages: 2 });
  const homeSettled = usePage("threads", () => (filtered() ? null : { homeOnly: true, bucket: "settled" as const }), { pages: 2 });
  // Home's pages hold every Home thread, not only this contact's: a press that read on and brought none of theirs ends
  // the hub path for this contact on this line (`hubExhaustion`), and reading earlier stops.
  const target = () => `${link()}\u0000${props.channel}\u0000${props.contact}`;
  const spent = hubExhaustion();
  const [spentAt, setSpentAt] = createSignal("", { ownedWrite: true });
  const hubEarlier = () => (filtered() ? contactPage.hasMore() : spentAt() !== target() && (homeListed.hasMore() || homeSettled.hasMore()));
  const reading = createMemo(() => homeListed.state().loading || homeSettled.state().loading);
  createEffect(
    reading,
    (on) => {
      const k = untrack(target);
      if (spent.loading(k, on) !== "settle") return;
      // The rows a page brought land in the copy a moment after it is read.
      const t = setTimeout(() => {
        if (spent.settle(k, untrack(threads).length)) setSpentAt(k);
      }, 400);
      return () => clearTimeout(t);
    },
  );
  // The Assistant's threads tagged for this contact, and for the owner his own assistant thread (made with no tag,
  // the workspace names it): the owner's conversation is that one thread, whichever of his channels he writes from.
  const tagged = useRows("thread", () => ({ kind: "thread", where: { "assistant.contact_id": props.contact, "assistant.agent": false } }));
  const workspace = useRows("workspace", () => ({ kind: "workspace" }));
  const owner = () => str((contact()?.access as Row | undefined)?.tier) === "owner";
  const blocked = () => !!contact() && tierOf(contact()) === "blocked";
  const group = () => isGroup(contact(), props.channel);
  const own = useRow("thread", () => (owner() ? str(workspace()[0]?.assistant_thread) || null : null));
  // This contact's conversations alone, a page at a time, from a hub that narrows pages: the owner's on every line (his
  // conversation is his, whichever channel he writes from), anyone else's on this line. Reading earlier stops once every
  // one the hub counts is held. Asked once the contact's row is read (`undefined` until then: whether it is the owner's
  // is not known yet) with an id the hub parses (`isContactId`, never a malformed route: #26706 M3). A removed contact
  // (its row `null`, listed as Removed) keeps its conversation, and its older threads are still read (S3c-FU N2). On a
  // cold copy the row can also read `null` a moment before it arrives: at most one page is then asked as anyone else's
  // (narrowed to this line), and once the row lands an owner's is asked again, unnarrowed (#29098).
  const contactPage = usePage(
    "threads",
    () => (filtered() && contact() !== undefined && isContactId(props.contact) ? { homeOnly: true, bucket: "listed" as const, contact: props.contact, ...(owner() ? {} : { channel: props.channel }) } : null),
    // Counted as the hub counts this contact's page: Home's threads a channel began or the Assistant's sessions, never
    // the owner's untagged own thread.
    { held: () => threads().filter((t) => !t.project && (originOf(t) || t.assistant)).length },
  );
  /** The owner's own assistant thread's id: never left out, whatever began it. */
  const ownId = () => (owner() ? str(workspace()[0]?.assistant_thread) || null : null);
  /** Oldest first. */
  const threads = createMemo(() => {
    const seen = new Set<string>();
    const mine = ownId();
    // Anyone else's tagged threads that no channel began are their routines' runs, never their conversation; nor is
    // a helper or a handoff a conversation began, tagged for them only to stay apart from work (`isConversationThread`).
    return [...all(), ...(owner() ? tagged() : []), ...(own() ? [own()!] : [])]
      .filter((t) => {
        if (seen.has(str(t.id)) || !isConversationThread(t, mine)) return false;
        seen.add(str(t.id));
        const o = originOf(t);
        if (o) return o.channel === props.channel && o.contact === props.contact;
        const tag = t.assistant as Row | undefined;
        if (tag) return str(tag.contact_id) === props.contact && (owner() || str(tag.line) === props.channel);
        return owner() && str(t.id) === str(workspace()[0]?.assistant_thread);
      })
      .sort((a, b) => Number(a.created_rev ?? 0) - Number(b.created_rev ?? 0));
  });
  const newest = () => threads()[threads().length - 1];
  /** The owner's own assistant thread, while it is among the chat's: the one his conversation goes on in. */
  const mineHeld = () => {
    const id = ownId();
    return id ? threads().find((t) => str(t.id) === id) : undefined;
  };
  // The thread the conversation goes on in (Full thread, Showing, Find): for the owner his assistant thread, unless it
  // is settled; for anyone else their newest.
  const current = () => (owner() && own() && own()!.state !== "archived" ? (mineHeld() ?? own()!) : newest());
  const isCurrent = (t: Row) => str(t.id) === str(current()?.id);
  const [shown, setShown] = createSignal(SHOWN, { ownedWrite: true });
  // The newest few, and the owner's own assistant thread always: however many newer ones there are, his conversation is there.
  const visible = createMemo(() => {
    const from = Math.max(0, threads().length - shown());
    const mine = mineHeld();
    return threads().filter((t, i) => i >= from || t === mine);
  });
  /** The name shown: the contact's own; a group with none is "Group chat", never one member's number. */
  const name = () => (contact() ? chatTitle(contact(), props.channel) || REMOVED : REMOVED);
  const style = createMemo(() => styleFor(contact(), channel()));
  const mark = () => channelMark(channel());
  const channelName = () => str(channel()?.name) || props.channel || "Channel";
  const address = () => addressOn(contact(), props.channel);
  /** Their address on this line as it may be shown: never a provider's opaque id (Telegram's numeric ids, WhatsApp's `user:…`). */
  const shownAt = () => shownAddress(((contact()?.addresses as Row[] | undefined) ?? []).find((a) => str(a.channel) === props.channel));
  const voice = () => ownOn(contact(), props.channel).voice;
  const rules = useRows("channel_rule", () => ({ kind: "channel_rule", where: { channel: props.channel } }));
  const replies = () => {
    const c = contact();
    const r = rules().find((x) => x.on !== false && [str(c?.id), str(c?.name), address()].filter(Boolean).includes(str(x.matches)));
    return replyWords(str(r?.reply));
  };
  const open = (t: Row | undefined) => t && openThread(str(t.id), str(t.project) || null);

  // Back, on both frames: the app's one Back, to the screen the chat was opened from (Home, a thread, the contact's
  // page), else up to the contact's page in Approved (the owner's own by the line this chat is on), written over it.
  const contactPlace = (): Place => {
    const c = contact();
    if (!c) return { project: null, screen: { kind: "assistant", tab: "approved" } };
    if (owner()) {
      const at = ((c.addresses as Row[] | undefined) ?? []).findIndex((a) => str(a.channel) === props.channel);
      return { project: null, screen: { kind: "assistant", tab: "approved", sel: `you-${Math.max(0, at)}` } };
    }
    return { project: null, screen: { kind: "assistant", tab: "approved", sel: str(c.id) } };
  };
  const back = () => void goBack(contactPlace());
  // Says where Back lands: the screen behind, else the contact's page it goes up to ("You" for the owner's own line, the
  // Approved list for a contact removed). The copy's names are kept current, so one drawn before its row says it once in.
  const backWhere = () => placeLabel(previousPlace() ?? contactPlace(), liveNames);

  // Each thread's parts, as its feed hands them up, stitched into one conversation, oldest first.
  const chat = createMemo((): ChatOf => ({ channel: props.channel, contact: props.contact, owner: owner(), group: group() }));
  const [feeds, setFeeds] = createSignal<Record<string, Part[]>>({}, { ownedWrite: true });
  // Returns nothing: a setter's value handed back to an effect or a cleanup would be taken for a cleanup.
  const report = (thread: string, parts: Part[] | null): void => {
    setFeeds((was) => {
      // Nothing held to take back: the sheet stays as it was.
      if (!parts && !(thread in was)) return was;
      const next = { ...was };
      if (parts) next[thread] = parts;
      else delete next[thread];
      return next;
    });
  };
  // Where each shown thread's transcript stands, as its feed hands it up: older pieces are read before older threads.
  const [pagers, setPagers] = createSignal<Record<string, Pager>>({}, { ownedWrite: true });
  const onPager = (thread: string, pager: Pager | null): void => {
    setPagers((was) => {
      if (!pager && !(thread in was)) return was;
      const next = { ...was };
      if (pager) next[thread] = pager;
      else delete next[thread];
      return next;
    });
  };
  const piecesEarlier = () => visible().some((t) => pagers()[str(t.id)]?.hasMore);
  const piecesLoading = () => visible().some((t) => pagers()[str(t.id)]?.loading);
  const parts = createMemo(() => stitch(visible().map((t) => feeds()[str(t.id)] ?? [])));
  // A new day, or a pause of half an hour, says when again; the first says when the conversation shown begins.
  // Runs of one speaker back to back, with no time said between them, read as one cluster (`head`, `foot`): drawn
  // only, the parts as `stitch` handed them.
  const rows = createMemo(() => {
    const gaps = parts().map((part, i, all) => {
      const b = all[i - 1];
      return part.kind === "wk" ? null : !b ? "day" : day(part.at) !== day(b.at) ? "day" : part.at - b.at > 30 * 60_000 ? "time" : null;
    });
    const joins = parts().map((part, i, all) => i > 0 && gaps[i] === null && sameSpeaker(all[i - 1]!, part));
    return parts().map((part, i) => ({ part, gap: gaps[i] ?? null, head: !joins[i], foot: !joins[i + 1] }));
  });
  const quiet = () => rows().length === 0 && visible().every((t) => str(t.id) in feeds());

  // Who is who in a group, worked out as it is drawn: the group's own names for its members, the owner's addresses,
  // the known contacts.
  const naming = createMemo(
    (): Naming => ({
      names: memberNamesOf(contact()),
      // The owner's own addresses, and the line's own for the owner (`member_address`), as the hub tells senders apart.
      own: [...((contacts().find((c) => tierOf(c) === "owner")?.addresses as Row[] | undefined) ?? []).map((a) => str(a.address)), str((channel()?.member_address as Row | undefined)?.address)].filter(Boolean),
      contacts: contacts().filter((c) => str(c.id) !== props.contact),
    }),
  );
  const members = createMemo(() => (group() ? membersOf(contact(), parts()) : []));
  const labelOf = (p: Extract<Part, { kind: "msg" }>) => (p.who === "assistant" ? "Your assistant" : owner() ? "You" : name());
  // In a group, each run under who wrote it, resolved now from the group's people, the line and every contact.
  const byOf = (p: Extract<Part, { kind: "msg" }>): SenderLabel | null =>
    group() && p.who === "person" && p.via_from ? senderLabel(contact(), contacts(), channel(), props.channel, { via_from: p.via_from, ...(p.sender_name ? { sender_name: p.sender_name } : {}) }) : null;

  // The pane, measured on the screen itself: the contact column stands beside the transcript from 880px of it.
  const [width, setWidth] = createSignal(0);
  let ro: ResizeObserver | undefined;
  onCleanup(() => ro?.disconnect());
  const measure = (el: HTMLElement) => {
    if (typeof ResizeObserver !== "function") return;
    ro?.disconnect();
    (ro = new ResizeObserver(([e]) => e && setWidth(e.contentRect.width))).observe(el);
  };
  const beside = () => !phone() && width() >= BESIDE_FROM;
  const [about, setAbout] = createSignal(false);
  createEffect(beside, (b) => {
    if (b) setAbout(false);
  });
  const aboutName = () => (group() ? CHAT_WORDS.aboutGroup : owner() ? CHAT_WORDS.aboutYou : CHAT_WORDS.about);

  // Renaming in place: the contact's name, or a group's title. An emptied name saves nothing, a group's as a person's
  // (the hub keeps every contact named; main's `renameArgs`). The owner is never renamed here.
  const [renaming, setRenaming] = createSignal(false);
  const [why, setWhy] = createSignal("");
  let pencil: HTMLButtonElement | undefined;
  const stopRename = (focus = true) => {
    setRenaming(false);
    setWhy("");
    if (focus) queueMicrotask(() => pencil?.focus());
  };
  const saveName = async (typed: string) => {
    const text = tidy(typed);
    const was = str(contact()?.name).trim();
    const args = renameArgs(props.contact, text, was);
    if (!args) return stopRename();
    const out = done(await act("assistant.contact.update", args), `Renamed to ${args.name}`);
    if (out.ok) stopRename();
    else setWhy(out.reason || CHAT_WORDS.nameRefused);
  };

  // A member named in a group (gap G44): only where the hub keeps names for a group's members. Sent as the hub takes
  // it (`memberNameArgs`): their line, address and kind, and the name, or null to clear it.
  const [naming1, setNaming1] = createSignal<string | null>(null);
  const [memberWhy, setMemberWhy] = createSignal("");
  const saveMember = async (m: Member, typed: string) => {
    const text = tidy(typed);
    if (text === m.name) return (setNaming1(null), setMemberWhy(""));
    const next = memberNameArgs(props.contact, { channel: m.channel || props.channel, address: m.handle, ...(m.kind ? { kind: m.kind } : {}), ...(m.name ? { name: m.name } : {}) }, text)?.member_names;
    if (!next) return (setNaming1(null), setMemberWhy(""));
    const out = done(await act("assistant.contact.update", { contact: props.contact, member_names: next }), text ? "Name saved" : "Name cleared");
    if (out.ok) (setNaming1(null), setMemberWhy(""));
    else setMemberWhy(out.reason || CHAT_WORDS.nameRefused);
  };

  // Someone named from the header over their messages: saved as People saves it, for the one who wrote that run.
  const senders = senderNaming(
    async (who, name) => {
      const args = memberNameArgs(props.contact, who.target, name);
      if (!args) return null;
      const out = done(await act("assistant.contact.update", args), "Name saved");
      return out.ok ? null : out.reason || CHAT_WORDS.nameRefused;
    },
    (why) => toast(why),
    // The field is brought above a phone's keys by the shell (`viewport.ts`): the keeper lets go of the foot first, or it
    // takes that move back; the line on screen it keeps, so older messages landing meanwhile never push the field away.
    // Closed, the chat goes back to its foot if it was there, else is kept where it then stands.
    (open) => {
      fieldOpen = open;
      // The finger that pressed the name, Save or Cancel may have rolled: a move that comes now is not its own.
      hands.clear(place());
      if (!open) return standAgain();
      tallBefore = Math.max(tallBefore, trx?.clientHeight ?? 0);
      heightBefore ||= trx?.scrollHeight ?? 0;
      fromFoot ||= !!keeper?.stuck();
      keeper?.release({ keepAnchor: true });
    },
  );
  onCleanup(() => senders.close());
  // The field goes with its header: whoever it names was named elsewhere (People, another device), or their messages went.
  // Left open unseen, it would come back with an Undo, and the chat would go on as if a name were being typed. Never
  // while its own save is under way (that name lands before its answer), nor while a thread's messages are still to come.
  const headed = (at: string) =>
    rows().some(({ part, head }) => head && part.kind === "msg" && namedAt(at, part.key, part.keys) && namesSender(contact(), byOf(part)));
  createEffect(
    () => {
      const at = senders.at();
      return at !== null && !senders.busy() && !!contact() && visible().every((t) => str(t.id) in feeds()) && !headed(at);
    },
    (gone) => {
      if (gone) senders.close();
    },
  );

  // The transcript opens at its foot, and keeps there while something new comes in, unless it was scrolled up.
  // Each thread's pieces come in on their own, so the foot is kept as the transcript grows, not only when a row changes.
  let trx: HTMLDivElement | undefined;
  // What is said here can be added to the vocabulary; there is no message to cite it in.
  let talk: HTMLDivElement | undefined;
  // Find (Wave F): every thread stitched into this chat asked of the hub as one, its matches stepped through newest
  // first whichever thread said them. Only what the chat draws (Review 1 P1-2): the hub's hits of messages said on the
  // channel, and the assistant's sends the client finds itself (the hub keeps them as events, not words it indexes).
  const ids = createMemo(() => threads().filter(searchableThread).map((t) => str(t.id)), { equals: (a, b) => a.length === b.length && a.every((x, i) => x === b[i]) });
  /** The assistant's sends drawn now, each a line of its own (`.bu`), as hits of the words in them. */
  const sends = (q: string): FindHit[] => {
    if (!talk) return [];
    const out: FindHit[] = [];
    for (const el of talk.querySelectorAll<HTMLElement>('.rn[data-from="assistant"] .bu[data-at]')) {
      const text = el.textContent ?? "";
      const n = matchesIn(text, q).length;
      if (!n) continue;
      const at = Number(el.dataset.at) || 0;
      out.push({ thread_id: "", thread_title: "", relation: "stitched", seq: at, last_seq: at, block: 0, at, speaker: "", message_kind: "sent", snippet: text, match_count: n, local: true });
    }
    return out;
  };
  /** A hit's own line: its time first, else the nearest line by time that holds the words; never the whole chat. */
  const lineOf = (hit: FindHit): Element | null => {
    if (!talk) return null;
    const lines = [...talk.querySelectorAll<HTMLElement>(".bu[data-at]")];
    const exact = lines.filter((el) => Number(el.dataset.at) === hit.at);
    const words = (el: HTMLElement) => matchesIn(el.textContent ?? "", find.query()).length > 0;
    const near = lines.filter((el) => Math.abs(Number(el.dataset.at) - hit.at) <= 5_000 && words(el)).sort((a, b) => Math.abs(Number(a.dataset.at) - hit.at) - Math.abs(Number(b.dataset.at) - hit.at));
    return exact.find(words) ?? exact[0] ?? near[0] ?? null;
  };
  // The transcript's scroll (`chatScroll.ts`, #38756): made as the transcript is drawn (`hold`, below).
  let keeper: Keeper | null = null;
  // A name's field closes with a phone's keys still up, the chat short of its foot by their height; as they go down it is
  // back there with no scroll to say so. So where it stands is read as the field closes, and again as it grows, until it
  // is as tall as before the field opened (0: nothing owed). Never while a field is open: it would hold the foot.
  let fieldOpen = false;
  let tallBefore = 0;
  // How much the transcript held as the field opened (0: none has): what came in since leaves it that much further off.
  let heightBefore = 0;
  // At its foot as the field opened, and not scrolled by hand since: put back there. The field brought into sight, and its
  // own height going, leave the chat short of it by a line or two (more than `FOOT_PX` for a header cut by the top).
  let fromFoot = false;
  // By hand: a finger or a wheel that moved it, never a tap that rolled (`handScroll`).
  const hands = handScroll();
  const place = () => (trx?.scrollTop ?? 0) - (keeper?.written() ?? 0);
  const byHand = () => {
    if (fromFoot && hands.hand(place())) fromFoot = false;
  };
  const byScroll = () => {
    if (hands.scrolled(place())) fromFoot = false;
  };
  let listening: AbortController | undefined;
  onCleanup(() => listening?.abort());
  const standAgain = () =>
    void requestAnimationFrame(() => {
      if (fieldOpen) return;
      keeper?.onScroll();
      if (!trx || trx.clientHeight < tallBefore - 1) return;
      const growth = heightBefore ? Math.max(0, trx.scrollHeight - heightBefore) : 0;
      const back = fromFoot && trx.scrollHeight - trx.scrollTop - trx.clientHeight <= 2 * FOOT_PX + growth;
      tallBefore = 0;
      heightBefore = 0;
      fromFoot = false;
      if (back) keeper?.reset();
    });
  const grown = typeof ResizeObserver === "function" ? new ResizeObserver(() => void (tallBefore && !fieldOpen && standAgain())) : null;
  onCleanup(() => grown?.disconnect());
  const find = useThreadSearch({
    key: `chat-${props.channel}-${props.contact}`,
    thread: () => str(current()?.id) || null,
    // The newest thread the member may search (a hidden check-in the hub opened is refused by the hub).
    origin: () => ids()[ids().length - 1] ?? null,
    threads: ids,
    // The newest first: the hub takes at most 50 beside the origin.
    extra: () => [...ids()].reverse(),
    keep: (h) => h.message_kind === "message",
    drawn: sends,
    title: () => name(),
    scroller: () => trx,
    root: () => trx?.closest<HTMLElement>("section.cc") ?? undefined,
    isLoaded: (h) => !!lineOf(h),
    locate: async (h) => lineOf(h),
    // Find's reveal is its own move: the keeper lets go of the foot and the line kept, so it never takes it back; nor
    // does a name's field closing after it, though it was opened at the foot.
    beforeReveal: () => {
      keeper?.release();
      fromFoot = false;
      hands.clear(place());
    },
  });
  // The transcript opens at its foot and keeps there while something new comes in, unless it was scrolled up; then what
  // was on screen stays exactly where it was while older messages land above it (`chatScroll.ts`, #38756).
  let top: HTMLDivElement | undefined;
  // Whether the transcript stands near its top (`NEAR_TOP_PX`): a failed page is said only there, never over the newest
  // messages at the foot. A chat shorter than its screen is at its top, so it is said at once.
  const [nearTop, setNearTop] = createSignal(true, { ownedWrite: true });
  const hold = (el: HTMLDivElement) => {
    trx = el;
    keeper?.dispose();
    keeper = keepScroll(el, { canLoad: () => untrack(canAuto), load: () => untrack(earlier), onNearTop: setNearTop });
    keeper.watchTop(top ?? el.querySelector<HTMLDivElement>(".cc-top"));
    grown?.disconnect();
    grown?.observe(el);
    listening?.abort();
    const { signal } = (listening = new AbortController());
    for (const move of ["touchmove", "wheel"]) el.addEventListener(move, byHand, { passive: true, signal });
    el.addEventListener("scroll", byScroll, { passive: true, signal });
    hands.clear(place());
  };
  onCleanup(() => keeper?.dispose());
  /** Older than what is shown: threads not shown yet, a page the hub holds, or older pieces of a thread shown. */
  const hasEarlier = () => threads().length > visible().length || hubEarlier() || piecesEarlier();
  // Through a memo: the status says much more than whether the line is open, and changes far more often.
  const lineOpen = createMemo(() => status()?.line === "open");
  /** A thread just shown whose feed has not handed up what it holds: it lands before the next load goes. */
  const feedsPending = () => lineOpen() && visible().some((t) => !(str(t.id) in feeds()));
  // A page of older threads asked for, its rows not yet in the copy (the answer comes before them, `paging.ts`): the
  // load stays under way until they land, the hub has no more, the page fails, or `PAGE_SETTLE_MS` after the read ends.
  const [pageArriving, setPageArriving] = createSignal(false, { ownedWrite: true });
  let threadsAtLoad = 0;
  /** Older messages being read: a page of threads (or its rows), a shown thread's older pieces, or a thread just shown. */
  const loadingEarlier = () => contactPage.state().loading || reading() || pageArriving() || piecesLoading() || feedsPending();
  /** A page of older threads the hub failed to give: said, with Try again, and never asked again by itself. */
  const earlierError = () => (filtered() ? contactPage.state().error : (homeListed.state().error ?? homeSettled.state().error)) ?? null;
  /** The hub's next page is the next step: no shown thread has older pieces, and every thread held is shown. */
  const hubNext = () => !piecesEarlier() && threads().length <= visible().length && hubEarlier();
  /** Whether a load may go by itself as the top comes near: a failed page stops only the step that needs it. */
  const canAuto = () => hasEarlier() && !loadingEarlier() && lineOpen() && !(earlierError() && hubNext());
  // A load the chat itself began, until it has landed: only then is "Loading earlier…" said (never for a new thread
  // at the foot, or another screen reading the same pages).
  const [earlierActive, setEarlierActive] = createSignal(false, { ownedWrite: true });
  const earlier = () => {
    if (loadingEarlier() || !hasEarlier()) return;
    setEarlierActive(true);
    if (piecesEarlier()) {
      // The shown threads' older pieces first: a long thread holds what was said before its newest window.
      for (const t of visible()) {
        const p = pagers()[str(t.id)];
        if (p?.hasMore && !p.loading) p.more();
      }
    } else {
      if (threads().length <= visible().length && hubEarlier()) {
        threadsAtLoad = threads().length;
        setPageArriving(true);
        if (filtered()) contactPage.more();
        else {
          spent.pressed(target(), threads().length);
          if (homeListed.hasMore()) homeListed.more();
          if (homeSettled.hasMore()) homeSettled.more();
        }
      }
      setShown(shown() + SHOWN);
    }
    // What was on screen stays where it was: the keeper puts the line back as each chunk lands. A load that set
    // nothing going says nothing.
    setTimeout(() => {
      if (!untrack(loadingEarlier)) setEarlierActive(false);
    }, 60);
  };
  /** Try again, after a page failed: the member's own hand, on the page that failed. */
  const retryEarlier = () => {
    keeper?.gesture();
    if (hubNext()) earlier();
  };
  // The rows a page brought: landed (or never coming) ends the wait at once; else it ends `PAGE_SETTLE_MS` after the
  // read itself has ended. A page failed before counts only once its retry's read has ended: until then the hub still
  // holds the old error (`paging.ts`), and the retry is under way.
  let arriveTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(arriveTimer));
  createEffect(
    () => (pageArriving() ? `${threads().length}\u0001${hubEarlier() ? 1 : 0}\u0001${earlierError() ? 1 : 0}\u0001${contactPage.state().loading || reading() ? 1 : 0}` : null),
    (key) => {
      clearTimeout(arriveTimer);
      if (key === null) return;
      const [n = "0", more, failed, reading1] = key.split("\u0001");
      if (rowsLanded({ threadsAt: threadsAtLoad, threads: Number(n), hubEarlier: more === "1", error: failed === "1" && reading1 !== "1" })) {
        setPageArriving(false);
        return;
      }
      if (reading1 !== "1") arriveTimer = setTimeout(() => setPageArriving(false), PAGE_SETTLE_MS);
    },
  );
  createEffect(loadingEarlier, (on) => {
    if (!on) setEarlierActive(false);
  });
  // Try again keeps its place while it reads (busy); once the page has come, the focus it held goes to the transcript.
  const showErr = () => !!earlierError() && hubNext() && nearTop();
  let errEl: HTMLParagraphElement | undefined;
  let errFocused = false;
  createEffect(showErr, (on) => {
    if (on || !errFocused) return;
    errFocused = false;
    queueMicrotask(() => trx?.focus({ preventScroll: true }));
  });
  // Once a load has landed (or anything that could let one go moves), the top is checked again: a transcript shorter
  // than its screen fills itself, at most `MAX_AUTO_BURSTS` in a row.
  createEffect(canAuto, (ok) => {
    if (ok) keeper?.check();
  });
  // The line back after it was down: the member's count starts again.
  let wasOpen = false;
  createEffect(lineOpen, (on) => {
    if (on && !wasOpen) keeper?.gesture();
    wasOpen = on;
  });
  // Another chat in the same screen: its foot, its first threads, the count from 0.
  let chatKey: string | null = null;
  createEffect(
    () => `${props.channel}\u0000${props.contact}`,
    (k) => {
      if (chatKey !== null && k !== chatKey) {
        senders.close();
        tallBefore = 0;
        heightBefore = 0;
        fromFoot = false;
        setShown(SHOWN);
        setPageArriving(false);
        setEarlierActive(false);
        keeper?.reset();
        hands.clear(place());
      }
      chatKey = k;
    },
  );

  // Loading: nothing of the copy can be drawn yet. Failed: the line is down and nothing of this chat is held.
  const loading = () => !contact() && !status()?.first && status()?.line !== "offline";
  const failed = () => !contact() && !status()?.first && status()?.line === "offline" && threads().length === 0;

  /** What is known about who this chat is with: for a group its people first, then the facts, then its threads. */
  const card = () => (
    <div class="cccard">
      <Show when={group()}>
        <Sec title={CHAT_WORDS.people} class="ccpeople">
          <p class="cchint">{CHAT_WORDS.peopleHint}</p>
          <List label={CHAT_WORDS.people}>
            <For each={members()} keyed={(m) => m.handle}>
              {(m) => {
                // A provider's own id for them is never shown: not as their name while nothing names them, nor under it.
                const who = () => memberShown(m().handle, m().kind, naming(), m().sent);
                const shownAs = () => who().name;
                const known = () => who().known;
                const handle = () => who().handle;
                const can = () => namesMembers(contact()) && shownAs() !== "You";
                return (
                  <li class="ccmem">
                    <Show
                      when={naming1() === m().handle}
                      fallback={
                        <KitRow
                          name={shownAs()}
                          second={known() && handle() ? handle() : undefined}
                          trail={can() ? (known() ? CHAT_WORDS.rename : CHAT_WORDS.name) : undefined}
                          label={can() ? `${known() ? CHAT_WORDS.rename : CHAT_WORDS.name} ${shownAs()}` : undefined}
                          onClick={can() ? () => (setMemberWhy(""), setNaming1(m().handle)) : undefined}
                        />
                      }
                    >
                      <div class="ccmemf">
                        <Renamer
                          label={`Name for ${shownAs()}`}
                          value={m().name}
                          hold={who().hold}
                          why={memberWhy()}
                          onSave={(t) => void saveMember(m(), t)}
                          onCancel={() => (setNaming1(null), setMemberWhy(""))}
                        />
                        <IconBtn icon="i-x" label={CHAT_WORDS.cancel} onClick={() => (setNaming1(null), setMemberWhy(""))} />
                        <Show when={handle()}>
                          <p class="cchand">{handle()}</p>
                        </Show>
                        <Show when={memberWhy()}>
                          <p class="ccwhy" role="alert">
                            {memberWhy()}
                          </p>
                        </Show>
                      </div>
                    </Show>
                  </li>
                );
              }}
            </For>
          </List>
        </Sec>
      </Show>
      <Show when={!blocked()}>
        <Facts
          label={group() ? "This chat" : name()}
          facts={
            [
              !group() && shownAt() ? { k: `${channelName()} address`, v: shownAt() } : null,
              contact() ? { k: "Access", v: TIER_NAME[tierOf(contact())] } : null,
              { k: "Style", v: presetName(style().preset) },
              voice() ? { k: "Voice", v: voice() } : null,
              replies() ? { k: "Replies", v: replies() } : null,
            ].filter(Boolean) as Fact[]
          }
        />
      </Show>
      <Show when={threads().length > 0}>
        <Sec title={CHAT_WORDS.threads} class="ccths">
          <List label={CHAT_WORDS.threads}>
            <For each={[...threads()].reverse()} keyed={(t) => str(t.id)}>
              {(t) => (
                <li onPointerEnter={() => warm(str(t().id))}>
                  <KitRow
                    icon="i-bubble"
                    name={titleOf(t())}
                    second={when(Number(t().last_at ?? 0)) || undefined}
                    trail={isCurrent(t()) ? CHAT_WORDS.showing : undefined}
                    current={isCurrent(t()) ? "true" : undefined}
                    onClick={() => (setAbout(false), open(t()))}
                  />
                </li>
              )}
            </For>
          </List>
        </Sec>
      </Show>
    </div>
  );

  return (
    <section ref={measure} class={{ main: true, cc: true, c: true, s10k: true, "u-kit": true, ccw: beside() }} aria-label={name()} data-find-host="">
      {/* `data-renaming` while the name is a field: the bar's rule reads it, never a `:has(.ccrn)` left of the tools
          (css-has-perf.test.mjs). */}
      <header class="ccbar" data-renaming={renaming() ? "" : undefined}>
        {/* Beside the sidebar's own Back (`.sh-back`) on a desktop or an iPad, none of its own (#38479). */}
        <Show when={detailBack()}>
          <IconBtn icon="i-back" label={`Back to ${backWhere()}`} class="ccback" onClick={back} />
        </Show>
        <Show when={group()}>
          <Ic i="i-users" class="u-ic ccg" />
        </Show>
        <div class="ccwho">
          <Show
            when={renaming()}
            fallback={
              <h1 id="cc-t" tabindex={-1}>
                {name()}
              </h1>
            }
          >
            <Renamer label="Name" value={str(contact()?.name)} hold={group() ? "Group chat" : ""} why={why()} onSave={(t) => void saveName(t)} onCancel={() => stopRename()} />
          </Show>
          <p class="sub">
            <Show when={mark()}>
              <svg class="bm" aria-hidden="true">
                <use href={`#${mark()}`} />
              </svg>
            </Show>
            <span>{chatSub(channelName(), group(), members().length)}</span>
          </p>
        </div>
        <SyncChromeStatus />
        <div class="cctools">
          <Show when={threads().length > 0}>
            <FindButton find={find} />
          </Show>
          <Show when={contact() && !owner() && !blocked()}>
            <Show
              when={renaming()}
              fallback={
                <IconBtn
                  icon="i-edit"
                  label={CHAT_WORDS.rename}
                  ref={(el) => (pencil = el)}
                  onClick={() => (setWhy(""), setRenaming(true))}
                />
              }
            >
              <IconBtn icon="i-x" label={CHAT_WORDS.cancel} onClick={() => stopRename()} />
            </Show>
          </Show>
          <Show when={!beside() && contact() && !blocked()}>
            <IconBtn icon={group() ? "i-users" : "i-contact"} label={aboutName()} onClick={() => setAbout(true)} />
          </Show>
        </div>
      </header>
      <SyncOfflineBar />
      <Show when={why()}>
        <p class="ccwhy cctop" role="alert">
          {why()}
        </p>
      </Show>
      <Show
        when={!blocked() && !loading() && !failed()}
        fallback={
          <div class="ccnone">
            <Show when={blocked()} fallback={<Show when={failed()} fallback={<Skeleton lines={6} />}>
              <Fail text={CHAT_WORDS.failed} onRetry={() => location.reload()} />
            </Show>}>
              <Empty
                icon="i-bubble"
                title={CHAT_WORDS.noChat}
                text={noChatText(name(), true)}
                actions={<Btn onClick={back}>{CHAT_WORDS.goApproved}</Btn>}
              />
            </Show>
          </div>
        }
      >
        <div class="ccbody">
          <div class="cctr">
            {/* Find floats over the transcript's own column, never over the contact's card beside it (Step 3 V-P1-2). */}
            <div class="tf-dock">
              <div class="tf-float">
                <FindBar find={find} what="chat" linked={false} tools={false} />
              </div>
            </div>
            {/* Loading earlier, or a page that failed: over the transcript's top, outside its flow and its log, so it
                moves nothing as it comes and goes (#38756 P2-1). */}
            <div class="cc-hud" role="status" aria-live="polite" data-find-skip="">
              <Show when={earlierActive() && loadingEarlier() && !showErr()}>
                <p class="cc-more">
                  Loading earlier…
                </p>
              </Show>
              <Show when={showErr()}>
                <p
                  class="cc-err"
                  ref={(el) => (errEl = el)}
                  onFocusIn={() => (errFocused = true)}
                  onFocusOut={() =>
                    queueMicrotask(() => {
                      if (errEl?.isConnected) errFocused = errEl.contains(document.activeElement);
                    })
                  }
                >
                  <span>Couldn’t load earlier messages</span>
                  <button type="button" class="lk" aria-busy={loadingEarlier() ? "true" : undefined} onClick={retryEarlier}>
                    Try again
                  </button>
                </p>
              </Show>
            </div>
            <div
              class="trx"
              role="log"
              aria-label="Messages"
              tabindex={0}
              ref={(el) => (hold(el), (talk = el))}
              onScroll={() => keeper?.onScroll()}
            >
              <div class="cccol">
                {/* Older messages come in by themselves as this line comes near (#38756): no button to press. */}
                <div
                  class="cc-top"
                  aria-hidden="true"
                  ref={(el) => {
                    top = el;
                    keeper?.watchTop(el);
                  }}
                />
                <For each={visible()} keyed={(t) => str(t.id)}>
                  {(t) => <ThreadFeed thread={t()} chat={chat()} report={report} onPager={onPager} startedRev={startedRev(tagged(), str(t().id), ownId())} />}
                </For>
                <For each={rows()} keyed={(r) => r.part.key}>
                  {(r) => (
                    <>
                      <Show when={r().gap === "day"}>
                        <h2 class="dy">
                          {`${day(r().part.at)}, `}
                          <span class="num">{hhmm(r().part.at)}</span>
                        </h2>
                      </Show>
                      <Show when={r().gap === "time"}>
                        <p class="tm num">{hhmm(r().part.at)}</p>
                      </Show>
                      <Show when={r().part.kind === "msg"} fallback={<Writing side={r().part.side} />}>
                        <Bubbles
                          part={r().part as Extract<Part, { kind: "msg" }>}
                          label={labelOf(r().part as Extract<Part, { kind: "msg" }>)}
                          by={byOf(r().part as Extract<Part, { kind: "msg" }>)}
                          naming={namesSender(contact(), byOf(r().part as Extract<Part, { kind: "msg" }>)) ? senders : null}
                          id={`cc-${r().part.key.replace(/[^\w-]/g, "_")}`}
                          head={r().head}
                          foot={r().foot}
                        />
                      </Show>
                    </>
                  )}
                </For>
                {/* An empty chat is one line, where the first message will stand: never while older threads or
                    pieces are still to be read. */}
                <Show when={(threads().length === 0 || quiet()) && !hasEarlier()}>
                  <p class="emp">{emptyLine({ group: group(), owner: owner(), name: name(), channel: channelName() })}</p>
                </Show>
              </div>
            </div>
            {/* Where a box to write in would be: read only, and the way to the full thread to step in. */}
            <div class="ccfoot">
              <Ic i="i-lock" class="u-ic" />
              <p>{CHAT_WORDS.readOnly}</p>
              <Show when={current()}>
                <Btn aria-label={`Full thread, ${name()}`} onClick={() => open(current())}>
                  {CHAT_WORDS.fullThread}
                </Btn>
              </Show>
            </div>
            <SelectionMenu within={() => talk} />
          </div>
          <Show when={beside()}>
            <aside class="ccx" aria-label={aboutName()}>
              {card()}
            </aside>
          </Show>
        </div>
      </Show>
      <Sheet open={about() && !beside()} title={name()} label={aboutName()} onClose={() => setAbout(false)} class="ccsheet">
        {card()}
      </Sheet>
    </section>
  );
}
