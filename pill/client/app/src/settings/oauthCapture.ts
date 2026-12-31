// A sign-in's return caught on the member's own machine, so nobody pastes an address (`feat:oauth_loopback_capture`):
// what an account's sign-in (`accountCapture.ts`, Auth.tsx) and an integration's (SetupKinds.tsx) share. Two may catch
// it: this device itself, where its app can listen on a port (`PlatformBridge.oauthCaptureStart`), and the member's
// machines, as the hub says (`oauth_capture`, a poll's `capture`). With neither the address is pasted, as it always was.
//
// Nothing here is kept or logged: not a state, not a return.

import { getPlatform } from "../platform/index";
import type { OauthCaptureEvent, OauthCaptureRequest, OauthCaptureStarted, PlatformBridge, Unlisten } from "../platform";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";

export type CaptureBridge = Pick<PlatformBridge, "oauthCaptureStart" | "oauthCaptureCancel" | "onOauthCapture" | "oauthCaptureOpens">;

/** How this device's own catcher stands. */
export type OwnWord = "starting" | "listening" | "port_in_use" | "unavailable" | "timeout" | "cancelled" | "error" | "caught";

/**
 * What a sign-in's screen draws. `off`: as before there was a catcher. `idle`: its page is to be opened, nothing is
 * asked for. `starting`, `listening`: nothing is asked for meanwhile. `finishing`: its return is here. `paste`: nothing
 * listens, so its address is asked for. `ended`: it is over, and only a new one goes on.
 */
export interface CaptureView {
  phase: "off" | "idle" | "starting" | "listening" | "finishing" | "paste" | "ended";
  /** How it stands, in words; "" where what is drawn already says it. */
  word: string;
}

/** How long a catcher may take to say it listens before the address is asked for; as long as a page being opened is waited on. */
export const STARTING_MOST_MS = 8_000;
/** How long an account's return is listened for with no panel that shows it: one drawn again elsewhere is no panel left. */
export const LEFT_MS = 1_000;
/** How long this device's app may take to answer a port's try or a stop: past it, it catches nothing. */
export const ANSWER_MOST_MS = 3_000;
/** How long a sign-in is waited on before "Not working?" stands beside it. What listens goes on listening. */
export const HELP_AFTER_MS = 60_000;
/** The same once the member is back from the provider's page: a return caught is heard of well within it. */
export const RETURN_HELP_MS = 2_500;
/** The same where only another machine listens: this browser may have landed on a page that never loads. */
export const REMOTE_HELP_AFTER_MS = 12_000;
/** How long another device's finish is followed: a first Google sign-in's own setup waits some 15 s between its tries. */
export const FOLLOW_MOST_MS = 60_000;

/**
 * How a sign-in's return stands, over this device's catcher (`own`) and the hub's word of the member's machines (`hub`).
 * One that listens is enough, so the address is never asked for while either does. `elsewhere`: this device's browser
 * never comes back to another machine's loopback (a phone's), so only a return already caught there counts. `slow`: what
 * was starting took too long. `refused`: the return came and its finish was turned away (why is said apart).
 */
export function captureStands(s: { own?: OwnWord; hub?: string; port?: number; finishing?: boolean; refused?: boolean; slow?: boolean; elsewhere?: boolean }): CaptureView {
  if (s.finishing) return { phase: "finishing", word: t("settingsInline.oauthCapture.signing") };
  if (s.refused) return { phase: "ended", word: "" };
  const hub = s.elsewhere && s.hub !== "caught" ? undefined : s.hub;
  if (s.own === "caught" || hub === "caught") return { phase: "finishing", word: t("settingsInline.oauthCapture.signing") };
  if (s.own === "listening" || hub === "listening") return { phase: "listening", word: t("settingsInline.oauthCapture.waitingSign") };
  if (!s.slow && (s.own === "starting" || hub === "starting")) return { phase: "starting", word: "" };
  // The hub's own time for it is up with the catcher's: its page and its address are both dead.
  if (s.own === "timeout") return { phase: "ended", word: t("settingsInline.oauthCapture.timedOut") };
  // The member closed the page a phone opened: there is no address to paste, only the page to open again.
  if (s.own === "cancelled") return { phase: "idle", word: t("settingsInline.oauthCapture.pageClosed") };
  if (s.own === "port_in_use" || hub === "port_in_use") return { phase: "paste", word: s.port ? t("settingsInline.oauthCapture.portUse", { port: `${s.port}` }) : t("settingsInline.oauthCapture.portUse2") };
  return { phase: "paste", word: "" };
}

/** What stands in its way, for a chip: "" while it works, which the line's own words say. */
export const chipOf = (v: CaptureView): string => (v.phase === "starting" || v.phase === "listening" || v.phase === "finishing" ? "" : v.word);

/** Whether "Not working?" may stand beside it: while it waits, or its page was closed. Not where the link is asked for. */
export const offersHelp = (v: CaptureView): boolean => v.phase === "starting" || v.phase === "listening" || (v.phase === "idle" && !!v.word);

/** This computer by any of the names a browser calls it. */
const THIS_COMPUTER = /^(?:(?:[^.]+\.)*localhost|127(?:\.\d{1,3}){3}|\[?::1\]?)$/i;

/**
 * Whether this is a browser's page served from another machine (a hub on the tailnet, a hosted page). A provider sends its
 * sign-in back to `localhost`, which is then the member's own computer: the page there may never load, though its address
 * has all that is needed. So the paste is offered from the start, beside what goes on listening. Never an app's own window.
 */
export function isRemoteWebOrigin(host: string | undefined = (globalThis.location as Location | undefined)?.hostname): boolean {
  return !!host && !THIS_COMPUTER.test(host) && getPlatform().kind === "web";
}

/** When "Not working?" comes: a clock of one sign-in, which rings once. */
export interface HelpClock {
  /** Its return is listened for: counted from here, unless it is already, or has rung. Rings at once on a page from another machine (`isRemoteWebOrigin`). */
  begin: () => void;
  /**
   * The provider's page was opened: counted anew from here, for `waitMs`, unless it has rung. `anew`: rung or not. From
   * here on the member coming back to Pill is waited on for `RETURN_HELP_MS` alone.
   */
  again: (anew?: boolean, waitMs?: number) => void;
  /** Rings now. */
  now: () => void;
  /** The sign-in is over. */
  stop: () => void;
}

/**
 * The member is most often in another tab, whose page may be held: the time is looked at again as they come back, too.
 * Back from the provider's page with nothing caught, they most likely landed on a page that did not load. A window beside
 * this one takes the focus and hides nothing, so that is leaving as well.
 */
export function helpClock(ring: () => void): HelpClock {
  let due = 0;
  let rung = false;
  let opened = false;
  let away = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let back: ReturnType<typeof setTimeout> | undefined;
  const doc = globalThis.document as Document | undefined;
  const win = globalThis.window as Window | undefined;
  const unwait = () => {
    clearTimeout(back);
    back = undefined;
  };
  const left = () => {
    if (!opened) return;
    away = true;
    unwait();
  };
  const returned = () => {
    if (doc?.hidden) return;
    if (due && Date.now() >= due) return now();
    // A tab shown again is most often focused too: the first of the two counts.
    if (!opened || !away || back) return;
    away = false;
    back = setTimeout(now, RETURN_HELP_MS);
  };
  const seen = () => (doc?.hidden ? left() : returned());
  const rest = () => {
    clearTimeout(timer);
    unwait();
    due = 0;
    doc?.removeEventListener?.("visibilitychange", seen);
    win?.removeEventListener?.("blur", left);
    win?.removeEventListener?.("focus", returned);
  };
  const run = (waitMs: number) => {
    rest();
    due = Date.now() + waitMs;
    timer = setTimeout(now, waitMs);
    doc?.addEventListener?.("visibilitychange", seen);
    if (!opened) return;
    win?.addEventListener?.("blur", left);
    win?.addEventListener?.("focus", returned);
  };
  function now(): void {
    rest();
    if (rung) return;
    rung = true;
    ring();
  }
  return {
    // Only here, where a loopback address is what is listened on: a page opened (`again`) may come back to Pill's own.
    begin: () => void (isRemoteWebOrigin() ? now() : due || rung || run(HELP_AFTER_MS)),
    again: (anew = false, waitMs = HELP_AFTER_MS) => {
      if (anew) rung = false;
      if (rung) return;
      opened = true;
      away = !!doc?.hidden;
      run(waitMs);
    },
    now,
    stop: () => {
      rest();
      rung = opened = away = false;
    },
  };
}

/** The host a return comes back to, as its link starts ("localhost:1455"); "" where that is not known. */
function siteOf(url: string | undefined): string {
  try {
    return url ? new URL(url).host : "";
  } catch {
    return "";
  }
}

const CUT_SHORT = () => t("settingsInline.oauthCapture.linkIncompleteCopyWholeLink");

/**
 * What is plainly wrong with a link pasted for a return to `redirect`; "" where the hub is to say. Every return carries
 * its `state`, and a `code` or an `error`. One cut short of them is never sent: a hub from before keeps an account's paste
 * that it cannot tell for a return ("localhost:1455/auth/callback") as its token.
 */
export function linkMiss(link: string, redirect: string | undefined): string {
  if (!link) return t("settingsInline.oauthCapture.pasteLinkFirst");
  const site = siteOf(redirect);
  const loopback = (host: string) => host.replace(/^localhost(?=:|$)/i, "127.0.0.1");
  if (site && /^https?:\/\//i.test(link) && loopback(siteOf(link)) !== loopback(site)) return t("settingsInline.oauthCapture.thatsDifferentLinkShouldStart", { site });
  return /\bstate=[^&#\s]/.test(link) && /\b(?:code|error)=[^&#\s]/.test(link) ? "" : CUT_SHORT();
}

/**
 * The hub's refusals of a pasted link that leave the sign-in waiting, its page still good to open again: an account's
 * (`oauth.rs` `code_of_from`), and an integration's (`pasted_return`, `checked_return`). An integration's that has ended
 * is said in other words, and is none of these: only starting again mends it.
 */
const LINK_REFUSED: readonly (readonly [RegExp, () => string])[] = [
  [/not from this sign-in \(its state differs\): start|from another sign-in: paste/i, () => t("settingsInline.oauthCapture.linkOtherSignIn")],
  [/carries no sign-in code|^that is not a sign-in code: paste the whole address|^that is not the address this sign-in/i, CUT_SHORT],
  [/^the sign-in was refused \(access_denied\)/i, () => t("settingsInline.oauthCapture.signInNotApproved")],
];

/** Why the hub refused a pasted link, as the member can mend it; "" for any other reason. */
export const linkRefused = (reason: string): string => LINK_REFUSED.find(([said]) => said.test(reason))?.[1]() ?? "";

/** Where a manifest tells the member to carry the address back by hand, as a clause and as a whole sentence; and what was
 *  only said after it, which nobody setting it up asks. */
const CARRIED_CLAUSE = /[;,] (?:if|then)\b[^.;]*\bpaste (?:its|the) address\b[^.;]*/gi;
const CARRIED = /^Pill keeps the tokens for this profile only\.$|\b(?:does not|doesn't) load\b|\bcopy (?:its|that|the) (?:whole |full )?address\b/i;

/**
 * A setup guide's words on a hub that catches returns: the sheet's own button by the name it has there ("Connect …"), and
 * none of what tells the member to carry the address back by hand, which the paste field says where it is still needed.
 * "" where nothing else was said.
 */
export const caughtWords = (text: string, name: string): string =>
  text
    .replace(`Continue to ${name}`, t("settingsInline.sandboxes.connect", { name }))
    .replace(CARRIED_CLAUSE, "")
    .split(/(?<=[.!?])\s+/)
    .filter((sentence) => !CARRIED.test(sentence))
    .join(" ");

/** A guide's steps in those words, a step left with none taken out. */
export const caughtSteps = <T extends { text: string }>(steps: readonly T[], name: string): T[] => steps.map((s) => ({ ...s, text: caughtWords(s.text, name) })).filter((s) => !!s.text);

/** The loopback address a sign-in's browser comes back to, and the `state` it comes with. */
export interface Loopback {
  host: "127.0.0.1" | "localhost";
  port: number;
  path: string;
  state: string;
  /** The address whole, as the provider was given it: what a return is handed to the hub under. */
  redirect: string;
}

/** The least port the hub lets a caller listen on (`OAUTH_REDIRECT_PORT_LEAST`). */
const PORT_LEAST = 1024;

/** Where `authorize` sends the browser back, where that is plain http on this machine; null for any other (a code page, the hub's own address). */
export function loopbackOf(authorize: string | undefined, redirectUri?: string): Loopback | null {
  try {
    const asked = new URL(authorize ?? "").searchParams;
    const redirect = redirectUri ?? asked.get("redirect_uri") ?? "";
    // Exactly one, as every catcher and the hub hold a return to.
    const [state, ...more] = asked.getAll("state");
    const u = new URL(redirect);
    const host = u.hostname;
    const port = Number(u.port || 80);
    if (u.protocol !== "http:" || (host !== "127.0.0.1" && host !== "localhost") || u.username || u.password || u.search || u.hash || !state || more.length || port < PORT_LEAST) return null;
    return { host, port, path: u.pathname, state, redirect };
  } catch {
    return null;
  }
}

/** The return as the hub takes a pasted one. */
export const returnedTo = (at: Loopback, query: string): string => `${at.redirect}?${query}`;

/** Opens a provider's page in the browser, only where it is `https` with no user or password in it, as the phones' apps hold it. */
export function openPage(page: string): boolean {
  try {
    const u = new URL(page);
    if (u.protocol !== "https:" || u.username || u.password) return false;
    window.open(u.href, "_blank", "noopener,noreferrer");
    return true;
  } catch {
    return false;
  }
}

/**
 * Whether the browser opens a page now, with the member's press some way behind (a wait on the hub since). Chrome and
 * Firefox do while the press is fresh, and say whether it is (`userActivation`). WebKit (Safari, and every browser on an
 * iPhone or iPad) opens one only while it handles the press itself, yet calls it fresh for seconds after: never there.
 * Edge and Opera say Chrome too, but where they are WebKit (Edge on an iPad, there as a Mac's). A browser that cannot say
 * is taken to.
 */
export const opensUnpressed = (): boolean => {
  if (typeof navigator === "undefined") return true;
  const ua = navigator.userAgent;
  if (/iP(hone|ad|od)/.test(ua) || (/AppleWebKit\//.test(ua) && !/(Chrome|Chromium|Android)/.test(ua))) return false;
  return !("userActivation" in navigator) || navigator.userActivation.isActive;
};

/** `asked`'s answer, or `instead` where it takes longer than `ms`: an app that never answers never holds a sign-in up. */
function within<T>(asked: Promise<T>, instead: T, ms = ANSWER_MOST_MS): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<T>((r) => (timer = setTimeout(() => r(instead), ms)));
  return Promise.race([asked.catch(() => instead), late]).finally(() => clearTimeout(timer));
}

/** What is waited for while only a port is tried: a word no browser is ever sent back with. */
function noState(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(24));
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

/** Whether a device that opens the page itself has it, or has it on its way: it is never opened in the browser too. */
export const pageIsUp = (word: OwnWord): boolean => word === "listening" || word === "starting" || word === "cancelled";

/** Listens a moment and stops: the port it had, or how it could not (`unanswered`: not said in time). */
async function tryPort(bridge: CaptureBridge, host: OauthCaptureRequest["host"], port: number): Promise<number | "port_in_use" | "unavailable" | "unanswered"> {
  const asked = bridge.oauthCaptureStart({ host, port, path: "/", state: noState(), ttl_ms: 5_000 });
  let waited = true;
  // Answered after it was given up on: let go at once, never left holding the port a machine is then asked to have.
  void asked.then((late) => void (!waited && late.status === "listening" && bridge.oauthCaptureCancel(late.id)), () => undefined);
  const got = await within<OauthCaptureStarted | null>(asked.catch((): OauthCaptureStarted => ({ status: "unavailable" })), null);
  waited = false;
  if (!got) return "unanswered";
  if (got.status !== "listening") return got.status === "port_in_use" ? "port_in_use" : "unavailable";
  await within(bridge.oauthCaptureCancel(got.id), { cancelled: false });
  return got.port;
}

/**
 * The port to start a sign-in for, tried before it is started (its catcher needs the `state` only the start gives):
 * `port` while it is free, so a client registered for it is used again; else, where the provider takes any (`any`), one
 * the device picks. `busy`: it is taken here, and nothing else will do. Null: this device catches nothing. One slow to
 * answer is taken for that, so the member's machines are asked instead; but not where the device opens the page itself (a
 * phone, still binding its browser): no machine catches for it, and its own start is waited on longer and ends this try.
 */
export async function portFor(bridge: CaptureBridge, want: { host: OauthCaptureRequest["host"]; port: number; any?: boolean }): Promise<{ port: number } | { busy: true } | null> {
  const first = await tryPort(bridge, want.host, want.port);
  if (typeof first === "number") return { port: first };
  if (first === "unanswered" && bridge.oauthCaptureOpens === true) return { port: want.port };
  if (first === "unavailable" || first === "unanswered") return null;
  if (!want.any) return { busy: true };
  const other = await tryPort(bridge, want.host, 0);
  return typeof other === "number" ? { port: other } : { busy: true };
}

/** What a phone's app answers a start with that a newer one replaced (`OauthCapture.swift`, `OauthCapture.kt`). */
export const REPLACED = "another sign-in was started";

/** This device's catcher of one sign-in's return, until it ends or is stopped. */
export interface Catcher {
  /** How it started: `listening`, or why it does not; `starting` where a device opening the page is still at it. */
  started: Promise<OwnWord>;
  /** Stops it: its port is free once this resolves. Nothing is said after. */
  stop: () => Promise<void>;
}

/**
 * Listens for `at`'s return: `say` hears each word as it changes, with the query of the one return caught. `page`: the
 * provider's page, which a device that opens it itself does once it listens.
 */
export function catchReturn(bridge: CaptureBridge, at: Loopback, ttlMs: number, say: (word: OwnWord, query?: string) => void, page?: string): Catcher {
  let id = "";
  let over = false;
  let freed: Promise<unknown> = Promise.resolve();
  let unlisten: Unlisten = () => {};
  /** Ends heard before the start's answer named which is this one's. */
  const early: OauthCaptureEvent[] = [];
  const end = (word: OwnWord, query?: string) => {
    if (over) return;
    over = true;
    unlisten();
    say(word, query);
  };
  const hear = (e: OauthCaptureEvent) => {
    if (!id) return void early.push(e);
    if (e.id !== id) return;
    if (e.kind === "caught" && e.query) end("caught", e.query);
    else if (e.kind === "caught") end("error");
    // The desktop opens no page to be closed: there it is another sign-in that took the port.
    else end(e.kind === "cancelled" && bridge.oauthCaptureOpens !== true ? "port_in_use" : e.kind);
  };
  // Heard before it is started: one caught at once is not missed.
  unlisten = bridge.onOauthCapture(hear);
  say("starting");
  const asked = bridge.oauthCaptureStart({ host: at.host, port: at.port, path: at.path, state: at.state, ttl_ms: ttlMs, ...(page && bridge.oauthCaptureOpens === true ? { authorize_url: page } : {}) });
  let answered = false;
  // Answered after it was given up on: stopped, never left listening for nobody.
  void asked.then((got) => void (answered && got.status === "listening" && got.id !== id && bridge.oauthCaptureCancel(got.id)), () => undefined);
  const settle = (got: OauthCaptureStarted): OwnWord => {
    answered = true;
    if (got.status !== "listening") {
      // A phone catches one at a time: a newer sign-in took this one's place, as if its page were closed.
      const word = got.status === "error" && got.detail === REPLACED ? "cancelled" : got.status;
      end(word);
      return word;
    }
    if (over) {
      // Stopped while it was starting.
      freed = bridge.oauthCaptureCancel(got.id);
      return "error";
    }
    id = got.id;
    say("listening");
    for (const e of early.splice(0)) hear(e);
    return "listening";
  };
  // One that opens the page is never given up on: Android binds the browser first, some seconds on a slow phone, and the
  // page may be up by the time it answers. Its caller only stops waiting for it, and opens nothing beside it.
  const opens = !!page && bridge.oauthCaptureOpens === true;
  const started = opens
    ? within(
        asked.catch((): OauthCaptureStarted => ({ status: "unavailable" })).then(settle),
        "starting",
        STARTING_MOST_MS,
      )
    : within(asked, { status: "unavailable" }).then(settle);
  return {
    started,
    stop: async () => {
      if (!over) {
        over = true;
        unlisten();
        if (id) freed = bridge.oauthCaptureCancel(id);
        else await within(started, "starting");
      }
      await within(freed, undefined);
    },
  };
}

/**
 * Whether a refused finish only says another of the member's devices finished it first (each is told `caught`, and one
 * wins), or started it again since. The sign-in's own row says how it stands then, so nothing went wrong here. The hub
 * gives no code for it, only these words (`way_in.rs`), which the tests read there.
 */
export function finishedElsewhere(a: { ok: boolean; reason?: unknown }): boolean {
  return !a.ok && /already with the provider|used already|already done|called off, or started again since/i.test(String(a.reason ?? ""));
}
