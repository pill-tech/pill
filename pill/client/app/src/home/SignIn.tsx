// The sign-in page, drawn when this device holds no hub yet and the address it
// was opened from gives it none. The phone app scans a pairing code first, a
// pasted link one press away; a browser asks for the link or the address, and
// says what is wrong with it. Opened from a pairing link, it pairs instead
// (`Pairing`): the hub holds the request while a signed-in member approves or
// denies it (Settings, Devices), and this screen waits. A link through a relay
// other than pill.link pairs only once confirmed here. All of it stands in one
// frame (`Frame`): the words, the capsule, and what is done here at the foot, so
// from one state to the next only the words and the capsule's cap move.

import { Show, createSignal, flush, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { withScheme } from "@pill/sync";
import { Ic, LOCKUP } from "../ui";
import { Sweep } from "../kit/Making";
import { PairCapsule } from "./PairCapsule";
import type { CapStage } from "./PairCapsule";
import { QrScanError, getPlatform, isConnectOnly, parsePairingText } from "../platform";
import { LEGAL_LINKS } from "./legal";
import type { QrScanFault } from "../platform";
import { ask, deviceName, linkSpent, nearOnly, refusedPairing, saidApart, saidOf } from "./pair";
import type { Config, Fault, Link } from "./pair";
import { pairingLinkIn, shortHub } from "./relayLink";
import type { RelayAsk } from "./relayLink";
import { UNREAD_MS, oneTry, usePairing } from "./usePairing";

export * from "./pair";

/**
 * The frame the sign-in page and the pairing screens share. The lockup stands where the app's own does, so it does not
 * move as this screen signs in, and pill.dev's own pages (privacy, terms, support) are at the foot of each.
 */
function Frame(props: { phone: boolean; mode: "ink" | "paper"; children: JSX.Element }): JSX.Element {
  return (
    <div class="bd">
      <div class={{ scr: true, pd: true, gate: true, si: true, phn: props.phone }} data-mode={props.mode}>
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
  const cancel = (e: MouseEvent) => void (p.cancel(e) && props.onCancel());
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
                      {at() === "waiting" ? "Waiting for approval" : "Connecting"}
                    </h1>
                    <Show when={at() === "waiting"}>
                      <p class="gph">Approve this screen on a signed-in device</p>
                      <p class="si-as">
                        It shows there as <b>{deviceName()}</b>
                      </p>
                    </Show>
                    <Sweep />
                  </div>
                }
              >
                <h1>{CHECK_LINK}</h1>
                <p class="gph" id="rc-d">
                  {CHECK_LEAD}
                </p>
              </Show>
            }
          >
            <div role="alert">
              <h1 id="si-e">{saidApart(fault()!).head}</h1>
            </div>
            <Show when={fault() === "unreachable" ? "Check that Pill is open on your other device and this one is online" : saidApart(fault()!).rest}>{(rest) => <p class="gph">{rest()}</p>}</Show>
          </Show>
        </div>
        <PairCapsule at={cap()} name={deviceName()} />
        <div class="si-a">
          {/* Not for a link that could never work from here: another is what it takes. */}
          <Show when={fault() && !linkSpent(fault()!)}>
            <button type="button" class="btn pri si-b" onClick={() => p.again()}>
              Retry
            </button>
          </Show>
          {/* One button from connecting to a fault, so it keeps its place and the focus a person gave it. Never focused as
              it comes: a stray Enter or Space gives nothing up. */}
          <Show when={at() !== "confirm"}>
            <button type="button" class="btn si-b" onClick={cancel}>
              Cancel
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
      <b>Settings</b>
      <Ic i="i-chev" />
      <span class="sr">, then </span>
      <b>Devices</b>
      <Ic i="i-chev" />
      <span class="sr">, then </span>
      <b>Pair a device</b>
    </span>
  );
}

/** The relay's question, as it is asked wherever a link is paired with. */
export const CHECK_LINK = "Check this link";
export const CHECK_LEAD = "This link goes through a server other than pill.link. Continue only if you know it.";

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
          <span class="gkk">Server</span>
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
            Connect
          </button>
          <button type="button" class="btn si-b" onClick={(e) => props.onCancel(e)}>
            Cancel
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

/** What the sign-in page says when the camera can't scan. */
export function scanFaultWords(why: QrScanFault): string {
  if (why === "denied") return `Pill can't use the camera. Allow it in this ${thisDevice()}'s settings, or use a pairing link.`;
  if (why === "unavailable") return "This device has no camera to scan with. Paste the pairing link instead.";
  // A scan already open, a share sheet of the app's up, or the scanner's present dropped by the system.
  if (why === "busy") return "Couldn't open the camera while something else is open. Close it and try again.";
  return "Couldn't open the camera. Try again, or paste the pairing link.";
}

/** What the phone app pairs, as its first screen names it. */
function thisDevice(): string {
  const name = deviceName();
  return /^(iPhone|iPad|Android)/.test(name) ? name : "device";
}

/**
 * The sign-in page. `fault`: what is wrong with `address`, or null when nothing is: a page served by a host with no
 * hub behind it (`appOnly`) opens with no address and says where a pairing link is made. With a camera (`scan`: the
 * phone app) the code is scanned first, and the field comes at a press; a browser shows the field at once.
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
  const scan = async () => {
    // What was said of the last try, or of an address, is not said of this one.
    setScanWhy("");
    setFault(null);
    setCamera("");
    let text: string | null;
    try {
      text = await getPlatform().scanQr();
    } catch (e) {
      // The camera could not be used: said, so the button never seems to do nothing. With none, the field is the way.
      if (e instanceof QrScanError && e.reason === "unavailable") (setAsked(true), setCamera("none"));
      if (e instanceof QrScanError && e.reason === "denied") setCamera("denied");
      return void setScanWhy(scanFaultWords(e instanceof QrScanError ? e.reason : "error"));
    }
    // Cancelled: nothing to say.
    if (text === null) return;
    const got = scannedLink(text);
    if (!got || !props.onLink) return void setScanWhy("That code isn't a pairing link. Try again.");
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
          <h1>{scans() ? `Pair this ${thisDevice()}` : "Sign in"}</h1>
          <Show
            when={scans()}
            fallback={
              <Show when={hint()}>
                <p class="gph si-mk" id="si-h">
                  Make a pairing link in <b>Settings, Devices</b> <span>on a signed-in screen</span>
                </p>
              </Show>
            }
          >
            <p class="gph" id="si-h">
              On a signed-in device, open <PairAt />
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
                  Scan QR code
                </button>
                <button type="button" class={{ btn: true, "si-b": true, pri: camera() === "denied" }} onClick={() => type()}>
                  Use a pairing link
                </button>
              </>
            }
          >
            <label class="si-l" for="si-i">
              Pairing link or address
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
              {busy() ? "Connecting" : fault() === "unreachable" ? "Try again" : "Continue"}
            </button>
            <Show when={scans() && camera() !== "none"}>
              {/* It scans, as on the page before, and a scan given up comes back to the field with what was typed. Not
                  while an address is asked: its answer would land on the scan. */}
              <button type="button" class="btn si-b" disabled={busy()} onClick={() => void scan()}>
                <Ic i="i-qr" />
                Scan QR code
              </button>
            </Show>
          </Show>
        </div>
      </form>
    </Frame>
  );
}
