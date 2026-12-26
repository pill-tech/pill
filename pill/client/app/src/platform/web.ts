// The bridge in a browser or installed PWA: what the web offers (notifications, the share sheet, the visual
// viewport), and a plain "no" for the rest (push registration, biometrics, the camera scanner). Every method resolves;
// none throws. The environment is passed in, so tests drive it with no page.

import { hashFor, isNotificationLink, parseDeepLink } from "./deepLink";
import type { BiometricKind, FileSaveResult, LocalNotice, PermissionState, PlatformBridge, PushRegistration, QuickAnswer, SharePayload, Unlisten } from "./types";

/** The parts of a page the web bridge reads; `globalThis` in the app. */
/**
 * How a notification's tap opens its screen: the app's router once it is up (`setHashOpener`), so the move is an entry of
 * the app's own; the address written by hand before then (or in a test).
 */
let hashOpener: ((hash: string) => void) | null = null;
export function setHashOpener(fn: ((hash: string) => void) | null): void {
  hashOpener = fn;
}

export interface WebEnv {
  localStorage?: Pick<Storage, "getItem" | "setItem" | "removeItem">;
  Notification?: {
    readonly permission: string;
    requestPermission(): Promise<string>;
    new (title: string, options?: { body?: string; tag?: string }): { onclick: ((this: unknown, ev: unknown) => unknown) | null; close?(): void };
  };
  navigator?: {
    share?: (data: SharePayload) => Promise<void>;
    canShare?: (data: SharePayload) => boolean;
    permissions?: { query(d: { name: string }): Promise<{ state: string }> };
    mediaDevices?: { getUserMedia(c: { audio: boolean }): Promise<{ getTracks(): Array<{ stop(): void }> }> };
  };
  visualViewport?: {
    readonly height: number;
    readonly offsetTop: number;
    addEventListener(type: "resize" | "scroll", fn: () => void): void;
    removeEventListener(type: "resize" | "scroll", fn: () => void): void;
  } | null;
  innerHeight?: number;
  document?: {
    readonly visibilityState: string;
    addEventListener(type: "visibilitychange", fn: () => void): void;
    removeEventListener(type: "visibilitychange", fn: () => void): void;
  };
  location?: { hash: string };
  focus?(): void;
  addEventListener?(type: string, fn: (event?: { persisted?: boolean }) => void): void;
  removeEventListener?(type: string, fn: (event?: { persisted?: boolean }) => void): void;
}

/** Where the web keeps the vault's entries: apart from the app's own keys. */
export const WEB_VAULT_PREFIX = "pill.platform.vault.";
/** A vault key: what both the web and the native vaults take. */
export const VAULT_KEY = /^[a-z0-9._-]{1,64}$/;

const permissionOf = (state: string | undefined): PermissionState => (state === "granted" ? "granted" : state === "denied" ? "denied" : "prompt");

/** The keyboard's height over the page: what the visual viewport lost at the bottom. */
export function keyboardInsetOf(env: Pick<WebEnv, "visualViewport" | "innerHeight">): number {
  const vv = env.visualViewport;
  if (!vv || typeof env.innerHeight !== "number") return 0;
  return Math.max(0, Math.round(env.innerHeight - vv.height - vv.offsetTop));
}

export function createWebBridge(env: WebEnv = globalThis as unknown as WebEnv): PlatformBridge {
  const store = () => {
    try {
      return env.localStorage ?? null;
    } catch {
      // A browser with storage switched off throws on the very read.
      return null;
    }
  };

  const vault: PlatformBridge["vault"] = {
    async get(key) {
      if (!VAULT_KEY.test(key)) return null;
      try {
        return store()?.getItem(WEB_VAULT_PREFIX + key) ?? null;
      } catch {
        return null;
      }
    },
    async set(key, value) {
      if (!VAULT_KEY.test(key) || typeof value !== "string") return false;
      try {
        const s = store();
        if (!s) return false;
        s.setItem(WEB_VAULT_PREFIX + key, value);
        return true;
      } catch {
        return false;
      }
    },
    async delete(key) {
      if (!VAULT_KEY.test(key)) return false;
      try {
        const s = store();
        if (!s) return false;
        s.removeItem(WEB_VAULT_PREFIX + key);
        return true;
      } catch {
        return false;
      }
    },
  };

  const push: PlatformBridge["push"] = {
    async permission(request = false) {
      const N = env.Notification;
      if (!N) return "denied";
      const now = permissionOf(N.permission);
      if (now !== "prompt" || !request) return now;
      try {
        return permissionOf(await N.requestPermission());
      } catch {
        return "prompt";
      }
    },
    // The web is reached through the hub's own connection while open; push to a closed tab is not offered.
    async register(): Promise<PushRegistration | null> {
      return null;
    },
    async unregister() {
      return true;
    },
    async takeQuickAnswers(): Promise<QuickAnswer[]> {
      return [];
    },
    onTokenChange(): Unlisten {
      return () => {};
    },
    async notifyLocal(notice: LocalNotice) {
      const N = env.Notification;
      if (!N || N.permission !== "granted") return false;
      try {
        const n = new N(notice.title, { body: notice.body, ...(notice.tag ? { tag: notice.tag } : {}) });
        const target = notice.deepLink && isNotificationLink(notice.deepLink) ? parseDeepLink(notice.deepLink) : null;
        const hash = target ? hashFor(target) : null;
        n.onclick = () => {
          env.focus?.();
          if (hash) {
            if (hashOpener) hashOpener(hash);
            else if (env.location) env.location.hash = hash;
          }
          n.close?.();
        };
        return true;
      } catch {
        return false;
      }
    },
  };

  const share: PlatformBridge["share"] = {
    async out(payload) {
      const nav = env.navigator;
      if (!nav?.share) return false;
      const data: SharePayload = {};
      if (payload.title) data.title = payload.title;
      if (payload.text) data.text = payload.text;
      if (payload.url) data.url = payload.url;
      if (!data.title && !data.text && !data.url) return false;
      try {
        if (nav.canShare && !nav.canShare(data)) return false;
        await nav.share(data);
        return true;
      } catch {
        // Cancelled (AbortError) or refused: nothing was shared.
        return false;
      }
    },
    async pending() {
      return null;
    },
  };

  const keyboard: PlatformBridge["keyboard"] = {
    async inset() {
      return keyboardInsetOf(env);
    },
    onInset(listener): Unlisten {
      const vv = env.visualViewport;
      if (!vv) return () => {};
      let last = -1;
      const fire = () => {
        const h = keyboardInsetOf(env);
        if (h !== last) listener((last = h));
      };
      vv.addEventListener("resize", fire);
      vv.addEventListener("scroll", fire);
      return () => {
        vv.removeEventListener("resize", fire);
        vv.removeEventListener("scroll", fire);
      };
    },
  };

  const voice: PlatformBridge["voice"] = {
    async requestPermission() {
      const nav = env.navigator;
      try {
        const now = await nav?.permissions?.query({ name: "microphone" });
        const state = permissionOf(now?.state);
        if (state !== "prompt") return state;
      } catch {
        // Firefox and older Safari have no "microphone" permission to query: ask instead.
      }
      if (!nav?.mediaDevices) return "denied";
      try {
        const stream = await nav.mediaDevices.getUserMedia({ audio: true });
        for (const t of stream.getTracks()) t.stop();
        return "granted";
      } catch (e) {
        return e && typeof e === "object" && (e as { name?: string }).name === "NotAllowedError" ? "denied" : "prompt";
      }
    },
  };

  return {
    kind: "web",
    connectOnly: false,
    vault,
    push,
    biometrics: {
      async available(): Promise<BiometricKind> {
        return "none";
      },
      async authenticate() {
        return false;
      },
    },
    async scanQr() {
      return null;
    },
    haptics: {
      async impact() {},
      async notify() {},
      async selection() {},
    },
    share,
    // The page saves a file itself (`files/download.ts`): a link, or the share sheet on an iPhone or iPad.
    files: {
      nativeSave: false,
      async saveFromUrl(): Promise<FileSaveResult> {
        return { outcome: "failed" };
      },
      async saveBlob(): Promise<FileSaveResult> {
        return { outcome: "failed" };
      },
    },
    keyboard,
    voice,
    links: {
      // The web reads its own address (`main.tsx`): there is no launch link to hand over.
      async launch() {
        return null;
      },
      onOpen(): Unlisten {
        return () => {};
      },
    },
    // A page listens on no port: the return is caught by the member's own machines, as the hub says, or pasted.
    async oauthCaptureStart() {
      return { status: "unavailable" };
    },
    async oauthCaptureCancel() {
      return { cancelled: false };
    },
    onOauthCapture(): Unlisten {
      return () => {};
    },
    onResume(listener): Unlisten {
      const doc = env.document;
      if (!doc) return () => {};
      // A page brought back from the back-forward cache says `pageshow` (`persisted`), on some browsers with
      // `visibilitychange` beside it: one return, told once.
      let told = false;
      const back = () => {
        if (told) return;
        told = true;
        listener({ fromBackground: true });
      };
      const away = () => void (told = false);
      const look = () => (doc.visibilityState === "visible" ? back() : away());
      const shown = (event?: { persisted?: boolean }) => {
        if (event?.persisted === true && doc.visibilityState === "visible") back();
      };
      doc.addEventListener("visibilitychange", look);
      env.addEventListener?.("pagehide", away);
      env.addEventListener?.("pageshow", shown);
      return () => {
        doc.removeEventListener("visibilitychange", look);
        env.removeEventListener?.("pagehide", away);
        env.removeEventListener?.("pageshow", shown);
      };
    },
  };
}
