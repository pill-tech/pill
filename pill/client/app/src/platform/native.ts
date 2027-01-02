// The bridge in the iOS and Android apps, through the `PillNative` Capacitor plugin (`pill/mobile/ios`,
// `pill/mobile/android`; its methods are listed in `pill/mobile/README.md`), and in the desktop app, through
// `window.__PILL_DESKTOP__` for each part it offers and the web's for the rest.
//
// Capacitor puts `window.Capacitor` in the app's web view itself, so the screens import nothing of it: the web build
// is the same file in a browser and in the app. Every answer from native code is checked before it is believed, and
// every method resolves with a plain "no" when the plugin is missing or fails.

// By path, as `deepLink.ts` reads the tailnet: the platform layer compiles alone in its tests.
import { plainWayOf } from "../../../sync/src/plainWay";
import { SAFE_ID, isNotificationLink, parseDeepLink } from "./deepLink";
import { computePushKeyId } from "./pushCrypto";
import { CLIENT_MSG_ID, MOST_REPLIES, REPLY_HUB_ID, checkReplies, replyChannel } from "./quickReply";
import { VAULT_KEY, otaOff } from "./web";
import type { WebEnv } from "./web";
import type { AppNotice, BiometricKind, DeepLinkTarget, FileSaveResult, IntentAction, LocalNotice, OauthCaptureEvent, OauthCaptureRequest, OauthCaptureStarted, OauthLinkEnd, OtaStagedInfo, OtaState, PendingAppIntent, PendingShare, PermissionState, PlatformBridge, PushRegistration, QrScanFault, QuickAnswer, QuickReply, SelectionAction, SelectionActions, ShareDestination, SharePayload, ShareTargets, Unlisten } from "./types";
import { QrScanError } from "./types";
import { SHARE_PICTURE_MOST } from "./shareTargetSync";
import "../i18n/catalogs/en/platform";
import { t } from "../i18n/t";

/** A listener's handle as Capacitor returns it. */
export interface ListenerHandle {
  remove(): Promise<void> | void;
}

/** The `PillNative` plugin as the web view sees it: every method takes and gives an object. */
export interface PillNativePlugin {
  [method: string]: unknown;
  addListener?(event: string, fn: (data: Record<string, unknown>) => void): Promise<ListenerHandle> | ListenerHandle;
  offstageOpen?(req: object): Promise<unknown>;
  offstagePaint?(req: object): Promise<unknown>;
  offstageClose?(req: object): Promise<unknown>;
}

/** The part of `window.Capacitor` the bridge uses. */
export interface CapacitorGlobal {
  getPlatform?(): string;
  isNativePlatform?(): boolean;
  registerPlugin?(name: string): unknown;
  Plugins?: Record<string, unknown>;
}

/** A notification as the desktop shell shows it (`pill_notify_show`, `DesktopNotifyRequest` in `pill/desktop`). */
export interface DesktopNotifyRequest {
  id: string;
  title: string;
  body?: string;
  deep_link?: string;
  collapse_id?: string;
  /** `subtle` only to a shell of version 2 or later (an older one refuses a sound it does not know). */
  sound?: "default" | "subtle" | "none";
  badge?: number;
  /** A reply field, with the hub a reply goes to (version 2 or later; an older shell's bridge leaves it out). */
  quick_reply?: { channel: string; hub_id: string; reply_label: string; placeholder: string };
}

/**
 * What the desktop app may offer the screens (`window.__PILL_DESKTOP__`, `pill/desktop/src/script.rs`); each part is
 * optional, so an older shell (or none) is read the same way. The shell holds no token and no hub address: its
 * notification and focus commands are a narrow IPC bridge, allowed from the hub's own page alone.
 */
export interface PillDesktopApi {
  /** The bridge's version: 2 and later take the `subtle` sound and a reply field. Left out: 1. */
  version?: number;
  /** `granted`, `denied`, `prompt` or `unsupported`, as the shell's `Permission` says. */
  notifyPermission?(): Promise<string> | string;
  notifyRequestPermission?(): Promise<string> | string;
  notifyShow?(req: DesktopNotifyRequest): Promise<unknown>;
  notifyDismiss?(collapseId: string): Promise<unknown>;
  setBadge?(count: number): Promise<unknown>;
  isFocused?(): Promise<boolean> | boolean;
  /** `{ focused }` each time the window gains or loses focus. Its undo may return a promise. */
  onFocusChange?(cb: (payload: { focused?: unknown } | null | undefined) => void): () => unknown;
  /** `{ id, deep_link }` when a notification the shell showed is clicked. Its undo may return a promise. */
  onNotificationTap?(cb: (payload: { id?: unknown; deep_link?: unknown } | null | undefined) => void): () => unknown;
  /**
   * Called when a reply is typed on a notification the shell showed with a reply field (version 2): the shell holds
   * it (`notifyQuickReplies`), and this wakes the page to read it. Its undo may return a promise.
   */
  onNotificationReply?(cb: (payload: unknown) => void): () => unknown;
  /**
   * The replies the shell holds for the hub `hubId`, oldest first (`{ client_msg_id, id, channel, hub_id, text, at }`):
   * read, not taken; any for another hub is let go of (version 2).
   */
  notifyQuickReplies?(hubId: string): Promise<unknown> | unknown;
  /** The hub has these replies, or refused them for good: the shell lets go of them (version 2). */
  notifyQuickRepliesDone?(ids: string[]): Promise<unknown> | unknown;
  /** The older shells' one notification method. */
  notify?(notice: LocalNotice): Promise<boolean> | boolean;
  vault?: {
    get(key: string): Promise<string | null>;
    set(key: string, value: string): Promise<boolean | void>;
    delete(key: string): Promise<boolean | void>;
  };
  /** Catches one sign-in's return on this machine's loopback (`pill/desktop/src/oauth_capture.rs`). */
  oauthCaptureStart?(req: OauthCaptureRequest): Promise<unknown>;
  oauthCaptureCancel?(id: string): Promise<unknown>;
  /** `{ id, kind, query?, detail? }` as one ends. Its undo may return a promise. */
  onOauthCapture?(cb: (payload: unknown) => void): () => unknown;
  launchUrl?(): Promise<string | null> | string | null;
  onDeepLink?(fn: (url: string) => void): Unlisten;
  share?(payload: SharePayload): Promise<boolean> | boolean;
  /**
   * Draws files in a web view of the shell's that is never shown (`deliverables/library/nativeStage.ts`). Left out where the
   * app's own frames have a thread to themselves (Windows), and by a shell from before it. A phone's is `phoneOffstage`.
   */
  offstage?: NativeOffstageTransport;
}

/**
 * A hidden web view the shell keeps for one thing: to draw files that may take for ever, in a process that is not the app's
 * and that the shell ends when told to. One for all of Pill's windows, and one file at a time.
 *
 * What is refused rejects with one word: `busy` (another window has it), `timeout` (stopped, past `timeoutMs`), `died` (its
 * process went by itself), `gone` (there is no such view any more, or none to be had just then), `refused` (past what may be asked), `failed` (the file does
 * not draw; the view is as it was), `unavailable` (there is no such view here).
 */
export interface NativeOffstageTransport {
  /** The most characters of a file's text it may be asked to open; left out where it takes any the library draws. */
  readonly textMost?: number;
  /**
   * Opens a file's text in the view, started on `code` (the app's own script, `offstage.frame.ts`) if there is none or it runs
   * another. With `sessionId`, in that view and no other: `gone` where it is not there any more, and none is started. `drawn`:
   * there is something to paint. `timeoutMs` is the shell's to hold to between 100 and 10 000.
   */
  open(req: { sessionId?: string; code: string; as: "drawing" | "slide" | "site"; text: string; side: number; timeoutMs: number }): Promise<{ sessionId: string; drawn: boolean; title: string; blurb: string }>;
  /** Paints what is open, all of it `w` by `h` from `x`, `y`, and gives the points as a PNG that is `across` by `down`. */
  paint(req: { sessionId: string; across: number; down: number; x: number; y: number; w: number; h: number; timeoutMs: number }): Promise<ArrayBuffer | Uint8Array | { pngBase64: string }>;
  /** Takes this page's view down. With `kill`, whatever it is doing. Without, only if it is doing nothing. Once this resolves another may be asked for. */
  close(req: { sessionId?: string; kill?: boolean }): Promise<unknown>;
}

/** Vault keys only the native side reads and writes: the push key, the lock-screen answers, the shared item. */
export const NATIVE_ONLY_KEYS = /^(push|qa|share)\./;

/** The `PillNative` plugin in this web view, or null. */
export function pillNativeOf(cap: CapacitorGlobal | undefined): PillNativePlugin | null {
  if (!cap) return null;
  try {
    const p = cap.registerPlugin?.("PillNative") ?? cap.Plugins?.PillNative;
    return p && (typeof p === "object" || typeof p === "function") ? (p as PillNativePlugin) : null;
  } catch {
    return null;
  }
}

/**
 * The most characters of a file's text that go over Android's bridge. The app's own process has several copies of it at a time
 * on its way, two bytes a character as soon as one of them is not ASCII, in a heap of some hundred megabytes: past that the
 * whole app is stopped, not the file. `OffstageDesk.kt` holds to the same (`TEXT_MOST`).
 */
const ANDROID_TEXT_MOST = 8 << 20;

/**
 * The phone's and the tablet's hidden web view (`NativeOffstageTransport`), through `PillNative`: a WKWebView of its own on
 * iOS, a process of the app's own on Android. Null where the app has no plugin, or is no phone's, and where its plugin
 * is from before 1.0.7 and has not the three: the shell puts on the page only the methods it has. The points come as base64.
 */
export function phoneOffstage(cap: CapacitorGlobal | undefined): NativeOffstageTransport | null {
  const on = cap?.getPlatform?.();
  if (on !== "ios" && on !== "android") return null;
  const plugin = pillNativeOf(cap);
  if (typeof plugin?.offstageOpen !== "function" || typeof plugin.offstagePaint !== "function" || typeof plugin.offstageClose !== "function") return null;
  // Capacitor's bridge rejects with an error class of its own, the word its message. It is given on as a plain error: one of any other class is taken for what the page itself threw.
  const worded = async <T>(answer: Promise<unknown>): Promise<T> => {
    try {
      return (await answer) as T;
    } catch (e) {
      throw new Error(e instanceof Error || isObj(e) ? String((e as { message?: unknown }).message ?? "") : String(e));
    }
  };
  return {
    ...(on === "android" ? { textMost: ANDROID_TEXT_MOST } : {}),
    open: async (req) => worded(plugin.offstageOpen!(req)),
    paint: async (req) => worded<{ pngBase64: string }>(plugin.offstagePaint!(req)),
    close: async (req) => worded(plugin.offstageClose!(req)),
  };
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const permissionOf = (v: unknown): PermissionState => (v === "granted" ? "granted" : v === "denied" ? "denied" : "prompt");
const BIOMETRICS: readonly BiometricKind[] = ["face", "touch", "fingerprint", "iris", "none"];
const PUSH_PUB = /^[A-Za-z0-9_-]{43}$/;
const KEY_ID = /^[0-9a-f]{16}$/;
/** A hub or device id as the push key derivation takes it (`pushInfo`). */
const CONTEXT_ID = /^[\x21-\x7e]{1,128}$/;
/** The most lock-screen answers handed over at once (the native queues keep 50). */
const MOST_ANSWERS = 50;

/** What iOS says, with `UNAVAILABLE` as for a missing camera, when for a moment there is no view to open a sheet from. */
const NO_VIEW = "No view to present from";

/**
 * A QR scan's rejection as a reason (`DENIED` and Android's `PERMISSION_DENIED`, `UNAVAILABLE`, `BUSY`); null with no
 * code. `unavailable` is no camera, for good; iOS with no view just then is an `error`, which may be tried again.
 */
export function qrFault(e: unknown): QrScanFault | null {
  const code = isObj(e) || e instanceof Error ? (e as { code?: unknown }).code : undefined;
  if (typeof code !== "string" || !code) return null;
  if (code === "DENIED" || code === "PERMISSION_DENIED") return "denied";
  if (code === "UNAVAILABLE") return (e as { message?: unknown }).message === NO_VIEW ? "error" : "unavailable";
  if (code === "BUSY") return "busy";
  return "error";
}

/** Whether a plugin's rejection is `BUSY`: a sheet of the app's already up, or (`fileSaveBegin`) too many saves open. */
export function isBusyRejection(e: unknown): boolean {
  return (isObj(e) || e instanceof Error) && (e as { code?: unknown }).code === "BUSY";
}

function shareOf(v: unknown): SharePayload | null {
  if (!isObj(v)) return null;
  const out: SharePayload = {};
  for (const k of ["title", "text", "url"] as const) {
    const val = v[k];
    if (typeof val === "string" && val) out[k] = val;
  }
  return out.title || out.text || out.url ? out : null;
}

// ------------------------------------------------------------------------------------------ shares and Shortcuts

/** At most this many files come in one share, each at most `SHARE_FILE_MOST` bytes, all at most `SHARE_BATCH_MOST`. */
export const SHARE_FILES_MOST = 10;
export const SHARE_FILE_MOST = 50 * 1024 * 1024;
export const SHARE_BATCH_MOST = 100 * 1024 * 1024;
/** Bytes read from a staged file at a time (the app refuses more). */
export const SHARE_CHUNK = 512 * 1024;
/** A staged batch's or file's id, as the app makes it: a lowercase UUID, never a path. */
export const SHARE_UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
/** The most places offered to the native share sheet and Shortcuts, and the longest name kept for one. */
export const SHARE_TARGETS_MOST = 200;
export const SHARE_TARGET_NAME_MOST = 120;
const INTENT_ACTIONS: readonly IntentAction[] = ["ask", "dictate", "inbox"];
/** The longest words a Shortcut hands over. */
const INTENT_PROMPT_MOST = 100_000;

/** A destination from native code when it is one: the Assistant, or a project by a safe id. */
export function destinationOf(v: unknown): ShareDestination | undefined {
  if (!isObj(v)) return undefined;
  if (v.kind === "assistant") return { kind: "assistant" };
  if (v.kind !== "project" || typeof v.id !== "string" || !SAFE_ID.test(v.id)) return undefined;
  const name = typeof v.name === "string" ? v.name.trim().slice(0, SHARE_TARGET_NAME_MOST) : "";
  return { kind: "project", id: v.id, ...(name ? { name } : {}) };
}

/** A staged file as the app describes it, checked: its id, a clean name, a type and a size within the caps. */
export interface StagedFile {
  id: string;
  name: string;
  mime: string;
  size: number;
}

/** A share from native code, checked: its words, link and destination, and its staged files' batch (up to the caps). */
export function pendingShareOf(v: unknown): { share: SharePayload & { destination?: ShareDestination }; batchId?: string; files: StagedFile[] } | null {
  const words = shareOf(v);
  if (!isObj(v)) return null;
  const batchId = typeof v.batchId === "string" && SHARE_UUID.test(v.batchId) ? v.batchId : undefined;
  const files: StagedFile[] = [];
  let total = 0;
  if (batchId && Array.isArray(v.files)) {
    for (const f of v.files.slice(0, SHARE_FILES_MOST)) {
      if (!isObj(f) || typeof f.id !== "string" || !SHARE_UUID.test(f.id)) continue;
      const size = f.size;
      if (typeof size !== "number" || !Number.isInteger(size) || size < 0 || size > SHARE_FILE_MOST || total + size > SHARE_BATCH_MOST) continue;
      total += size;
      const mime = typeof f.mime === "string" && /^[\w.+-]+\/[\w.+-]+$/.test(f.mime) ? f.mime.toLowerCase() : "application/octet-stream";
      files.push({ id: f.id, name: cleanFileName(f.name), mime, size });
    }
  }
  const destination = destinationOf(v.destination);
  if (!words && !files.length) return null;
  return { share: { ...(words ?? {}), ...(destination ? { destination } : {}) }, ...(batchId ? { batchId } : {}), files };
}

/** Bytes from standard base64; null when it is not base64. */
export function bytesOfBase64(text: unknown): Uint8Array | null {
  if (typeof text !== "string" || text.length % 4 === 1 || /[^A-Za-z0-9+/=]/.test(text)) return null;
  try {
    const bin = atob(text);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  } catch {
    return null;
  }
}

/**
 * The project glyphs the native share sheets draw: the 22 of `GLYPH_DRAWINGS` (ui.tsx), by name. Kept here, not
 * imported, so the bridge never loads the UI; `share-intents-contract.test.mjs` holds the two lists equal.
 */
export const SHARE_GLYPHS: readonly string[] = [
  "anchor", "arrows", "shield", "house", "folder", "server", "laptop", "page", "gear", "star", "heart",
  "bolt", "flag", "book", "box", "chart", "code", "bag", "leaf", "mountain", "briefcase", "calendar",
];

/** The capsules the native share sheets draw in full colour: a project's capsule icon, by its kept name (`craft/capsules.ts`). */
export const SHARE_CAPSULES: readonly string[] = [
  "capsule_moss", "capsule_porcelain", "capsule_cobalt", "capsule_butter", "capsule_ink", "capsule_lilac", "capsule_plum", "capsule_celadon",
];

/** Where a project's picture is kept, as the native side takes it. */
const SHARE_PICTURE = /^sha256:[0-9a-f]{64}$/;
/** A picture's bytes in base64, and the most of it: `SHARE_PICTURE_MOST` bytes. */
const SHARE_PICTURE_DATA = /^[A-Za-z0-9+/]+={0,2}$/;
const SHARE_PICTURE_DATA_MOST = Math.ceil(SHARE_PICTURE_MOST / 3) * 4;

/**
 * The places for the native side, checked: safe ids, trimmed names, no repeats, at most `SHARE_TARGETS_MOST`; and the
 * pictures of theirs that came along.
 */
export function shareTargetsArgs(targets: ShareTargets): { assistantName?: string; projects: ShareTargets["projects"]; pictures?: Record<string, string> } {
  const seen = new Set<string>();
  const projects: ShareTargets["projects"] = [];
  for (const p of targets.projects ?? []) {
    if (projects.length >= SHARE_TARGETS_MOST) break;
    if (!p || typeof p.id !== "string" || !SAFE_ID.test(p.id) || seen.has(p.id)) continue;
    const name = (typeof p.name === "string" ? p.name : "").trim().slice(0, SHARE_TARGET_NAME_MOST);
    if (!name) continue;
    seen.add(p.id);
    // A glyph the native sheets cannot draw is dropped (the letter shows), never sent.
    const glyph = typeof p.glyph === "string" && (SHARE_GLYPHS.includes(p.glyph) || SHARE_CAPSULES.includes(p.glyph)) ? p.glyph : undefined;
    const picture = typeof p.picture === "string" && SHARE_PICTURE.test(p.picture) ? p.picture : undefined;
    projects.push({ id: p.id, name, ...(glyph ? { glyph } : {}), ...(picture ? { picture } : {}) });
  }
  const pictures: Record<string, string> = {};
  for (const { picture } of projects) {
    const data = picture && targets.pictures?.[picture];
    if (typeof data === "string" && data.length % 4 === 0 && data.length <= SHARE_PICTURE_DATA_MOST && SHARE_PICTURE_DATA.test(data)) pictures[picture!] = data;
  }
  const assistantName = typeof targets.assistantName === "string" ? targets.assistantName.trim().slice(0, SHARE_TARGET_NAME_MOST) : "";
  return { ...(assistantName ? { assistantName } : {}), projects, ...(Object.keys(pictures).length ? { pictures } : {}) };
}

/** A Shortcut's request from native code, checked; null when it is not one. */
export function pendingIntentOf(v: unknown): PendingAppIntent | null {
  if (!isObj(v) || typeof v.action !== "string" || !(INTENT_ACTIONS as readonly string[]).includes(v.action)) return null;
  const action = v.action as IntentAction;
  const prompt = action === "ask" && typeof v.prompt === "string" ? v.prompt.trim().slice(0, INTENT_PROMPT_MOST) : "";
  const destination = action === "inbox" ? undefined : destinationOf(v.destination);
  return { action, ...(prompt ? { prompt } : {}), ...(destination ? { destination } : {}) };
}

/** The longest query a catcher hands over (the hub's `OAUTH_CAPTURE_QUERY_MOST`). */
const CAPTURE_QUERY_MOST = 8 * 1024;
const CAPTURE_KINDS: readonly OauthCaptureEvent["kind"][] = ["caught", "timeout", "cancelled", "error"];

/** How a catcher started, as native code says it, checked; anything else is an error. */
export function captureStartedOf(v: unknown): OauthCaptureStarted {
  if (isObj(v)) {
    const { status, id, port, detail } = v;
    if (status === "listening" && typeof id === "string" && id && typeof port === "number" && Number.isInteger(port) && port > 0 && port < 65536) return { status, id, port };
    if (status === "port_in_use" || status === "unavailable") return { status };
    if (status === "error") return { status, detail: typeof detail === "string" ? detail : "" };
  }
  return { status: "error", detail: "" };
}

/** The one address a sign-in's return is a link of the app's at (`OauthLink` on each side): `oauthBounce.ts`'s page. */
const OAUTH_LINK = "https://app.pill.link/oauth/callback";

/** How a sign-in opened by its page's link ended, as native code says it, checked; anything else is an error. */
export function linkEndOf(v: unknown): OauthLinkEnd {
  if (isObj(v) && v.status === "caught" && typeof v.query === "string" && v.query && v.query.length <= 8192 && /^[!-"$-~]+$/.test(v.query)) return { status: "caught", query: v.query };
  return { status: isObj(v) && v.status === "cancelled" ? "cancelled" : "error" };
}

/** How a catcher ended, checked; null when it is no such event. A caught one with no query (or too long) is an error. */
export function captureEventOf(v: unknown): OauthCaptureEvent | null {
  if (!isObj(v) || typeof v.id !== "string" || !v.id) return null;
  const kind = CAPTURE_KINDS.find((k) => k === v.kind);
  if (!kind) return null;
  if (kind !== "caught") return { id: v.id, kind, ...(typeof v.detail === "string" ? { detail: v.detail } : {}) };
  // With no `?` of its own: it is put after the redirect address's.
  const query = typeof v.query === "string" ? v.query.replace(/^\?+/, "") : "";
  return query && query.length <= CAPTURE_QUERY_MOST ? { id: v.id, kind, query } : { id: v.id, kind: "error" };
}

/** A registration from native code when it is whole and its key id is its key's: null otherwise. */
export async function checkRegistration(v: unknown): Promise<PushRegistration | null> {
  if (!isObj(v)) return null;
  const { provider, token, environment, pushPub, pushKeyId } = v;
  if (provider !== "apns" && provider !== "fcm") return null;
  if (typeof token !== "string" || !token || token.length > 4096) return null;
  if (typeof pushPub !== "string" || !PUSH_PUB.test(pushPub)) return null;
  if (typeof pushKeyId !== "string" || !KEY_ID.test(pushKeyId)) return null;
  try {
    if ((await computePushKeyId(pushPub)) !== pushKeyId) return null;
  } catch {
    return null;
  }
  const env = environment === "production" || environment === "sandbox" ? environment : null;
  return { provider, token, environment: provider === "apns" ? env : null, pushPub, pushKeyId };
}

/** Lock-screen answers from native code, each checked; anything malformed is dropped. */
export function checkAnswers(v: unknown): QuickAnswer[] {
  if (!isObj(v) || !Array.isArray(v.answers)) return [];
  const out: QuickAnswer[] = [];
  for (const a of v.answers.slice(0, MOST_ANSWERS)) {
    if (!isObj(a)) continue;
    if (typeof a.askId !== "string" || !SAFE_ID.test(a.askId)) continue;
    if (typeof a.value !== "string" || !a.value || a.value.length > 1024) continue;
    if (typeof a.at !== "number" || !Number.isFinite(a.at)) continue;
    out.push({ askId: a.askId, value: a.value, at: a.at });
  }
  return out;
}

// ------------------------------------------------------------------------------------------------ saving a file

/**
 * The `PillNative` methods a native save takes (`pill/mobile/README.md`): an app with all five saves natively; an
 * older one without them is left to the page.
 */
export const FILE_SAVE_METHODS = ["fileSaveFromUrl", "fileSaveBegin", "fileSaveChunk", "fileSaveFinish", "fileSaveAbort"] as const;
/** Bytes per piece of a held file handed to the app, as base64 (the app refuses a piece over 1 MiB). */
export const FILE_SAVE_CHUNK = 512 * 1024;
/** The most bytes handed to the app in pieces (the app refuses more). */
export const FILE_SAVE_MOST = 2 * 1024 ** 3;
/** A save's id, as the app makes it (a UUID). */
const SAVE_ID = /^[0-9A-Fa-f-]{8,64}$/;
/** A ticket's path on the hub (`file_stream.rs`), under whatever path the hub is served from. */
const STREAM_PATH = /\/files\/stream\/[0-9a-f]+$/;

/**
 * Whether the app may fetch this address itself: only the hub's file address (`/files/stream/<ticket>`) over `http`
 * or `https`, with no user or password in it. The app checks the same again, and follows no redirect to elsewhere.
 */
export function isStreamFileUrl(url: unknown): boolean {
  if (typeof url !== "string" || url.length > 4096) return false;
  try {
    const u = new URL(url);
    return (u.protocol === "https:" || u.protocol === "http:") && !u.username && !u.password && !u.search && !u.hash && STREAM_PATH.test(u.pathname);
  } catch {
    return false;
  }
}

/** Characters a file's name never keeps: controls, bidi overrides (a name that reads backwards), and what Windows refuses. */
const NAME_DROP = /[\u0000-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/g;
const NAME_SWAP = /[<>:"|?*]/g;
/** The longest name kept, in characters (its ending kept whole). */
const NAME_MOST = 180;

/**
 * A file's name as it is saved: its last part only (never a folder), no control or bidi characters, nothing Windows
 * refuses, no leading dot (a hidden file) and at most `NAME_MOST` characters, its ending kept; `file` when nothing is
 * left. iOS and Android clean it the same way again (`PillNativePlugin`).
 */
export function cleanFileName(name: unknown, fallback = "file"): string {
  const raw = typeof name === "string" ? name : "";
  const last = raw.split(/[\\/]/).filter((p) => p.trim()).pop() ?? "";
  let out = last.replace(NAME_DROP, "").replace(NAME_SWAP, "_").trim().replace(/^[.\s]+/, "");
  const chars = Array.from(out);
  if (chars.length > NAME_MOST) {
    const dot = out.lastIndexOf(".");
    const ext = dot > 0 && out.length - dot <= 16 ? Array.from(out.slice(dot)) : [];
    out = chars.slice(0, NAME_MOST - ext.length).join("") + ext.join("");
  }
  return out || fallback;
}

/** A file save refused `BUSY` (`callSave`): a sheet already up, or `fileSaveBegin` at its cap of open saves. */
const BUSY: unique symbol = Symbol("busy");
const busyResult = (): FileSaveResult => ({ outcome: "failed", busy: true });

/** How a native save ended, from what the app said: no answer (a rejection, no plugin) is a failure. */
export function fileSaveOutcome(v: Record<string, unknown> | null): FileSaveResult {
  if (!v) return { outcome: "failed" };
  if (v.completed !== true) return { outcome: "cancelled" };
  return { outcome: v.destination === "downloads" ? "saved" : "shared" };
}

/** Bytes as standard base64, a slice at a time (no argument list too long for one call). */
export function base64Of(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

// ------------------------------------------------------------------------------------------- the signed UI update

/** A version as a release names it (`1.0.2-redpill.3+abc`), and nothing else. */
const OTA_VERSION = /^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.+-]{1,64})?$/;
/** The most of a release's notes kept (the hub's own cap is far under it). */
const OTA_NOTES_MOST = 64 * 1024;
const otaVersion = (v: unknown): string => (typeof v === "string" && OTA_VERSION.test(v) ? v : "");
const otaNumber = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : null);
const otaWords = (v: unknown, most: number): string | null => (typeof v === "string" && v.trim() ? v.trim().slice(0, most) : null);

/** A staged update from native code, checked; null when it names no version. */
function otaStagedOf(v: unknown): OtaStagedInfo | null {
  if (!isObj(v)) return null;
  const version = otaVersion(v.version);
  if (!version) return null;
  return {
    version,
    commit: otaWords(v.commit, 64) ?? "",
    manifestSeq: otaNumber(v.manifestSeq) ?? 0,
    headline: otaWords(v.headline, 200),
    notes: otaWords(v.notes, OTA_NOTES_MOST),
    publishedAt: otaNumber(v.publishedAt) ?? 0,
  };
}

/** The signed UI update's state from native code, checked; null when it is not one (an app without the method). */
export function otaStateOf(v: unknown): OtaState | null {
  if (!isObj(v) || typeof v.enabled !== "boolean") return null;
  if (!v.enabled) return otaOff();
  return {
    enabled: true,
    channel: v.channel === "stable" || v.channel === "redpill" ? v.channel : null,
    nativeVersion: otaVersion(v.nativeVersion),
    bundledVersion: otaVersion(v.bundledVersion),
    activeVersion: otaVersion(v.activeVersion),
    usingOta: v.usingOta === true,
    checking: v.checking === true,
    staged: otaStagedOf(v.staged),
    lastCheckedAt: otaNumber(v.lastCheckedAt),
    lastError: otaWords(v.lastError, 200),
    rolledBackFrom: otaVersion(v.rolledBackFrom) || null,
  };
}

function listen(plugin: PillNativePlugin | null, event: string, fn: (data: Record<string, unknown>) => void): Unlisten {
  if (!plugin?.addListener) return () => {};
  let handle: ListenerHandle | null = null;
  let gone = false;
  const safe = (data: unknown) => {
    if (!gone) fn(isObj(data) ? data : {});
  };
  try {
    const h = plugin.addListener(event, safe);
    Promise.resolve(h).then(
      (got) => {
        handle = got;
        if (gone) void Promise.resolve(got.remove()).catch(() => {});
      },
      () => {},
    );
  } catch {
    return () => {};
  }
  return () => {
    gone = true;
    if (handle) void Promise.resolve(handle.remove()).catch(() => {});
  };
}

/** Said on the page once the widgets are cleared (`widgets.clear`): the widgets' sync stops for the page's life. */
export const WIDGETS_CLEARED_EVENT = "pill:widgets-cleared";

/** How long the app's way to a plain hub may take to start: the page never waits on it for good. */
const PLAIN_WAY_MOST = 5_000;

/** Said on the page by the iOS app as its grace in the back ends (`@pill/sync`'s own name for it, which saves the copy then). */
const BACKGROUND_EXPIRING_EVENT = "pillbackgroundexpiring";

/** The licence texts an app says it carries; what is not one is left out. */
function noticesOf(said: unknown): AppNotice[] {
  if (!Array.isArray(said)) return [];
  return said.flatMap((n: unknown) => {
    if (!isObj(n) || typeof n.file !== "string" || typeof n.name !== "string" || typeof n.text !== "string") return [];
    // The file's name is its page's address too.
    return /^\w[\w.-]{0,99}\.txt$/.test(n.file) && n.name.trim() && n.text.trim() ? [{ file: n.file, name: n.name, text: n.text }] : [];
  });
}

/** The bridge on iOS or Android, through `PillNative`. `page`: where the app's window events are said. */
export function createNativeBridge(kind: "ios" | "android", plugin: PillNativePlugin | null, page: Pick<WebEnv, "addEventListener" | "removeEventListener"> = globalThis as unknown as WebEnv): PlatformBridge {
  /** The widgets were cleared on this page: final until it loads again. */
  let widgetsCleared = false;
  /** Calls a plugin method; null when there is no plugin, no such method, or it failed. */
  const call = async (method: string, args: Record<string, unknown> = {}): Promise<Record<string, unknown> | null> => {
    const fn = plugin?.[method];
    if (typeof fn !== "function") return null;
    try {
      const out: unknown = await (fn as (a: Record<string, unknown>) => unknown).call(plugin, args);
      return isObj(out) ? out : {};
    } catch {
      return null;
    }
  };
  /** As `call` for a file save, a `BUSY` rejection told apart from any other failure. */
  const callSave = async (method: string, args: Record<string, unknown>): Promise<Record<string, unknown> | null | typeof BUSY> => {
    const fn = plugin?.[method];
    if (typeof fn !== "function") return null;
    try {
      const out: unknown = await (fn as (a: Record<string, unknown>) => unknown).call(plugin, args);
      return isObj(out) ? out : {};
    } catch (e) {
      return isBusyRejection(e) ? BUSY : null;
    }
  };
  /** The licence texts the app carries: none where it has no such method. Rejects when it has them and could not read them. */
  const notices = async (): Promise<AppNotice[]> => {
    if (typeof plugin?.buildNotices !== "function") return [];
    try {
      const said: unknown = await plugin.buildNotices({});
      return noticesOf(isObj(said) ? said.notices : null);
    } catch (e) {
      if ((isObj(e) || e instanceof Error) && (e as { code?: unknown }).code === "UNREADABLE") throw e;
      return [];
    }
  };
  const webKey = (key: string) => VAULT_KEY.test(key) && !NATIVE_ONLY_KEYS.test(key);
  const nativeSave = FILE_SAVE_METHODS.every((m) => typeof plugin?.[m] === "function");
  /**
   * A staged file read whole, a piece at a time (`shareFileReadChunk`): null when a piece is refused, malformed, or
   * the file turns out other than its size said.
   */
  const readStaged = async (batchId: string, f: StagedFile): Promise<File | null> => {
    const parts: Uint8Array[] = [];
    let at = 0;
    for (;;) {
      const got = await call("shareFileReadChunk", { batchId, id: f.id, offset: at, length: SHARE_CHUNK });
      const bytes = got ? bytesOfBase64(got.data) : null;
      if (!got || !bytes || bytes.length > SHARE_CHUNK) return null;
      at += bytes.length;
      if (at > f.size) return null;
      if (bytes.length) parts.push(bytes);
      if (got.eof === true) break;
      // A piece with nothing in it that is not the end would never finish.
      if (!bytes.length) return null;
    }
    if (at !== f.size) return null;
    return new File(parts as BlobPart[], f.name, { type: f.mime });
  };
  /** Runs a save, telling `onReady` once the app says it is about to show its sheet (`fileSaveReady`). */
  const saving = async (onReady: (() => void) | undefined, work: () => Promise<FileSaveResult>): Promise<FileSaveResult> => {
    const off = onReady ? listen(plugin, "fileSaveReady", () => onReady()) : () => {};
    try {
      return await work();
    } finally {
      off();
    }
  };

  return {
    kind,
    connectOnly: true,
    // An app from before the bridge has no such method, and lets the page ask by itself.
    ...(kind === "android" && typeof plugin?.hubBridgeInfo === "function" ? { plainWay: async () => plainWayOf(await Promise.race([call("hubBridgeInfo"), new Promise<null>((none) => setTimeout(() => none(null), PLAIN_WAY_MOST))])) } : {}),
    ...(kind === "android" ? { notices } : {}),
    vault: {
      async get(key) {
        if (!webKey(key)) return null;
        const out = await call("vaultGet", { key });
        return typeof out?.value === "string" ? out.value : null;
      },
      async set(key, value) {
        if (!webKey(key) || typeof value !== "string") return false;
        return (await call("vaultSet", { key, value })) !== null;
      },
      async delete(key) {
        if (!webKey(key)) return false;
        return (await call("vaultDelete", { key })) !== null;
      },
    },
    push: {
      async permission(request = false) {
        const out = await call("pushPermission", { request });
        return out ? permissionOf(out.state) : "denied";
      },
      async register(hubId, deviceId) {
        if (!CONTEXT_ID.test(hubId) || !CONTEXT_ID.test(deviceId)) return null;
        return checkRegistration(await call("pushRegister", { hubId, deviceId }));
      },
      async unregister() {
        return (await call("pushUnregister")) !== null;
      },
      async takeQuickAnswers() {
        return checkAnswers(await call("quickAnswersTake"));
      },
      // Replies typed on the lock screen: read, and let go of only once the hub has them. Null when not read (an
      // older app without the method, or the read failed): not the same as none waiting.
      async quickReplies(hubId) {
        // The app keeps only the paired hub's (and lets go of the rest); checked again here.
        const read = await call("quickRepliesRead");
        if (!read || !Array.isArray(read.replies)) return null;
        const replies = checkReplies(read);
        // One the app holds that the checks here refuse (words that are only white space as read here, a bad hub)
        // would never be sent: let go of, as refused, rather than left taking a place until it is a week old.
        const refused = refusedReplies(read.replies, replies);
        if (refused.length) await call("quickRepliesDone", { sent: [], refused });
        return replies.filter((r) => r.hubId === hubId);
      },
      async quickRepliesDone(done) {
        const ids = (list: string[]) => list.filter((id) => CLIENT_MSG_ID.test(id)).slice(0, 50);
        await call("quickRepliesDone", { sent: ids(done.sent), refused: ids(done.refused) });
      },
      onQuickReply(listener) {
        return listen(plugin, "quickReply", () => listener());
      },
      async notifyLocal(notice) {
        const out = await call("notifyLocal", {
          title: notice.title,
          body: notice.body,
          // Only a link to an ask, thread, discussion or task: never a pairing link or the share inbox.
          ...(notice.deepLink && isNotificationLink(notice.deepLink) ? { deepLink: notice.deepLink } : {}),
          ...(notice.tag ? { tag: notice.tag } : {}),
        });
        return out?.shown === true;
      },
      onTokenChange(listener) {
        return listen(plugin, "pushToken", () => listener());
      },
    },
    biometrics: {
      async available() {
        const out = await call("biometricsAvailable");
        const k = out?.kind;
        return typeof k === "string" && (BIOMETRICS as readonly string[]).includes(k) ? (k as BiometricKind) : "none";
      },
      async authenticate(reason) {
        return (await call("biometricsAuthenticate", { reason }))?.ok === true;
      },
      async deviceSecure() {
        // An older shell says nothing of it: read as yes, so the App lock stays shut.
        return (await call("biometricsAvailable"))?.secure !== false;
      },
    },
    async scanQr() {
      const fn = plugin?.qrScan;
      if (typeof fn !== "function") return null;
      let out: unknown;
      try {
        out = await (fn as (a: Record<string, unknown>) => unknown).call(plugin, {});
      } catch (e) {
        // Cancelling resolves with no text; a rejection says why the camera could not be used.
        const why = qrFault(e);
        if (why) throw new QrScanError(why);
        return null;
      }
      return isObj(out) && typeof out.text === "string" && out.text ? out.text : null;
    },
    haptics: {
      async impact(style = "light") {
        await call("hapticsImpact", { style });
      },
      async notify(type) {
        await call("hapticsNotify", { type });
      },
      async selection() {
        // A shell with no selection tap of its own: the lightest impact stands in.
        if (typeof plugin?.hapticsSelection === "function") await call("hapticsSelection");
        else await call("hapticsImpact", { style: "light" });
      },
    },
    share: {
      async out(payload) {
        const p = shareOf(payload);
        return p ? (await call("shareOut", { ...p }))?.completed === true : false;
      },
      async pending() {
        const got = (await call("getPendingShare"))?.share;
        const batchId = isObj(got) && typeof got.batchId === "string" && SHARE_UUID.test(got.batchId) ? got.batchId : null;
        try {
          // Every file the share sheet staged (named in the batch), to count those that never come back.
          const staged = batchId && isObj(got) && Array.isArray(got.files) ? got.files.length : 0;
          const p = pendingShareOf(got);
          const named = isObj(got) ? destinationOf(got.destination) : undefined;
          const out: PendingShare = p ? { ...p.share } : named ? { destination: named } : {};
          const files: File[] = [];
          for (const f of p?.files ?? []) {
            const file = await readStaged(p!.batchId!, f);
            if (file) files.push(file);
          }
          if (files.length) out.files = files;
          // Refused by the checks (past the caps, a bad id) or not read back: the share says how many, never silently.
          const missing = Math.max(0, staged - files.length);
          if (missing) out.missingFiles = missing;
          return out.title || out.text || out.url || out.files || out.missingFiles ? out : null;
        } finally {
          // The staged files are let go of whatever came of the reads: nothing shared is left on the device.
          if (batchId) await call("shareFileRelease", { batchId });
        }
      },
      async syncTargets(targets) {
        if (targets === null) return (await call("syncShareTargets", { projects: [], clear: true })) !== null;
        return (await call("syncShareTargets", shareTargetsArgs(targets))) !== null;
      },
    },
    intents: {
      async pending() {
        return pendingIntentOf((await call("getPendingIntent"))?.intent);
      },
    },
    files: {
      nativeSave,
      async saveFromUrl({ url, name, mime, shareMime, onReady }) {
        if (!nativeSave || !isStreamFileUrl(url)) return { outcome: "failed" };
        return saving(onReady, async () => {
          const out = await callSave("fileSaveFromUrl", { url, name: cleanFileName(name), mime: typeof mime === "string" ? mime : "", ...(typeof shareMime === "string" ? { shareMime } : {}) });
          return out === BUSY ? busyResult() : fileSaveOutcome(out);
        });
      },
      async saveBlob({ blob, name, mime, shareMime, onReady }) {
        if (!nativeSave || typeof blob?.slice !== "function" || blob.size > FILE_SAVE_MOST) return { outcome: "failed" };
        return saving(onReady, async () => {
          const begun = await callSave("fileSaveBegin", { name: cleanFileName(name), mime: typeof mime === "string" ? mime : blob.type || "", ...(typeof shareMime === "string" ? { shareMime } : {}), size: blob.size });
          if (begun === BUSY) return busyResult();
          const id = begun?.id;
          if (typeof id !== "string" || !SAVE_ID.test(id)) return { outcome: "failed" };
          try {
            for (let at = 0; at < blob.size; at += FILE_SAVE_CHUNK) {
              const bytes = new Uint8Array(await blob.slice(at, at + FILE_SAVE_CHUNK).arrayBuffer());
              if ((await call("fileSaveChunk", { id, data: base64Of(bytes) })) === null) throw new Error("piece refused");
            }
            const done = await callSave("fileSaveFinish", { id });
            // Refused `BUSY`, the app has already let go of the file and the save: nothing to abort.
            if (done === BUSY) return busyResult();
            if (done === null) throw new Error("not finished");
            return fileSaveOutcome(done);
          } catch {
            // The app lets go of what it wrote so far: nothing half-saved is left behind.
            await call("fileSaveAbort", { id });
            return { outcome: "failed" };
          }
        });
      },
    },
    keyboard: {
      async inset() {
        const h = (await call("keyboardInset"))?.height;
        return typeof h === "number" && Number.isFinite(h) && h > 0 ? Math.round(h) : 0;
      },
      onInset(listener) {
        return listen(plugin, "keyboardInset", (d) => {
          const h = d.height;
          const ms = d.duration;
          const duration = typeof ms === "number" && Number.isFinite(ms) && ms >= 0 ? Math.round(ms) : undefined;
          const meta: { duration?: number; bar?: boolean } = {};
          if (duration !== undefined) meta.duration = duration;
          if (d.bar === true) meta.bar = true;
          listener(typeof h === "number" && Number.isFinite(h) && h > 0 ? Math.round(h) : 0, duration === undefined && !meta.bar ? undefined : meta);
        });
      },
    },
    voice: {
      async requestPermission() {
        const out = await call("voiceRequestPermission");
        return out ? permissionOf(out.state) : "denied";
      },
    },
    links: {
      async launch() {
        const url = (await call("appUrlOpen"))?.url;
        return typeof url === "string" ? parseDeepLink(url) : null;
      },
      onOpen(listener) {
        return listen(plugin, "appUrlOpen", (d) => {
          const t: DeepLinkTarget | null = typeof d.url === "string" ? parseDeepLink(d.url) : null;
          if (t) listener(t);
        });
      },
    },
    // The widgets (Wave N7b): the app checks the snapshot again (`widgetsSync`) before it keeps it. Capacitor's plugin
    // proxy answers every name with a function, so an app from before the widgets is offered them too: its calls are
    // refused (`call` gives null) and read as not written, harmlessly. `widgets` is left out only with no plugin at all
    // (or a plain object without the method, as the tests' stand-ins).
    ...(typeof plugin?.widgetsSync === "function"
      ? {
          widgets: {
            async sync(snapshotJson: string) {
              // Once cleared (sign-out), nothing is written again until the page loads anew: a write already on its
              // way, or one a timer still held, can never put the old account's words back.
              if (widgetsCleared) return false;
              return typeof snapshotJson === "string" && (await call("widgetsSync", { snapshot: snapshotJson }))?.ok === true;
            },
            async clear() {
              widgetsCleared = true;
              try {
                globalThis.dispatchEvent?.(new Event(WIDGETS_CLEARED_EVENT));
              } catch {
                // No page to tell (the tests).
              }
              return (await call("widgetsClear"))?.ok === true;
            },
          },
        }
      : {}),
    // Capacitor's proxy answers every name, so an app from before this is offered it too: its call is refused, read as
    // not supported, and the page keeps a menu of its own.
    ...(typeof plugin?.setSelectionActions === "function"
      ? {
          selectionMenu: {
            async setActions({ cite, vocab }: SelectionActions) {
              return (await call("setSelectionActions", { cite: cite === true, vocab: vocab === true }))?.supported === true;
            },
            onAction(listener: (action: SelectionAction) => void) {
              return listen(plugin, "selectionAction", (d) => {
                if (d.action === "cite" || d.action === "vocab") listener(d.action);
              });
            },
          },
        }
      : {}),
    // As the menu above: an app from before these refuses them, and the page's own clipboard is asked.
    ...(typeof plugin?.clipboardWrite === "function" && typeof plugin.clipboardRead === "function"
      ? {
          clipboard: {
            async write(text: string, sensitive = false) {
              const out = await call("clipboardWrite", { text, sensitive });
              return out ? out.ok === true : null;
            },
            async read() {
              const got = await call("clipboardRead");
              if (got?.status === "blocked" || got?.status === "empty") return { status: got.status };
              return typeof got?.text === "string" ? { status: "ok", text: got.text } : null;
            },
          },
        }
      : {}),
    // As the clipboard: an app from before 1.0.6 refuses it, which reads as not asked.
    ...(typeof plugin?.requestReview === "function" ? { review: { request: async () => (await call("requestReview"))?.requested === true } } : {}),
    // `call` answers null where the app has no such method (one from before it): no catcher, never an error.
    async oauthCaptureStart(req) {
      const got = await call("oauthCaptureStart", { ...req });
      return got ? captureStartedOf(got) : { status: "unavailable" };
    },
    oauthCaptureOpens: typeof plugin?.oauthCaptureStart === "function",
    async oauthCaptureCancel(id) {
      return { cancelled: (await call("oauthCaptureCancel", { id }))?.cancelled === true };
    },
    onOauthCapture(listener) {
      return listen(plugin, "oauthCapture", (d) => {
        const e = captureEventOf(d);
        if (e) listener(e);
      });
    },
    ...(typeof plugin?.oauthLinkReady === "function"
      ? {
          oauthLink: {
            ready: async () => (await call("oauthLinkReady"))?.ready === true,
            open: async (authorize_url: string) => linkEndOf(await call("oauthAuthSessionStart", { authorize_url, callback_url: OAUTH_LINK })),
          },
        }
      : {}),
    onResume(listener) {
      // An app from before it said how is taken as back from the background: the whole wake, as it always was.
      return listen(plugin, "resume", (d) => listener({ fromBackground: Boolean(d?.fromBackground ?? true) }));
    },
    onBackground(listener) {
      // Apps before 1.0.4 never send `background`. The iOS ones say on the page that their grace in the back ends: late,
      // but said before the app is suspended.
      const off = listen(plugin, "background", () => listener());
      const expiring = () => listener();
      page.addEventListener?.(BACKGROUND_EXPIRING_EVENT, expiring);
      return () => {
        off();
        page.removeEventListener?.(BACKGROUND_EXPIRING_EVENT, expiring);
      };
    },
    appearance: {
      async setMode(mode, followsSystem, ground, grounds) {
        if (mode !== "ink" && mode !== "paper") return;
        // A shell from before the grounds reads the two it knows and leaves the rest.
        const said = Object.entries({ ground, inkGround: grounds?.ink, paperGround: grounds?.paper }).filter(([, v]) => typeof v === "string" && /^#[0-9a-f]{6}$/i.test(v));
        await call("setAppearance", { mode, followsSystem: followsSystem === true, ...Object.fromEntries(said) });
      },
    },
    // The signed UI update. An app from before it refuses each call, read as an app that takes none.
    async otaGetState() {
      return otaStateOf(await call("otaGetState")) ?? otaOff();
    },
    async otaCheckNow() {
      // A look that was refused still leaves a state to show (the version that runs, why it failed): that is read.
      return otaStateOf(await call("otaCheckNow")) ?? otaStateOf(await call("otaGetState")) ?? otaOff();
    },
    async otaApplyStaged() {
      return { applied: (await call("otaApplyStaged"))?.applied === true };
    },
    async otaConfirmBoot() {
      return { confirmed: (await call("otaConfirmBoot"))?.confirmed === true };
    },
    async otaRollbackToBundled() {
      return { rolledBack: (await call("otaRollbackToBundled"))?.rolledBack === true };
    },
    onOtaStateChanged(cb) {
      return listen(plugin, "otaStateChanged", (d) => {
        const state = otaStateOf(d);
        if (state) cb(state);
      });
    },
  };
}

/** An id the desktop shell takes (`check_id` in `pill/desktop/src/notify.rs`). */
const DESKTOP_ID = /^[A-Za-z0-9_.:-]{1,128}$/;
let localShown = 0;

/** A title to show: the notice's own, or the fallback when it is empty or only spaces (as iOS and Android do). */
const titleOf = (title: string | undefined) => (typeof title === "string" && title.trim() ? title : t("platform.notice.fallback"));

/** The shell's permission word as the bridge's: `unsupported` (no notification service) reads as denied. */
function desktopPermission(v: unknown): PermissionState {
  return v === "granted" ? "granted" : v === "prompt" ? "prompt" : "denied";
}

/** A notice as the desktop shell takes it: its id kept when it is one the shell takes, a link only when it is Pill's. */
export function desktopNotice(notice: LocalNotice, version = 1): DesktopNotifyRequest {
  const tag = notice.tag && DESKTOP_ID.test(notice.tag) ? notice.tag : undefined;
  const id = notice.id && DESKTOP_ID.test(notice.id) ? notice.id : (tag ?? `local-${Date.now().toString(36)}-${++localShown}`);
  return {
    id,
    title: titleOf(notice.title),
    body: typeof notice.body === "string" ? notice.body : "",
    ...(notice.deepLink && isNotificationLink(notice.deepLink) ? { deep_link: notice.deepLink } : {}),
    ...(tag ? { collapse_id: tag } : {}),
    // `subtle` plays the shell's own sound where it does not know a softer one (version 1).
    ...(notice.sound ? { sound: notice.sound === "subtle" && version < 2 ? "default" : notice.sound } : {}),
    ...(typeof notice.badge === "number" && Number.isFinite(notice.badge) && notice.badge >= 0 ? { badge: Math.floor(notice.badge) } : {}),
    ...(version >= 2 && notice.quickReply && replyChannel(notice.quickReply.channel) !== null && typeof notice.hubId === "string" && REPLY_HUB_ID.test(notice.hubId)
      ? { quick_reply: { channel: notice.quickReply.channel, hub_id: notice.hubId, reply_label: notice.quickReply.reply_label, placeholder: notice.quickReply.placeholder } }
      : {}),
  };
}

/**
 * The ids of the replies a shell handed over (`raw`, as read) that `checkReplies` refused (`kept` is what it let
 * through): each a well-formed id, at most `MOST_REPLIES`, none of those kept (a second entry under a kept id is the
 * same reply, never let go of). Refused here, a reply is never sent, so the shell lets go of it.
 */
export function refusedReplies(raw: unknown, kept: readonly QuickReply[]): string[] {
  if (!Array.isArray(raw)) return [];
  const keep = new Set(kept.map((r) => r.clientMsgId));
  const out = new Set<string>();
  for (const r of raw.slice(0, MOST_REPLIES)) {
    const id = isObj(r) ? r.clientMsgId : undefined;
    if (typeof id === "string" && CLIENT_MSG_ID.test(id) && !keep.has(id)) out.add(id);
  }
  return [...out];
}

/**
 * Replies typed on the desktop's notifications, held by the shell (not the page) until the hub has them: one typed
 * while no page listened (Pill launched by the reply, a reload, the pairing screen) is read once one does. The shell
 * gives each its own id as it is typed, as a phone does, and says each typed (`onNotificationReply`) to wake the page.
 */
export function desktopReplies(d: PillDesktopApi): Pick<PlatformBridge["push"], "quickReplies" | "quickRepliesDone" | "onQuickReply"> {
  const typed = new Set<() => void>();
  let undo: (() => unknown) | null = null;
  const hear = () => {
    if (undo || !d.onNotificationReply) return;
    try {
      undo = d.onNotificationReply(() => {
        for (const fn of typed) fn();
      });
    } catch {
      undo = null;
    }
  };
  return {
    async quickReplies(hubId) {
      if (!d.notifyQuickReplies || !REPLY_HUB_ID.test(hubId)) return [];
      let out: unknown;
      try {
        out = await d.notifyQuickReplies(hubId);
      } catch {
        // Not read: null, never none (the page's wait between rounds stands).
        return null;
      }
      if (!Array.isArray(out)) return null;
      const replies = out.map((r: unknown) => {
        if (!r || typeof r !== "object") return null;
        const { client_msg_id, channel, text, at, hub_id } = r as Record<string, unknown>;
        return { clientMsgId: client_msg_id, channel, text, at, hubId: hub_id };
      });
      const checked = checkReplies({ replies });
      // One the shell holds that the checks here refuse would never be sent: let go of rather than left taking a
      // place until it is a week old or Pill quits.
      const refused = refusedReplies(replies, checked);
      if (refused.length && d.notifyQuickRepliesDone) {
        try {
          await d.notifyQuickRepliesDone(refused);
        } catch {
          // Still held: let go of on the next read.
        }
      }
      return checked.filter((r) => r.hubId === hubId);
    },
    async quickRepliesDone(done) {
      const ids = [...done.sent, ...done.refused].filter((id) => CLIENT_MSG_ID.test(id)).slice(0, MOST_REPLIES);
      if (!ids.length || !d.notifyQuickRepliesDone) return;
      try {
        await d.notifyQuickRepliesDone(ids);
      } catch {
        // Still held by the shell: handed again on the next read, and the hub keeps it once.
      }
    },
    onQuickReply(listener) {
      typed.add(listener);
      hear();
      return () => {
        typed.delete(listener);
        if (typed.size || !undo) return;
        const u = undo;
        undo = null;
        void Promise.resolve(u()).catch(() => {});
      };
    },
  };
}

/** The bridge in the desktop app: the desktop's own part where `__PILL_DESKTOP__` offers one, the web's otherwise. */
export function createDesktopBridge(desktop: PillDesktopApi | undefined, web: PlatformBridge, page: { open?: unknown } = {}): PlatformBridge {
  const d = desktop ?? {};
  const vault = d.vault;
  return {
    ...web,
    kind: "desktop",
    connectOnly: false,
    vault: vault
      ? {
          async get(key) {
            if (!VAULT_KEY.test(key)) return null;
            try {
              const v = await vault.get(key);
              return typeof v === "string" ? v : null;
            } catch {
              return null;
            }
          },
          async set(key, value) {
            if (!VAULT_KEY.test(key) || typeof value !== "string") return false;
            try {
              return (await vault.set(key, value)) !== false;
            } catch {
              return false;
            }
          },
          async delete(key) {
            if (!VAULT_KEY.test(key)) return false;
            try {
              return (await vault.delete(key)) !== false;
            } catch {
              return false;
            }
          },
        }
      : web.vault,
    push: {
      ...web.push,
      // The shell's own permission where it says it (macOS always reads granted); the web's otherwise.
      async permission(request = false) {
        const ask = request ? d.notifyRequestPermission : d.notifyPermission;
        if (!ask) return web.push.permission(request);
        try {
          return desktopPermission(await ask.call(d));
        } catch {
          return "denied";
        }
      },
      // The desktop shows the hub's notifications natively, over its own hub connection: no push service.
      async notifyLocal(notice) {
        if (d.notifyShow) {
          try {
            await d.notifyShow(desktopNotice(notice, typeof d.version === "number" ? d.version : 1));
            return true;
          } catch {
            return false;
          }
        }
        if (!d.notify) return web.push.notifyLocal(notice);
        try {
          return (await d.notify({ ...notice, title: titleOf(notice.title) })) === true;
        } catch {
          return false;
        }
      },
      async dismiss(collapseId) {
        if (!d.notifyDismiss || !DESKTOP_ID.test(collapseId)) return;
        try {
          await d.notifyDismiss(collapseId);
        } catch {
          // Gone already, or a shell that cannot take one back (macOS): nothing to do.
        }
      },
      ...(d.onNotificationReply && d.notifyQuickReplies && d.notifyQuickRepliesDone ? desktopReplies(d) : {}),
      async setBadge(count) {
        if (!d.setBadge) return;
        try {
          await d.setBadge(Math.max(0, Math.floor(Number(count) || 0)));
        } catch {
          // A shell with no badge: nothing to do.
        }
      },
      onTap(listener) {
        if (!d.onNotificationTap) return () => {};
        try {
          const undo = d.onNotificationTap((p) => {
            // Only ever a link to an ask, thread, discussion or task: a tap can never pair or take in a share.
            const link = p && typeof p === "object" ? p.deep_link : undefined;
            if (typeof link === "string" && isNotificationLink(link)) listener(link);
          });
          return () => void Promise.resolve(typeof undo === "function" ? undo() : undefined).catch(() => {});
        } catch {
          return () => {};
        }
      },
    },
    ...(d.isFocused || d.onFocusChange
      ? {
          focus: {
            async isFocused() {
              try {
                return d.isFocused ? (await d.isFocused()) === true : true;
              } catch {
                return true;
              }
            },
            onChange(listener: (focused: boolean) => void) {
              if (!d.onFocusChange) return () => {};
              try {
                const undo = d.onFocusChange((p) => {
                  if (p && typeof p === "object" && typeof p.focused === "boolean") listener(p.focused);
                });
                return () => void Promise.resolve(typeof undo === "function" ? undo() : undefined).catch(() => {});
              } catch {
                return () => {};
              }
            },
          },
        }
      : {}),
    share: {
      ...web.share,
      async out(payload) {
        const p = shareOf(payload);
        if (!p) return false;
        if (!d.share) return web.share.out(p);
        try {
          return (await d.share(p)) === true;
        } catch {
          return false;
        }
      },
    },
    // The app that can has put its own `window.open` in place of the web view's (`OUTSIDE`, desktop/src/script.rs); one from
    // before it leaves the web view's, which is the browser's own.
    opensOutside: () => !!desktop && typeof page.open === "function" && !/\[native code\]/.test(Function.prototype.toString.call(page.open)),
    async oauthCaptureStart(req) {
      if (!d.oauthCaptureStart || !d.oauthCaptureCancel || !d.onOauthCapture) return { status: "unavailable" };
      try {
        return captureStartedOf(await d.oauthCaptureStart(req));
      } catch {
        // Refused (another window than the main one, a page not the hub's): it catches nothing here.
        return { status: "unavailable" };
      }
    },
    async oauthCaptureCancel(id) {
      if (!d.oauthCaptureCancel) return { cancelled: false };
      try {
        const got = await d.oauthCaptureCancel(id);
        return { cancelled: isObj(got) && got.cancelled === true };
      } catch {
        return { cancelled: false };
      }
    },
    onOauthCapture(listener) {
      if (!d.onOauthCapture) return () => {};
      try {
        const undo = d.onOauthCapture((p) => {
          const e = captureEventOf(p);
          if (e) listener(e);
        });
        return () => void Promise.resolve(typeof undo === "function" ? undo() : undefined).catch(() => {});
      } catch {
        return () => {};
      }
    },
    links: {
      async launch() {
        if (!d.launchUrl) return null;
        try {
          const url = await d.launchUrl();
          return typeof url === "string" && isNotificationLink(url) ? parseDeepLink(url) : null;
        } catch {
          return null;
        }
      },
      // The shell's links are its notifications' taps alone: with `onNotificationTap` they come by `push.onTap`, so not
      // here too; an older shell's `onDeepLink` is held to the same allow-list (never a pairing link nor a share).
      onOpen(listener) {
        if (d.onNotificationTap || !d.onDeepLink) return () => {};
        try {
          return d.onDeepLink((url) => {
            const t = typeof url === "string" && isNotificationLink(url) ? parseDeepLink(url) : null;
            if (t) listener(t);
          });
        } catch {
          return () => {};
        }
      },
    },
  };
}
