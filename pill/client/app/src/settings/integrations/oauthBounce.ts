// A sign-in that comes back to the app's own static page (`public/oauth/callback.html`), for a screen with no straight
// line to its hub: https://app.pill.link is served with no hub behind it, so the vendor has no address of the hub's to
// send the member back to. The page hands what it was sent (`{ type, query }`) to the tabs of its own origin and to
// nobody else; the one whose sign-in it is finishes it on the hub, which checks it as it does a pasted address.

import { hasFeature } from "../../features";
import { directOrigin } from "../../files/stream";
import { detectPlatform } from "../../platform/index";
import type { PlatformGlobals } from "../../platform/index";

/** The static page's path (`remote_mcp_oauth::BOUNCE_CALLBACK_PATH`). */
export const OAUTH_BOUNCE_PATH = "/oauth/callback";
/** The channel the page says the return on, in every tab of its origin. */
export const OAUTH_BOUNCE_CHANNEL = "pill:oauth-callback";
/** What it calls the message, there and to the tab that opened it. */
export const OAUTH_BOUNCE_MESSAGE = "pill-oauth-callback";
/** The longest return the page hands over and the hub takes (`OAUTH_CAPTURE_QUERY_MOST`). */
export const OAUTH_BOUNCE_QUERY_MOST = 8192;

type BounceGlobals = PlatformGlobals & { location?: { origin?: string; protocol?: string }; navigator?: { standalone?: boolean } };

/**
 * The origin whose static page may take a sign-in's return: this page's own, in a browser, on `https`, while the hub
 * offers it and has no address of its own to come back to. Never in the phone and desktop apps, which are on no such
 * origin, nor in an app on an iPhone's Home Screen: Safari, where the vendor's page opens, shares no channel with it.
 */
export function bounceCallbackOrigin(g: BounceGlobals = globalThis as unknown as BounceGlobals): string | undefined {
  if (!hasFeature("oauth_loopback_capture") || directOrigin()) return undefined;
  if (detectPlatform(g) !== "web" || g.navigator?.standalone === true) return undefined;
  return g.location?.protocol === "https:" ? g.location.origin : undefined;
}

/** The `state` an address names, by which a tab knows its own sign-in's return. */
export function oauthStateOf(url: string): string | undefined {
  try {
    return new URL(url).searchParams.get("state") || undefined;
  } catch {
    return undefined;
  }
}

/**
 * Hears each return the static page hands over, as the address the vendor sent the member to. Anything that is not the
 * page's own message, or comes from another origin, is passed over. Returns what stops listening.
 */
export function onOauthBounceCallback(onReturn: (returnedUrl: string) => void): () => void {
  const w = globalThis as unknown as { location?: { origin?: string }; addEventListener?: Window["addEventListener"]; removeEventListener?: Window["removeEventListener"] };
  const origin = w.location?.origin;
  const take = (data: unknown) => {
    if (!origin) return;
    const d = data as { type?: unknown; query?: unknown } | null | undefined;
    if (typeof d !== "object" || d?.type !== OAUTH_BOUNCE_MESSAGE || typeof d.query !== "string") return;
    // A query as an address bar holds one: no fragment, space or control character.
    if (!d.query || d.query.length > OAUTH_BOUNCE_QUERY_MOST || !/^[!-"$-~]+$/.test(d.query)) return;
    onReturn(`${origin}${OAUTH_BOUNCE_PATH}?${d.query}`);
  };
  const onMessage = (ev: MessageEvent) => {
    if (ev.origin === origin) take(ev.data);
  };
  w.addEventListener?.("message", onMessage as EventListener);
  let channel: BroadcastChannel | undefined;
  try {
    channel = typeof BroadcastChannel === "function" ? new BroadcastChannel(OAUTH_BOUNCE_CHANNEL) : undefined;
  } catch {
    channel = undefined;
  }
  if (channel) channel.onmessage = (ev: MessageEvent) => take(ev.data);
  return () => {
    w.removeEventListener?.("message", onMessage as EventListener);
    channel?.close();
  };
}
