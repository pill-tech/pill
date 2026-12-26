// The platform bridge's runtime (`platform/bridgeRuntime.ts`), mounted with the app: this screen's focus told to the
// hub, the hub's notifications shown where this device shows its own, a phone's push registration, lock-screen
// answers, links and shares. And the optional App lock (`createAppLock`): a phone the person turned the lock on for
// opens behind it, and locks again each time it goes to the back. And the device's Back: a swipe in from the left
// edge on a touch screen, and Android's system Back, both the app's one Back (`shell/swipeBack.ts`).

import { Show, createEffect, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Json, Row } from "@pill/sync";
import { getPlatform, hashFor, setHashOpener } from "../platform";
import { IN_APP_SURFACE, appLockOn, askSaidHere, createAppLock, pinsReadUnknown, pushWantedFrom, startBridgeRuntime } from "../platform/bridgeRuntime";
import type { AppLockState, AskLike, BridgeRuntime as Runtime } from "../platform/bridgeRuntime";
import type { DeepLinkTarget, PendingAppIntent, PendingShare, QuickReply, SharePayload, ShareTargets } from "../platform/types";
import { replyCommandId, replyReadAt, replyRefusedForGood } from "../platform/quickReply";
import { appendDraft, cancelPlaceWait, clearDictationStart, clearShareHandoffs, giveSharedWords, placeIntent, placeWhenKnown, queueInAppDraft, queueSharedFiles } from "../platform/shareHandoff";
import type { DestinationReads, HandoffPlace } from "../platform/shareHandoff";
import { back, backTarget, canGoBack, drawer, go, openThread, parseHash, phone, place } from "../route";
import { liveNames, placeLabel } from "./backLabel";
import { send, status, the, useRow } from "../sync";
import { setInAppInUse, useInAppOn, useInAppUnread, useInAppUnreadKnown } from "../chat/inAppData";
import { badgeSourceFor, prefsOf } from "../settings/notificationsModel";
import { draftOf, keepDraft, newDraftKey } from "../drafts";
import { useModel } from "../model";
import { startPlaces } from "./newTarget";
import { chatInUse, chatOnScreen, inAppLinkHash, inAppOn } from "../chat/inApp";
import { heldHub } from "./link";
import { selfDevice } from "../settings/Devices";
import { ASSISTANT_NAME, Ic, LOCKUP, cap, str } from "../ui";
import { dismissToast, isToastOpen, toast } from "../kit/Toast";
import { plainMarkdownTitle } from "../kit/plainMarkdown";
import { mode } from "../theme";
import { readPins } from "../deliverables/hubBridge";
import { answering } from "../asks/askRow";
import { blocks } from "../asks/focusQueue";
import { sourceThread } from "../asks/lead";
import { pageAttribution, viaWords, viewsOf } from "../views/model";
import { humanError } from "../assistant/logic";
import { installSwipeBack, installSystemBack, swipeBackWanted, systemBack } from "./swipeBack";
import { useWidgetSync } from "./widgetSync";
import { linkRoute } from "./widgetLaunch";
import { lockState, setLockState } from "./appLockState";
import { isPopoutWindow } from "./popout";
import "../design/app-lock.css";
import "./swipe-back.css";

/**
 * The lockup with gradient ids of its own: the app's header holds another copy, and an id found first in a hidden one
 * (the phone hides the header's) would leave the mascot undrawn (as `InitialSync.tsx` and `Onboarding.tsx` do).
 */
const LOCK_LOCKUP = LOCKUP.replace(/(id="|url\(#)(lk[dl][a-z])\b/g, "$1alk-$2");

/** The ask by its id from the device's copy: undefined when the copy does not say in time (never a guess). */
function askRow(id: string): Promise<AskLike | null | undefined> {
  return new Promise((resolve) => {
    let done = false;
    let stop: (() => void) | null = null;
    const finish = (v: AskLike | null | undefined) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      queueMicrotask(() => stop?.());
      resolve(v);
    };
    const timer = setTimeout(() => finish(undefined), 5_000);
    stop = the().watchRow("ask", id, (row, pending) => {
      if (!pending) finish((row as AskLike | null) ?? null);
    });
    if (done) stop();
  });
}

/** The toast for a reply typed on a notification that the hub refused: one id, so several are never stacked. */
const QUICK_REPLY_REFUSED_TOAST = "quick-reply-refused";

/**
 * A reply typed on a notification to the assistant's In-app message, handed to the hub as the chat sends one
 * (`channel.in_app_send`, its `client_msg_id` the reply's own) under a command id of its own: handed again, the hub
 * answers the first result and keeps it once. Taken, the chat is read up to it (answering is reading), so its
 * notification and the badge are put right on every device. Refused for good (`replyRefusedForGood`), it is let go
 * of and said; refused for now (the store failed or is full, the channel paused), it rejects and waits on the device to
 * be handed again; a line that is down leaves it unanswered: it waits.
 */
async function replyToAssistant(r: QuickReply): Promise<{ ok: true } | { ok: false; reason: string }> {
  const args: Json = { channel: r.channel, text: r.text, client_msg_id: r.clientMsgId };
  const a = await the().send("channel.in_app_send", args, { id: replyCommandId(r.clientMsgId) }).answer;
  if (!a.ok) {
    if (replyRefusedForGood(a.rejected?.why)) return { ok: false, reason: humanError(a.reason) };
    throw new Error(a.reason);
  }
  const read: Json = { read_at: replyReadAt(r.at, a.output, a.again === true, Date.now()) };
  void the()
    .send("member.mark_in_app_read", read)
    .answer.catch(() => {});
  return { ok: true };
}

/** How long a lock-screen answer waits on the hub to say whether its ask pins a file. */
const PIN_CHECK_MS = 5_000;
/** The toast for lock-screen answers held back because their ask pins a file: one id, so it is never stacked. */
const PINNED_QUICK_ANSWER_TOAST = "pinned-quick-answer";

/**
 * Whether the ask pins a file, read from the hub: undefined when it can't say in time or at all (offline, a refusal),
 * and the lock-screen answer is kept, never sent on a guess. A hub that says it has no such read predates pins
 * altogether, so its asks pin nothing: false (`pinsReadUnknown`), never kept on until it gives up.
 */
function askHasPins(ask: string): Promise<boolean | undefined> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<undefined>((done) => (timer = setTimeout(() => done(undefined), PIN_CHECK_MS)));
  const read = readPins({ ask }).then(
    (r) => (r.deliverables?.length ?? 0) > 0,
    (e: unknown) => (pinsReadUnknown(e) ? false : undefined),
  );
  return Promise.race([read, late]).finally(() => clearTimeout(timer));
}

/** The hub's id (as pill.link names it) and this device's, as kept with the pairing; null before both are known. */
function ids(): { hub: string; device: string } | null {
  try {
    const held = JSON.parse(heldHub() ?? "{}") as Row;
    const hub = str(held.hubId);
    const device = selfDevice();
    return hub && device ? { hub, device } : null;
  } catch {
    return null;
  }
}

/**
 * Whether this device takes pushes (`pushWantedFrom`): null until the member's row and this device's are both in the
 * copy, so the first registration (or letting go) never runs on rows not come yet.
 */
function pushWanted(): boolean | null {
  const p = the();
  const me = status()?.member;
  const device = selfDevice();
  if (!me || !device) return null;
  const member = p.row("member", me);
  const row = p.row("device", device);
  if (member === undefined || row === undefined) return null;
  return pushWantedFrom(member, device);
}

/** A shared item as a new thread's draft: its title, words and address, one to a line, never sent by itself. */
export function shareDraft(s: SharePayload): string {
  const lines = [s.title, s.text, s.url].map((v) => (v ?? "").trim()).filter(Boolean);
  // A link the words already hold is said once.
  return lines.filter((l, i) => !(i === lines.length - 1 && s.url && lines.slice(0, -1).some((x) => x.includes(s.url!.trim())))).join("\n");
}

/**
 * What the device's copy says of where a share or Shortcut lands (`placeWhenKnown`): whether the Assistant's In-app chat
 * is on, and whether a project is open (not archived). Undefined while the copy cannot say yet (opened cold from the
 * share sheet, before the sync worker answers): a row or channel not come reads as none only once the copy has caught
 * up, so a share never falls back to Home on rows still on their way.
 */
const destinationReads: DestinationReads = {
  inApp() {
    try {
      const p = the();
      const keys = p.list({ kind: "channel", order: [{ field: "name" }] }) ?? p.list({ kind: "channel" });
      const rows = (keys ?? []).map((k) => p.row("channel", k));
      if (rows.some((c) => inAppOn(c))) return true;
      return keys && !rows.some((c) => c === undefined) && p.status?.caughtUp ? false : undefined;
    } catch {
      return false;
    }
  },
  project(id) {
    try {
      const p = the();
      const row = p.row("project", id);
      if (row) return str(row.state) !== "archived" ? id : null;
      return p.status?.caughtUp && row === null ? null : undefined;
    } catch {
      return null;
    }
  },
  // The rows it needs watched (a row is read only while watched), and the copy's status: each wakes the wait.
  listen(destination, wake) {
    const p = the();
    const offs: Array<() => void> = [p.onStatus(() => wake())];
    if (destination.kind === "project") offs.push(p.watchRow("project", destination.id, () => wake()));
    else {
      const rows = new Map<string, () => void>();
      offs.push(() => rows.forEach((off) => off()));
      offs.push(
        p.watchList({ kind: "channel" }, (keys) => {
          for (const k of keys ?? []) if (!rows.has(k)) rows.set(k, p.watchRow("channel", k, () => wake()));
          wake();
        }),
      );
    }
    // Let go of out of the call that ended the wait, as `askRow` does.
    return () => queueMicrotask(() => offs.splice(0).forEach((off) => off()));
  },
};

/**
 * Puts a share's or Shortcut's words and files where it lands, and goes there. A new thread's draft keeps any words
 * already in it (the share's follow): given to its field when that is drawn there already (it would write over a draft
 * changed under it), else added to the draft it opens with. Nothing is ever sent by itself.
 */
function handOff(to: HandoffPlace, words: string, files: readonly File[]): void {
  if (to.kind === "in-app") {
    queueInAppDraft(words, files);
    go({ project: null, screen: { kind: "in-app" } }, { under: null });
    return;
  }
  const key = newDraftKey(to.project);
  if (words.trim() && !giveSharedWords(to, words)) keepDraft(key, appendDraft(draftOf(key), words));
  if (files.length) queueSharedFiles(to.project, files);
  go({ project: to.project, screen: { kind: "new" } }, { under: null });
}

/** A share from another app, where it asked to go (Home when it named nowhere, as before the picker). */
function openShare(s: PendingShare): void {
  placeWhenKnown(s.destination, destinationReads, (to) => {
    handOff(to, shareDraft(s), s.files ?? []);
    // Files the share sheet staged that could not be read back: said once, never silently gone.
    if ((s.missingFiles ?? 0) > 0) toast({ id: SHARE_MISSING_TOAST, text: "Some shared files couldn't be attached.", tone: "neutral" });
  });
}

/** The toast for a share's files that could not be attached: one id, so it is never stacked. */
const SHARE_MISSING_TOAST = "share-missing-files";

/**
 * A Shortcut's or widget's request: the Inbox, or a composer with its words (never sent), where it asked to go (a
 * widget's Dictate with no project: Home's new thread). A dictation the app itself kept (`trusted`) starts the
 * composer's mic once it is drawn (`VoiceButton`); one from a bare link never does, nor one that comes, or finds its
 * place, while the App lock is up or after it engaged (`isLocked`, the lock's own state; `placeIntent`): it opens the
 * composer only, and is never held to start once the lock opens.
 */
function openIntent(intent: PendingAppIntent, trusted: boolean, isLocked: () => boolean): void {
  if (intent.action === "inbox") {
    cancelPlaceWait();
    go({ project: null, screen: { kind: "needs" } }, { under: null });
    return;
  }
  placeIntent(intent, trusted, isLocked, destinationReads, (to, words) => handOff(to, words, []));
}

/** The places the native share sheet and Shortcuts offer: the Assistant's name and each open project, in order. */
export function shareTargetsOf(projects: ReadonlyArray<{ id?: unknown; name?: unknown; icon?: unknown; state?: unknown }>, assistantName: string): ShareTargets {
  const open = startPlaces(projects, "").filter((p): p is typeof p & { id: string } => p.id !== null);
  return { assistantName: assistantName.trim() || ASSISTANT_NAME, projects: open.map((p) => ({ id: p.id, name: p.name, ...glyphOf(p.icon) })) };
}

/** A project's glyph for the native share sheet, when its icon is a built-in one: its name only, never its hue. */
function glyphOf(icon: unknown): { glyph?: string } {
  const i = icon as { kind?: unknown; glyph?: unknown } | null | undefined;
  return i && typeof i === "object" && i.kind === "glyph" && typeof i.glyph === "string" && i.glyph ? { glyph: i.glyph } : {};
}

// A web notification's tap opens its screen through the router too (`platform/web.ts`).
setHashOpener((hash) => go(parseHash(hash), { under: null }));

/** The In-app chat, for a link to the assistant's own thread while In-app is on: read from the device's copy. */
function inAppHashOf(t: DeepLinkTarget): string | null {
  try {
    const p = the();
    const ws = p.list({ kind: "workspace" })?.[0];
    const thread = ws ? str(p.row("workspace", ws)?.assistant_thread) || null : null;
    const channels = (p.list({ kind: "channel", order: [{ field: "name" }] }) ?? p.list({ kind: "channel" }) ?? []).map((k) => p.row("channel", k));
    return inAppLinkHash(t, thread, channels.some((c) => inAppOn(c)));
  } catch {
    return null;
  }
}

function openTarget(t: DeepLinkTarget) {
  const hash = inAppHashOf(t) ?? hashFor(t);
  // A move like a press (a new entry, stamped), never the address written by hand: an unstamped entry reads as one
  // arrived from outside, a stack of one with nothing to go back to.
  // Under its default parent, never the screen the member happened to be on.
  // A task with no outcome named: its project's Inbox is the nearest page that holds it (`linkRoute`).
  const route = linkRoute(t, hash);
  if (route?.to === "hash") {
    go(parseHash(route.hash), { under: null });
  } else if (route?.to === "needs") go({ project: route.project, screen: { kind: "needs" } }, { under: null });
}

/** The ask toasts up now, by their toast's id: one whose ask the member has since gone to is taken down. */
const shownAsks = new Map<string, { target: DeepLinkTarget; thread: string | null }>();

/** Takes down an ask's toast once its ask is on screen (the Inbox, its thread): it would cover what shows it. */
function dropShownAsks(screen: { kind: string; id?: string }): void {
  for (const [id, a] of shownAsks) {
    if (!isToastOpen(id)) shownAsks.delete(id);
    else if (!askSaidHere(a.target, screen, a.thread)) {
      shownAsks.delete(id);
      dismissToast(id);
    }
  }
}

/**
 * A notification said in the app while this screen is in front. One that opens an ask the copy holds is said as the
 * ask: its title, who asked in which project, Answer to open it and Open thread to where it was raised. An ask not in
 * the copy yet is an ask all the same, with the notification's body under its title. Anything else is its own words,
 * with Open where it links.
 */
function sayHere(text: string, target?: DeepLinkTarget, body?: string): void {
  const p = the();
  const id = target?.kind === "inbox" ? target.id : "";
  const ask = id ? p.row("ask", id) : null;
  // Already where it would be answered (the Inbox, or the thread that asked it): the page shows it, so no card covers
  // the page's own controls with it.
  const at = place().screen;
  if (!askSaidHere(target, at, ask ? str(ask.thread) || null : null)) return;
  if (!target || !ask) {
    const heard = body ? `${text}. ${body}` : undefined;
    // An ask the copy does not hold yet still goes once its ask is on screen (the Inbox), as its full toast would.
    if (id) {
      shownAsks.set(`push-ask-${id}`, { target: target!, thread: null });
      toast({ id: `push-ask-${id}`, icon: "i-ask", text, subtitle: body, heard, actions: [{ label: "Answer", primary: true, run: () => openTarget(target!) }] });
      return;
    }
    toast({ text, subtitle: body, heard, actions: target ? [{ label: "Open", run: () => openTarget(target) }] : [] });
    return;
  }
  // Read once, as the push comes: the toast is said then and never again, so a thread or role the copy does not hold
  // leaves its words to the ask's own project and the notification's body.
  const thread = str(ask.thread) ? p.row("thread", str(ask.thread)) : null;
  const role = thread && str(thread.role) ? p.row("role", str(thread.role)) : null;
  // Who asked as the ask's own line says it: a View the member was viewing (`via view "Habits"`, Sidebar Pages S4), the
  // role of the thread that raised it, or Hive in a project. The View is looked up by the ask's own page id alone.
  const by = (ask.raised as { by?: { kind?: unknown; page?: unknown } } | undefined)?.by;
  const page = by?.kind === "page" && typeof by.page === "string" ? by.page : "";
  const via = page ? pageAttribution(ask.raised as Row, viewsOf([p.row("sidebar_page", page) as Row | null])) : null;
  const who = via ? viaWords(via.title) : cap(str(role?.name)) || (thread?.project ? "Hive" : "");
  const project = str(ask.project) || str(thread?.project);
  const where = project ? str(p.row("project", project)?.name) : "";
  // The ask's own title in plain words, as the notification said it (`kit/plainMarkdown`).
  const title = plainMarkdownTitle(str(ask.title)) || text;
  const lead = blocks(ask) ? "Blocking ask" : "Ask";
  const subtitle = who || where ? `${lead}${via ? ` ${who}` : who ? ` from ${who}` : ""}${where ? ` in ${where}` : ""}` : body;
  const src = sourceThread(ask, thread);
  shownAsks.set(`push-ask-${id}`, { target, thread: str(ask.thread) || null });
  toast({
    id: `push-ask-${id}`,
    icon: "i-ask",
    text: title,
    subtitle,
    actions: [
      { label: "Answer", primary: true, run: () => openTarget(target) },
      ...(src ? [{ label: "Open thread", phoneLabel: "Thread", quiet: true, run: () => openThread(src.id, src.project, { under: null }) }] : []),
    ],
  });
}

const mobileKind = (k: string) => k === "ios" || k === "android";

/**
 * Whether an edge swipe's Back goes to the list the phone's drawer holds (the project's own page, or Home's), so the
 * pane may follow the finger over it (`shell/swipeBack.ts` `peekSide`): on a phone only, never with the list already the
 * screen (`side`), nor for a Back to any other screen.
 */
export function peeksSide(side?: () => boolean): boolean {
  if (!phone() || side?.()) return false;
  const to = backTarget();
  return to?.screen.kind === "none" && to.project === place().project;
}

/** What an edge swipe's mark says: where Back goes ("Inbox", the thread's title). */
export function swipeLabel(): string {
  const to = backTarget();
  return to ? placeLabel(to, liveNames) : "";
}

/**
 * Starts the runtime once the app is drawn; stops it with the app. Draws the App lock while it is locked, outside the
 * app's frame (`App.tsx`), so the first sync's gate never holds its button out of reach.
 */
export function BridgeRuntime(props: { side?: () => boolean; onPeek?: (on: boolean) => void } = {}): JSX.Element {
  const platform = getPlatform();
  // The Home Screen widgets' snapshot, kept current (iOS and Android only).
  useWidgetSync(platform);
  const m = useModel();
  // The places the native share sheet and Shortcuts offer, kept in step with the open projects (sent only on a change);
  // forgotten, with anything handed off and not yet taken, once this screen is signed out.
  if (platform.share.syncTargets) {
    let sent = "";
    createEffect(
      () => (status()?.member ? JSON.stringify(shareTargetsOf(m.projects(), str(m.workspace()?.assistant_name))) : ""),
      (json) => {
        if (json === sent) return;
        const was = sent;
        sent = json;
        if (json) void platform.share.syncTargets?.(JSON.parse(json) as ShareTargets);
        else if (was) {
          clearShareHandoffs();
          void platform.share.syncTargets?.(null);
        }
      },
    );
  }
  // An ask's toast said elsewhere goes once the member reaches its ask (the Inbox, the thread that asked it).
  createEffect(
    () => place().screen,
    (screen) => dropShownAsks(screen),
  );
  let rt: Runtime | null = null;
  // The assistant's chat on screen (a phone's root list up over it is not, nor one behind the App lock): told to the hub
  // with the focus, so its messages are neither shown nor pushed to this device while it shows them itself.
  // In use too (the screen in front, focused and visible, as the runtime tells the hub): only then is it read
  // (`member.mark_in_app_read`, which clears its notifications everywhere), and again each time it comes back into use.
  const [focused, setFocused] = createSignal(false, { ownedWrite: true });
  const [visible, setVisible] = createSignal(typeof document === "undefined" || document.visibilityState === "visible", { ownedWrite: true });
  const chatScreen = () => ({ screen: place().screen.kind, covered: phone() && drawer(), locked: lockState().locked, focused: focused(), visible: visible() });
  const chatShown = () => chatOnScreen(chatScreen());
  createEffect(chatShown, (on) => rt?.showing(on ? IN_APP_SURFACE : null));
  createEffect(
    () => chatInUse(chatScreen()),
    (on) => void setInAppInUse(on),
  );
  // The app's badge where this device's counts the assistant's messages alone (Messaging mode, `assistant_only`): the
  // synced unread count, set the moment it changes (the chat read here or on another device, a message come), once the
  // count is known and only while In-app is on (never a 0 for not knowing yet). Any other badge also counts open asks,
  // which the hub sets with each notification and each dismissal.
  const me = useRow("member", () => status()?.member ?? null);
  const inAppIsOn = useInAppOn();
  const unread = useInAppUnread();
  const unreadKnown = useInAppUnreadKnown();
  createEffect(
    () => (inAppIsOn() && unreadKnown() && badgeSourceFor(prefsOf(me()), selfDevice()) === "assistant_only" ? unread() : null),
    (n) => {
      if (n !== null) void platform.push.setBadge?.(n);
    },
  );
  // As the lock engages, a toast showing is taken down (it would stand over the lock) and the hub told this screen is
  // away; as it opens, told it is back, and the lock-screen answers held behind it sent.
  let wasLocked = false;
  const changed = (s: AppLockState) => {
    setLockState(s);
    if (s.locked === wasLocked) return;
    wasLocked = s.locked;
    // A dictation queued, or still finding its place, is dropped as the lock engages: it never starts the mic once it
    // opens (`dictationLease`).
    if (s.locked) clearDictationStart();
    if (s.locked) dismissToast();
    rt?.refreshFocus();
    if (!s.locked) void rt?.drain();
    // And the replies typed on a notification, held behind it too.
    if (!s.locked) void rt?.drainReplies();
  };
  // Made before anything is drawn: a phone with the lock on opens locked, whatever the biometric says (fails closed).
  const lock = createAppLock({
    on: () => mobileKind(platform.kind) && appLockOn(globalThis.localStorage),
    secure: () => platform.biometrics.deviceSecure?.() ?? Promise.resolve(true),
    authenticate: (reason) => platform.biometrics.authenticate(reason),
    changed,
  });
  wasLocked = lock.state().locked;
  setLockState(lock.state());
  onSettled(() => {
    // A pop-out window (Wave N3) is the main window's companion: the main one alone tells the hub this screen's focus,
    // shows the notifications and opens their links, so none is said twice.
    if (isPopoutWindow()) return () => {};
    const p = the();
    lock.start();
    // Locked as the app goes to the back; asked again as it comes back.
    const away = () => lock.background();
    const look = () => {
      setVisible(document.visibilityState === "visible");
      return document.visibilityState === "hidden" ? lock.background() : lock.front();
    };
    document.addEventListener("visibilitychange", look);
    window.addEventListener("pagehide", away);
    const offResume = platform.onResume(() => lock.front());
    const runtime = startBridgeRuntime({
      platform,
      line: {
        sendFocus: (f, s) => p.sendFocus(f, s),
        registerPush: (r) => p.registerPush({ provider: r.provider, environment: r.environment ?? null, device_token: r.device_token, push_public_key: r.push_public_key }),
        unregisterPush: () => p.unregisterPush(),
        onNotify: (fn) => p.onNotify((n) => fn(n)),
        onNotifyDismiss: (fn) => p.onNotifyDismiss(fn),
      },
      askRow,
      // The hub's answer as it came: a refusal because the ask pins a file is held back as the pin check's own.
      answer: async (ask, part, value) => await answering([ask], send("ask.answer", { ask, part, value: { kind: value }, through: "push" })).answer,
      open: openTarget,
      askHasPins,
      // One toast however many answers were held back: said again, it stands in for the last, never stacked.
      onPinnedQuickAnswer: () => toast({ id: PINNED_QUICK_ANSWER_TOAST, text: "Review the pinned file before answering.", tone: "neutral", icon: "i-ask" }),
      reply: replyToAssistant,
      onReplyRefused: (reason) => toast({ id: QUICK_REPLY_REFUSED_TOAST, text: "Reply not sent", subtitle: reason, tone: "fault" }),
      // Prefilled, never sent: the composer (or the In-app chat) holds it until the person presses Send.
      openShare,
      // The lock's own state, never the signal (as `isLocked` below): a dictation asked for behind it never starts.
      openIntent: (intent, trusted) => openIntent(intent, trusted, () => lock.state().locked),
      // A screen signed in already keeps its own hub and drops a pairing link (as `main.tsx` does when opened at one):
      // nothing pairs from here.
      pair: () => {},
      ids,
      pushWanted,
      // As the copy catches up, never held back for a resume (`Pill.onCaughtUp`).
      onCaughtUp: (fn) => p.onCaughtUp(fn),
      say: sayHere,
      // Read from the lock itself, never the signal: a write to it may not be read back until it settles.
      isLocked: () => lock.state().locked,
      // The device says the app is back in front: the line is checked at once, a quick reconnect kept off the screen
      // (only asked, when the app was never put away).
      wake: (info) => p.resumed(info),
      // This screen in use or not, as the hub is told: the In-app chat reads only while it is.
      onFocus: setFocused,
      doc: document,
      win: window,
    });
    rt = runtime;
    runtime.showing(chatShown() ? IN_APP_SURFACE : null);
    // The rows push depends on, kept watched (a row is read only while watched): the member's choices and this
    // device's own; a change registers or lets the registration go.
    let watching = "";
    let offRows: Array<() => void> = [];
    const watchRows = () => {
      const me = status()?.member ?? "";
      const device = selfDevice();
      if (`${me}/${device}` === watching) return;
      watching = `${me}/${device}`;
      for (const off of offRows.splice(0)) off();
      if (me) offRows.push(p.watchRow("member", me, () => void runtime.refreshPush()));
      if (device) offRows.push(p.watchRow("device", device, () => void runtime.refreshPush()));
    };
    watchRows();
    const offStatus = p.onStatus(watchRows);
    // Back: never from behind the lock (Android's system Back then puts the app in the back, as it does).
    const coarse = globalThis.matchMedia?.("(pointer: coarse)").matches ?? false;
    const offSwipe = swipeBackWanted(platform.kind, navigator as Navigator & { standalone?: boolean }, coarse)
      ? installSwipeBack({ back, can: () => !lock.state().locked && canGoBack(), haptic: () => void platform.haptics.impact("light"), peekSide: () => peeksSide(props.side), label: swipeLabel, onPeek: props.onPeek })
      : () => {};
    const offSystemBack = installSystemBack(window, () => !lock.state().locked && systemBack(document, back));
    return () => {
      rt = null;
      // A share or Shortcut still waiting on its destination goes with the runtime.
      cancelPlaceWait();
      offSwipe();
      offSystemBack();
      runtime.stop();
      offResume();
      offStatus();
      document.removeEventListener("visibilitychange", look);
      window.removeEventListener("pagehide", away);
      for (const off of offRows.splice(0)) off();
    };
  });
  return (
    <Show when={lockState().locked}>
      <div class="pd alk" data-mode={mode()} role="dialog" aria-modal="true" aria-labelledby="alk-t">
        <span class="wmk alk-mk" role="img" aria-label="pill.dev" innerHTML={LOCK_LOCKUP} />
        <h1 id="alk-t">Pill is locked</h1>
        <Show when={lockState().failed}>
          <p class="alk-why" role="status">
            Couldn't verify it's you. Try again.
          </p>
        </Show>
        <button type="button" class="btn pri alk-go" disabled={lockState().busy} onClick={() => void lock.unlock()}>
          <Ic i="i-lock" />
          {lockState().failed ? "Try again" : "Unlock"}
        </button>
      </div>
    </Show>
  );
}
