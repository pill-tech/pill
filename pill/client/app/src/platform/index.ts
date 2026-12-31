// Which device the screens run on, and its bridge: the iOS or Android app (Capacitor's `window.Capacitor`, native),
// the desktop app (`window.__PILL_DESKTOP__`, or a Tauri web view), or a browser / installed PWA. Read once and kept.
// The mobile app is connect-only: it pairs with a hub and never runs a node or a harness of its own.

import { createDesktopBridge, createNativeBridge, pillNativeOf } from "./native";
import type { CapacitorGlobal, PillDesktopApi } from "./native";
import { createWebBridge } from "./web";
import type { WebEnv } from "./web";
import type { PlatformBridge, PlatformKind } from "./types";
import { screensBundled } from "../shell/workspace";

export type * from "./types";
export { PUSH_KINDS, QrScanError } from "./types";
export { buildDeepLink, hashFor, isNotificationLink, parseDeepLink, parsePairingText } from "./deepLink";
export { setHashOpener } from "./web";
export { FILE_SAVE_CHUNK, FILE_SAVE_MOST, cleanFileName, isStreamFileUrl } from "./native";
export { FALLBACK_TITLE, PushCryptoError, computePushKeyId, decryptPushPayload, openPush, parsePushPayload } from "./pushCrypto";

/** The globals detection reads; `globalThis` in the app. */
export type PlatformGlobals = WebEnv & {
  Capacitor?: CapacitorGlobal;
  __PILL_DESKTOP__?: PillDesktopApi;
  __TAURI_INTERNALS__?: unknown;
  __TAURI__?: unknown;
};

/** Where these screens run, from the globals the shells put in the page. */
export function detectPlatform(g: PlatformGlobals = globalThis as unknown as PlatformGlobals): PlatformKind {
  const cap = g.Capacitor;
  try {
    if (cap?.isNativePlatform?.()) {
      const p = cap.getPlatform?.();
      if (p === "ios" || p === "android") return p;
    }
  } catch {
    // A page that merely defines `Capacitor` (or breaks it) is the web.
  }
  if (g.__PILL_DESKTOP__ || "__TAURI_INTERNALS__" in g || "__TAURI__" in g) return "desktop";
  return "web";
}

/** The bridge for a platform, over the given globals. */
export function createPlatform(g: PlatformGlobals = globalThis as unknown as PlatformGlobals): PlatformBridge {
  const kind = detectPlatform(g);
  if (kind === "ios" || kind === "android") return createNativeBridge(kind, pillNativeOf(g.Capacitor), g);
  const web = createWebBridge(g);
  return kind === "desktop" ? createDesktopBridge(g.__PILL_DESKTOP__, web, g as { open?: unknown }) : web;
}

let current: PlatformBridge | null = null;

/** This device's bridge, made on first use. */
export function getPlatform(): PlatformBridge {
  return (current ??= createPlatform());
}

/** True on iOS and Android: the app only connects to a hub, never runs one or a node. */
export function isConnectOnly(kind: PlatformKind = getPlatform().kind): boolean {
  return kind === "ios" || kind === "android";
}

/**
 * Whether the page may ask its own address for a hub: never in the iOS / Android app, whose bundled origin
 * (`capacitor://localhost`, `https://localhost`) never hosts one, nor in the desktop app while no hub runs on its
 * computer (`shell/workspace.ts`); always in a browser.
 */
export function shouldProbeOwnOrigin(kind: PlatformKind = getPlatform().kind): boolean {
  return !screensComeWithApp(kind);
}

/**
 * Whether these screens come with the app rather than from the hub: a reload loads the same ones again, and a newer
 * app comes with an app update. The iOS / Android app's always; the desktop app's while no hub runs on its computer.
 */
export function screensComeWithApp(kind: PlatformKind = getPlatform().kind): boolean {
  return isConnectOnly(kind) || (kind === "desktop" && screensBundled());
}

/** Forgets the bridge made, so the next `getPlatform()` reads the globals again. For tests. */
export function resetPlatform(): void {
  current = null;
}
