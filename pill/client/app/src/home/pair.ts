// Pairing with another device's Pill, apart from the screens that draw it: what an address says, what a pairing link
// is, the pairing itself, and why it did not work, in words. The sign-in page (`SignIn.tsx`) and the guide's connect
// screen (`onboarding/flow/Join.tsx`) both go by this and by `usePairing.ts`, so there is one way to pair.

import { PairError, PairLinkError, isLanHost, isLoopbackHost, isTailnetHost, pageIsSecure, pair, pairRelay, parsePairLink, relayLineUrl, relaySocket, signOutDevice, withScheme } from "@pill/sync";
import { isConnectOnly } from "../platform";
import { desktopWorkspace, thisWord } from "../shell/workspace";
import { hubFeedAt } from "./hubFeed";
import { pairingLinkIn, relayKey, relayToConfirm } from "./relayLink";
import type { RelayAsk } from "./relayLink";

export interface Config {
  url: string;
  token: string;
  /** The device this screen was paired as, when it paired by a link. */
  device?: string;
  /**
   * How it reaches the hub: at `url` (direct, the default: configs kept before the relay have no mode), or through a
   * pill.link relay, end to end to the hub's key. Then `url` only names the line.
   */
  mode?: "direct" | "relay";
  relayUrl?: string;
  hubId?: string;
  hubKey?: string;
}

/** A pairing link's parts: its hub key (`k`) and token (`t`), and the whole link when it was opened or pasted whole. */
export interface Link {
  k: string;
  t: string;
  raw?: string;
}

/** The relay a kept config goes through, or none (a direct line). */
export function relayOf(c: Config): { relayUrl: string; hubKey: string } | undefined {
  return c.mode === "relay" && c.relayUrl && c.hubKey ? { relayUrl: c.relayUrl, hubKey: c.hubKey } : undefined;
}

/**
 * A pill.link relay link: its key is the hub's Ed25519 key (43 characters of base64url), which only a relay link
 * carries. A direct link's is the hub's `hpk_…` key; any other key is read as a direct link, as every link was
 * before the relay.
 */
export const viaRelay = (link: Link) => relayKey(link.k);

/**
 * Why an address gave no hub: no answer, not an address, nothing there, an answer that is no pill.dev hub's, or a
 * hub that serves this app and hands no token by its address (`notPaired`: this screen pairs with a link first);
 * or why a pairing link did not pair: spent, made by another hub, denied, not approved in time, or tried too often.
 * `mixedContent`: a plain `http://` address to another machine (a Tailscale address, say), which a browser refuses
 * from an `https://` page before anything is sent: said as such, never as a hub not reached.
 */
export type Fault = "unreachable" | "invalid" | "missing" | "wrong" | "notPaired" | "unpaired" | "elsewhere" | "denied" | "late" | "throttled" | "badLink" | "mixedContent" | OwnFault;
/**
 * What this side finds by itself. `nearOnly`: a link that only works on the computer it came from (its loopback address,
 * or plain http on a home network). `ownLink`: one made by the Pill this screen is on. Both before anything is sent.
 * `notSaved`: approved, but the sign-in could not be kept here. `notLeft`: approved, but this browser could not be
 * signed out of the Pill it is on, so it did not move.
 */
export type OwnFault = "nearOnly" | "ownLink" | "notSaved" | "notLeft";

/**
 * Whether this page refuses plain `http://` to another machine: a browser's `https://` page does (mixed content); the
 * iOS and Android apps do not (their own transport rules let this machine, the local network and the tailnet through),
 * nor does a page loaded over `http` or the desktop app's own scheme.
 */
export function refusesPlain(): boolean {
  return !isConnectOnly() && pageIsSecure();
}

/** Whether an address is plain `http://` to another machine, which a page that `refusesPlain` never reaches. */
export function mixedContent(base: URL, refuses = refusesPlain()): boolean {
  return refuses && (base.protocol === "http:" || base.protocol === "ws:") && !isLoopbackHost(base.hostname);
}

/** A pairing fault the hub decided: the link is done with, and the screen signs in another way. */
export function refusedPairing(fault: Fault): boolean {
  return fault === "unpaired" || fault === "elsewhere" || fault === "denied" || fault === "late" || fault === "badLink";
}

/**
 * Whether what this page's own address said means it serves the app alone, with no hub behind it: app.pill.link on
 * Cloudflare Pages answers `/pill.json` with the app's own `index.html` (200, `wrong`), another static host with a
 * 404 (`missing`). Nothing is wrong there: the sign-in page opens with nothing said against the address, and says
 * where a pairing link is made.
 */
export function appOnly(fault: Fault | null): boolean {
  return fault === "wrong" || fault === "missing";
}

/**
 * What an address gives a device: its hub's line and the device's token, or what is wrong. `bare`: the hub's line
 * alone is enough (a pairing link brings the token), so an answer without a device token is still one. `signal` gives
 * the ask up: it ends as `unreachable` with nothing logged, and whoever gave it up reads no answer from it.
 */
export async function ask(address: string, bare = false, signal?: AbortSignal): Promise<Config | Fault> {
  let base: URL;
  try {
    // Typed without a scheme: plain http for this machine, the local network and a Tailscale address, https otherwise.
    base = new URL(address.includes("://") ? address : withScheme(address), location.href);
  } catch {
    return "invalid";
  }
  // Refused by the browser before it is sent: said as such, rather than as no answer.
  if (mixedContent(base)) return "mixedContent";
  let got: unknown;
  const at = new URL("/pill.json", base);
  // Nothing is said of an ask given up, however it ended.
  const warn = (said: string) => {
    if (!signal?.aborted) console.warn(`pill.dev: ${at.href}${said}`);
  };
  try {
    const res = await fetch(at, { cache: "no-store", signal });
    if (!res.ok) {
      warn(` answered ${res.status}`);
      // A server error (a proxy's 502, the watchdog's 503 while the hub restarts) is a hub not reached, not none.
      return res.status >= 500 ? "unreachable" : "missing";
    }
    // A page where a hub's answer should be (a static host's SPA fallback): no hub, and nothing to parse.
    if (/^text\/html\b/i.test(res.headers.get("content-type") ?? "")) {
      warn(" answered a page, not a hub");
      return "wrong";
    }
    got = await res.json();
  } catch (e) {
    if (signal?.aborted) return "unreachable";
    warn(`: ${e instanceof Error ? e.message : String(e)}`);
    return e instanceof SyntaxError ? "wrong" : "unreachable";
  }
  const c = got as (Partial<Config> & { restarting?: unknown }) | null;
  // The watchdog's answer while the hub starts again: a hub, not reached yet.
  if (c?.restarting === true) return "unreachable";
  if (!c || typeof c.url !== "string") {
    warn(" gives no hub address");
    return "wrong";
  }
  // The hub itself: its address, and never a token by it. This screen pairs with a link from a signed-in one.
  if (!bare && typeof c.token !== "string") return "notPaired";
  const url = hubFeedAt(c.url, base);
  if (!url) {
    warn(" names another address as the hub's");
    return "wrong";
  }
  return { url, token: typeof c.token === "string" ? c.token : "" };
}

/** This screen's system and browser, as the member approving it sees them: `iOS 26`, `Android 17`, `macOS`; `Safari`. */
export function deviceAbout(ua = navigator.userAgent): { os: string; client: string } {
  const v = (re: RegExp) => (ua.match(re)?.[1] ?? "").replace(/_/g, ".").split(".")[0];
  const os = /iPhone|iPad/.test(ua)
    ? `iOS ${v(/OS (\d+)[_.]/)}`.trim()
    : /Android/.test(ua)
      ? `Android ${v(/Android (\d+)/)}`.trim()
      : /Macintosh|Mac OS X/.test(ua)
        ? "macOS"
        : /Windows/.test(ua)
          ? "Windows"
          : /CrOS/.test(ua)
            ? "ChromeOS"
            : /Linux/.test(ua)
              ? "Linux"
              : "";
  const client = /Edg\//.test(ua) ? "Edge" : /Firefox\/|FxiOS/.test(ua) ? "Firefox" : /Chrome\/|CriOS/.test(ua) ? "Chrome" : /Safari\//.test(ua) ? "Safari" : "";
  return { os, client };
}

/**
 * What this screen is called when it pairs, from what it is: `iPhone`, `iPad`, `Android phone`, `Mac`, `Chrome on
 * Windows`. The desktop app's is its computer's own name, as its shell says it, so both devices show the same.
 */
export function deviceName(ua = navigator.userAgent, touch = navigator.maxTouchPoints ?? 0): string {
  const computer = desktopWorkspace()?.computer.trim();
  if (computer) return computer;
  if (/iPhone/.test(ua)) return "iPhone";
  if (/iPad/.test(ua) || (/Macintosh/.test(ua) && touch > 1)) return "iPad";
  if (/Android/.test(ua)) return /Mobile/.test(ua) ? "Android phone" : "Android tablet";
  const browser = /Edg\//.test(ua) ? "Edge" : /Firefox\//.test(ua) ? "Firefox" : /Chrome\//.test(ua) ? "Chrome" : /Safari\//.test(ua) ? "Safari" : "";
  if (/Macintosh|Mac OS X/.test(ua)) return "Mac";
  const os = /Windows/.test(ua) ? "Windows" : /CrOS/.test(ua) ? "ChromeOS" : /Linux/.test(ua) ? "Linux" : "";
  return browser && os ? `${browser} on ${os}` : os || browser || "Browser";
}

/**
 * Whether a direct link only works on the computer it came from, or on its own network: a loopback address, or plain
 * http to a home network. A relay link never does, nor one to a tailnet.
 */
export function nearOnly(link: Link, address: string): "here" | "network" | null {
  if (viaRelay(link)) return null;
  let at: URL;
  try {
    at = new URL(address.includes("://") ? address : withScheme(address));
  } catch {
    return null;
  }
  if (isLoopbackHost(at.hostname)) return "here";
  const home = isLanHost(at.hostname) || /\.local\.?$/i.test(at.hostname) || !/[.:]/.test(at.hostname);
  return (at.protocol === "http:" || at.protocol === "ws:") && home && !isTailnetHost(at.hostname) ? "network" : null;
}

/** Whether a link was made by the hub with these keys (its `hpk_…` key, its Ed25519 key), as this device knows them. */
export const madeBy = (link: Link, keys: readonly (string | null | undefined)[]): boolean => keys.some((k) => !!k && k === link.k);

/** A relay link whole, as it is read: as opened or pasted, or else made from the address it is for. */
function linkHref(link: Link, address: string): string {
  return link.raw ?? `${address.replace(/\/+$/, "")}${location.pathname}#k=${link.k}&t=${link.t}`;
}

/**
 * The relay a relay link must be confirmed for before it pairs (any but pill.link), with the hub id its key gives;
 * null for pill.link, a direct link, or a link that will not read. Throws for a relay link that reads with no relay
 * or hub (`relayToConfirm`, failing closed): the caller refuses it, never pairs it unasked.
 */
export async function relayAsk(link: Link, address = location.origin): Promise<RelayAsk | null> {
  if (!viaRelay(link)) return null;
  let parsed;
  try {
    parsed = await parsePairLink(linkHref(link, address));
  } catch {
    // Null only because a link that will not read never dials: `pairWith` reads the very same address (`linkHref`)
    // with the same parser, fails the same way, and says why (`badLink` or `elsewhere`) before any line is opened.
    return null;
  }
  return relayToConfirm(parsed);
}

/**
 * Signs out, with its own token, a device that was made for this screen and that it never became (an approval that
 * crossed a cancel, a sign-in given up before it was kept), so it does not stay in the other device's list. Best effort.
 */
export function dropDevice(c: Config): Promise<boolean> {
  if (!c.device || !c.token) return Promise.resolve(false);
  const relay = relayOf(c);
  return signOutDevice(c.url, { device: c.device, token: c.token }, relay ? 15_000 : 5_000, relay ? relaySocket(relay) : undefined);
}

/**
 * Pairs this screen with a link's token: the hub's line from the address it was opened from, then `pair` there.
 * `onWaiting` is called once the hub took the link and asks a signed-in member to approve this screen, with when that
 * ends (ms since 1970). A hub that
 * said no gives why (`refusedPairing`); a hub not reached gives `unreachable`, and the same link may be tried again.
 * `signal` gives the pairing up: its line closes, which ends the request at the hub, and it gives null whatever the
 * hub says after. An approval that crossed the cancel is dropped here (`dropDevice`), never a config.
 */
export async function pairWith(link: Link, address = location.origin, onWaiting?: (expiresAt: number) => void, signal?: AbortSignal): Promise<Config | Fault | null> {
  // Asked again after every wait: a call each time, so none is taken for the last one's answer.
  const givenUp = () => signal?.aborted === true;
  if (givenUp()) return null;
  const waiting = (at?: { expiresAt: number }) => {
    if (!givenUp()) onWaiting?.(at?.expiresAt ?? 0);
  };
  const about = { ...deviceAbout(), onWaiting: waiting, signal };
  /** An approval nobody took: the device it made is signed out where it was made. */
  const drop = (c: Config) => void dropDevice(c).catch(() => {});
  try {
    // A pill.link relay link: read whole (its relay and the hub's id are in its address), paired end to end.
    if (viaRelay(link)) {
      let parsed;
      try {
        parsed = await parsePairLink(linkHref(link, address));
      } catch (e) {
        if (givenUp()) return null;
        console.warn(`pill.dev: not a pairing link: ${e instanceof Error ? e.message : String(e)}`);
        return e instanceof PairLinkError && /another hub/i.test(e.message) ? "elsewhere" : "badLink";
      }
      if (givenUp()) return null;
      if (parsed.mode === "relay") {
        const { relayUrl, hubId, hubKey } = parsed;
        const configOf = (d: { device: string; token: string }): Config => ({ url: relayLineUrl({ relayUrl, hubId, hubKey }), token: d.token, device: d.device, mode: "relay", relayUrl, hubId, hubKey });
        const got = await pairRelay(parsed, deviceName(), undefined, { ...about, onDropped: (d) => drop(configOf(d)) });
        if (givenUp()) return drop(configOf(got)), null;
        if (got.hub_key !== hubKey) return "elsewhere";
        return configOf(got);
      }
    }
    // A direct link to another address (pasted, scanned, opened in the app) holds to the rule every other reader of
    // one does (`parsePairLink`): plain http only to this machine or the tailnet, never the local network or beyond.
    // A link at this page's own address (opened here, or pasted) pairs with it, as it always did: the page is there.
    const near = address === location.origin ? null : nearOnly(link, address);
    if (address !== location.origin) {
      // A home network's plain http never carries a pairing; and on a phone this machine's own address is the phone's.
      if (near === "network" || (near === "here" && isConnectOnly())) return "nearOnly";
      try {
        await parsePairLink(linkHref(link, address));
      } catch (e) {
        if (givenUp()) return null;
        console.warn(`pill.dev: not a pairing link: ${e instanceof Error ? e.message : String(e)}`);
        return "badLink";
      }
      if (givenUp()) return null;
    }
    const at = await ask(address, true, signal);
    if (givenUp()) return null;
    // Nothing answers at this machine's own address: the link is another computer's.
    if (typeof at === "string") return near === "here" && at === "unreachable" ? "nearOnly" : at;
    const got = await pair(at.url, link.t, deviceName(), link.k, 15_000, { ...about, onDropped: (d) => drop({ url: at.url, token: d.token, device: d.device }) });
    if (givenUp()) return drop({ url: at.url, token: got.token, device: got.device }), null;
    if (got.hub_key !== link.k) return "elsewhere";
    return { url: at.url, token: got.token, device: got.device };
  } catch (e) {
    if (givenUp() || (e instanceof PairError && e.aborted)) return null;
    const why = e instanceof Error ? e.message : String(e);
    if (!(e instanceof PairError && e.refused)) {
      console.warn(`pill.dev: the hub was not reached to pair: ${why}`);
      return "unreachable";
    }
    console.warn(`pill.dev: pairing refused: ${why}`);
    if (/another hub/.test(why)) return "elsewhere";
    if (/denied/.test(why)) return "denied";
    if (/in time/.test(why)) return "late";
    if (/too many/.test(why)) return "throttled";
    return "unpaired";
  }
}

/**
 * Each fault in words, one line: what is wrong, then what to do. `mixedContent` is a browser's alone. Where one is a
 * screen's heading, its first sentence is the heading and the rest the line under it (`saidApart`).
 */
export function saidOf(fault: Fault): string {
  switch (fault) {
    case "unreachable":
      return "No answer. Check that Pill is open on your other device.";
    case "invalid":
      return "That isn't a pairing link.";
    case "badLink":
      return "Part of the link is missing. Copy it again.";
    case "missing":
    case "wrong":
      return "No Pill at this address.";
    case "notPaired":
      return "Found it. Now paste the pairing link from that device.";
    case "unpaired":
      return "This link was used or has expired. Copy a new one.";
    case "elsewhere":
      return "This link is for a different device. Copy a new one.";
    case "denied":
      return "Denied on your other device.";
    case "late":
      return "Not approved in time. Copy a new link.";
    case "throttled":
      return "Too many tries. Wait a minute.";
    case "nearOnly":
      return "This link only works on the computer it came from. There, choose pill.link, then copy the new link.";
    case "ownLink":
      return `This link is from ${thisWord()}. Copy one from your other device.`;
    case "notSaved":
      return `Couldn't save the sign-in on ${thisWord()}. Your other device approved it, so no new link is needed.`;
    case "notLeft":
      return "Couldn't sign this browser out. It is still signed in to Pill on this computer.";
    case "mixedContent":
      return "Your browser blocks plain http from this https page. Open the http address directly, use its https address, or use the Pill app.";
  }
}

/** A fault as a heading (its first sentence, with no full stop) and the line under it, if there is more to say. */
export function saidApart(fault: Fault): { head: string; rest: string } {
  const all = saidOf(fault);
  const end = all.indexOf(". ");
  return end < 0 ? { head: all.replace(/\.$/, ""), rest: "" } : { head: all.slice(0, end), rest: all.slice(end + 2) };
}

/** Whether what was pasted is done with once it failed so: spent, or never going to work. Else it stays to be tried again. */
export const linkSpent = (fault: Fault): boolean => fault === "notPaired" || fault === "unpaired" || fault === "elsewhere" || fault === "denied" || fault === "late" || fault === "nearOnly" || fault === "ownLink";
