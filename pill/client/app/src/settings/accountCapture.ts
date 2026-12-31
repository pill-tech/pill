// An account's sign-in whose return is caught (`oauthCapture.ts`), and what the hub says of every sign-in's catchers
// (`oauth_capture`). Kept by account for as long as the page lives, not by the panel that draws it: a return caught by
// one of the member's machines is finished here whichever screen is open. This device's own catcher lasts only while a
// panel shows its sign-in (`holdAccount`): the panel gone, its port is let go, and it listens again if the panel is back.
//
// What is kept is of one sign-in, never of the account's name alone: a new link (its `state`), started here or on another
// device, lets go of all of it (`heardLink`). The hub's word is of one line (`lineOpened`), and all of it of one hub.
//
// All of it waits for the hub's `feat:oauth_loopback_capture`: without it nothing is asked, heard or drawn.

import { createSignal } from "solid-js";
import type { OauthCaptureSaid } from "@pill/sync";
import { hasFeature } from "../features";
import { isAppleTouch } from "../files/download";
import { getPlatform, isConnectOnly } from "../platform";
import { onHubSwitch } from "../shell/hubSwitch";
import { plainWords } from "../shell/refusals";
import { send } from "../sync";
import { ANSWER_MOST_MS, FOLLOW_MOST_MS, LEFT_MS, REMOTE_HELP_AFTER_MS, STARTING_MOST_MS, captureStands, catchReturn, finishedElsewhere, helpClock, isRemoteWebOrigin, loopbackOf, offersHelp, pageIsUp, portFor, returnedTo } from "./oauthCapture";
import type { CaptureView, Catcher, HelpClock, Loopback, OwnWord } from "./oauthCapture";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";

/** Whether the hub offers it: every other part of this asks first. */
export const captureOffered = (): boolean => hasFeature("oauth_loopback_capture") === true;

/** Whether this device's browser never comes back to another machine's loopback: a phone or a tablet, in the app or not. */
export function browsesElsewhere(): boolean {
  const nav = globalThis.navigator as Navigator | undefined;
  return isConnectOnly(getPlatform().kind) || isAppleTouch(nav) || /Android/i.test(nav?.userAgent ?? "");
}

/**
 * Where each provider's own sign-in comes back to (`pill/providers/<id>.json`), by its id: the port this device tries
 * before it starts one. `any`: its client takes any loopback port. One not here is listened for once its page is known.
 */
export const PROVIDER_PORTS: Readonly<Record<string, { host: "127.0.0.1" | "localhost"; port: number; any?: boolean }>> = {
  codex: { host: "localhost", port: 1455 },
  "google-antigravity": { host: "127.0.0.1", port: 51121, any: true },
};

/** What is known of one account's sign-in under way. */
interface Said {
  /** Which one: its link's `state`, or the link itself where it comes back to no port here. */
  of?: string;
  /** Being started: its page is not to be opened yet. */
  asking?: boolean;
  own?: OwnWord;
  hub?: string;
  port?: number;
  slow?: boolean;
  /** Waited on for long enough to offer help, or its page was closed. */
  late?: boolean;
  finishing?: boolean;
  refused?: boolean;
  why?: string;
}
const [said, setSaid] = createSignal<Readonly<Record<string, Said>>>({}, { ownedWrite: true });
const put = (account: string, more: Said) => void setSaid((was) => ({ ...was, [account]: { ...was[account], ...more } }));

/** When each account's sign-in is waited on for long: kept here, so a panel drawn again finds it as it was. */
const helps = new Map<string, HelpClock>();
function clockOf(account: string): HelpClock {
  const clock = helps.get(account) ?? helpClock(() => put(account, { late: true }));
  helps.set(account, clock);
  return clock;
}

const drop = (account: string) => {
  helps.get(account)?.stop();
  helps.delete(account);
  setSaid((was) => {
    const { [account]: _gone, ...rest } = was;
    return rest;
  });
};

/** This device's catcher of an account's return, and what to listen for again when its panel is back. */
interface Own {
  at: Loopback;
  until: number;
  catcher?: Catcher;
}
const owns = new Map<string, Own>();
/** The panels that show an account's sign-in now. */
const held = new Map<string, number>();
/** The catchers stopped last: their ports are free once these are done. */
const freeing = new Map<string, Promise<void>>();
/** Each account's sign-ins started here, counted: an answer to an earlier one says nothing of a later. */
const tries = new Map<string, number>();
/** One more each time the hub is switched. */
let hub = 0;
/** The sign-in under way for an account, as one word: an answer to an earlier one, or of another hub, finds another. */
const nowOf = (account: string): string => `${hub}:${tries.get(account) ?? 0}`;
/** The finishes on their way, each account's by the sign-in it is of. */
const finishing = new Map<string, string>();
const finishes = (account: string): boolean => finishing.get(account) === nowOf(account);
const timers = new Map<string, ReturnType<typeof setTimeout>>();

function later(key: string, ms: number, then: () => void): void {
  clearTimeout(timers.get(key));
  timers.set(
    key,
    setTimeout(() => (timers.delete(key), then()), ms),
  );
}
function never(key: string): void {
  clearTimeout(timers.get(key));
  timers.delete(key);
}

/** Starting for too long is said as not listening; one that listens after all is heard as ever. */
const boundStarting = (account: string, ms = STARTING_MOST_MS) => later(`slow:${account}`, ms, () => put(account, { slow: true }));

/** Whether this device opens a provider's page itself, over the app: it catches one return at a time, from that press on. */
const opensPages = (): boolean => getPlatform().oauthCaptureOpens === true;

function letGo(account: string): void {
  const own = owns.get(account);
  if (!own?.catcher) return;
  freeing.set(account, own.catcher.stop());
  own.catcher = undefined;
  // A phone's app listens again only as its page is pressed: until then it is not said to.
  if (opensPages()) put(account, { own: undefined });
}

/** Lets go now of what is held a moment longer for a panel just left: a sign-in started since may want its port. */
function letGoLeft(): Promise<unknown> {
  const left = [...owns.keys()].filter((account) => timers.has(`left:${account}`));
  for (const account of left) (never(`left:${account}`), letGo(account));
  return Promise.all(left.map((account) => freeing.get(account)));
}

/** Forgets an account's sign-in: started again, called off, or its account removed. Its port is free once this resolves. */
export async function forgetCapture(account: string): Promise<void> {
  tries.set(account, (tries.get(account) ?? 0) + 1);
  letGo(account);
  owns.delete(account);
  never(`slow:${account}`);
  never(`follow:${account}`);
  never(`left:${account}`);
  drop(account);
  await freeing.get(account);
}

/** What tells one sign-in from another: the `state` its provider was given. */
const signInOf = (link: string): string => loopbackOf(link)?.state ?? link;

/**
 * The hub sent a sign-in's page (`sign_in_link`), started on any of the member's devices. Of a new sign-in: the last one's
 * catcher would refuse its return, and what was kept of that one is untrue of this. Listened for here again where this
 * device listened for the last, once a panel shows it.
 */
export function heardLink(account: string, link: string): void {
  if (!captureOffered()) return;
  const of = signInOf(link);
  const was = said()[account];
  if (was?.asking) return put(account, { of });
  if (was?.of === of || owns.get(account)?.at.state === of) return;
  const listened = owns.has(account);
  const freed = forgetCapture(account);
  put(account, { of });
  const at = loopbackOf(link);
  if (!listened || !at || opensPages()) return;
  owns.set(account, { at, until: Date.now() + ttlOf(undefined) });
  void freed.then(() => listenAgain(account));
}

/**
 * Listens for what is still waited for, where a panel shows it and nothing here does yet. An account just left is let go
 * first: the desktop gives a port to whoever asks last, which would end that one's sign-in as if its port were taken.
 */
async function listenAgain(account: string): Promise<void> {
  if (!owns.has(account)) return;
  await letGoLeft();
  const own = owns.get(account);
  if (own && !own.catcher && own.until > Date.now() && held.get(account) && captureOffered() && !opensPages()) void listen(account, own);
}

function listen(account: string, own: Own, page?: string): Promise<OwnWord> {
  const catcher = catchReturn(getPlatform(), own.at, Math.max(5_000, own.until - Date.now()), (word, query) => {
    if (owns.get(account) !== own) return;
    // Ended by itself: nothing to listen for again.
    if (word !== "starting" && word !== "listening") owns.delete(account);
    put(account, { own: word, port: own.at.port });
    if (word === "listening") clockOf(account).begin();
    // Its page closed under it: there is nothing to wait a minute for.
    if (word === "cancelled") clockOf(account).now();
    if (query) void finishAccount(account, returnedTo(own.at, query));
  }, page);
  own.catcher = catcher;
  // Started afresh, however long the one before it took.
  put(account, { slow: false });
  boundStarting(account);
  return catcher.started;
}

/** What starting a sign-in answered: its page and when it lapses, or why it did not start. */
export interface StartedSignIn {
  why: string;
  link?: string;
  lapsesAt?: number;
}

/** The hub's clock is not this device's: a lapse that makes no sense of a sign-in just started is read as ten minutes. */
const ttlOf = (lapsesAt: number | undefined): number => {
  const left = Number(lapsesAt ?? 0) - Date.now();
  return left >= 60_000 && left <= 15 * 60_000 ? left : 10 * 60_000;
};

/**
 * Starts an account's sign-in (`start`, given the port this device listens on, if any, and whether it is still the one
 * under way) and catches its return here where it can. The port is tried first, so a page is never opened for one that is
 * taken: then the start names none, and the member's other machines are asked instead. Taken in the moment between, it is
 * started once more that way. A phone's app tries and holds nothing before its page is pressed (`openCaught`): it catches
 * one at a time, and a try would end the one another sign-in waits on. One not started after one that is over leaves it
 * over: the link the panel still holds is that one's, which nothing listens for and the hub takes no more.
 */
export async function startCaught(account: string, provider: string | undefined, start: (port: number | undefined, still: () => boolean) => Promise<StartedSignIn>): Promise<string> {
  if (!captureOffered()) return (await start(undefined, () => true)).why;
  const wasOver = captureStands({ ...said()[account], elsewhere: browsesElsewhere() }).phase === "ended";
  const freed = forgetCapture(account);
  // Counted as it is called, so of two starts at once only the later is this account's.
  const mine = nowOf(account);
  const over = () => nowOf(account) !== mine;
  const still = () => !over();
  put(account, { asking: true });
  try {
    await freed;
    await letGoLeft();
    if (over()) return "";
    const want = provider !== undefined && Object.hasOwn(PROVIDER_PORTS, provider) ? PROVIDER_PORTS[provider] : undefined;
    const found = want ? (opensPages() ? { port: want.port } : await portFor(getPlatform(), want)) : undefined;
    if (over()) return "";
    const port = found && "port" in found ? found.port : undefined;
    if (found && "busy" in found) put(account, { own: "port_in_use", port: want!.port });
    const got = await start(port, still);
    if (over()) return "";
    if (got.why) {
      if (wasOver) put(account, { own: undefined, refused: true });
      return got.why;
    }
    if (got.link) put(account, { of: signInOf(got.link) });
    const at = loopbackOf(got.link);
    // Nothing comes back here, nothing here can listen for it (the hub's word, or the paste), or its page is to be pressed.
    if (!at || found === null || (found && "busy" in found) || opensPages()) return "";
    const own: Own = { at, until: Date.now() + ttlOf(got.lapsesAt) };
    owns.set(account, own);
    const word = await listen(account, own);
    if (over()) return "";
    if (word === "port_in_use" && port !== undefined) {
      const again = await start(undefined, still);
      if (over()) return "";
      if (again.link) put(account, { of: signInOf(again.link) });
      return again.why;
    }
    // No panel came for it (the member moved on as it started): its port is let go.
    later(`held:${account}`, STARTING_MOST_MS, () => !held.get(account) && letGo(account));
    return "";
  } finally {
    if (!over()) put(account, { asking: false });
  }
}

/** Whether only a machine of the member's listens, which this browser may not be on: its loopback is then another's. */
const onlyMachine = (s: Said | undefined): boolean => !s?.own && s?.hub === "listening" && !browsesElsewhere();

/** The member opened an account's page: help is offered a while from here, sooner where only a machine listens. */
export function pageOpened(account: string): void {
  if (!captureOffered()) return;
  if (onlyMachine(said()[account])) clockOf(account).again(false, REMOTE_HELP_AFTER_MS);
  else clockOf(account).again();
}

/** Whether an account's page is opened by the device, over the app (`openCaught`), rather than by a link. */
export const opensHere = (link: string): boolean => captureOffered() && opensPages() && !!loopbackOf(link);

/** Opens an account's page over the app, its return listened for afresh. False where it can't: the link is opened. */
export async function openCaught(account: string, link: string): Promise<boolean> {
  // A second press while the first is on its way: one catcher at a time has the port.
  if (opening.has(account)) return true;
  opening.add(account);
  try {
    return await openOnce(account, link);
  } finally {
    opening.delete(account);
  }
}
const opening = new Set<string>();
async function openOnce(account: string, link: string): Promise<boolean> {
  const at = loopbackOf(link);
  if (!at) return false;
  const mine = nowOf(account);
  const until = owns.get(account)?.until ?? Date.now() + ttlOf(undefined);
  letGo(account);
  await freeing.get(account);
  if (nowOf(account) !== mine) return true;
  const own: Own = { at, until };
  owns.set(account, own);
  put(account, { of: at.state, refused: false, why: "" });
  pageOpened(account);
  const word = await listen(account, own, link);
  // Called off, started again elsewhere or its panel left while the page was opening: it is nobody's to open any more.
  return !own.catcher || pageIsUp(word);
}

/**
 * A panel shows this account's sign-in: its return is listened for here until the last one that does is gone, and a
 * moment more (`LEFT_MS`). A list that regroups draws its panel again, and that is not to end what is listened for: a
 * phone's app could not listen again before its page is pressed, and it may be open.
 */
export function holdAccount(account: string): () => void {
  held.set(account, (held.get(account) ?? 0) + 1);
  never(`left:${account}`);
  if (owns.has(account)) void Promise.resolve(freeing.get(account)).then(() => listenAgain(account));
  let gone = false;
  return () => {
    if (gone) return;
    gone = true;
    const left = (held.get(account) ?? 1) - 1;
    if (left > 0) return void held.set(account, left);
    held.delete(account);
    if (owns.get(account)?.catcher) later(`left:${account}`, LEFT_MS, () => letGo(account));
    // Finished and its row moved on, which took the panel away: nothing of it is said of a later sign-in. One still on
    // its way, or followed, is.
    if (said()[account]?.finishing && !finishes(account) && !timers.has(`follow:${account}`)) drop(account);
  };
}

/** Whether something on screen shows this account's sign-in (`holdAccount`): it goes on there. */
export const accountHeld = (account: string): boolean => (held.get(account) ?? 0) > 0;

/** Why a finish was turned away, in the words of the page the member has just left ("Sign-in cancelled", "Sign-in failed"). */
const endedWords = (reason: unknown): string => (/access_denied/i.test(String(reason ?? "")) ? t("settingsInline.accountCapture.signCancelled") : plainWords(reason, t("settingsInline.accountCapture.signFailed")));

/**
 * Finishes an account's sign-in with the return caught: this device's (`returned`), else the one the hub holds. Every
 * device of the member's is told of that one, so another may have finished it first: its row is followed then. It is of
 * the sign-in under way as it was sent: one started since is told nothing of how it ended.
 */
export async function finishAccount(account: string, returned?: string): Promise<void> {
  if (finishes(account)) return;
  const mine = nowOf(account);
  finishing.set(account, mine);
  put(account, { finishing: true, refused: false, why: "" });
  let words = "";
  let elsewhere = false;
  try {
    const a = await send("account.finish_sign_in", { account, ...(returned ? { pasted: returned } : {}) }).answer;
    const reason = (a as { reason?: unknown }).reason;
    elsewhere = finishedElsewhere({ ok: a.ok, reason });
    if (!a.ok && !elsewhere) words = endedWords(reason);
  } catch {
    words = t("settingsInline.settings.couldntReachHubTryAgain");
  } finally {
    if (finishing.get(account) === mine) finishing.delete(account);
  }
  if (nowOf(account) !== mine) return;
  if (words) put(account, { finishing: false, refused: true, why: words });
  else if (elsewhere) followFinish(account);
  // Taken, with no panel to go as its row moves on: nothing of it is left for a later sign-in.
  else if (!held.get(account)) drop(account);
}

/** Another device has this sign-in's return: its row says how it ends. One that never moves on is said to have failed. */
export function followFinish(account: string): void {
  put(account, { finishing: true, refused: false, why: "" });
  later(`follow:${account}`, FOLLOW_MOST_MS, () => (held.get(account) ? put(account, { finishing: false, refused: true, why: t("settingsInline.accountCapture.signFailed") }) : drop(account)));
}

/** How an account's sign-in stands, for its panel: `link` is the page this device holds for it. */
export function accountCapture(account: string, link: string | undefined): CaptureView & { asking: boolean; port?: number; why: string; help: boolean } {
  const none = { word: "", asking: false, why: "", help: false };
  if (!captureOffered()) return { phase: "off", ...none };
  const s = said()[account];
  if (s?.asking) return { phase: "starting", ...none, asking: true };
  // Sent back to a page of the provider's own, with a code to copy (Claude): nothing to catch.
  if (link && !loopbackOf(link)) return { phase: "off", ...none };
  // Started on another device, or before this page loaded, and the hub says nothing of it: no page is open from here.
  if (!link && !s?.hub && !s?.finishing && !s?.refused) return { phase: "idle", ...none };
  // A phone's app listens from the press of its page on: until then there is only that to do.
  if (link && opensPages() && !s?.own && !s?.finishing && !s?.refused && s?.hub !== "caught") return { phase: "idle", ...none };
  const view = captureStands({ ...s, elsewhere: browsesElsewhere() });
  // Waited for since before this page loaded: its wait is not begun again.
  const resumedRemote = !link && onlyMachine(s);
  // Served from another machine, the link may be all that comes back: how to paste it is offered from the start.
  return { ...view, asking: false, port: s?.port ?? loopbackOf(link)?.port, why: s?.why ?? "", help: (!!s?.late || resumedRemote || isRemoteWebOrigin()) && offersHelp(view) };
}

// ------------------------------------------------------------------ the hub's word

/** An integration's flow, as the hub last said it: said before its start is answered, so a few are kept until then. */
const flows = new Map<string, OauthCaptureSaid>();
const FLOWS_MOST = 16;
const flowListeners = new Map<string, Set<(said: OauthCaptureSaid) => void>>();

/** Hears how the catchers of an integration's sign-in stand, what was said already first. Returns what stops it. */
export function onFlowCapture(flow: string, fn: (said: OauthCaptureSaid) => void): () => void {
  const all = flowListeners.get(flow) ?? new Set();
  all.add(fn);
  flowListeners.set(flow, all);
  const last = flows.get(flow);
  if (last) fn(last);
  return () => {
    all.delete(fn);
    if (all.size) return;
    if (flowListeners.get(flow) === all) flowListeners.delete(flow);
    flows.delete(flow);
  };
}

/** What the hub says of a sign-in's catchers (`PillLink.onOauthCapture`). An account's return caught is finished at once. */
export function hearCapture(s: OauthCaptureSaid): void {
  if (!captureOffered()) return;
  if (s.flow_id) {
    flows.delete(s.flow_id);
    flows.set(s.flow_id, s);
    for (const old of flows.keys()) {
      if (flows.size <= FLOWS_MOST) break;
      flows.delete(old);
    }
    for (const fn of flowListeners.get(s.flow_id) ?? []) fn(s);
  }
  if (!s.account) return;
  // Waited for again, after one that ended: another device started a new sign-in.
  const was = said()[s.account];
  if (s.state !== "caught" && (was?.finishing || was?.refused) && !finishes(s.account)) {
    never(`follow:${s.account}`);
    drop(s.account);
  }
  put(s.account, { hub: s.state, slow: false, ...(s.port ? { port: s.port } : {}) });
  if (s.state === "starting") boundStarting(s.account);
  if (s.state === "listening" && !browsesElsewhere()) clockOf(s.account).begin();
  if (s.state === "caught") void finishAccount(s.account);
}

/**
 * The line opened again: what the hub said of a catcher was said on the last one, and a hub started again holds none. Its
 * greeting says at once how those still waited for stand; until then, and a moment at most, they are only starting. Only
 * what kept the paste away is untrue without it: where the address is asked for already, it goes on being, its field as it
 * was, until the hub says one listens.
 */
export function lineOpened(): void {
  flows.clear();
  for (const [account, was] of Object.entries(said())) {
    if (was.hub !== "listening" && (was.hub !== "starting" || was.slow)) continue;
    put(account, { hub: "starting", slow: false });
    boundStarting(account, ANSWER_MOST_MS);
  }
}

// Another hub's accounts may go by the same names: nothing of this one's is kept. The panels shown stay counted.
onHubSwitch(() => {
  hub++;
  for (const account of owns.keys()) letGo(account);
  for (const key of [...timers.keys()]) never(key);
  owns.clear();
  finishing.clear();
  for (const clock of helps.values()) clock.stop();
  helps.clear();
  opening.clear();
  flows.clear();
  flowListeners.clear();
  setSaid({});
});
