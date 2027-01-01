// The platform bridge: one shape for what the screens ask of the device they run on, whether a browser or installed
// PWA (`web.ts`), the iOS / Android app (`native.ts`, through the `PillNative` Capacitor plugin) or the desktop app
// (`native.ts`, through `window.__PILL_DESKTOP__` when it offers a part, the web's otherwise). The mobile app is
// connect-only: it pairs with a hub as a browser does and never runs a node or an agent harness of its own.

import type { PlainWay } from "../../../sync/src/plainWay";

/** Where the screens run. */
export type PlatformKind = "web" | "ios" | "android" | "desktop";

/** A licence text of the app's own: its file's name, what it is listed as, and all its words. */
export interface AppNotice {
  file: string;
  name: string;
  text: string;
}

/** A permission as the device reports it: `prompt` when it has not been asked yet (or may be asked again). */
export type PermissionState = "granted" | "denied" | "prompt";

/** Why a QR scan could not run: camera access off, no camera, a scan already open, or anything else. */
export type QrScanFault = "denied" | "unavailable" | "busy" | "error";

export class QrScanError extends Error {
  readonly reason: QrScanFault;
  constructor(reason: QrScanFault) {
    super(`QR scan: ${reason}`);
    this.name = "QrScanError";
    this.reason = reason;
  }
}

/** The biometric a device unlocks with, or `none`. */
export type BiometricKind = "face" | "touch" | "fingerprint" | "iris" | "none";

export type HapticImpact = "light" | "medium" | "heavy";
export type HapticNotice = "success" | "warning" | "error";

/**
 * A device's registration for push, for the hub to keep (Wave M3): the provider's token, and the device's push key
 * (X25519, raw 32 bytes as unpadded base64url) the hub seals every notification to. The private half never leaves the
 * device's Keychain (iOS App Group `group.dev.pill.app`) or Keystore-wrapped storage (Android).
 */
export interface PushRegistration {
  provider: "apns" | "fcm";
  /** The APNs device token (hex) or the FCM registration token. */
  token: string;
  /** APNs only: which gateway the token belongs to, named as the pill.link relay names it (`environment`). */
  environment: "production" | "sandbox" | null;
  /** The device's X25519 public key, unpadded base64url (43 characters). */
  pushPub: string;
  /** `computePushKeyId(pushPub)`: 16 lowercase hex characters. */
  pushKeyId: string;
}

/** What a notification is about (`pill.push.v1`). */
export type PushKind =
  | "inbox_notice"
  | "inbox_ask_blocking"
  | "inbox_ask_nonblocking"
  | "thread_done"
  | "discussion_done"
  | "agent_activity"
  | "task_done"
  | "agent_ping"
  | "in_app_assistant"
  | "update_available"
  | "dismiss";

export const PUSH_KINDS: readonly PushKind[] = [
  "inbox_notice",
  "inbox_ask_blocking",
  "inbox_ask_nonblocking",
  "thread_done",
  "discussion_done",
  "agent_activity",
  "task_done",
  "agent_ping",
  "in_app_assistant",
  "update_available",
  "dismiss",
];

/** How a notification sounds: the device's own, a softer one where the device has it (else its own), or none. */
export type PushSound = "default" | "subtle" | "none";

/** Approve / Decline from the lock screen, on a single-step ask. */
export interface QuickApproveAction {
  ask_id: string;
  approve_label: string;
  decline_label: string;
  approve_value: string;
  decline_value: string;
}

/** A reply typed on the lock screen to the assistant's In-app message, sent on that In-app channel. */
export interface QuickReplyAction {
  /** The In-app channel, by its name. */
  channel: string;
  reply_label: string;
  /** What the reply field says while empty. */
  placeholder: string;
}

/**
 * A notification as the device decrypts it (`pill.push.v1`), after `parsePushPayload`: every optional field the hub
 * left out, or sent malformed, is null, so iOS, Android and the web read one payload the same way.
 */
export interface PushPayloadV1 {
  v: 1;
  id: string;
  kind: PushKind;
  title: string | null;
  body: string | null;
  project_id: string | null;
  project_name: string | null;
  /** A `pill://inbox|thread|discussion|task/<id>` link, never a pairing link. */
  deep_link: string | null;
  collapse_id: string | null;
  badge: number | null;
  sound: PushSound;
  /** Only on an ask (`inbox_ask_blocking`, `inbox_ask_nonblocking`). */
  quick_approve: QuickApproveAction | null;
  /** Only on the assistant's In-app message (`in_app_assistant`). */
  quick_reply: QuickReplyAction | null;
}

/** An answer given from the lock screen, kept on the device until the app sends it (`ask.answer`). */
export interface QuickAnswer {
  askId: string;
  value: string;
  /** When it was given, in ms since the epoch. */
  at: number;
}

/**
 * A reply typed on a notification to the assistant's In-app message (a phone's lock screen, the desktop's banner), kept
 * on the device until the app hands it to the hub (`channel.in_app_send`). `clientMsgId` is chosen when it is typed and
 * never again: sent twice (a retry, a second drain), the hub keeps it once.
 */
export interface QuickReply {
  clientMsgId: string;
  /** The In-app channel, by its name, as the notification said it. */
  channel: string;
  text: string;
  /** When it was typed, in ms since the epoch. */
  at: number;
  /** The hub the device was paired with when the notification came: the reply goes to that hub alone. */
  hubId: string;
}

/** A notification the app shows itself (a foreground one, or the web's fallback). */
export interface LocalNotice {
  title: string;
  body: string;
  /** Where tapping it goes. */
  deepLink?: string;
  /** Replaces an earlier notice with the same tag. */
  tag?: string;
  /** The notification's own id, where the device keeps one (the hub's, for a notification it sent). */
  id?: string;
  /** `none`: shown without a sound; `subtle`: a softer one where the device has it (else its own). */
  sound?: PushSound;
  /** The count on the app's icon once it is shown, where the device shows one. */
  badge?: number;
  /** A reply field on it (the assistant's In-app message), where the device offers one (`push.onQuickReply`). */
  quickReply?: QuickReplyAction;
  /** The hub this device is paired with: a reply typed on it goes to that hub alone. No field without it. */
  hubId?: string;
}

/** Where a `pill://` (or pill.link) link leads. */
export type DeepLinkTarget =
  | { kind: "inbox"; id: string; project?: string }
  | { kind: "thread"; id: string; project?: string }
  | { kind: "discussion"; id: string; project?: string }
  | { kind: "task"; id: string; project?: string; outcome?: string }
  /** Settings, Updates (`pill://settings/updates`): where a release found is reviewed. No other setting has a link. */
  | { kind: "updates" }
  | { kind: "share" }
  /**
   * A widget's taps (Wave N7b): the Inbox, Home, a project, and a new thread there. A widget's Dictate is no link of its
   * own: it is a trusted native handoff (`share.intent`) opened as `intent` below.
   */
  | { kind: "inboxList" }
  | { kind: "home" }
  | { kind: "project"; id: string }
  | { kind: "new"; project?: string }
  /**
   * A Shortcut, Siri or the Action Button opened the app (`pill://intent/<action>[?project=<id>]`, iOS App Intents):
   * the words asked, if any, wait natively (`intents.pending`), never in the link.
   */
  | { kind: "intent"; action: IntentAction; project?: string }
  /** A pairing link, written the way the pairing screen reads one (`<relay>/pair/<hub>#k=…&t=…`, or a direct hub's). */
  | { kind: "pair"; link: string };

/** What is shared out to, or in from, the OS share sheet. */
export interface SharePayload {
  title?: string;
  text?: string;
  url?: string;
}

/** Where a share or a Shortcut asked to go: the member's Assistant, or one of their open projects. */
export type ShareDestination = { kind: "assistant" } | { kind: "project"; id: string; name?: string };

/** What another app shared into Pill (`share.pending`): its words and link, where it goes, and its files. */
export interface PendingShare extends SharePayload {
  destination?: ShareDestination;
  /** The files staged by the share sheet, read whole off the device and let go of there. */
  files?: File[];
  /** How many staged files could not be read back (gone, refused, other than their size said): said once, in a toast. */
  missingFiles?: number;
}

/** The places the native share sheet and Shortcuts offer (`share.targets`): the Assistant, then each open project. */
export interface ShareTargets {
  assistantName?: string;
  /**
   * `glyph`: the project's built-in glyph (one of `SHARE_GLYPHS`) or capsule (`SHARE_CAPSULES`), when its icon is one.
   * `picture`: where its picture is kept (`sha256:` and 64 hex digits), when its icon is one. A letter shows otherwise.
   */
  projects: Array<{ id: string; name: string; glyph?: string; picture?: string }>;
  /** Pictures the app may not have yet, by where they are kept: each a small PNG in base64. An app before them drops them. */
  pictures?: Record<string, string>;
}

/** What a Shortcut asked for: a message, a dictation, or the Inbox. */
export type IntentAction = "ask" | "dictate" | "inbox";

/** A Shortcut's request as the app kept it (`share.intent`), taken once. */
export interface PendingAppIntent {
  action: IntentAction;
  prompt?: string;
  destination?: ShareDestination;
}

/** Undoes a listener. */
export type Unlisten = () => void;

/**
 * How the app came back to the front. `fromBackground` true: it was put away (another app, the Home Screen, a tab
 * hidden) and is shown again; false: something lay over it a moment (Notification Center, Control Center, Android's
 * notification shade, a system sheet) and it was never put away.
 */
export interface ResumeInfo {
  fromBackground: boolean;
}

/**
 * How a native save ended: `saved` into the device's Downloads (Android 10+), `shared` through the OS share sheet (iOS,
 * older Android), `cancelled` by the person (the sheet put away), or `failed` (no plugin, a refused address, an error).
 */
export type FileSaveOutcome = "saved" | "shared" | "cancelled" | "failed";

export interface FileSaveResult {
  outcome: FileSaveOutcome;
  /**
   * Failed because the app refused it `BUSY`: a sheet of its own already up (or on its way), or, for bytes sent in
   * pieces, as many saves open at once as it takes. Trying again another way at once meets the same refusal.
   */
  busy?: boolean;
}

/** A file to save natively from the hub's address (`/files/stream/<ticket>`), streamed to disk by the app itself. */
export interface FileSaveUrl {
  url: string;
  name: string;
  /** The type it is saved as: plain bytes where Android's Downloads would add the type's ending to its name. */
  mime?: string;
  /** Its own type for a share sheet, when `mime` isn't that: Android offers apps by it. Left out, `mime` is. */
  shareMime?: string;
  /** The app is about to show the share sheet (or saved without one): a "Preparing…" toast can go. */
  onReady?: () => void;
}

/** A file whose bytes the page already holds, handed to the app in pieces. */
export interface FileSaveBlob {
  blob: Blob;
  name: string;
  /** As `FileSaveUrl`'s. */
  mime?: string;
  shareMime?: string;
  onReady?: () => void;
}

/** What the native keyboard says with its height: how long it takes to get there (ms; 0: at once). */
export interface KeyboardInsetMeta {
  duration?: number;
  /** What covers the foot is a bar of the keys' (an iPad's Shortcuts Bar), not the keys, whatever its height says. */
  bar?: boolean;
}

/** What the page adds to the system's edit menu for the words selected: `SelectionMenu`'s Cite and Add to vocabulary. */
export interface SelectionActions {
  cite: boolean;
  vocab: boolean;
}
export type SelectionAction = keyof SelectionActions;

/** One sign-in's return to catch on this device's loopback: the redirect address's parts, and the `state` it must name. */
export interface OauthCaptureRequest {
  host: "127.0.0.1" | "localhost";
  /** 0: one the device picks. */
  port: number;
  path: string;
  state: string;
  ttl_ms?: number;
  /** The provider's page, opened by the device once it listens, over the app: only where `oauthCaptureOpens`. */
  authorize_url?: string;
}

/** How a catcher started. `unavailable`: this device has none (a browser, an app from before it). */
export type OauthCaptureStarted = { status: "listening"; id: string; port: number } | { status: "port_in_use" } | { status: "error"; detail: string } | { status: "unavailable" };

/** How a catcher ended, once. `query`: only when caught, as the browser sent it, with no `?`. */
export interface OauthCaptureEvent {
  id: string;
  kind: "caught" | "timeout" | "cancelled" | "error";
  query?: string;
  detail?: string;
}

/** A signed UI update downloaded, checked and unpacked on the device, waiting to be swapped in. */
export interface OtaStagedInfo {
  version: string;
  commit: string;
  manifestSeq: number;
  headline: string | null;
  notes: string | null;
  publishedAt: number;
}

/**
 * How the iOS / Android app's own screens stand (the signed in-app UI update): what runs, what came with the app, and
 * what is staged. `enabled` false: this app takes none (the web, the desktop app, F-Droid's, an app from before it).
 */
export interface OtaState {
  enabled: boolean;
  channel: "stable" | "redpill" | null;
  nativeVersion: string;
  bundledVersion: string;
  activeVersion: string;
  usingOta: boolean;
  /** Looking for an update, or downloading and checking one. */
  checking: boolean;
  staged: OtaStagedInfo | null;
  lastCheckedAt: number | null;
  lastError: string | null;
  /** The version that failed its first start and was taken back. */
  rolledBackFrom: string | null;
}

/** How a sign-in the app opened by its page's link ended (`PlatformBridge.oauthLink`). `query`: as the browser sent it, with no `?`. */
export type OauthLinkEnd = { status: "caught"; query: string } | { status: "cancelled" } | { status: "error" };

/** What the screens ask of the device. Every method resolves (never rejects) with a plain "no" where unsupported. */
export interface PlatformBridge {
  readonly kind: PlatformKind;
  /** True on iOS and Android: the app pairs with a hub and never runs a node of its own. */
  readonly connectOnly: boolean;

  /**
   * The app's own way to a hub over plain `http` and `ws` (Android: its web view asks for neither off the phone). Null
   * when it could not start; left out where the page asks a hub itself.
   */
  plainWay?(): Promise<PlainWay | null>;

  /**
   * The licence texts the app carries beside the web client's own (Android: Google Play's app has those inside Google's
   * libraries). None from an app that has none, or is too old to say; refused by one that could not read its own just then;
   * left out where there is no such app.
   */
  notices?(): Promise<AppNotice[]>;

  /** Small secrets (keys, tokens) kept by the device: the Keychain / Keystore on mobile, local storage on the web. */
  vault: {
    get(key: string): Promise<string | null>;
    set(key: string, value: string): Promise<boolean>;
    delete(key: string): Promise<boolean>;
  };

  push: {
    /** The notification permission; `request` asks the person when they have not been asked yet. */
    permission(request?: boolean): Promise<PermissionState>;
    /** Registers for push with the hub's and this device's ids; null where push is not offered (the web, desktop). */
    register(hubId: string, deviceId: string): Promise<PushRegistration | null>;
    unregister(): Promise<boolean>;
    /** Answers given from the lock screen not sent yet, taken off the device's queue (each handed out once). */
    takeQuickAnswers(): Promise<QuickAnswer[]>;
    /**
     * Replies typed on a notification for the hub `hubId` (the one paired now) not yet handed to it, oldest first.
     * Read, not taken: each stays on the device until `quickRepliesDone` names it, so a reply is never lost between
     * the device and the line. One typed for another hub is never given (the device lets go of it). Null when the
     * device could not be read (the read failed, or an app too old to answer): nothing is known of what waits, unlike
     * `[]` (none waits). Never rejects. Left out: the device offers no reply on a notification.
     */
    quickReplies?(hubId: string): Promise<QuickReply[] | null>;
    /** The hub has these replies (`sent`), or refused them for good (`refused`): off the device, and the notification
     * they were typed on put right. */
    quickRepliesDone?(done: { sent: string[]; refused: string[] }): Promise<void>;
    /** A reply was typed on a notification just now: read them (`quickReplies`). */
    onQuickReply?(listener: () => void): Unlisten;
    /** Shows a notification from the app itself; false when it could not be shown. */
    notifyLocal(notice: LocalNotice): Promise<boolean>;
    /** The push service gave this device a new token (FCM rotates them): register again so the hub has it. */
    onTokenChange(listener: () => void): Unlisten;
    /** Takes the notifications shown under a collapse id off the screen (answered elsewhere); where the device can. */
    dismiss?(collapseId: string): Promise<void>;
    /** The count on the app's icon (what still waits); where the device shows one. */
    setBadge?(count: number): Promise<void>;
    /**
     * A notification the app showed was tapped: the `pill://` link it carried, only ever one of an ask, thread,
     * discussion or task (`isNotificationLink`), never a pairing link or the share inbox.
     */
    onTap?(listener: (deepLink: string) => void): Unlisten;
  };

  /** Whether the app's window is in front, where the device says so itself (the desktop app); the page's own otherwise. */
  focus?: {
    isFocused(): Promise<boolean>;
    onChange(listener: (focused: boolean) => void): Unlisten;
  };

  biometrics: {
    available(): Promise<BiometricKind>;
    /** Asks the owner: the biometric, with the device's passcode or credential behind it where the OS offers it. */
    authenticate(reason: string): Promise<boolean>;
    /**
     * Whether the device has any way to prove its owner (a passcode at least), whatever its biometric's state; left
     * out, or failing, it reads as yes (App lock fails closed).
     */
    deviceSecure?(): Promise<boolean>;
  };

  /**
   * Scans a QR code with the camera: the text it holds, or null when the person cancelled (or no camera is offered).
   * Rejects with a `QrScanError` when the camera can't be used, saying why.
   */
  scanQr(): Promise<string | null>;

  haptics: {
    impact(style?: HapticImpact): Promise<void>;
    notify(type: HapticNotice): Promise<void>;
    /**
     * A selection tick, as a picker's wheel clicks (`platform/haptics.ts` `hapticTick`). Optional: a bridge without one
     * (an older shell, a test's mock) is given the lightest impact in its place.
     */
    selection?(): Promise<void>;
  };

  share: {
    /** Opens the OS share sheet; true when something was shared. */
    out(payload: SharePayload): Promise<boolean>;
    /** What another app shared into Pill, taken once (its staged files read and let go of). */
    pending(): Promise<PendingShare | null>;
    /**
     * Tells the native share sheet and Shortcuts which places to offer; null forgets them (signed out). Left out where
     * there is no native share sheet (the web, desktop). Whether the app kept them.
     */
    syncTargets?(targets: ShareTargets | null): Promise<boolean>;
  };

  /** Shortcuts, Siri and the Action Button (iOS App Intents): the request the app was opened for, taken once. */
  intents?: {
    pending(): Promise<PendingAppIntent | null>;
  };

  /**
   * Saving a file to the device where the web view cannot (`files/download.ts`): the iOS and Android apps, whose web
   * views ignore `<a download>`. `nativeSave` false (a browser, the PWA, the desktop app): the page saves it itself.
   */
  files: {
    readonly nativeSave: boolean;
    saveFromUrl(req: FileSaveUrl): Promise<FileSaveResult>;
    saveBlob(req: FileSaveBlob): Promise<FileSaveResult>;
  };

  keyboard: {
    /** The on-screen keyboard's height over the page, in CSS pixels (0 when hidden). */
    inset(): Promise<number>;
    /**
     * Each change of the keyboard's height. `meta.duration`: how long the native keyboard takes to get there, in ms
     * (0: at once), when the native app says (iOS, and Android 11+ as its keys start to move); absent on the web, on
     * Android 8-10, and for a change the keys make without animating.
     */
    onInset(listener: (height: number, meta?: KeyboardInsetMeta) => void): Unlisten;
  };

  voice: {
    /** The microphone (and, on iOS, speech) permission dictation needs. */
    requestPermission(): Promise<PermissionState>;
  };

  links: {
    /** The link the app was opened with, if any, taken once. */
    launch(): Promise<DeepLinkTarget | null>;
    onOpen(listener: (target: DeepLinkTarget) => void): Unlisten;
  };

  /**
   * Catches one sign-in's return on this device's own loopback, so nobody pastes an address (the desktop app; the iOS
   * and Android apps that have it). Called only where the hub said `feat:oauth_loopback_capture`. Listen with
   * `onOauthCapture` before starting one: it ends once, in one event, and only a caught one carries anything.
   */
  oauthCaptureStart(req: OauthCaptureRequest): Promise<OauthCaptureStarted>;
  /**
   * Whether the device opens the provider's page itself (iOS and Android): a phone puts an app away with the browser in
   * front, and its listener with it, so the page comes up over the app. Closed by the person, the catcher is `cancelled`.
   */
  readonly oauthCaptureOpens?: boolean;
  /**
   * Whether the app hands a page to the member's own browser itself, press or no press (the desktop app that can). Left out,
   * or false, where the browser or the web view opens it, and may hold back one no press asks for.
   */
  opensOutside?(): boolean;
  /** Stops it; its port is free once this resolves. False for one that ended already. */
  oauthCaptureCancel(id: string): Promise<{ cancelled: boolean }>;
  onOauthCapture(listener: (event: OauthCaptureEvent) => void): Unlisten;
  /**
   * A sign-in that comes back to the app's own page, `https://app.pill.link/oauth/callback`, whose link this app takes
   * itself (the iOS and Android apps that can): its page opened over the app, its return never a page in the browser.
   * `ready`: whether the system gives this app that link (iOS 17.4; Android, once it has verified it). `open` ends once.
   */
  oauthLink?: {
    ready(): Promise<boolean>;
    open(authorizeUrl: string): Promise<OauthLinkEnd>;
  };

  /**
   * The Home Screen and Lock Screen widgets (iOS and Android): the snapshot they draw (`platform/widgetSnapshot.ts`),
   * written as JSON the app checks again before it keeps it; cleared on sign-out. Absent where there are none.
   */
  widgets?: {
    sync(snapshotJson: string): Promise<boolean>;
    clear(): Promise<boolean>;
  };

  /**
   * The system's own edit menu over selected words (Copy, Look Up), where the page can add to it: the iOS and Android
   * apps. Left out in a browser and the desktop app.
   */
  selectionMenu?: {
    /** What the menu offers for the words selected now. False where the app is too old to add anything. */
    setActions(actions: SelectionActions): Promise<boolean>;
    onAction(listener: (action: SelectionAction) => void): Unlisten;
  };

  /**
   * The device's clipboard, by the app itself (iOS and Android): the web view's own is refused after a wait, or asks each
   * time. Left out in a browser and the desktop app, whose page has its own (`clipboard.ts`).
   */
  clipboard?: {
    /** Whether the text is on it now; null where the app is too old to say. `sensitive`: never shown by the system. */
    write(text: string, sensitive?: boolean): Promise<boolean | null>;
    /** The text on it, or why there is none: no text there, or the device (or the member, asked by it) refused. Null where
     *  the app is too old to have one. */
    read(): Promise<{ status: "ok"; text: string } | { status: "empty" } | { status: "blocked" } | null>;
  };

  /**
   * The phone's store's own rating sheet (iOS and Android). True when the store took the request: it decides whether the
   * sheet is drawn, and tells no one. False where it did not, where the build has no store (Android's `foss`), and where the
   * app is too old to ask. Left out in a browser and the desktop app. When it is asked is `reviewPrompt.ts`'s to say.
   */
  review?: { request(): Promise<boolean> };

  /**
   * The app came back to the foreground (a tab shown again, on the web), and how (`ResumeInfo`): a listener that takes
   * nothing hears every one.
   */
  onResume(listener: (info?: ResumeInfo) => void): Unlisten;

  /**
   * The app was put away (a tab hidden, on the web). May be said again before it is back. An Android app before 1.0.4
   * never says it, and an iOS one that old only as its grace in the back ends: the page's own `visibilitychange` is heard
   * beside this (`foreground.ts`, which screens ask).
   */
  onBackground(listener: () => void): Unlisten;

  /**
   * The app's own chrome (status and navigation bars, the window behind the web view) to match the page's theme,
   * where the device draws it itself (iOS and Android). `followsSystem`: the page follows the device's own Light or
   * Dark (System), so iOS leaves its style unpinned and the page keeps reading the device's scheme. `ground`: the page's
   * own ground (`#RRGGBB`) where a palette is chosen, for the window behind it, and `grounds` that palette's in both
   * modes, for a shell that turns with the device or starts before the page has said; neither for Pill Default, whose
   * two the shell has. A shell that does not know them keeps the mode's. Never throws.
   */
  appearance?: {
    setMode(mode: "ink" | "paper", followsSystem?: boolean, ground?: string, grounds?: Readonly<Record<"ink" | "paper", string>>): Promise<void>;
  };

  otaGetState(): Promise<OtaState>;
  /** Looks now, and stages what it finds: the state once that ends. */
  otaCheckNow(): Promise<OtaState>;
  /** Swaps the staged screens in and loads them: `applied` true, and this page is about to go. */
  otaApplyStaged(): Promise<{ applied: boolean }>;
  /** These screens started: without it the app takes a new update back after 30 seconds. */
  otaConfirmBoot(): Promise<{ confirmed: boolean }>;
  /** Back to the screens that came with the app, loaded at once. */
  otaRollbackToBundled(): Promise<{ rolledBack: boolean }>;
  onOtaStateChanged(cb: (state: OtaState) => void): Unlisten;
}
