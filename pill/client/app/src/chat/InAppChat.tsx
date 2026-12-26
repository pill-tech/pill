// The In-app chat (`#/in-app`): the member texting their assistant inside Pill, as on a phone's messages app. Their
// messages stand on the right in the accessible blue, the assistant's on the left; a run of one side stacks with tight
// corners and a tail on its last bubble; a quiet gap puts a centred stamp over the next message. Tapbacks sit on a
// bubble's outer top corner as vector marks (never emoji characters); a reply carries a quote of what it answers, which
// scrolls to it. Under the member's last message: Delivered, then Read once the assistant's turn took it. While the
// assistant writes back, three dots on its side.
//
// Desktop: the bar names the assistant (its mark, its name, "In-app" under it) with Search, the full thread and the
// channel's settings at its end; a bubble's React and Reply show on hover. Phone and tablet: Back to Home, the
// assistant centred, the full thread at the end; a tap on a bubble opens its sheet (the tapbacks, Reply, Copy). The
// dock steps aside on the phone (`dock.ts`). The composer: `+` to attach (or drop, or paste), the words, the mic, and
// the blue send. Enter sends with a keyboard and a mouse; on a phone Enter is a new line and the send button sends.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import mascot from "../design/pill-dev-mascot-small.svg?url";
import { go, goBack, openThread, phone, previousPlace } from "../route";
import { backLabelFor, liveNames } from "../shell/backLabel";
import { send } from "../sync";
import { useModel } from "../model";
import { ASSISTANT_NAME, Ic, str } from "../ui";
import { Btn, IconBtn } from "../kit/Button";
import { Sheet } from "../kit/Sheet";
import { Empty, Fail, Skeleton } from "../kit/States";
import { toast } from "../kit/Toast";
import { announce } from "../shell/Announcer";
import { SyncChromeStatus, SyncOfflineBar } from "../shell/InitialSync";
import { VoiceButton } from "../dictation/VoiceButton";
import { VoiceComposerBar } from "../dictation/VoiceComposerBar";
import { useVoiceHost } from "../dictation/voiceHost";
import { cancel as cancelDictation, detach as detachDictation, stopAndDetach } from "../dictation/record";
import { WaveMark } from "../dictation/DictatedBadge";
import { readKept } from "../files/threadFile";
import { uploadFile } from "../attach/transfer";
import { appendDraft, consumeInAppDraft, onShareHandoff } from "../platform/shareHandoff";
import { InAppCard } from "./InAppCard";
import { ChatApproval } from "./ChatApproval";
import { chatApprovals, raisedAt, withShares } from "./approvals";
import { cardsOnHub, drawsCardApproval } from "./cardsData";
import type { ChatLine, ChatShare } from "./approvals";
import { LINES_SEL } from "../settings/channelPlugins";
import { act } from "../assistant/data";
import { TAPBACKS, TAPBACK_NAMES, layout, mineOn, quoteOf, withoutCards, wordsOf } from "./inApp";
import type { Bubble, FeedFile, FeedMessage, Line, Run, Tapback } from "./inApp";
import { cancelInAppTranscribing, dropInApp, reactInApp, retryInApp, sendInApp, sendInAppWhenTranscribed, settingOn, useInAppChannel, useInAppFeed, useSeenWhileShown, usingStandIn } from "./inAppData";
import { AssistantAvatar } from "../assistant/AssistantAvatar";
import type { Sending } from "./inAppData";
import { lessMotion } from "../appearance/motion";

/** Each message's words get an id of their own, so the message names them as its description (P2-1). */
let wordsSeq = 0;

/** The biggest picture drawn in a bubble, read whole. */
const PICTURE_MOST = 16 * 1024 * 1024;

/** A scroll as the member's settings want it: smooth, unless they asked for less motion. */
const glide = (): ScrollBehavior => (lessMotion() ? "auto" : "smooth");

/** Focus moved by script, never scrolled to (m-g). `visible`: moved by the keyboard, so drawn as the keyboard's
 *  (`focusVisible`, P2-A); engines that read no `focusVisible` keep their own heuristic. `scroll`: the engine brings it
 *  into view, for a focus that may land off the screen (the bar the keyboard opens, #41843 R-2). */
const focusEl = (el: HTMLElement | null | undefined, visible = false, scroll = false): void =>
  el?.focus({ preventScroll: !scroll, ...(visible ? { focusVisible: true } : {}) } as FocusOptions);

/** Whether the pointer is a mouse or a trackpad: Enter sends, and React and Reply show on hover. */
const finePointer = () => typeof matchMedia === "function" && matchMedia("(hover: hover) and (pointer: fine)").matches;

// ------------------------------------------------------------------ the marks

/** The tail at a run's last bubble. */
function Tail(): JSX.Element {
  return (
    <svg class="iac-tail" viewBox="0 0 11 16" aria-hidden="true">
      <path fill="currentColor" d="M0 0h5c0 7 2 11 6 14-5 1-8.5-.5-11-3.5V0z" />
    </svg>
  );
}

/** A tapback's mark: drawn, one weight, never an emoji character. */
export function TapMark(props: { t: Tapback }): JSX.Element {
  return (
    <Switch>
      <Match when={props.t === "love"}>
        <svg class="iac-tm" viewBox="0 0 16 16" aria-hidden="true">
          <path d="M8 14s-5.7-3.4-5.7-7.7C2.3 3.9 4.1 2.2 6.2 2.2c1.2 0 2.1.6 1.8 1.5-.3-.9.6-1.5 1.8-1.5 2.1 0 3.9 1.7 3.9 4.1C13.7 10.6 8 14 8 14Z" />
        </svg>
      </Match>
      <Match when={props.t === "like"}>
        <svg class="iac-tm" viewBox="0 0 16 16" aria-hidden="true">
          <path d="M5.6 7.1 8.1 2.4c.5-.8 1.8-.4 1.8.6v2.7h3.1c1 0 1.7.9 1.4 1.9l-1 4.2c-.2.9-1 1.5-1.9 1.5H5.6V7.1ZM2 7.2h2.2v6.1H2a.8.8 0 0 1-.8-.8V8c0-.4.4-.8.8-.8Z" />
        </svg>
      </Match>
      <Match when={props.t === "dislike"}>
        <svg class="iac-tm" viewBox="0 0 16 16" aria-hidden="true">
          <path d="M10.4 8.9 7.9 13.6c-.5.8-1.8.4-1.8-.6v-2.7H3c-1 0-1.7-.9-1.4-1.9l1-4.2c.2-.9 1-1.5 1.9-1.5h5.9v6.2ZM14 8.8h-2.2V2.7H14c.4 0 .8.4.8.8V8c0 .4-.4.8-.8.8Z" />
        </svg>
      </Match>
      <Match when={props.t === "laugh"}>
        <svg class="iac-tm iac-tm-ha" viewBox="0 0 16 16" aria-hidden="true">
          <text x="8" y="7.1" text-anchor="middle">
            HA
          </text>
          <text x="8" y="14.1" text-anchor="middle">
            HA
          </text>
        </svg>
      </Match>
      <Match when={props.t === "emphasize"}>
        <svg class="iac-tm" viewBox="0 0 16 16" aria-hidden="true">
          <path d="M4.3 2.2h2.4l-.4 8.1H4.7l-.4-8.1Zm5 0h2.4l-.4 8.1H9.7l-.4-8.1ZM5.5 11.4a1.2 1.2 0 1 1 0 2.4 1.2 1.2 0 0 1 0-2.4Zm5 0a1.2 1.2 0 1 1 0 2.4 1.2 1.2 0 0 1 0-2.4Z" />
        </svg>
      </Match>
      <Match when={props.t === "question"}>
        <svg class="iac-tm" viewBox="0 0 16 16" aria-hidden="true">
          <path d="M8.1 1.8c2.3 0 4 1.4 4 3.4 0 1.5-.8 2.3-1.9 3-.9.6-1.2.9-1.2 1.7v.4H6.8v-.6c0-1.3.5-2 1.6-2.7.9-.6 1.3-.9 1.3-1.6 0-.8-.7-1.3-1.6-1.3-1 0-1.7.6-1.8 1.6H3.9c.1-2.4 1.8-3.9 4.2-3.9Zm-.2 10.1a1.3 1.3 0 1 1 0 2.6 1.3 1.3 0 0 1 0-2.6Z" />
        </svg>
      </Match>
    </Switch>
  );
}

/**
 * The assistant in a round frame: its own picture where one is set (`AssistantAvatar`, the frame's flat ground and no
 * ring), else its mark, as ever. `big` is the empty chat's hello.
 */
function Avatar(props: { big?: boolean }): JSX.Element {
  return (
    <AssistantAvatar
      size={props.big ? 56 : 26}
      class="iac-aav"
      fallback={
        <span class={props.big ? "iac-av big" : "iac-av"} aria-hidden="true">
          <img src={mascot} alt="" />
        </span>
      }
    />
  );
}

// ------------------------------------------------------------------ a picture

/** A picture a message carries: read from the hub as the thread's are, drawn edge to edge; a file chip until then. */
function Picture(props: { id?: string; thread: string | null; file: FeedFile & { local?: string }; onOpen: () => void; onLoad?: () => void }): JSX.Element {
  const [url, setUrl] = createSignal<string | null>(props.file.src ?? props.file.local ?? null, { ownedWrite: true });
  const [gone, setGone] = createSignal(false, { ownedWrite: true });
  createEffect(
    () => (props.file.src || props.file.local ? null : props.file.id),
    (id) => {
      if (!id || typeof URL.createObjectURL !== "function") return;
      let left = false;
      let made: string | null = null;
      readKept(props.thread, id, { more: (h) => h.size === null || h.size <= PICTURE_MOST })
        .then((got) => {
          if (left) return;
          if (!got.complete || !got.blob.size) return void setGone(true);
          made = URL.createObjectURL(got.blob);
          setUrl(made);
        })
        .catch(() => !left && setGone(true));
      return () => {
        left = true;
        if (made) URL.revokeObjectURL(made);
      };
    },
  );
  return (
    <Show when={!gone()} fallback={<FileChip id={props.id} file={props.file} thread={props.thread} />}>
      <button type="button" class="iac-photo" id={props.id} aria-label={`Photo${props.file.name ? `, ${props.file.name}` : ""}`} onClick={() => props.onOpen()}>
        <Show when={url()} fallback={<span class="iac-photo-wait" aria-hidden="true"><Ic i="i-img" class="ic s" /></span>}>
          {(u) => <img src={u()} alt="" draggable="false" onLoad={() => props.onLoad?.()} />}
        </Show>
      </button>
    </Show>
  );
}

/** A file that is no picture (or a picture not read): a chip that opens it, as a thread's attachment opens. */
function FileChip(props: { id?: string; file: FeedFile; thread: string | null }): JSX.Element {
  const open = () => void import("../files/threadFile").then((f) => f.openKeptFile(props.thread, props.file.id, props.file.name || "File", false)).catch(() => toast("Couldn't open the file"));
  return (
    <button type="button" class="iac-file" id={props.id} onClick={(e) => (e.stopPropagation(), open())} disabled={!props.file.id || props.file.id.startsWith("att_stand_in")}>
      <Ic i={props.file.image ? "i-img" : "i-doc"} class="ic s" />
      <span class="iac-file-n">{props.file.name || (props.file.image ? "Photo" : "File")}</span>
    </button>
  );
}

// ------------------------------------------------------------------ the screen

export function InAppChat(): JSX.Element {
  const m = useModel();
  const channel = useInAppChannel();
  const { feed: whole, loaded, failed, reload } = useInAppFeed();
  // On a hub with cards off, a card's message is its title in words (`withoutCards`).
  const cardsOn = createMemo(() => cardsOnHub());
  const feed = createMemo(() => (cardsOn() ? whole() : withoutCards(whole())));
  useSeenWhileShown(feed);
  const name = () => str(m.workspace()?.assistant_name) || ASSISTANT_NAME;
  const chName = () => str(channel()?.name);
  // Paused, as the channel's row says it (or the feed, read with it).
  const paused = () => ((channel()?.line ?? {}) as Record<string, unknown>).paused === true || feed().paused === true;
  const reactions = () => settingOn(channel(), "reactions");
  const typingShown = () => settingOn(channel(), "typing_indicators") && feed().typing;
  const [now, setNow] = createSignal(Date.now());
  // The stamps' "Today" moves on at midnight: read again each few minutes while the screen is up (nothing else ticks).
  const clock = setInterval(() => setNow(Date.now()), 5 * 60_000);
  onCleanup(() => clearInterval(clock));
  // The shares this conversation waits on the member for, answered here (N3c). One answered here stays a line in its
  // place while the screen is up; one answered in Inbox goes, and its card comes.
  const waiting = createMemo(() => new Map(chatApprovals([...m.asks(), ...m.asksAway().snoozed, ...m.asksAway().settled], feed().thread, drawsCardApproval).map((a) => [str(a.id), a])));
  const [answered, setAnswered] = createSignal<ChatShare[]>([]);
  const answeredAs = (share: ChatShare, word: string) => setAnswered((all) => [...all.filter((x) => x.id !== share.id), ...(word ? [{ ...share, word }] : [])]);
  const shares = createMemo<ChatShare[]>(() => [...answered().filter((x) => !waiting().has(x.id)), ...[...waiting().values()].map((a) => ({ id: str(a.id), at: raisedAt(a), word: "" }))]);
  const lines = createMemo<ChatLine[]>(() => withShares(layout(feed(), now(), { typing: typingShown() }), shares()));
  const byId = createMemo(() => new Map(feed().messages.map((x) => [x.message_id, x])));

  // ---- the transcript's scroll: at its foot on open, and kept there while it is

  let scroller: HTMLDivElement | undefined;
  let stuck = true;
  const toFoot = (smooth = false): void => void requestAnimationFrame(() => scroller?.scrollTo({ top: scroller.scrollHeight, behavior: smooth ? glide() : "auto" }));
  /** A picture, a card or a share's terms came in: kept at the foot if the transcript was there (its height arrives after
   *  the bubble). */
  const settled = () => {
    if (stuck) toFoot();
  };
  createEffect(
    () => `${feed().messages.length}\u0001${feed().messages.at(-1)?.message_id ?? ""}\u0001${typingShown() ? 1 : 0}\u0001${shares().map((x) => x.id + x.word).join()}`,
    () => {
      if (stuck) toFoot();
    },
  );
  onSettled(() => void toFoot());

  /** A message brought into view and lit a moment (a reply's quote pressed, a search's hit). */
  const flash = (id: string) => {
    const el = scroller?.querySelector<HTMLElement>(`[data-mid="${CSS.escape(id)}"]`);
    if (!el) return;
    el.scrollIntoView({ block: "center", behavior: glide() });
    el.classList.remove("lit");
    void el.offsetWidth;
    el.classList.add("lit");
    setTimeout(() => el.classList.remove("lit"), 1400);
  };

  // ---- search

  const [finding, setFinding] = createSignal(false);
  const [query, setQuery] = createSignal("");
  // The hit on screen, by its message: a feed read again (a new message, a tapback) never moves it (M8).
  const [hitId, setHitId] = createSignal<string | null>(null, { ownedWrite: true });
  const hits = createMemo(() => {
    const q = query().trim().toLowerCase();
    if (!q) return [] as string[];
    return feed().messages.filter((x) => wordsOf(x).toLowerCase().includes(q)).map((x) => x.message_id);
  });
  const hitSet = createMemo(() => new Set(hits()));
  const hitAt = () => Math.max(0, hits().indexOf(hitId() ?? ""));
  // A new search starts at the newest hit; the same search read again keeps where it is.
  createEffect(query, () => {
    const h = untrack(hits);
    const last = h[h.length - 1] ?? null;
    setHitId(last);
    if (last) flash(last);
  });
  createEffect(hits, (h) => {
    const id = untrack(hitId);
    if (id && !h.includes(id)) setHitId(h[h.length - 1] ?? null);
  });
  const step = (by: number) => {
    const h = hits();
    if (!h.length) return;
    const next = h[(hitAt() + by + h.length) % h.length]!;
    setHitId(next);
    flash(next);
  };
  let findEl: HTMLInputElement | undefined;
  const openFind = () => {
    setFinding(true);
    requestAnimationFrame(() => findEl?.focus());
  };
  const closeFind = () => {
    setFinding(false);
    setQuery("");
  };

  // ---- the composer

  const [text, setText] = createSignal("");
  const [files, setFiles] = createSignal<Array<Sending & { up: boolean; key: string }>>([]);
  const [replyTo, setReplyTo] = createSignal<string | null>(null);
  const [dropping, setDropping] = createSignal(false);
  let field: HTMLTextAreaElement | undefined;
  let picker: HTMLInputElement | undefined;
  const fit = () => {
    if (!field) return;
    field.style.height = "auto";
    field.style.height = `${Math.min(field.scrollHeight, 160)}px`;
  };
  createEffect(text, () => void queueMicrotask(fit));
  const uploading = () => files().some((f) => f.up);
  const canSend = () => !!chName() && !paused() && !uploading() && (text().trim().length > 0 || files().length > 0);
  let made = 0;
  const attach = (list: FileList | readonly File[] | null) => {
    // Paused: nothing is taken in, by the picker, a drop or a paste (M11).
    if (paused()) return;
    for (const file of Array.from(list ?? [])) {
      const key = `f${++made}`;
      const image = file.type.startsWith("image/");
      const local = image && typeof URL.createObjectURL === "function" ? URL.createObjectURL(file) : undefined;
      setFiles((fs) => [...fs, { key, id: "", name: file.name || "File", media_type: file.type || "application/octet-stream", image, local, up: true }]);
      if (usingStandIn()) {
        setFiles((fs) => fs.map((f) => (f.key === key ? { ...f, id: `att_stand_in_${key}`, up: false } : f)));
        continue;
      }
      void uploadFile((n, args) => send(n, args).answer as Promise<{ ok: boolean; output?: unknown; reason?: unknown }>, file, file.name || "File", file.type || "application/octet-stream")
        .then((kept) => setFiles((fs) => fs.map((f) => (f.key === key ? { ...f, id: kept.id, name: kept.name, media_type: kept.mime, up: false } : f))))
        .catch((e: unknown) => {
          setFiles((fs) => fs.filter((f) => f.key !== key));
          if (local) URL.revokeObjectURL(local);
          toast(e instanceof Error ? e.message : `Couldn't upload ${file.name}`);
        });
    }
  };
  // A share or a Shortcut for the Assistant (`platform/shareHandoff.ts`): its words added after what is typed, its files
  // attached, never sent. Taken as the chat is drawn, or at once if it already is; out of the drawing (a microtask), so
  // the composer's state is written as a press would write it.
  const takeHandoff = () => {
    const got = consumeInAppDraft();
    if (!got) return;
    if (got.text) setText((t) => appendDraft(t, got.text));
    // Paused, the chat takes no files (its attach is off): said, never silently dropped.
    if (got.files.length && paused()) toast({ text: "In-app chat is paused. Attachments weren't added.", tone: "neutral" });
    else if (got.files.length) attach(got.files);
    requestAnimationFrame(() => field?.focus());
  };
  onSettled(() => {
    queueMicrotask(takeHandoff);
    return onShareHandoff(() => queueMicrotask(takeHandoff));
  });
  const unattach = (key: string) =>
    setFiles((fs) => {
      const f = fs.find((x) => x.key === key);
      if (f?.local) URL.revokeObjectURL(f.local);
      return fs.filter((x) => x.key !== key);
    });
  // The pictures drawn from this device are let go once sent, removed, or the screen left (M10).
  onCleanup(() => untrack(files).forEach((f) => f.local && URL.revokeObjectURL(f.local)));
  const submit = async () => {
    if (!canSend()) return;
    const words = text().trim();
    const sending = files().map(({ up: _up, key: _key, local, ...f }) => (local && URL.revokeObjectURL(local), f));
    const reply = replyTo();
    setText("");
    setFiles([]);
    setReplyTo(null);
    stuck = true;
    toFoot(true);
    field?.focus();
    const why = await sendInApp(chName(), words, sending, reply);
    if (why) announce(`Not sent. ${why}`);
  };
  // The chat's own mic: while it records or writes down, its bar takes the field's row (the words kept, hidden).
  const voice = useVoiceHost();
  /** Whether a send could go now, its words aside: a line, not paused, nothing still uploading. */
  const mayGo = () => !!chName() && !paused() && !uploading();
  /**
   * Send pressed on the chat's own recording: while it is written down (the bar's Send), or the tick swiped up while it
   * records (`instant`). The composer empties at once and the message waits in the feed, "Transcribing…", until its
   * words come (`sendInAppWhenTranscribed`): the member may carry on, or go elsewhere.
   */
  const sendSpoken = (instant: boolean): boolean => {
    if (!mayGo()) return false;
    const handle = instant ? stopAndDetach(voice.mic) : detachDictation(voice.mic);
    if (!handle) return false;
    const words = text().trim();
    const sending = files().map(({ up: _up, key: _key, local, ...f }) => (local && URL.revokeObjectURL(local), f));
    const reply = replyTo();
    setText("");
    setFiles([]);
    setReplyTo(null);
    stuck = true;
    toFoot(true);
    sendInAppWhenTranscribed(chName(), words, sending, reply, handle);
    announce("Sending once transcribed");
    return true;
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
    if (phone() || !finePointer()) return;
    e.preventDefault();
    void submit();
  };

  // ---- a bubble's actions: React and Reply on hover; a sheet on a touch

  const [barFor, setBarFor] = createSignal<string | null>(null);
  const [sheetFor, setSheetFor] = createSignal<FeedMessage | null>(null);
  // The bar opened from the keyboard takes the focus (its tapback in force, else the first), m3; one opened by a
  // pointer leaves it where it is.
  let barByKeys = false;
  const openBar = (id: string, byKeys: boolean) => {
    barByKeys = byKeys;
    setBarFor((v) => (v === id ? null : id));
  };
  /** The message itself, given the focus back as its bar goes (Escape, or a tapback picked), never scrolled to (m-g).
   *  `visible`: the keyboard moved it, so it shows as the keyboard's (`:focus-visible`) in every engine (P2-A). */
  const refocus = (id: string, visible = false) => requestAnimationFrame(() => focusEl(scroller?.querySelector<HTMLElement>(`[data-mid="${CSS.escape(id)}"] > .iac-bw`), visible));
  /** Whether the focus is in a message's bar now. */
  const inBar = () => typeof document !== "undefined" && !!document.activeElement?.closest(".iac-bar");
  /** Whether the focus is anywhere in this message now: its bar, React (a pointer's click, a Firefox screen reader's),
   *  Reply, a photo or a file (#41843 R-1). */
  const inMessage = (id: string) => typeof document !== "undefined" && !!document.activeElement?.closest(`[data-mid="${CSS.escape(id)}"]`);
  /** A tapback picked from the bar gives the message the focus back, however it was pressed: a screen reader's click
   *  in Firefox says `detail` 1 as a mouse's does, and the bar going would drop the focus to the page (m-b). `byKeys`
   *  (a keyboard's press, `detail` 0) returns it as the keyboard's, so React and Reply show; a mouse's pick returns it
   *  plainly, so they never pin open (m-1, P2-A). */
  const react = async (id: string, t: Tapback, byKeys = false) => {
    const had = mineOn(feed().reactions[id]);
    if (inBar()) refocus(id, byKeys);
    setBarFor(null);
    setSheetFor(null);
    const why = await reactInApp(chName(), id, had === t ? null : t, had);
    if (why) toast(why);
  };
  /** A toolbar's tapbacks (the bar's, the sheet's) walked with the arrow keys, Home and End, as an APG toolbar's are
   *  (m-2, m-c): its one tab stop moves with the focus. */
  const toolbarKeys = (setAt: (i: number) => void) => (e: KeyboardEvent) => {
    // A modifier's arrow is the browser's or the app's (Alt+Left is Back, Cmd+Left a line's start), never the bar's (m-e).
    if (e.altKey || e.metaKey || e.ctrlKey) return;
    const bar = e.currentTarget as HTMLElement;
    const all = Array.from(bar.querySelectorAll<HTMLButtonElement>(".iac-opt"));
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    if (at < 0) return;
    // Right to left, the arrows walk as drawn: Right goes back (as IconPicker's grid).
    const fwd = getComputedStyle(bar).direction === "rtl" ? -1 : 1;
    const to = e.key === "ArrowRight" ? at + fwd : e.key === "ArrowLeft" ? at - fwd : e.key === "Home" ? 0 : e.key === "End" ? all.length - 1 : null;
    if (to === null) return;
    e.preventDefault();
    const next = (to + all.length) % all.length;
    setAt(next);
    focusEl(all[next], true);
  };
  /** The tab stop follows the focus however it came in (a screen reader's cursor, a pointer), so Tab back in lands on
   *  the tapback last on (APG, m-d). */
  const toolbarFocus = (setAt: (i: number) => void) => (e: FocusEvent) => {
    const at = Array.from((e.currentTarget as HTMLElement).querySelectorAll(".iac-opt")).indexOf(e.target as Element);
    if (at >= 0) setAt(at);
  };
  // The sheet's toolbar: one tab stop too, on the tapback in force (else the first) as the sheet opens (m-c).
  const [sheetRoving, setSheetRoving] = createSignal(0);
  const sheetKeys = toolbarKeys(setSheetRoving);
  const sheetFocus = toolbarFocus(setSheetRoving);
  const openSheet = (x: FeedMessage) => {
    setSheetRoving(Math.max(0, TAPBACKS.indexOf(mineOn(feed().reactions[x.message_id]) as Tapback)));
    setSheetFor(x);
  };
  const reply = (id: string) => {
    setBarFor(null);
    setSheetFor(null);
    setReplyTo(id);
    requestAnimationFrame(() => field?.focus());
  };
  const copy = async (x: FeedMessage) => {
    setSheetFor(null);
    try {
      await navigator.clipboard.writeText(wordsOf(x));
      toast("Copied");
    } catch {
      toast("Couldn't copy");
    }
  };
  // A press outside the bar puts it away; so does Escape.
  const away = (e: PointerEvent) => {
    if (barFor() && !(e.target instanceof Element && e.target.closest(".iac-bar, .iac-acts"))) setBarFor(null);
  };
  const esc = (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    const bar = barFor();
    // From anywhere in the message, not only its bar: React keeps the focus after a pointer's click, and hides as the
    // bar goes, which would leave the focus on nothing (#41843 R-1).
    if (bar) return void (e.preventDefault(), inMessage(bar) && refocus(bar, true), setBarFor(null));
    if (finding()) return void (e.preventDefault(), closeFind());
    if (replyTo()) return void (e.preventDefault(), setReplyTo(null));
  };
  document.addEventListener("pointerdown", away, true);
  onCleanup(() => document.removeEventListener("pointerdown", away, true));

  const openPicture = (file: FeedFile) => {
    const t = feed().thread;
    void import("../files/threadFile").then((f) => f.openKeptFile(t, file.id, file.name || "Photo", false)).catch(() => toast("Couldn't open the photo"));
  };

  // ---- the parts

  // A run is no group of its own: each message is named by who said it, so a run named too says it twice in browse mode.
  const RunView = (p: { run: Run }) => (
    <div class={`iac-run ${p.run.side}`}>
      <For each={p.run.bubbles} keyed={(b) => b.key}>
        {(b) => <BubbleView b={b()} side={p.run.side} />}
      </For>
      <Show when={p.run.cue}>
        <span class="iac-cue num">{p.run.cue}</span>
      </Show>
    </div>
  );

  const BubbleView = (p: { b: Bubble; side: "out" | "in" }) => {
    const x = () => p.b.message;
    const words = () => wordsOf(x());
    const pics = () => (x().unsent ? [] : x().attachments.filter((f) => f.image));
    const docs = () => (x().unsent ? [] : x().attachments.filter((f) => !f.image));
    const mine = () => mineOn(feed().reactions[x().message_id]);
    const live = () => !x().pending && !x().failed && !x().message_id.startsWith("pending-");
    const open = () => {
      if (!live() || finePointer()) return;
      openSheet(x());
    };
    // The keyboard reaches each message (P2-3): Enter or Space opens its tapbacks and Reply, beside it with a mouse, in
    // its sheet with a finger; Tab then walks React and Reply, which show while the message holds the focus.
    const onKeys = (e: KeyboardEvent) => {
      if (e.target !== e.currentTarget || (e.key !== "Enter" && e.key !== " ") || !live()) return;
      e.preventDefault();
      if (finePointer() && reactions()) openBar(x().message_id, true);
      else if (finePointer()) reply(x().message_id);
      else openSheet(x());
    };
    // The message's name as the keyboard lands on it: who said it, and whether it was edited; never its words (P2-1).
    // The words stay in the tree as text (read by line, word or character, and in braille) and describe the message.
    const said = () => `${p.side === "out" ? "You" : name()}${x().edited_text !== undefined && !x().unsent ? ", edited" : ""}`;
    const wordsId = `iac-w-${++wordsSeq}`;
    // Its attachments, photos then files, as drawn; a message with no words is described by its first (m-a).
    const fileId = (i: number) => `${wordsId}-f${i}`;
    const described = () => {
      if (words().trim() || x().unsent) return wordsId;
      const n = pics().length + docs().length;
      return n ? Array.from({ length: n }, (_, i) => fileId(i)).join(" ") : undefined;
    };
    // The bar is one tab stop (APG toolbar, m-2): the tapback in force, else the first, holds tabindex 0; the arrows,
    // Home and End move it.
    const [roving, setRoving] = createSignal(0, { ownedWrite: true });
    const start = () => Math.max(0, TAPBACKS.indexOf(mine() as Tapback));
    const barKeys = toolbarKeys(setRoving);
    const barFocus = toolbarFocus(setRoving);
    /** Drawn: its one tab stop on the tapback in force (else the first); the focus goes in when the keyboard opened it,
     *  scrolled to: the bar stands over the message, so a message at the top's edge may push it off (#41843 R-2). */
    const barDrawn = (el: HTMLDivElement) => {
      setRoving(start());
      if (!barByKeys) return;
      barByKeys = false;
      requestAnimationFrame(() => focusEl(el.querySelector<HTMLButtonElement>('.iac-opt[tabindex="0"]'), true, true));
    };
    return (
      <div
        class={{ "iac-b": true, [p.b.place]: true, tap: p.b.badges.length > 0, hit: hitSet().has(x().message_id), now: hitId() === x().message_id, pend: !!x().pending, bad: !!x().failed }}
        data-mid={x().message_id}
      >
        <Show when={p.b.quote}>
          {(q) => (
            <button type="button" class="iac-q" onClick={() => flash(q().id)} aria-label={`Replying to: ${q().text}`}>
              <Ic i="i-undo" class="ic xs" />
              <span>{q().text}</span>
            </button>
          )}
        </Show>
        <div class="iac-bw" tabindex={live() ? 0 : -1} role="group" aria-label={said()} aria-describedby={described()} onKeyDown={onKeys}>
          <Show when={p.b.badges[0]}>
            {(first) => (
              <span class={{ "iac-tap": true, mine: first().mine, [first().tapback]: true }} role="img" aria-label={p.b.badges.map((d) => `${TAPBACK_NAMES[d.tapback]}${d.mine ? " from you" : ""}`).join(", ")}>
                <TapMark t={first().tapback} />
                <Show when={p.b.badges.length > 1}>
                  <span class="iac-tap-n num" aria-hidden="true">
                    {p.b.badges.length}
                  </span>
                </Show>
              </span>
            )}
          </Show>
          <For each={pics()}>{(f, i) => <Picture id={fileId(i())} thread={feed().thread} file={f} onOpen={() => openPicture(f)} onLoad={settled} />}</For>
          {/* A pill.link card the assistant sent: drawn natively in its own bubble (`InAppCard.tsx`). */}
          <Show when={cardsOn() && !x().unsent && x().card}>{(c) => <InAppCard card={c()} thread={feed().thread} onLoad={settled} />}</Show>
          <Show when={words().trim() || docs().length || x().unsent || x().transcribing}>
            <div class="iac-bub" onClick={open}>
              <Show
                when={x().unsent}
                fallback={
                  <Show when={words().trim() || !x().transcribing}>
                    <span class="iac-w" id={wordsId}>
                      {words()}
                    </span>
                  </Show>
                }
              >
                <span class="iac-w iac-un" id={wordsId}>
                  Unsent
                </span>
              </Show>
              <For each={docs()}>{(f, i) => <FileChip id={fileId(pics().length + i())} file={f} thread={feed().thread} />}</For>
              {/* Its spoken words still being written down: the spoken mark and the word, in the bubble's own ink. */}
              <Show when={x().transcribing}>
                <span class="iac-tx">
                  <WaveMark class="wvm wvm-live" />
                  <span class="iac-tx-l">Transcribing…</span>
                </span>
              </Show>
              <Show when={x().edited_text !== undefined && !x().unsent}>
                <span class="iac-ed" aria-hidden="true">
                  Edited
                </span>
              </Show>
              <Show when={p.b.tail}>
                <Tail />
              </Show>
            </div>
          </Show>
          <Show when={live() && !x().unsent}>
            <span class="iac-acts" role="group" aria-label="Message actions">
              <Show when={reactions()}>
                <button type="button" class="iac-act" aria-label="React" title="React" aria-expanded={barFor() === x().message_id ? "true" : "false"} onClick={(e) => openBar(x().message_id, e.detail === 0)}>
                  <Ic i="i-heart" class="ic s" />
                </button>
              </Show>
              <button type="button" class="iac-act" aria-label="Reply" title="Reply" onClick={() => reply(x().message_id)}>
                <Ic i="i-undo" class="ic s" />
              </button>
            </span>
          </Show>
        </div>
        {/* After the message in the keyboard's order (Tab from it, React and Reply reach it), drawn over it (m3). */}
        <Show when={barFor() === x().message_id}>
          <div class="iac-bar" role="toolbar" aria-label="Tapback" ref={barDrawn} onKeyDown={barKeys} onFocusIn={barFocus}>
            <For each={TAPBACKS}>
              {(t) => (
                <button
                  type="button"
                  class={{ "iac-opt": true, picked: mine() === t }}
                  tabindex={TAPBACKS.indexOf(t) === roving() ? 0 : -1}
                  aria-label={TAPBACK_NAMES[t]}
                  aria-pressed={mine() === t ? "true" : "false"}
                  onClick={(e) => void react(x().message_id, t, e.detail === 0)}
                >
                  <TapMark t={t} />
                </button>
              )}
            </For>
          </div>
        </Show>
        <Show when={x().transcribing}>
          <span class="iac-fail">
            <button type="button" class="iac-lk" onClick={() => cancelInAppTranscribing(x().client_msg_id ?? "")}>
              Cancel
            </button>
          </span>
        </Show>
        <Show when={x().failed}>
          {(why) => (
            <span class="iac-fail">
              {/* Its spoken words failed: why, in a word (Nothing heard); a refusal at the hub says Not sent. */}
              <span class="iac-fail-w">
                <Ic i="i-fail" class="ic s" />
                {x().spokenFailed ? why() : "Not sent"}
              </span>
              <Show when={!x().spokenFailed || x().spokenFailed!.retryable}>
                <button type="button" class="iac-lk" onClick={() => void retryInApp(chName(), x().client_msg_id ?? "")} title={why()}>
                  Try again
                </button>
              </Show>
              <button type="button" class="iac-lk" onClick={() => dropInApp(x().client_msg_id ?? "")}>
                Delete
              </button>
            </span>
          )}
        </Show>
      </div>
    );
  };

  const fullThread = () => {
    const t = feed().thread;
    if (t) openThread(t, null);
  };
  const settings = () => go({ project: null, screen: { kind: "assistant", tab: "lines", sel: LINES_SEL.channel(chName() || "In-app") } });
  // The app's one Back (#31374): to the screen the chat was opened from, else Home written over it, never Home pushed
  // on top (Back from Home would come back here, a loop). Its words say where it lands.
  const homePlace = { project: null, screen: { kind: "none" as const } };
  const home = () => void goBack(homePlace);
  const backSays = () => backLabelFor(previousPlace() ?? homePlace, liveNames);
  const turnOn = async () => {
    const out = await act("assistant.line.update", { line: chName(), paused: false });
    if (!out.ok) toast(out.reason);
  };

  return (
    <section
      class={{ main: true, iac: true, "u-kit": true, drop: dropping() }}
      aria-label={name()}
      onKeyDown={esc}
      onDragOver={(e) => {
        if (!e.dataTransfer?.types.includes("Files") || !chName() || paused()) return;
        e.preventDefault();
        setDropping(true);
      }}
      onDragLeave={(e) => {
        if (!(e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget))) setDropping(false);
      }}
      onDrop={(e) => {
        if (!e.dataTransfer?.files.length) return;
        e.preventDefault();
        if (paused()) return void setDropping(false);
        setDropping(false);
        attach(e.dataTransfer.files);
      }}
    >
      <header class="iac-h">
        <Show
          when={phone()}
          fallback={
            <>
              <Avatar />
              <div class="iac-who">
                <h1 id="iac-t">{name()}</h1>
                <span class="iac-sub">In-app</span>
              </div>
              <SyncChromeStatus />
              <div class="iac-tools">
                <IconBtn icon="i-search" label="Search messages" pressed={finding()} onClick={() => (finding() ? closeFind() : openFind())} />
                <Show when={feed().thread}>
                  <IconBtn icon="i-open" label="Open full thread" onClick={fullThread} />
                </Show>
                <IconBtn icon="i-gear" label="Channel settings" onClick={settings} />
              </div>
            </>
          }
        >
          <IconBtn icon="i-back" label={backSays()} class="iac-back" onClick={home} />
          <div class="iac-who mid">
            <Avatar />
            <h1 id="iac-t">{name()}</h1>
          </div>
          <Show when={feed().thread} fallback={<span class="iac-pad" aria-hidden="true" />}>
            <IconBtn icon="i-open" label="Open full thread" onClick={fullThread} />
          </Show>
        </Show>
      </header>
      <SyncOfflineBar />
      <Show when={finding()}>
        <div class="iac-find" role="search">
          <Ic i="i-search" class="ic s" />
          <input
            ref={(el: HTMLInputElement) => (findEl = el)}
            type="search"
            autocorrect="off"
            spellcheck="false"
            placeholder="Search messages"
            aria-label="Search messages"
            value={query()}
            onInput={(e) => setQuery(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") (e.preventDefault(), step(e.shiftKey ? -1 : 1));
              if (e.key === "Escape") (e.preventDefault(), e.stopPropagation(), closeFind());
            }}
          />
          <Show when={query().trim()}>
            <span class="iac-find-n num" aria-live="polite">
              {hits().length ? `${hitAt() + 1}/${hits().length}` : "0/0"}
            </span>
          </Show>
          <IconBtn icon="i-upc" label="Previous" disabled={!hits().length} onClick={() => step(-1)} />
          <IconBtn icon="i-down" label="Next" disabled={!hits().length} onClick={() => step(1)} />
          <IconBtn icon="i-x" label="Close search" onClick={closeFind} />
        </div>
      </Show>
      <Switch>
        <Match when={!channel()}>
          <div class="iac-none">
            <Empty icon="i-bubble" title="In-app is off" actions={<Btn onClick={() => go({ project: null, screen: { kind: "assistant", tab: "lines", add: true } })}>Add In-app</Btn>} />
          </div>
        </Match>
        <Match when={failed() && !feed().messages.length}>
          <div class="iac-none">
            <Fail text="Couldn't load the conversation." onRetry={reload} />
          </div>
        </Match>
        <Match when={!loaded()}>
          <div class="iac-none">
            <Skeleton lines={6} />
          </div>
        </Match>
        <Match when={true}>
          <div
            class="iac-log"
            role="log"
            aria-label="Messages"
            aria-live="polite"
            tabindex={0}
            ref={(el: HTMLDivElement) => (scroller = el)}
            onScroll={(e) => {
              const el = e.currentTarget;
              stuck = el.scrollHeight - el.scrollTop - el.clientHeight < 64;
            }}
          >
            <div class="iac-col">
              <Show when={!feed().messages.length && !typingShown() && !shares().length}>
                <div class="iac-hello">
                  <Avatar big />
                  <p class="iac-hello-n">{name()}</p>
                </div>
              </Show>
              <For each={lines()} keyed={(l) => l.key}>
                {(l) => (
                  <Switch>
                    <Match when={l().kind === "stamp"}>
                      <p class="iac-stamp num">{(l() as Extract<Line, { kind: "stamp" }>).text}</p>
                    </Match>
                    <Match when={l().kind === "run"}>
                      <RunView run={l() as Run} />
                    </Match>
                    <Match when={l().kind === "share" && (l() as Extract<ChatLine, { kind: "share" }>).share}>
                      {(x) => (
                        <Show when={waiting().get(x().id)} fallback={<p class="iac-stamp">{x().word}</p>}>
                          {(ask) => <ChatApproval ask={ask()} onLoad={settled} onAnswer={(word) => answeredAs({ ...x(), word: "" }, word)} />}
                        </Show>
                      )}
                    </Match>
                    <Match when={l().kind === "typing"}>
                      <div class="iac-run in">
                        <div class="iac-typing" role="status" aria-label={`${name()} is writing`}>
                          <i />
                          <i />
                          <i />
                          <Tail />
                        </div>
                      </div>
                    </Match>
                  </Switch>
                )}
              </For>
            </div>
          </div>
        </Match>
      </Switch>
      <Show when={channel()}>
        <div class="iac-foot">
          <Show when={paused()}>
            <div class="iac-paused">
              <span>Paused</span>
              <Btn onClick={() => void turnOn()}>Turn on</Btn>
            </div>
          </Show>
          <Show when={replyTo()}>
            {(id) => (
              <div class="iac-replying">
                <Ic i="i-undo" class="ic s" />
                <span class="iac-replying-w">
                  <span class="iac-replying-k">Replying to</span>
                  <span class="iac-replying-q">{quoteOf(byId().get(id()))}</span>
                </span>
                <IconBtn icon="i-x" label="Cancel reply" onClick={() => setReplyTo(null)} />
              </div>
            )}
          </Show>
          <Show when={files().length}>
            <ul class="iac-chips" aria-label="Attached">
              <For each={files()} keyed={(f) => f.key}>
                {(f) => (
                  <li class={{ "iac-chip": true, up: f().up }}>
                    <Show when={f().local} fallback={<Ic i={f().image ? "i-img" : "i-doc"} class="ic s" />}>
                      {(u) => <img src={u()} alt="" />}
                    </Show>
                    <span class="iac-chip-n">{f().name}</span>
                    <Show when={f().up}>
                      <span class="iac-chip-s">Uploading</span>
                    </Show>
                    <IconBtn icon="i-x" label={`Remove ${f().name}`} onClick={() => unattach(f().key)} />
                  </li>
                )}
              </For>
            </ul>
          </Show>
          <form
            class="iac-comp"
            onSubmit={(e) => {
              e.preventDefault();
              void submit();
            }}
          >
            <button type="button" class="iac-plus" aria-label="Attach a photo or file" title="Attach a photo or file" disabled={paused()} onClick={() => picker?.click()}>
              <Ic i="i-plus" />
            </button>
            <input ref={(el: HTMLInputElement) => (picker = el)} type="file" multiple hidden onChange={(e) => (attach(e.currentTarget.files), (e.currentTarget.value = ""))} />
            <div class={{ "iac-field": true, "vcb-rec": voice.on() }}>
              <textarea
                ref={(el: HTMLTextAreaElement) => (field = el)}
                id="iac-msg"
                rows={1}
                placeholder={`Message ${name()}`}
                aria-label={`Message ${name()}`}
                disabled={paused()}
                value={text()}
                onInput={(e) => setText(e.currentTarget.value)}
                onKeyDown={onKey}
                onPaste={(e) => {
                  const got = Array.from(e.clipboardData?.files ?? []);
                  if (!got.length) return;
                  e.preventDefault();
                  attach(got);
                }}
              />
              <VoiceButton id={voice.mic} class="iac-mic" quiet handoff="in-app" onText={(w) => setText((t) => (t.trim() ? `${t.replace(/\s+$/, "")} ${w}` : w))} />
              <button type="submit" class="iac-send" aria-label="Send" title="Send" disabled={!canSend()}>
                <Ic i="i-up" class="ic s" />
              </button>
              <Show when={voice.on()}>
                <VoiceComposerBar
                  phase={voice.phase()}
                  sendLabel="Send"
                  sendDisabled={!mayGo()}
                  onSend={() => void sendSpoken(false)}
                  onInstantSend={() => sendSpoken(true)}
                  onCancel={() => (cancelDictation(), queueMicrotask(() => field?.focus()))}
                  onLeave={() => (!document.activeElement || document.activeElement === document.body) && field?.focus()}
                />
              </Show>
            </div>
          </form>
        </div>
      </Show>
      <Sheet open={!!sheetFor()} title="Message" onClose={() => setSheetFor(null)} class="iac-sheet">
        <Show when={sheetFor()}>
          {(x) => (
            <div class="iac-sh">
              <p class="iac-sh-q">{quoteOf(x())}</p>
              <Show when={reactions()}>
                <div class="iac-sh-taps" role="toolbar" aria-label="Tapback" onKeyDown={sheetKeys} onFocusIn={sheetFocus}>
                  <For each={TAPBACKS}>
                    {(t) => (
                      <button
                        type="button"
                        class={{ "iac-opt": true, picked: mineOn(feed().reactions[x().message_id]) === t }}
                        tabindex={TAPBACKS.indexOf(t) === sheetRoving() ? 0 : -1}
                        aria-label={TAPBACK_NAMES[t]}
                        aria-pressed={mineOn(feed().reactions[x().message_id]) === t ? "true" : "false"}
                        onClick={() => void react(x().message_id, t)}
                      >
                        <TapMark t={t} />
                      </button>
                    )}
                  </For>
                </div>
              </Show>
              <div class="iac-sh-acts">
                <Btn icon="i-undo" onClick={() => reply(x().message_id)}>
                  Reply
                </Btn>
                <Show when={wordsOf(x()).trim()}>
                  <Btn icon="i-copy" onClick={() => void copy(x())}>
                    Copy
                  </Btn>
                </Show>
              </div>
            </div>
          )}
        </Show>
      </Sheet>
    </section>
  );
}
