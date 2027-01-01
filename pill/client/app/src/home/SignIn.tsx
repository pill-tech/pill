// The sign-in page, drawn when this device holds no hub yet and the address it
// was opened from gives it none. The phone app scans a pairing code first, a
// pasted link one press away; a browser asks for the link or the address, says
// what is wrong with it, and scans a code too where it has a camera
// (`WebQrScanner`). Opened from a pairing link, it pairs instead
// (`Pairing`): the hub holds the request while a signed-in member approves or
// denies it (Settings, Devices), and this screen waits. A link through a relay
// other than pill.link pairs only once confirmed here. A phone's browser at
// app.pill.link is offered the app first (`AppOffer`), and neither page is there
// until it goes on without it. All of it stands in one
// frame (`Frame`): the words, the capsule, and what is done here at the foot, so
// from one state to the next only the words and the capsule's cap move.

import { Show, createSignal, flush, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { isLoopbackHost, withScheme } from "@pill/sync";
import { Ic, LOCKUP } from "../ui";
import { Sweep } from "../kit/Making";
import { PairCapsule } from "./PairCapsule";
import type { CapStage } from "./capPose";
import { QrScanError, getPlatform, isConnectOnly, parsePairingText } from "../platform";
import { LEGAL_LINKS } from "./legal";
import type { QrScanFault } from "../platform";
import type { WebQrScanner } from "./WebQrScanner";
import { ask, deviceName, linkSpent, nearOnly, refusedPairing, saidApart, saidOf } from "./pair";
import type { Config, Fault, Link } from "./pair";
import { pairingLinkIn, shortHub, throughPillLink } from "./relayLink";
import type { RelayAsk } from "./relayLink";
import { UNREAD_MS, oneTry, usePairing } from "./usePairing";
import { isOfferDeclined, storeAppFor } from "./storeApps";
import type { StoreApp } from "./storeApps";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/panels";
import { nameGap } from "../i18n/join";

export * from "./pair";
export { declineOffer } from "./storeApps";

// When a press last took what it was on away (a Cancel, or the offer's Continue in browser). Of the page and not of a
// frame: the pairing screen's goes with it.
let givenUp = -Infinity;
/** Either one pressed: the second tap of a double one is let go of (`Frame`). A key's press, with no `detail`, has none. */
const gaveUp = (press?: MouseEvent) => {
  if (press && press.detail > 0) givenUp = press.timeStamp;
};

/**
 * The frame the sign-in page and the pairing screens share. The lockup stands where the app's own does, so it does not
 * move as this screen signs in, and the links on pill.dev (privacy, terms, support, Discord) are at the foot of each.
 * Whatever comes in the place of a Cancel, or of the offer's Continue, takes no press for `UNREAD_MS` after it: a scan,
 * an address or a link opened by the second tap of a double one was asked for by nobody.
 */
function Frame(props: { phone: boolean; mode: "ink" | "paper"; children: JSX.Element }): JSX.Element {
  let box: HTMLDivElement | undefined;
  onSettled(() => {
    const frame = box!;
    const unread = (e: MouseEvent) => {
      if (e.detail > 0 && e.timeStamp - givenUp < UNREAD_MS) (e.preventDefault(), e.stopPropagation());
    };
    frame.addEventListener("click", unread, true);
    return () => frame.removeEventListener("click", unread, true);
  });
  return (
    <div class="bd">
      <div class={{ scr: true, pd: true, gate: true, si: true, phn: props.phone }} data-mode={props.mode} ref={(el) => (box = el)}>
        <header class="gth">
          <span class="wmk" role="img" aria-label="pill.dev" innerHTML={LOCKUP} />
        </header>
        {props.children}
        <nav class="gft" aria-label="pill.dev">
          {LEGAL_LINKS.map((l) => (
            <a href={l.href} target="_blank" rel="noopener noreferrer">
              {l.short}
            </a>
          ))}
        </nav>
      </div>
    </div>
  );
}

/**
 * The app this page offers before it pairs or signs in, or null: read once, as the page opens. Never over something
 * wrong with the address, nor for a link through a relay other than pill.link, which is asked about first
 * (`RelayConfirm`), nor once this browser went on without it. What the device says is read only as `storeAppFor` asks.
 */
export function offeredApp(opened: { fault: Fault | null; link: Link | null }): StoreApp | null {
  if (opened.fault || (opened.link && !throughPillLink(opened.link)) || isOfferDeclined()) return null;
  return storeAppFor({
    kind: getPlatform().kind,
    origin: location.origin,
    ua: navigator.userAgent,
    get standalone() {
      return (navigator as Navigator & { standalone?: boolean }).standalone === true || matchMedia("(display-mode: standalone)").matches;
    },
    get timeZone() {
      return Intl.DateTimeFormat().resolvedOptions().timeZone;
    },
  });
}

/**
 * Pill's app for this phone, or the browser it is open in. A pairing link is good once, and the hub spends it as a
 * screen asks, so nothing is sent while this is up: the link is still good in the app, once installed. The store opens
 * from this tab, as a new one may be left empty behind it.
 */
export function AppOffer(props: { app: StoreApp; /** Opened from a pairing link. */ link: boolean; phone: boolean; mode: "ink" | "paper"; onBrowser: () => void }): JSX.Element {
  return (
    <Frame phone={props.phone} mode={props.mode}>
      <div class="gc gpr">
        <div class={{ "si-w": true, "si-t": !props.link }}>
          <h1>{t("panels.getApp.title", { device: props.app.device })}</h1>
          <Show when={props.link}>
            <p class="gph">{t("panels.getApp.again")}</p>
          </Show>
        </div>
        <PairCapsule at="open" name={deviceName()} />
        <div class="si-a">
          <a class="btn pri si-b" href={props.app.href}>
            {t("panels.getApp.store", { store: props.app.store })}
          </a>
          {/* What comes in its place (Cancel, Scan QR code) takes no second tap of a double one. */}
          <button type="button" class="btn si-b" onClick={(e) => (gaveUp(e), props.onBrowser())}>
            {t("panels.getApp.browser")}
          </button>
        </div>
      </div>
    </Frame>
  );
}

/**
 * Opened from a pairing link: pairs, then waits while a signed-in member approves this screen. A link through a
 * relay other than pill.link asks first, showing the relay and the hub it names: it pairs only once confirmed, and
 * Cancel drops it (`onCancel`). A hub not reached says so with Retry, which tries the same link again (kept in
 * memory: the address lost it as soon as it was read). A hub that said no hands over to the sign-in page (`onRefused`).
 *
 * Every state has Cancel, and Cancel ends the pairing on both sides: the line closes, so the hub drops the request and
 * the link, and the try is given up here, so an approval already on its way signs nothing in. So does this screen
 * going any other way, as when a newer link takes its place.
 */
export function Pairing(props: {
  link: Link;
  /** The hub's address the link is for: this page's own unless the link was pasted from another. */
  address?: string;
  phone: boolean;
  mode: "ink" | "paper";
  onSignedIn: (c: Config) => void;
  onRefused: (fault: Fault) => void;
  /** Cancel, in any state: the link is dropped, and the sign-in page opens. */
  onCancel: () => void;
  /** Whether it is connecting or waiting for an approval now, said as that changes. */
  onTrying?: (trying: boolean) => void;
}): JSX.Element {
  const address = () => props.address ?? location.origin;
  const p = usePairing({
    paired: (got) => props.onSignedIn(got),
    // Refused by the hub, or by this page before anything was sent (another try here would be refused the same way): the
    // sign-in page, saying why.
    failed: (why) => void ((refusedPairing(why) || why === "mixedContent") && props.onRefused(why)),
    trying: (now) => props.onTrying?.(now),
  });
  const cancel = (e: MouseEvent) => void (p.cancel(e) && (gaveUp(e), props.onCancel()));
  onSettled(() => p.start(props.link, address()));
  const fault = () => p.fault();
  const at = () => p.stage().at;
  const relay = (): RelayAsk | null => {
    const s = p.stage();
    return s.at === "confirm" ? s.relay : null;
  };
  const cap = (): CapStage => (fault() ? "off" : at() === "confirm" ? "open" : at() === "waiting" ? "held" : "near");
  return (
    <Frame phone={props.phone} mode={props.mode}>
      <div class="gc gpr">
        <div class={{ "si-w": true, "si-k": at() !== "confirm" }}>
          <Show
            when={fault()}
            fallback={
              <Show
                when={at() === "confirm"}
                fallback={
                  // Connecting to the hub, then waiting for a signed-in device to approve this one: a hairline sweep
                  // under the words, never a dot. The name is the one the approval shows (Settings, Devices).
                  <div class="gpg" role="status" aria-live="polite">
                    <h1 class="gpw" data-pairing={at() === "waiting" ? "waiting" : "asking"}>
                      {at() === "waiting" ? t("panels.pairing.waiting") : t("panels.pairing.connecting")}
                    </h1>
                    <Show when={at() === "waiting"}>
                      <p class="gph">{t("panels.pairing.approve")}</p>
                      <p class="si-as">
                        {t("panels.pairing.showsAs")} <b>{deviceName()}</b>
                      </p>
                    </Show>
                    <Sweep />
                  </div>
                }
              >
                <h1>{t("panels.relay.check")}</h1>
                <p class="gph" id="rc-d">
                  {t("panels.relay.lead")}
                </p>
              </Show>
            }
          >
            <div role="alert">
              <h1 id="si-e">{saidApart(fault()!).head}</h1>
            </div>
            <Show when={fault() === "unreachable" ? t("panels.pairing.checkBoth") : saidApart(fault()!).rest}>{(rest) => <p class="gph">{rest()}</p>}</Show>
          </Show>
        </div>
        <PairCapsule at={cap()} name={deviceName()} />
        <div class="si-a">
          {/* Not for a link that could never work from here: another is what it takes. */}
          <Show when={fault() && !linkSpent(fault()!)}>
            <button type="button" class="btn pri si-b" onClick={() => p.again()}>
              {t("panels.pairing.retry")}
            </button>
          </Show>
          {/* One button from connecting to a fault, so it keeps its place and the focus a person gave it. Never focused as
              it comes: a stray Enter or Space gives nothing up. */}
          <Show when={at() !== "confirm"}>
            <button type="button" class="btn si-b" onClick={cancel}>
              {t("common.cancel")}
            </button>
          </Show>
          <Show when={relay()}>{(r) => <RelayConfirm relay={r()} onConnect={() => p.confirm()} onCancel={cancel} />}</Show>
        </div>
      </div>
    </Frame>
  );
}

/**
 * A relay's origin in the pieces a line may end between: its scheme, each name of its host, and the last two with the
 * port as one, since whose relay it is is read there (`https://`, `relay.`, `harbour-studio.example:8443`). Joined, they
 * are the origin as it was.
 */
export function relayPieces(origin: string): { scheme: string; host: string[] } {
  const at = origin.indexOf("://");
  const scheme = at < 0 ? "" : origin.slice(0, at + 3);
  const names = origin.slice(scheme.length).split(".");
  return { scheme, host: [...names.slice(0, -2).map((n) => `${n}.`), names.slice(-2).join(".")] };
}

/** Where a pairing link is made, as a path: words, never something to press. Read as one line, "then" for each mark. */
export function PairAt(props: { class?: string }): JSX.Element {
  return (
    <span class={props.class ? `si-at ${props.class}` : "si-at"}>
      <b>{t("common.settings")}</b>
      <Ic i="i-chev" />
      <span class="sr">{t("panels.pairAt.then")}</span>
      <b>{t("panels.pairAt.devices")}</b>
      <Ic i="i-chev" />
      <span class="sr">{t("panels.pairAt.then")}</span>
      <b>{t("panels.pairAt.pair")}</b>
    </span>
  );
}

/**
 * A relay other than pill.link, before it pairs: the relay's canonical origin and the hub its key names, both as
 * written, so a link someone else made is never followed unseen. Focus moves to the question as it opens (the
 * pairing line or a pasted address it replaces may have held it), so a screen reader says it, by the words over the
 * capsule (`rc-d`, Pairing's); never to Connect, so a stray Enter cannot confirm. Nor can a stray tap: on a phone
 * Connect stands where the sign-in page's Continue did, so a press in its first `UNREAD_MS` is let go.
 */
export function RelayConfirm(props: {
  relay: RelayAsk;
  onConnect: () => void;
  onCancel: (e: MouseEvent) => void;
  /** Another screen's buttons (the guide's) in place of these: it is handed what its Connect does. */
  hold?: (connect: (e: MouseEvent) => void) => void;
}): JSX.Element {
  let box: HTMLDivElement | undefined;
  // When it was first drawn; until then nobody has seen it.
  let shown = Infinity;
  onSettled(() => {
    box?.focus();
    const frame = requestAnimationFrame(() => (shown = performance.now()));
    return () => cancelAnimationFrame(frame);
  });
  // By when it was pressed, not when it is heard: a page busy drawing hears a tap late. One let go gives the focus a
  // press brings to Connect back to the question.
  const connect = (e: MouseEvent) => {
    if (e.timeStamp - shown < UNREAD_MS) box?.focus();
    else props.onConnect();
  };
  props.hold?.(connect);
  return (
    <div class="grc" data-relay-confirm="" role="group" aria-labelledby="rc-d" tabindex="-1" ref={(el) => (box = el)}>
      <div class="gkv">
        <div class="gkr">
          <span class="gkk">{t("panels.relay.server")}</span>
          <span class="gkw">
            <code class="grv" id="rc-r" data-relay={props.relay.relay}>
              <span class="grs">{relayPieces(props.relay.relay).scheme}</span>
              {relayPieces(props.relay.relay).host.map((piece) => (
                <>
                  <wbr />
                  {/* one too long for a phone's line starts on its own, and breaks where it must */}
                  <span class={piece.length > 24 ? "grl" : "grh"}>{piece}</span>
                </>
              ))}
            </code>
          </span>
        </div>
        <div class="gkr">
          <span class="gkk">ID</span>
          <span class="gkw">
            <code class="grv" data-hub={props.relay.hub} title={props.relay.hub}>
              {shortHub(props.relay.hub)}
            </code>
          </span>
        </div>
      </div>
      <Show when={!props.hold}>
        <div class="gra">
          <button type="button" class="btn pri si-b" aria-describedby="rc-d rc-r" onClick={connect}>
            {t("panels.relay.connect")}
          </button>
          <button type="button" class="btn si-b" onClick={(e) => props.onCancel(e)}>
            {t("common.cancel")}
          </button>
        </div>
      </Show>
    </div>
  );
}

/**
 * A pairing link typed or pasted as the address: its fragment, and the address it was made for (a relay link whole,
 * the short `/pair/<hub>` one or the address pill.link redirected it to).
 */
export function linkIn(typed: string): { link: Link; at: string } | null {
  // Read as `relayLink.ts` reads it (where it is tested): a secret intake link pasted here is never paired with.
  // Typed without a scheme: plain http for this machine, the local network and a Tailscale address (`withScheme`).
  return pairingLinkIn(typed, location, withScheme);
}

/**
 * A scanned code as a pairing link this screen pairs with: a pill.link or direct pairing link (or `pill://pair`), read
 * the way a pasted one is; null for anything else.
 */
export function scannedLink(text: string | null): { link: Link; at: string } | null {
  if (!text) return null;
  const t = parsePairingText(text);
  return t?.kind === "pair" ? linkIn(t.link) : null;
}

/** What the sign-in page says of a code that is no pairing link, and of a pairing link that can't be used from here: by key. */
export const NOT_A_LINK = "panels.scan.notALink";
export const NEAR_CODE = "panels.scan.near";
/** Why a code is not paired with. */
export type CodeFault = typeof NOT_A_LINK | typeof NEAR_CODE;

/**
 * A scanned code: the pairing link to pair with, or what to say of it. One that only works on the computer it came from,
 * or on its own network, is said here, as a pasted one is, and nothing is sent: a code is another screen's, so this
 * machine's own address in it is never this one's, unless this page came from there too.
 */
export function readCode(text: string | null): { link: Link; at: string } | CodeFault {
  const got = scannedLink(text);
  // A home network's plain address is no link that is ever followed (`scannedLink`), but it is known for what it is.
  const named = got ?? (text ? linkIn(text) : null);
  const near = !named || named.at === location.origin ? null : nearOnly(named.link, named.at);
  if (near === "network" || (near === "here" && (isConnectOnly() || !isLoopbackHost(location.hostname)))) return NEAR_CODE;
  return got ?? NOT_A_LINK;
}

/** What the sign-in page says when the camera can't scan. `web`: in a browser, whose settings and tabs are not the device's. */
export function scanFaultWords(why: QrScanFault, web = !isConnectOnly()): string {
  if (why === "denied") return web ? t("panels.scan.deniedBrowser") : t("panels.scan.deniedDevice", { device: thisDevice() });
  if (why === "unavailable") return t("panels.scan.noCamera");
  // A scan already open, a share sheet of the app's up, or the scanner's present dropped by the system; in a browser,
  // another app or tab has the camera.
  if (why === "busy") return web ? t("panels.scan.busyBrowser") : t("panels.scan.busyDevice");
  return t("panels.scan.failed");
}

/** What the phone app pairs, as its first screen names it. */
function thisDevice(): string {
  const name = deviceName();
  if (name === "Android phone") return t("panels.signIn.androidPhone");
  if (name === "Android tablet") return t("panels.signIn.androidTablet");
  return /^(iPhone|iPad|Android)/.test(name) ? name : t("panels.signIn.device");
}

/**
 * The sign-in page. `fault`: what is wrong with `address`, or null when nothing is: a page served by a host with no
 * hub behind it (`appOnly`) opens with no address and says where a pairing link is made. In the phone app (`scan`) the
 * code is scanned first, and the field comes at a press; a browser shows the field at once, and a scan under it.
 */
export function SignIn(props: { address: string; fault: Fault | null; phone: boolean; mode: "ink" | "paper"; onSignedIn: (c: Config) => void; onLink?: (link: Link, at: string) => void; scan?: boolean }): JSX.Element {
  const [fault, setFault] = createSignal<Fault | null>(props.fault);
  const [busy, setBusy] = createSignal(false);
  // The phone app pairs by its camera first: the pairing code a signed-in screen shows (Settings, Devices).
  const scans = () => props.scan ?? isConnectOnly();
  const [scanWhy, setScanWhy] = createSignal("");
  // Not allowed the camera: another scan is refused the same way, so the link is what is offered first. With none, no
  // scan is offered at all.
  const [camera, setCamera] = createSignal<"" | "denied" | "none">("");
  // The field: always there in a browser, on the phone app once asked for.
  const [asked, setAsked] = createSignal(false);
  const typing = () => !scans() || asked();
  // A browser's camera: on a page it calls secure, and never in the desktop app, whose shell refuses it.
  const webCamera = () => getPlatform().kind === "web" && typeof navigator !== "undefined" && !!navigator.mediaDevices?.getUserMedia;
  /** Under the field: scanning is offered too, unless there is nothing to scan with. */
  const scansToo = () => (scans() || webCamera()) && camera() !== "none";
  // The camera over this page, in a browser: its chunk is fetched by the press that opens it.
  const [scanner, setScanner] = createSignal<{ View: typeof WebQrScanner } | null>(null);
  let scanButton: HTMLButtonElement | undefined;
  let gone = false;
  onCleanup(() => (gone = true));
  /** The camera could not be used: said, so the button never seems to do nothing. With none, the field is the way. */
  const noScan = (why: QrScanFault) => {
    if (why === "unavailable") (setAsked(true), setCamera("none"));
    if (why === "denied") setCamera("denied");
    setFault(null);
    setScanWhy(scanFaultWords(why));
  };
  /** The camera gone from over the page: the focus is back where it was before it (Safari gives a pressed button none). */
  const closeScanner = (press?: MouseEvent) => {
    gaveUp(press);
    setScanner(null);
    flush();
    // With no camera the button is gone too. On a phone the field would bring the keys up over what was said.
    if (scanButton?.isConnected) scanButton.focus();
    else if (!matchMedia("(pointer: coarse)").matches) input?.focus();
  };
  let opening = false;
  const scanHere = async () => {
    if (opening) return;
    opening = true;
    try {
      const { WebQrScanner: View } = await import("./WebQrScanner");
      // An address asked meanwhile, or a pairing link opened: its answer would land on the scan. Or the page left for
      // another tab: no camera comes on behind it.
      if (!gone && !busy() && !document.hidden) setScanner({ View });
    } catch {
      if (!gone && !busy()) noScan("error");
    } finally {
      opening = false;
    }
  };
  /** The codes the camera sees: the first that pairs is taken, else what is wrong with one is said and it looks on. */
  const take = (texts: string[]): (() => void) | string => {
    const read = texts.map(readCode);
    const got = read.find((r) => typeof r !== "string");
    if (got && props.onLink) return () => (setScanner(null), props.onLink!(got.link, got.at));
    return t(read.includes(NEAR_CODE) ? NEAR_CODE : NOT_A_LINK);
  };
  const scan = async () => {
    // What was said of the last try, or of an address, is not said of this one.
    setScanWhy("");
    setFault(null);
    setCamera("");
    if (!scans()) return scanHere();
    let text: string | null;
    try {
      text = await getPlatform().scanQr();
    } catch (e) {
      return noScan(e instanceof QrScanError ? e.reason : "error");
    }
    // Cancelled: nothing to say.
    if (text === null) return;
    const got = readCode(text);
    if (typeof got === "string" || !props.onLink) return void setScanWhy(t(typeof got === "string" ? got : NOT_A_LINK));
    props.onLink(got.link, got.at);
  };
  let input: HTMLInputElement | undefined;
  /** From the code to the field: what was said of the one is not said of the other. */
  const type = () => {
    setScanWhy("");
    setFault(null);
    setAsked(true);
    // In the same press, or iOS keeps its keyboard down.
    flush();
    input?.focus();
  };
  // What was typed, kept as this page draws again: a fault said under it once emptied the field, and "Try again" then had
  // nothing to try. Null until something is: the page's own address, which may still be on its way.
  const [typed, setTyped] = createSignal<string | null>(null);
  // Where a pairing link is made: for a screen the hub serves unpaired, and always on a page with no hub behind it
  // (no address of its own), whatever went wrong there: a new pairing link is what it needs.
  // Never under a plain tailnet address this page refused: what it needs is the tailnet's https name, said above.
  const hint = () => fault() !== "mixedContent" && (fault() === "notPaired" || !props.address);
  // What was wrong is not said of the try under way: said again after it, it is heard again.
  const said = () => (busy() ? null : fault());
  // The address being asked, given up once a pairing link takes over or this page goes: its answer signs nothing in.
  const { begin, abandon } = oneTry();
  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    if (busy()) return;
    // What the camera said is not said of an address.
    setScanWhy("");
    // A pairing link, pasted: this screen pairs with it.
    const pasted = linkIn(input?.value.trim() ?? "");
    if (pasted && props.onLink) {
      // One that could not reach from here is said under it, and nothing is sent.
      const near = pasted.at === location.origin ? null : nearOnly(pasted.link, pasted.at);
      if (near === "network" || (near === "here" && isConnectOnly())) {
        // It will not work from here however often it is tried: the field is ready for the next one.
        setTyped("");
        return void setFault("nearOnly");
      }
      abandon();
      return props.onLink(pasted.link, pasted.at);
    }
    const { signal, over } = begin();
    setBusy(true);
    const got = await ask(input?.value.trim() || props.address, false, signal);
    if (over()) return;
    setBusy(false);
    if (typeof got === "string") setFault(got);
    else props.onSignedIn(got);
  };
  return (
    <Frame phone={props.phone} mode={props.mode}>
      <form class="gc" onSubmit={submit}>
        <div class={{ "si-w": true, "si-t": !scans() && !hint() }}>
          <h1>{scans() ? t("panels.signIn.pairThis", { device: thisDevice() }) : t("common.signIn")}</h1>
          <Show
            when={scans()}
            fallback={
              <Show when={hint()}>
                <p class="gph si-mk" id="si-h">
                  {t("panels.signIn.makeIn")}
                  <b>{t("panels.signIn.makeAt")}</b>
                  {nameGap(t("panels.signIn.makeAt"), t("panels.signIn.makeOn"))}
                  <span>{t("panels.signIn.makeOn")}</span>
                </p>
              </Show>
            }
          >
            <p class="gph" id="si-h">
              {t("panels.scan.openAt")}
              <PairAt />
            </p>
          </Show>
        </div>
        <PairCapsule at={busy() ? "near" : "open"} name={deviceName()} />
        <div class="si-a">
          <Show when={scanWhy()}>
            <p class="si-n" role="status">
              <Ic i="i-fault" />
              <span>{scanWhy()}</span>
            </p>
          </Show>
          <Show
            when={typing()}
            fallback={
              <>
                <Show when={fault()}>
                  <p class="si-n" role="status">
                    <Ic i="i-fault" />
                    <span id="si-e">{saidOf(fault()!)}</span>
                  </p>
                </Show>
                <button type="button" class={{ btn: true, "si-b": true, pri: camera() !== "denied" }} aria-describedby="si-h" onClick={() => void scan()}>
                  <Ic i="i-qr" />
                  {t("panels.scan.code")}
                </button>
                <button type="button" class={{ btn: true, "si-b": true, pri: camera() === "denied" }} onClick={() => type()}>
                  {t("panels.signIn.useLink")}
                </button>
              </>
            }
          >
            <label class="si-l" for="si-i">
              {t("panels.signIn.field")}
            </label>
            <div class="fld si-f">
              <input
                ref={(el) => (input = el)}
                id="si-i"
                type="text"
                inputmode="url"
                enterkeyhint="go"
                value={typed() ?? props.address}
                autocomplete="url"
                autocapitalize="off"
                autocorrect="off"
                spellcheck="false"
                placeholder="https://pill.link/…"
                aria-invalid={said() ? "true" : undefined}
                aria-describedby={said() && hint() ? "si-e si-h" : said() ? "si-e" : hint() ? "si-h" : undefined}
                onInput={(e) => {
                  setTyped(e.currentTarget.value);
                  setFault(null);
                  setScanWhy("");
                }}
              />
            </div>
            {/* One line for how it goes: a hairline sweep while the address is asked, then what was wrong. Its room is kept
                while there is neither, so nothing moves. */}
            <div class="si-s">
              <Show when={busy()}>
                <Sweep class="gst" />
              </Show>
              <Show when={said()}>
                <span class="frf" id="si-e" role="status">
                  {saidOf(said()!)}
                </span>
              </Show>
            </div>
            <button type="submit" class="btn pri si-b" disabled={busy()} aria-busy={busy() ? "true" : undefined}>
              {busy() ? t("panels.pairing.connecting") : fault() === "unreachable" ? t("common.tryAgain") : t("common.continue")}
            </button>
            <Show when={scansToo()}>
              {/* It scans, as on the page before, and a scan given up comes back to the field with what was typed. Not
                  while an address is asked: its answer would land on the scan. */}
              <button type="button" class="btn si-b" ref={(el) => (scanButton = el)} disabled={busy()} onClick={() => void scan()}>
                <Ic i="i-qr" />
                {t("panels.scan.code")}
              </button>
            </Show>
          </Show>
        </div>
      </form>
      <Show when={scanner()} keyed>
        {({ View }) => (
          <View
            take={take}
            onFault={(why) => {
              noScan(why);
              closeScanner();
            }}
            onClose={closeScanner}
          />
        )}
      </Show>
    </Frame>
  );
}
