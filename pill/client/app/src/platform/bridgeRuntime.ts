// What the platform bridge does while the app runs, apart from any page: this device's focus told to the
// hub, the hub's notifications shown (and taken back) where the device shows its own, a phone's push registration
// kept with the hub, lock-screen answers sent once each is checked against the ask they answer, links and shares
// opened, and the optional App lock (`createAppLock`). The soft keyboard is the page's own (`viewport.ts`, `--kb`).
// Everything it needs is passed in (`RuntimeDeps`), so tests drive it with no page, no hub and no device.

import type { Row } from "@pill/sync";

import { isNotificationLink, parseDeepLink } from "./deepLink";
import { MAX_REPLY_LABEL, MAX_REPLY_PLACEHOLDER, REPLY_HUB_ID, replyChannel, replyRetryMs } from "./quickReply";
import type { DeepLinkTarget, PendingAppIntent, PendingShare, PlatformBridge, PushSound, QuickAnswer, QuickReply, QuickReplyAction, ResumeInfo, Unlisten } from "./types";
import "../i18n/catalogs/en/platform";
import { t } from "../i18n/t";

/** A notification as the hub sends it on the line (`notify`, `pill.push.v1`). */
export interface NotifyIn {
  id: string;
  kind: string;
  title?: string;
  body?: string;
  project_name?: string;
  deep_link?: string;
  collapse_id?: string;
  badge?: number;
  sound?: string;
  /** A reply field on the assistant's In-app message (`in_app_assistant`). */
  quick_reply?: { channel?: unknown; reply_label?: unknown; placeholder?: unknown } | null;
  /**
   * How the hub means it shown (`NotificationChannel`): `in_app` to a screen in use (a toast), `push` to one that is
   * not (the system's own). Left out by a hub from before channels, and in a sealed push.
   */
  channel?: "in_app" | "push";
}

/** What a notification said in the app is, beyond its title: its kind, the id a later one or a dismissal names, and its body. */
export interface SaidMeta {
  kind: string;
  collapseId?: string;
  body?: string;
}

/** The kinds a hub from before channels (no `channel` on the line) still has said in the app while it is in use. */
const SAID_BEFORE_CHANNELS = new Set(["agent_ping", "inbox_ask_blocking", "inbox_ask_nonblocking"]);

/** Notifications that leave the screen, and what still waits. */
export interface DismissIn {
  collapse_id: string;
  badge: number;
}

/** A push registration as the line takes it (`register_push`). */
export interface PushRegIn {
  provider: "apns" | "fcm";
  environment?: "production" | "sandbox" | null;
  device_token: string;
  push_public_key: string;
}

/** An ask as the device's copy has it, as far as a lock-screen answer is checked against it. */
export interface AskLike {
  id?: unknown;
  state?: unknown;
  for_hive?: unknown;
  held?: unknown;
  parts?: unknown;
}

/** A clock and timers, passed in so tests can run them by hand. */
export interface RuntimeClock {
  now(): number;
  after(ms: number, fn: () => void): () => void;
  every(ms: number, fn: () => void): () => void;
}

const REAL_CLOCK: RuntimeClock = {
  now: () => Date.now(),
  after: (ms, fn) => {
    const t = setTimeout(fn, ms);
    return () => clearTimeout(t);
  },
  every: (ms, fn) => {
    const t = setInterval(fn, ms);
    return () => clearInterval(t);
  },
};

/** How often a screen in front says so again: well inside the hub's 30 minutes, after which it forgets a focus. */
export const FOCUS_AGAIN_MS = 10 * 60_000;
/** After the app comes back to the front, how often and how long lock-screen answers the copy can't place yet are tried. */
export const ANSWER_RETRY_MS = 3_000;
export const ANSWER_RETRY_FOR_MS = 60_000;
/** How long a lock-screen answer is kept while the copy can't say whether its ask is open, and how many are kept. */
export const ANSWER_KEPT_MS = 15 * 60_000;
export const MOST_KEPT_ANSWERS = 32;
/**
 * How long after it is taken a lock-screen answer still counts as the member coming back for it: one to an ask that
 * pins a file opens that ask in the Inbox if it resolves within this time and before the app leaves and comes back again.
 */
export const JUST_TAKEN_MS = 30_000;

/**
 * What the hub said of a lock-screen answer: taken (`true`, `{ ok: true }`), or not (`false`, or its refusal as it came:
 * `reason` in words, `rejected.why` its kind and `rejected.reason` the record's own words).
 */
export type QuickAnswerOut = boolean | { ok: true } | { ok: false; reason?: unknown; rejected?: { why?: unknown; reason?: unknown } | null };

export interface RuntimeDeps {
  platform: PlatformBridge;
  /** The hub's line: focus, push registration and notifications. */
  line: {
    sendFocus(focused: boolean, surface?: string): void;
    registerPush(reg: PushRegIn): void;
    unregisterPush(): void;
    onNotify(fn: (n: NotifyIn) => void): Unlisten;
    onNotifyDismiss(fn: (d: DismissIn) => void): Unlisten;
  };
  /** The ask by its id, once the device's copy has it (undefined while it does not know, null when there is none). */
  askRow(id: string): Promise<AskLike | null | undefined>;
  /**
   * Answers an ask's part from the lock screen (`through: "push"`): true (or `{ ok: true }`) when the hub took it; false,
   * or the hub's refusal as it came (`{ ok: false, reason, rejected }`), when it did not. A refusal because the ask pins a
   * file (`pinnedPushRefusal`) is said as one held back here; any other is given up.
   */
  answer(ask: string, part: string, value: string): Promise<QuickAnswerOut>;
  /** Opens a link's target (an ask, a thread, a discussion, a task). */
  open(target: DeepLinkTarget): void;
  /**
   * Hands a reply typed on a notification to the hub (`channel.in_app_send`, under `replyCommandId`): `{ ok: true }`
   * once the hub has it, `{ ok: false, reason }` when it refused it for good (`replyRefusedForGood`). A refusal that may
   * pass (the store failed, the channel paused) rejects, and a line that is down leaves it unanswered (the promise
   * waits, or rejects): the reply stays on the device and is handed again. Left out: replies wait.
   */
  reply?(reply: QuickReply): Promise<{ ok: true } | { ok: false; reason: string }>;
  /** A reply typed on a notification that the hub refused: said, with why. */
  onReplyRefused?(reason: string): void;
  /**
   * Whether the ask pins a file (DELIVERABLES_UNIFIED_SPEC 11.4): true when it pins one or more, false when none (a hub
   * that does not know pins at all, too), undefined when the hub can't say now (offline, a refusal, too slow). A pinned
   * ask is a review, and a lock screen shows no file to check: its answer is never sent from there. Left out: no ask
   * pins anything.
   */
  askHasPins?(id: string): Promise<boolean | undefined>;
  /**
   * A lock-screen answer to an ask that pins a file was not sent. Said for each one, never behind the App lock (one the
   * hub answers for after the lock came back on is said once it opens); its ask is opened in the Inbox only for an answer
   * taken since the app last came back, and lately (`JUST_TAKEN_MS`, judged when the hub answers), once each time it
   * comes back; never for one kept from an earlier return or for longer than that.
   */
  onPinnedQuickAnswer?(askId: string): void;
  /** Opens where a share asked to go (the Assistant, a project; Home when it named none) with it as a draft, never sent. */
  openShare(payload: PendingShare): void;
  /**
   * A Shortcut's request (Siri, the Action Button): opens the Inbox, or a composer with its words, never sent.
   * `trusted`: the app itself kept the request (`intents.pending`), so it may start a dictation; a bare
   * `pill://intent/…` link from anywhere else only opens the composer. Left out: Shortcuts' links are ignored.
   */
  openIntent?(intent: PendingAppIntent, trusted: boolean): void;
  /** A pairing link: the pairing screen, which asks before anything pairs. */
  pair(link: string): void;
  /** Which hub and which device this is, for a push registration; null until known. */
  ids(): { hub: string; device: string } | null;
  /**
   * Whether this device should take pushes now (the member's master switch and this device's override); null while
   * the rows that say so have not come yet, and nothing is registered or let go until they have.
   */
  pushWanted(): boolean | null;
  /** Called once the device's copy is caught up, then again each time it is (lock-screen answers wait for it). */
  onCaughtUp(fn: () => void): Unlisten;
  /**
   * Says a notification in the app, with an Open action when it links somewhere: whatever the hub sends this screen in
   * front as an in-app notification (`channel: "in_app"`, every category the member keeps on for it), and from a hub
   * that does not tune the ways apart an agent's ping (Send a test) or an ask. `said.body` is what it says under its
   * title, never run on into it (`Redpill?: Publish`). Left out: nothing is said.
   */
  say?(title: string, open: DeepLinkTarget | undefined, said: SaidMeta): void;
  /** Takes down what was said in the app under this collapse id: dismissed on another device, or answered. */
  unsay?(collapseId: string): void;
  /**
   * Whether the App lock is up: a locked screen is not in use (the hub is told it is away, nothing is said over the
   * lock) and lock-screen answers wait until it opens. Left out: never locked.
   */
  isLocked?(): boolean;
  /**
   * This screen's use changed: in front and focused, not behind the App lock (true), or not (false). Told once at the
   * start and on every change, the same truth the hub is told with the focus, so the page can act on it (the In-app
   * chat reads only while it is really in use). Left out: nothing is told.
   */
  onFocus?(focused: boolean): void;
  /**
   * Whether the app is in front as this starts (`isForeground`, `foreground.ts`, heard since before the first screen):
   * read once, for an app put away or come back before anything here listened. The desktop's window says its own. Left
   * out: the page's own word alone.
   */
  isForeground?(): boolean;
  /**
   * Wakes the device's copy now: the app came back to the front, as the device says it (`platform.onResume`), which a
   * phone's web view may say late or not at all with `visibilitychange`. The sync client checks its line at once and
   * keeps a quick reconnect off the screen (`Pill.resumed`). `info` as the device said it: back from under something
   * that lay over the app, the line is only asked. Left out: the page's own events alone wake it.
   */
  wake?(info?: ResumeInfo): void;
  /**
   * The app was put away, as the device says it (`platform.onBackground`), which a phone's web view may say late or not at
   * all: the sync client saves its copy now (`Pill.backgrounded`). May be said again before it is back.
   */
  backgrounded?(): void;
  /** Timers; left out, the real ones. */
  clock?: RuntimeClock;
  /**
   * The owner prompts this device shows (`promptOwner`): the app coming back just after one ends is the prompt's own
   * sheet, not the member returning, so it starts no new return for lock-screen answers. Left out: the app's own.
   */
  prompts?: OwnerPrompts;
  /** The page, for its focus and visibility; left out in tests that need none. */
  doc?: {
    visibilityState: string;
    hasFocus?(): boolean;
    addEventListener(type: string, fn: () => void): void;
    removeEventListener(type: string, fn: () => void): void;
  };
  win?: {
    addEventListener(type: string, fn: () => void): void;
    removeEventListener(type: string, fn: () => void): void;
  };
}

/** How the lock is kept on the device (not synced): on only where the person turned it on. */
export const APP_LOCK_KEY = "pill.appLock";
/** Said on the page (`window`) each time this page turns the App lock on or off: the widgets redact, or stop. */
export const APP_LOCK_EVENT = "pill:applock";

/**
 * Whether this device takes pushes, from the member's row: the master switch and this device's override. Its push
 * channel switched off (the member's `push.enabled`, the device's own, or `device.push.enabled`) is not read: off, it
 * stays registered and the hub sends it nothing, so switching it on again from another device works at once.
 */
export function pushWantedFrom(member: Row | null, device: string): boolean {
  const prefs = (member?.notification_prefs as Row | undefined) ?? {};
  if (prefs.enabled === false) return false;
  const over = ((prefs.device_overrides as Row | undefined)?.[device] as Row | undefined) ?? {};
  return over.enabled !== false;
}

/** A hub's id as a push registration names it, or null for anything else. */
function hubIdOf(v: unknown): string | null {
  const id = typeof v === "string" ? v.trim() : "";
  return REPLY_HUB_ID.test(id) ? id : null;
}

/** The kept pairing (`pill.hub`) as an object; null when none is kept, or what is kept is no pairing. */
function heldPairing(heldRaw: string | null): Row | null {
  try {
    const held: unknown = JSON.parse(heldRaw ?? "null");
    return held && typeof held === "object" && !Array.isArray(held) ? (held as Row) : null;
  } catch {
    return null;
  }
}

/** The hub's own id as its workspace row says it, whether or not the relay is on; null when it says none. */
export function workspaceHubId(workspace: Row | null | undefined): string | null {
  const connection = workspace?.connection as { relay?: { hub_id?: unknown } | null } | null | undefined;
  return hubIdOf(connection?.relay?.hub_id);
}

/**
 * Which hub and device this is, for a push registration. A pill.link pairing keeps the hub's id; one made directly
 * (the local network, Tailscale, an address of one's own) keeps none, and the workspace row says it. Null with no
 * pairing kept, whatever row is still in memory: signed out, this device is no hub's.
 */
export function pushIdsFrom(heldRaw: string | null, device: string, workspace?: Row | null): { hub: string; device: string } | null {
  const held = heldPairing(heldRaw);
  if (!held || !device) return null;
  const hub = hubIdOf(held.hubId) ?? workspaceHubId(workspace);
  return hub ? { hub, device } : null;
}

/**
 * Whether the hub's id is still on its way: a pairing is kept without one, and the workspace row has not come. The copy
 * answers null, not undefined, for a row it does not hold yet, and every hub has this one: null is not come either.
 */
export function pushIdsPending(heldRaw: string | null, workspace: Row | null | undefined): boolean {
  const held = heldPairing(heldRaw);
  return !!held && !hubIdOf(held.hubId) && !workspace;
}

/** The surface the hub reads as the assistant's In-app chat on screen (`pill_proto::notifications::IN_APP_SURFACE`). */
export const IN_APP_SURFACE = "in-app";

/** The surface this device is, for the hub's focus (`FocusFrame.surface`). */
export function surfaceOf(kind: PlatformBridge["kind"]): string {
  return kind === "ios" || kind === "android" ? "mobile" : kind;
}

/**
 * Whether a lock-screen answer may be sent: the ask is in the copy, open, not Hive's, not held, of exactly one part,
 * that part an approval with no answer, no condition and never rewritten by `ask.update` (the words on the lock screen
 * may be the older ones), and the value one of the two a lock screen offers. Anything else (answered elsewhere,
 * withdrawn, changed since) is never sent.
 */
export function quickAnswerPart(ask: AskLike | null | undefined, answer: QuickAnswer): string | null {
  if (!ask || typeof ask !== "object") return null;
  if (ask.id !== answer.askId || ask.state !== "open" || ask.for_hive || ask.held) return null;
  if (!Array.isArray(ask.parts) || ask.parts.length !== 1) return null;
  const part = ask.parts[0] as { id?: unknown; spec?: { kind?: unknown } | null; answer?: unknown; when?: unknown; updated_rev?: unknown } | null;
  if (!part || typeof part !== "object" || typeof part.id !== "string" || !part.id) return null;
  if (part.answer || part.when || part.spec?.kind !== "approve") return null;
  if (typeof part.updated_rev === "number" ? part.updated_rev > 0 : part.updated_rev !== undefined && part.updated_rev !== null) return null;
  return answer.value === "yes" || answer.value === "no" ? part.id : null;
}

/**
 * Whether a refused read of an ask's pins says the hub has no such read at all (a hub from before pins: "`<read>` is not
 * one of the reads", or an unknown variant naming it). Such a hub pins nothing, so its asks' lock-screen answers may go.
 * Any other refusal, a dropped line or a timeout says nothing about the pins: the answer stays kept.
 */
export function pinsReadUnknown(e: unknown): boolean {
  const said = e instanceof Error ? e.message : typeof e === "string" ? e : "";
  return /deliverables\.pins/.test(said) && /is not one of the reads|unknown variant|unknown read|no such read/i.test(said);
}

/**
 * Whether the hub refused a lock-screen answer because its ask pins a file: a pin that landed after the pin check, or an
 * answer the check could not make. A hub that types the refusal says so by its kind alone (`pinned_push`, whatever its
 * words); one from before that says `not_allowed` ("asks with pinned deliverables cannot be answered from a push
 * notification…"), read from the record's own words (`PINNED_PUSH_REFUSED`, which the app's tests read from its source).
 * Any other refusal (the ask closed, changed, another member's) is not one.
 */
export function pinnedPushRefusal(out: QuickAnswerOut | null | undefined): boolean {
  if (!out || typeof out !== "object" || out.ok !== false) return false;
  const rejected = out.rejected && typeof out.rejected === "object" ? out.rejected : null;
  if (rejected?.why === "pinned_push") return true;
  if (rejected?.why !== "not_allowed") return false;
  const said = [rejected.reason, out.reason].filter((v): v is string => typeof v === "string").join(" ");
  return /pinned deliverables/i.test(said) && /push notification/i.test(said);
}

/**
 * Whether an ask said in the app while it is in front gets its toast: never where it is already on
 * screen to be answered, the Inbox (its list or an ask in it) or the thread that asked it, so no card covers the page's
 * own controls with what the page shows. `askThread`: the thread that raised the ask, when the copy knows it.
 */
export function askSaidHere(target: DeepLinkTarget | undefined, screen: { kind: string; id?: string }, askThread: string | null): boolean {
  if (target?.kind !== "inbox") return true;
  if (screen.kind === "needs") return false;
  return !(screen.kind === "thread" && !!askThread && screen.id === askThread);
}

/** A notification's sound as the device is asked for it: `none` and `subtle` said, the device's own otherwise. */
export function soundOf(sound: unknown): PushSound | undefined {
  return sound === "none" || sound === "subtle" ? sound : undefined;
}

/**
 * The reply field a notification offers: only on the assistant's In-app message, on a channel named as a lock screen
 * may name it (`replyChannel`), with the labels the push payload takes (else the defaults).
 */
export function replyOf(n: Pick<NotifyIn, "kind" | "quick_reply">): QuickReplyAction | undefined {
  const q = n.quick_reply;
  if (n.kind !== "in_app_assistant" || !q || typeof q !== "object") return undefined;
  const channel = replyChannel(q.channel);
  if (channel === null) return undefined;
  const text = (v: unknown, most: number, fallback: string) => (typeof v === "string" && v.length > 0 && v.length <= most ? v : fallback);
  return { channel, reply_label: text(q.reply_label, MAX_REPLY_LABEL, t("platform.notice.reply")), placeholder: text(q.placeholder, MAX_REPLY_PLACEHOLDER, t("platform.notice.message")) };
}

/** A link as a notification may carry it: an ask, thread, discussion, task or Settings' Updates, never a pairing link nor a share. */
export function tapTarget(link: string): DeepLinkTarget | null {
  return isNotificationLink(link) ? parseDeepLink(link) : null;
}

/** The runtime: started once the app is drawn, stopped with it. */
export interface BridgeRuntime {
  stop(): void;
  focused(): boolean;
  /**
   * Sends the lock-screen answers waiting, each checked first; how many the hub took. One whose ask the copy can't
   * place yet is kept and tried again (`kept`), until a copy caught up since it was taken says the ask is gone or closed.
   */
  drain(): Promise<number>;
  /** Lock-screen answers kept for another try. */
  kept(): number;
  /** Hands the replies typed on notifications to the hub, each once; how many were handed over this time. */
  drainReplies(): Promise<number>;
  registered(): boolean;
  /** Looks again whether this screen is in use (the App lock engaged or opened) and tells the hub if that changed. */
  refreshFocus(): void;
  /**
   * What is on screen, as the hub weighs it with the focus: `IN_APP_SURFACE` while the assistant's chat is open (the
   * hub then sends its messages to this device neither live nor by push), null for anything else.
   */
  showing(surface: string | null): void;
  /**
   * The member's choices or this device's switch changed: registers if it is wanted and not yet, lets the registration
   * go if it is no longer wanted. `again` registers anew even when registered (a new token, the app back in front).
   */
  refreshPush(again?: boolean): Promise<void>;
}

export function startBridgeRuntime(deps: RuntimeDeps): BridgeRuntime {
  const { platform, line } = deps;
  const clock = deps.clock ?? REAL_CLOCK;
  const prompts = deps.prompts ?? ownerPrompts;
  const offs: Unlisten[] = [];
  const on = (t: { addEventListener(type: string, fn: () => void): void; removeEventListener(type: string, fn: () => void): void } | undefined, type: string, fn: () => void) => {
    if (!t) return;
    t.addEventListener(type, fn);
    offs.push(() => t.removeEventListener(type, fn));
  };
  const own = surfaceOf(platform.kind);
  // The surface told with the focus: this device's own, or what is on screen when the hub weighs it (`in-app`: the
  // assistant's chat, whose messages it then keeps off this device, the chat showing them).
  let surface = own;
  const locked = () => deps.isLocked?.() === true;
  let stopped = false;

  // ------------------------------------------------------------- focus

  let focused = false;
  let said: boolean | null = null;
  // What the window or page last said, before the lock is weighed: a locked screen is never in use.
  let seen = false;
  const say = (raw: boolean) => {
    seen = raw;
    const f = raw && !locked();
    focused = f;
    if (said === f) return;
    said = f;
    line.sendFocus(f, surface);
    deps.onFocus?.(f);
  };
  // A phone's web view says no focus until it is first touched (WebKit's on iOS has it only while its content view is
  // first responder), so a phone's page is in use while it is shown and its window has not lost focus since (Android's
  // shade pulled down over it): opened from a notification, or launched cold, the page is in use before any touch.
  const phone = platform.kind === "ios" || platform.kind === "android";
  let blurred = false;
  // What was said before this listened: put away, or back in front, while the shell was still being drawn.
  const inFront = deps.isForeground?.();
  // Put away, as the device says it: in use no more, whatever the web view says, until it or the device says it is back.
  let putAway = inFront === false;
  // Whether this app says it is put away: a web view that says hidden already has no word of its own for it, and a screen
  // held in use after would keep the member's pushes off. iOS always does (before 1.0.4, as its grace in the back ends);
  // an Android app before 1.0.4 never does, so there it is believed over its page only once heard. Nor is it heard where
  // this started with the app in the back already (the `background` event is not kept for a late listener): the first
  // return then waits for the page's own word, as before 1.0.4, and each one after a `background` heard is believed.
  // `inFront` false is no such word: the page alone may have said it (hidden, `pagehide`).
  let saysAway = platform.kind === "ios";
  // Back in front as the device says it, with the web view still hidden (`foreground.ts`): in use all the same, until the
  // page next says whether it is shown or the app is put away; a glance then is a glance. A blur does not end it: it is
  // `blurred`'s alone, as over a page shown, so the focus coming back (the shade up, the App lock's prompt gone) is enough.
  // So from the start too, where the app came back before this listened and says when it is put away.
  let backHidden = phone && saysAway && inFront === true && deps.doc?.visibilityState === "hidden";
  const pageFocused = () => {
    if (putAway) return false;
    const d = deps.doc;
    if (!d) return true;
    if (d.visibilityState !== "visible") return phone && backHidden && saysAway && !blurred;
    if (phone) return !blurred;
    return d.hasFocus ? d.hasFocus() : true;
  };
  if (platform.focus) {
    // The desktop's window says itself whether it is in front: the page's focus inside it is no part of it.
    const f = platform.focus;
    void f.isFocused().then(say, () => say(true));
    offs.push(f.onChange(say));
  } else {
    say(pageFocused());
    const look = () => say(pageFocused());
    on(deps.doc, "visibilitychange", () => {
      // Hidden, a blur is forgotten: shown again, the page is in use again.
      if (deps.doc?.visibilityState !== "visible") blurred = false;
      else putAway = false;
      backHidden = false;
      look();
    });
    on(deps.win, "focus", () => {
      blurred = false;
      // iOS Safari and a home-screen app may say they are back with this alone.
      if (deps.doc?.visibilityState === "visible") putAway = false;
      look();
    });
    on(deps.win, "blur", () => {
      // Focus gone into a frame of the page (an HTML view, a View, an editor) leaves the page in use: only a blur that
      // leaves the page's frames altogether takes it away.
      blurred = !(deps.doc?.hasFocus?.() ?? false);
      look();
    });
    on(deps.win, "pagehide", () => {
      backHidden = false;
      say(false);
    });
  }
  // The hub forgets a focus it has not heard for 30 minutes: a screen still in front says so again well before.
  offs.push(
    clock.every(FOCUS_AGAIN_MS, () => {
      if (focused && said === true) line.sendFocus(true, surface);
    }),
  );

  // ------------------------------------------------------------- notifications

  // The phones show the hub's pushes themselves; the desktop app and a browser show the line's notifications while not
  // in front. A screen in front shows none from the OS: the hub keeps quiet for it, and the page it is on says the
  // rest (a release found is the app's own toast, `shell/Update.tsx`, by its own switch). An agent's ping (Send a test
  // is one) has no page of its own, so it is said in the app instead of lost.
  const showsOwn = platform.kind === "desktop" || platform.kind === "web";
  offs.push(
    line.onNotify((n) => {
      if (typeof n.badge === "number") void platform.push.setBadge?.(n.badge);
      if (n.kind === "dismiss") return;
      const link = n.deep_link && isNotificationLink(n.deep_link) ? n.deep_link : undefined;
      if (focused) {
        // Meant for a screen not in use (its focus changed on the way): the hub showed it nowhere in the app, nor here.
        if (n.channel === "push") return;
        // In use: said in the app, every kind the hub sends in-app; from a hub that names no way, an agent's ping or an
        // ask (the toast names it, with Answer), its page saying the rest.
        const inApp = n.channel === "in_app" || (n.channel === undefined && SAID_BEFORE_CHANNELS.has(n.kind));
        if (inApp && deps.say && !locked()) {
          const [title, body] = [n.title, n.body].map((v) => (v ?? "").trim()).filter(Boolean);
          deps.say(title || n.project_name?.trim() || "Pill", (link && tapTarget(link)) || undefined, { kind: n.kind, ...(n.collapse_id ? { collapseId: n.collapse_id } : {}), ...(body ? { body } : {}) });
        }
        return;
      }
      // Meant for a screen in use (its focus changed on the way): no OS alert for an in-app one.
      if (n.channel === "in_app") return;
      if (!showsOwn) return;
      // The body is the hub's for this device: a private preview's "New message" stays as it came, never the words.
      const sound = soundOf(n.sound);
      // A reply field only with the hub it goes to: typed after pairing anew, it never goes to the other hub. Read only
      // where the device takes replies: in a browser, `ids()` would make another tab's newer pairing this tab's to forget.
      const hubId = deps.reply && platform.push.onQuickReply ? deps.ids()?.hub : undefined;
      const reply = hubId ? replyOf(n) : undefined;
      void platform.push.notifyLocal({
        title: n.title ?? "",
        body: n.body ?? "",
        ...(link ? { deepLink: link } : {}),
        ...(n.collapse_id ? { tag: n.collapse_id } : {}),
        ...(n.id ? { id: n.id } : {}),
        ...(sound ? { sound } : {}),
        ...(typeof n.badge === "number" ? { badge: n.badge } : {}),
        ...(reply ? { quickReply: reply, hubId } : {}),
      });
    }),
  );
  offs.push(
    line.onNotifyDismiss((d) => {
      if (d.collapse_id) void platform.push.dismiss?.(d.collapse_id);
      if (d.collapse_id) deps.unsay?.(d.collapse_id);
      if (typeof d.badge === "number") void platform.push.setBadge?.(d.badge);
    }),
  );

  // ------------------------------------------------------------- links

  const openTarget = (t: DeepLinkTarget) => {
    if (t.kind === "pair") return deps.pair(t.link);
    if (t.kind === "share") {
      void platform.share.pending().then((p) => p && deps.openShare(p), () => {});
      return;
    }
    if (t.kind === "intent") {
      // A dictation asked for while the App lock is up, as it arrives or once the kept request is read back (the read
      // crosses to the app and back), is never trusted to start the mic: it only opens the composer. An ask's words
      // still prefill it either way.
      const lockedAtArrival = locked();
      void intentFor(t).then(
        (got) => {
          if (!got) return;
          const trusted = got.trusted && !(got.intent.action === "dictate" && (lockedAtArrival || locked()));
          deps.openIntent?.(got.intent, trusted);
        },
        () => {},
      );
      return;
    }
    deps.open(t);
  };
  /**
   * What a Shortcut's link asks for: the request the app kept (its words, its place) when it is the one the link names;
   * otherwise only what the link says, and a dictation asked for by a link alone opens the composer without starting
   * the mic.
   */
  const intentFor = async (t: Extract<DeepLinkTarget, { kind: "intent" }>): Promise<{ intent: PendingAppIntent; trusted: boolean } | null> => {
    const kept = (await platform.intents?.pending().catch(() => null)) ?? null;
    // Trusted only as the very request this link stands for (its action and its project): a request kept by the app and
    // a link from elsewhere that names another never mix, and the link is then only what it says.
    const keptProject = kept?.destination?.kind === "project" ? kept.destination.id : undefined;
    if (kept && kept.action === t.action && keptProject === t.project) return { intent: kept, trusted: true };
    const destination = t.project ? { kind: "project" as const, id: t.project } : { kind: "assistant" as const };
    if (t.action === "inbox") return { intent: { action: "inbox" }, trusted: false };
    return { intent: { action: "ask", destination }, trusted: false };
  };
  void platform.links.launch().then((t) => t && openTarget(t), () => {});
  offs.push(platform.links.onOpen(openTarget));
  if (platform.push.onTap) {
    offs.push(
      platform.push.onTap((link) => {
        // Held to the allow-list again here: a tap never pairs nor takes in a share, whatever the bridge passed on.
        const t = tapTarget(link);
        if (t) deps.open(t);
      }),
    );
  }

  // ------------------------------------------------------------- push registration (iOS, Android)

  const mobile = platform.kind === "ios" || platform.kind === "android";
  let registered = false;
  /** The pairing the hub's registration was made for: paired anew since, it is no longer this device's. */
  let registeredFor: { hub: string; device: string } | null = null;
  const keepPush = async (again: boolean) => {
    if (!mobile) return;
    const wanted = deps.pushWanted();
    // The member's and this device's rows not come yet: nothing registered nor let go on a guess.
    if (wanted === null) return;
    const ids = deps.ids();
    if (!wanted || !ids) {
      if (registered) {
        registered = false;
        registeredFor = null;
        line.unregisterPush();
        await platform.push.unregister();
      }
      return;
    }
    if (registered && !again && registeredFor?.hub === ids.hub && registeredFor.device === ids.device) return;
    if ((await platform.push.permission(false)) !== "granted") return;
    const reg = await platform.push.register(ids.hub, ids.device);
    if (!reg) return;
    // Paired anew while the device registered: the token is for a hub and device this is no longer, never sent; looked
    // at again with the pairing it is now. (Signed out or turned off meanwhile, the run after this one lets it go.)
    const now = deps.ids();
    if (now && (now.hub !== ids.hub || now.device !== ids.device)) {
      dirty = true;
      return;
    }
    line.registerPush({ provider: reg.provider, environment: reg.environment, device_token: reg.token, push_public_key: reg.pushPub });
    registered = true;
    registeredFor = ids;
  };
  // One run at a time; a reason to look again while one runs (a row changed, a new token) looks again once it ends.
  let registering: Promise<void> | null = null;
  let dirty: boolean | null = null;
  const push = (again = true): Promise<void> => {
    if (registering) {
      dirty = (dirty ?? false) || again;
      return registering;
    }
    registering = (async () => {
      let next: boolean | null = again;
      while (next !== null) {
        dirty = null;
        await keepPush(next).catch(() => {});
        next = dirty;
      }
    })().finally(() => {
      registering = null;
      dirty = null;
    });
    return registering;
  };

  // ------------------------------------------------------------- lock-screen answers

  // An answer taken from the device is the only copy left (the native queue is emptied): one whose ask the copy can't
  // place yet (the line still catching up after the app came back) is kept and tried again, and given up only when a
  // copy caught up since it was taken says the ask is gone, closed or not one a lock screen may answer.
  interface Kept {
    answer: QuickAnswer;
    taken: number;
    /** How many catch-ups had happened when it was taken. */
    seen: number;
    /** Which return to the app it was taken in (`resumes`). */
    resume: number;
    /** Held back as pinned, but the App lock came back on before it was said: said once the lock opens, never sent. */
    held?: true;
  }
  let kept: Kept[] = [];
  let catchUps = 0;
  // Each return to the app counts one, the start included: an answer opens its ask only in the return it was taken
  // in, and one return opens the Inbox at most once, so several answers never flip the screen from one ask to the next.
  // An owner prompt's sheet coming down is not a return (`resumed`).
  let resumes = 1;
  let openedIn = 0;
  // The app is back from a glance (`resumed`), which is no return by itself: an answer given there makes it one, so its
  // ask can open as any other's.
  let glanced = false;
  let draining: Promise<number> | null = null;
  let drainAgain = false;
  const drainOnce = async () => {
    let sent = 0;
    // Behind the App lock nothing is taken from the device: the answers wait there until it opens.
    if (locked()) return sent;
    const now = clock.now();
    const took = await platform.push.takeQuickAnswers().catch(() => [] as QuickAnswer[]);
    if (glanced && took.length) resumes++;
    glanced = false;
    const fresh = took.map((answer): Kept => ({ answer, taken: now, seen: catchUps, resume: resumes }));
    // One held back behind the lock never ages out: it is said once the lock opens, never dropped unsaid.
    const all = [...kept, ...fresh].filter((k) => k.held || now - k.taken < ANSWER_KEPT_MS);
    const left: Kept[] = [];
    // Taken in this pass, or in this return to the app and lately: the member came back from the lock screen for it.
    // Taken in this pass holds even if the app blips back to the front while the hub is asked (`resumes` moves on).
    const takenNow = new Set<Kept>(fresh);
    // Judged when it is said, not when the pass began: the hub may take long to answer (a stalled pin check or answer).
    const justTaken = (k: Kept) => clock.now() - k.taken < JUST_TAKEN_MS && (takenNow.has(k) || k.resume === resumes);
    /** One Inbox opened at most per pass, and per return, so several pinned answers never flip the screen. */
    let opened = false;
    // An answer held back because its ask pins a file: given up, and said. Its ask opens in the Inbox only when the
    // answer was just taken (the member is coming back from the lock screen for it), even if the hub could first say
    // only later in that same return; one kept from an earlier return, or for longer, resolves while they are busy
    // elsewhere, so the screen is left where it is.
    // The lock may have come back on while the hub was asked: behind it nothing opens and nothing is said. The answer is
    // kept (`held`, so the hub is not asked again) and said once the lock opens; by then it is seldom still just taken.
    const heldPinned = (k: Kept) => {
      if (locked()) {
        k.held = true;
        left.push(k);
        return;
      }
      if (justTaken(k) && !opened && openedIn !== k.resume && openedIn !== resumes) {
        opened = true;
        openedIn = resumes;
        deps.open({ kind: "inbox", id: k.answer.askId });
      }
      deps.onPinnedQuickAnswer?.(k.answer.askId);
    };
    for (const k of all) {
      const a = k.answer;
      const ask = await deps.askRow(a.askId).catch(() => undefined);
      const part = quickAnswerPart(ask, a);
      if (k.held) {
        // Held behind the lock, maybe for long (or across a re-pair): said only if its ask is still one the answer was
        // for. Closed, answered elsewhere, changed or gone meanwhile: dropped unsaid, as there is nothing left to review.
        // A copy that can't place the ask yet keeps it held (never sent: the hub has already refused it).
        if (part) heldPinned(k);
        else if (ask === undefined) left.push(k);
        continue;
      }
      if (part) {
        // An ask that pins a file is answered where the file is seen: a pin may land after the push carried its
        // buttons, so it is checked here. Pinned: never sent, held back (`heldPinned`). Unknown (the hub can't say
        // now): never sent either, kept and tried again, as an ask the copy can't place.
        const pinned = deps.askHasPins ? await Promise.resolve().then(() => deps.askHasPins!(a.askId)).catch(() => undefined) : false;
        if (pinned === true) {
          heldPinned(k);
          continue;
        }
        if (pinned !== false) {
          left.push(k);
          continue;
        }
        // A pin that lands between the check and the answer, or a host with no check: the hub refuses the answer in
        // the same write that would take it, and that refusal is held back the same way, never dropped unsaid.
        const out = await Promise.resolve().then(() => deps.answer(a.askId, part, a.value)).catch(() => false as const);
        if (out === true || (!!out && typeof out === "object" && out.ok === true)) sent++;
        else if (pinnedPushRefusal(out)) heldPinned(k);
        continue;
      }
      // The copy said, and it has caught up since the answer was taken: that is the ask's state, not a lag.
      if (ask !== undefined && catchUps > k.seen) continue;
      // A value no lock screen offers never becomes sendable.
      if (a.value !== "yes" && a.value !== "no") continue;
      left.push(k);
    }
    // At most MOST_KEPT_ANSWERS waiting to be sent, the newest; one held back behind the lock is never evicted unsaid
    // (there are as few as the answers the hub refused as pinned while the lock was on).
    const waiting = left.filter((k) => !k.held);
    const dropped = new Set(waiting.slice(0, Math.max(0, waiting.length - MOST_KEPT_ANSWERS)));
    kept = left.filter((k) => !dropped.has(k));
    return sent;
  };
  const drain = (): Promise<number> => {
    if (locked()) return Promise.resolve(0);
    if (draining) {
      drainAgain = true;
      return draining;
    }
    draining = (async () => {
      let sent = 0;
      do {
        drainAgain = false;
        sent += await drainOnce();
      } while (drainAgain);
      return sent;
    })().finally(() => (draining = null));
    return draining;
  };
  // For a while after the app comes back, answers kept are tried again on a timer too (a copy that was caught up all
  // along says no catch-up).
  let stopRetry: (() => void) | null = null;
  const retrySoon = () => {
    if (stopped) return;
    stopRetry?.();
    const until = clock.now() + ANSWER_RETRY_FOR_MS;
    const stopEvery = clock.every(ANSWER_RETRY_MS, () => {
      if (!kept.length || clock.now() >= until) {
        stopEvery();
        if (stopRetry === stopEvery) stopRetry = null;
        return;
      }
      void drain();
    });
    stopRetry = stopEvery;
  };
  offs.push(() => stopRetry?.());

  // ------------------------------------------------------------- notification replies

  // A reply typed on a notification stays on the device until the hub has it (`quickRepliesDone`): each is handed to
  // the line once a page (under a command id of its own, so a page that loads anew and hands it again changes nothing),
  // and let go of when the hub answers. One the hub refused for good is let go of too, and said; one refused for now (or
  // not answered) waits, and is handed again a little later: 30 seconds, then twice as long after each round that the
  // hub answers none of (up to 5 minutes), back to 30 seconds once it answers one, or once none waits (each let go of,
  // aged out after 7 days, or wiped by a pairing anew): a wait from rounds before never carries over to the next reply.
  const handing = new Set<string>();
  let stopReplyRetry: (() => void) | null = null;
  let replyRounds = 0;
  const retryReplies = () => {
    if (stopReplyRetry || stopped) return;
    replyRounds++;
    stopReplyRetry = clock.after(replyRetryMs(replyRounds), () => {
      stopReplyRetry = null;
      void drainReplies();
    });
  };
  offs.push(() => stopReplyRetry?.());
  const handOne = (r: QuickReply) => {
    handing.add(r.clientMsgId);
    let answer: Promise<{ ok: true } | { ok: false; reason: string }>;
    try {
      answer = deps.reply!(r);
    } catch {
      handing.delete(r.clientMsgId);
      return;
    }
    void answer.then(
      (out) => {
        // Answered (taken, or refused for good): the hub is taking replies, so the next wait starts short again.
        replyRounds = 0;
        const done = out.ok ? { sent: [r.clientMsgId], refused: [] } : { sent: [], refused: [r.clientMsgId] };
        if (!out.ok) deps.onReplyRefused?.(out.reason);
        void Promise.resolve(platform.push.quickRepliesDone?.(done))
          .catch(() => {})
          .finally(() => handing.delete(r.clientMsgId));
      },
      // No answer (the line went), or refused for now: handed again on the next drain, or a little later.
      () => {
        handing.delete(r.clientMsgId);
        retryReplies();
      },
    );
  };
  const drainReplies = async (): Promise<number> => {
    // Behind the App lock nothing is read from the device: the replies wait there until it opens.
    if (!platform.push.quickReplies || !deps.reply || locked() || stopped) return 0;
    // Only to the hub each was typed for: none while unpaired, and one for another hub (paired anew since) never.
    const hub = deps.ids()?.hub;
    if (!hub) return 0;
    // Null when the device could not be read (the bridges say so rather than reject; the catch only guards one that
    // does): nothing is known of what waits, so the wait stands. Both apps refuse the read when their store cannot be
    // opened (Android's Keystore, iOS's Keychain), which `native.ts` says as null; only none waiting reads as `[]`.
    const replies = await platform.push.quickReplies(hub).catch(() => null);
    if (!replies) return 0;
    if (!replies.length) {
      // None waits: the next refusal for now starts at 30 seconds again, and no retry stays set for replies gone.
      replyRounds = 0;
      stopReplyRetry?.();
      stopReplyRetry = null;
      return 0;
    }
    let handed = 0;
    for (const r of replies) {
      if (handing.has(r.clientMsgId) || r.hubId !== hub || stopped || deps.ids()?.hub !== hub) continue;
      handOne(r);
      handed++;
    }
    return handed;
  };
  if (platform.push.onQuickReply) offs.push(platform.push.onQuickReply(() => void drainReplies()));

  // ------------------------------------------------------------- resume

  const resumed = (info?: ResumeInfo) => {
    // Back from under something that lay over the app (Notification Center, the shade) while it stayed in use: no
    // return begins (unless an answer was given there, `glanced`), the focus is as it was said and the registration stands. The line is asked and what was answered or
    // typed on a notification there still goes.
    // Over a page still hidden it stays in use behind the App lock too (`backHidden`, not `focused`), but not once
    // blurred: the app may be all that says the shade is up again, so that begins a return and the blur is forgotten, as
    // over a page shown.
    const glance = info?.fromBackground === false && (focused || (backHidden && !blurred));
    // An owner prompt's sheet coming down (or one just ended) is not the member coming back: only a real return starts
    // a new one. Only when it ended counts, never whether one is up: the App lock prompts as the app comes back, before this.
    if (!glance && clock.now() - prompts.endedAt >= PROMPT_GRACE_MS) resumes++;
    glanced = glance && clock.now() - prompts.endedAt >= PROMPT_GRACE_MS;
    // The line first: everything after it (focus, push, lock-screen answers) goes out on it.
    try {
      deps.wake?.(info);
    } catch {
      // Not started yet: it dials by itself once it is.
    }
    if (!glance && !platform.focus) {
      // Back in front: in use again, whatever the web view said before it went.
      blurred = false;
      putAway = false;
      backHidden = phone && deps.doc?.visibilityState === "hidden";
      say(pageFocused());
    }
    if (!glance) void push();
    void drain().then(() => !stopped && kept.length && retrySoon());
    void drainReplies();
  };
  offs.push(platform.onResume(resumed));
  offs.push(
    platform.onBackground(() => {
      try {
        deps.backgrounded?.();
      } catch {
        // Not started yet: it has nothing to save.
      }
      // The desktop's window says itself whether it is in front.
      if (platform.focus) return;
      saysAway = true;
      putAway = true;
      backHidden = false;
      say(false);
    }),
  );
  offs.push(platform.push.onTokenChange(() => void push()));
  offs.push(
    deps.onCaughtUp(() => {
      catchUps++;
      void push();
      void drain();
      void drainReplies();
    }),
  );
  void push();
  void drain().then(() => !stopped && kept.length && retrySoon());
  void drainReplies();

  return {
    stop() {
      stopped = true;
      for (const off of offs.splice(0)) {
        try {
          off();
        } catch {
          // Gone already.
        }
      }
    },
    focused: () => focused,
    showing(on: string | null) {
      const next = on || own;
      if (next === surface) return;
      surface = next;
      // Told at once while in use: the hub hears the chat open (or closed) before the assistant's next message.
      if (said === true) line.sendFocus(true, surface);
    },
    drain,
    kept: () => kept.length,
    drainReplies,
    registered: () => registered,
    refreshFocus: () => (platform.focus ? say(seen) : say(pageFocused())),
    refreshPush: (again = false) => push(again),
  };
}

// ------------------------------------------------------------------ App lock

/** Whether the lock is on here: kept on the device alone, never synced. */
export function appLockOn(store: Pick<Storage, "getItem"> | null | undefined): boolean {
  try {
    return store?.getItem(APP_LOCK_KEY) === "1";
  } catch {
    return false;
  }
}

/** Turns the lock on or off here. */
export function setAppLock(store: Pick<Storage, "setItem" | "removeItem"> | null | undefined, on: boolean): void {
  try {
    if (on) store?.setItem(APP_LOCK_KEY, "1");
    else store?.removeItem(APP_LOCK_KEY);
  } catch {
    // Storage switched off: the lock stays as it was.
    return;
  }
  try {
    globalThis.dispatchEvent?.(new Event(APP_LOCK_EVENT));
  } catch {
    // No page to tell (the tests): nothing listens.
  }
}

/** The words for a device's biometric: `Face ID`, `Touch ID`, or `Biometrics`; null when it has none. */
export function biometricName(kind: string, platform: PlatformBridge["kind"]): string | null {
  if (kind === "none") return null;
  if (platform === "ios" && kind === "face") return "Face ID";
  if (platform === "ios" && kind === "touch") return "Touch ID";
  return t("platform.lock.biometrics");
}

/**
 * Prompts this device shows for its owner (Face ID, a fingerprint, the passcode), from the lock or from Settings. While
 * one is up, and just after, the app leaving the front and coming back is the prompt's own doing (iOS makes the app
 * inactive under its sheet), never a reason to lock or to prompt again.
 */
export interface OwnerPrompts {
  busy: number;
  endedAt: number;
}

export const ownerPrompts: OwnerPrompts = { busy: 0, endedAt: Number.NEGATIVE_INFINITY };

/** How long after a prompt ends the app leaving or coming back is still the prompt's doing. */
export const PROMPT_GRACE_MS = 1_500;

/** Asks the owner to prove it is them, counted in `prompts`; false when they did not or the device failed. */
export async function promptOwner(authenticate: (reason: string) => Promise<boolean>, reason: string, now: () => number = Date.now, prompts: OwnerPrompts = ownerPrompts): Promise<boolean> {
  prompts.busy++;
  try {
    return (await authenticate(reason)) === true;
  } catch {
    return false;
  } finally {
    prompts.busy = Math.max(0, prompts.busy - 1);
    prompts.endedAt = now();
  }
}

export interface AppLockState {
  locked: boolean;
  /** The last prompt did not unlock. */
  failed: boolean;
  /** A prompt is up now. */
  busy: boolean;
}

export interface AppLockDeps {
  /** Whether the lock is on here (read each time: Settings turns it on and off). */
  on(): boolean;
  /** Whether the device has any way to prove its owner at all (a passcode at least); a failure to say reads as yes. */
  secure(): Promise<boolean>;
  authenticate(reason: string): Promise<boolean>;
  changed(state: AppLockState): void;
  now?(): number;
  prompts?: OwnerPrompts;
}

export interface AppLock {
  state(): AppLockState;
  /** The app opened: locked already (set when made), and the owner asked at once. */
  start(): void;
  /** The app left the front (hidden, or the page put away): locked. */
  background(): void;
  /** The app came back to the front: the owner asked, once, if it locked while away. */
  front(): void;
  /** Asks the owner now (the Unlock button); one prompt at a time, a second press waits on the first. */
  unlock(): Promise<boolean>;
}

/**
 * The App lock. Fails closed: with the lock on, the app starts locked (before anything is drawn) and unlocks only for
 * the owner (Face ID or Touch ID with the passcode behind them, a fingerprint or the device credential), whatever the
 * biometric's state; only a device with no way to prove its owner at all opens. It locks when the app goes to the
 * back, never on coming to the front, so a prompt's own coming and going never locks it again.
 */
export function createAppLock(deps: AppLockDeps): AppLock {
  const now = deps.now ?? Date.now;
  const prompts = deps.prompts ?? ownerPrompts;
  let locked = deps.on();
  let failed = false;
  let unlocking: Promise<boolean> | null = null;
  let askOnFront = false;
  const state = (): AppLockState => ({ locked, failed, busy: unlocking !== null });
  const emit = () => deps.changed(state());
  const promptNear = () => prompts.busy > 0 || now() - prompts.endedAt < PROMPT_GRACE_MS;
  const unlock = (): Promise<boolean> => {
    if (!locked) return Promise.resolve(true);
    if (unlocking) return unlocking;
    failed = false;
    askOnFront = false;
    unlocking = promptOwner(deps.authenticate, t("platform.lock.unlock"), now, prompts)
      .then((ok) => {
        if (ok) locked = false;
        failed = !ok;
        return ok;
      })
      .finally(() => {
        unlocking = null;
        emit();
      });
    emit();
    return unlocking;
  };
  return {
    state,
    start() {
      if (!locked) return;
      void deps
        .secure()
        .catch(() => true)
        .then((secure) => {
          if (secure === false) {
            // No passcode, no biometric: nothing could ever open it.
            locked = false;
            failed = false;
            emit();
            return;
          }
          void unlock();
        });
    },
    background() {
      if (unlocking || !deps.on() || promptNear()) return;
      askOnFront = true;
      if (locked) return;
      locked = true;
      failed = false;
      emit();
    },
    front() {
      if (!locked || !askOnFront || unlocking || promptNear()) return;
      void unlock();
    },
    unlock,
  };
}

/**
 * Locks as the app goes to the back and asks again as it comes back, by the page's word and the device's, until undone.
 * The device's counts even while the page says hidden: a phone's web view may still say so from before the app came
 * back, and says nothing as it is put away again. Each word is passed on, never the first alone: one that comes as the
 * owner is asked locks nothing (`background`), and the next still does.
 */
export function followAppLock(lock: Pick<AppLock, "background" | "front">, deps: { doc: Document; win: Window; platform: Pick<PlatformBridge, "onResume" | "onBackground"> }): () => void {
  const { doc, win, platform } = deps;
  const away = () => lock.background();
  const front = () => lock.front();
  const look = () => (doc.visibilityState === "hidden" ? away() : front());
  doc.addEventListener("visibilitychange", look);
  win.addEventListener("pagehide", away);
  const offs = [platform.onResume(front), platform.onBackground(away)];
  return () => {
    doc.removeEventListener("visibilitychange", look);
    win.removeEventListener("pagehide", away);
    for (const off of offs) off();
  };
}
