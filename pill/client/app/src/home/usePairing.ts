// One pairing at a time, from a link to a device's token: asking about a relay, connecting, waiting for an approval,
// what went wrong, and giving it up. The sign-in page's `Pairing` and the guide's connect screen draw it; neither has a
// way of its own.
//
// Giving up has two halves, both here. The line closes at once (`AbortSignal`), which ends the request at the hub; and
// each try has a number of its own (`oneTry`), so what it still hears after is not acted on, an approval already in
// least of all. A device such an approval made is signed out where it was made (`pairWith`).
//
// The link is a secret: it is held here in memory, for this try and the same one again, and let go of as soon as it is
// spent, given up or done with.

import { createSignal, onCleanup } from "solid-js";
import type { Accessor } from "solid-js";
import { ask, linkSpent, pairWith, relayAsk } from "./pair";
import type { Config, Fault, Link } from "./pair";
import type { RelayAsk } from "./relayLink";
import { REVIEW } from "../kit/pieces";

/**
 * A component's tries at a hub, one at a time: `begin` gives up the one before it, `abandon` the one under way, and the
 * component going does too. A try given up is aborted, which closes its line and its fetch, and is `over`: what it
 * still hears is not acted on, even an answer that was already in when it was given up.
 */
export function oneTry(): { begin: () => { signal: AbortSignal; over: () => boolean }; abandon: () => void } {
  let attempt = 0;
  let current: AbortController | null = null;
  const abandon = () => {
    attempt++;
    const was = current;
    current = null;
    was?.abort();
  };
  onCleanup(abandon);
  const begin = () => {
    abandon();
    const mine = attempt;
    const { signal } = (current = new AbortController());
    return { signal, over: () => attempt !== mine || signal.aborted };
  };
  return { begin, abandon };
}

/** How long (ms) a question or a button is up before it takes a press: longer than a double tap, shorter than a read. */
export const UNREAD_MS = 500;

export type PairStage =
  | { at: "rest" }
  | { at: "connecting" }
  | { at: "confirm"; relay: RelayAsk }
  /** Until `expiresAt` (ms since 1970; 0 where the hub did not say). */
  | { at: "waiting"; expiresAt: number }
  | { at: "paired" }
  | { at: "fault"; fault: Fault };

export interface Pairs {
  stage: Accessor<PairStage>;
  /** The fault it stands at, or null. */
  fault: Accessor<Fault | null>;
  /** Tries `link`, for the hub at `address`; any other under way is given up. */
  start: (link: Link, address: string) => void;
  /** Asks an address, given in place of a link, what is there: a hub that is, says which link it needs (`notPaired`). */
  look: (address: string) => void;
  /** Paired already, and what comes after it is tried again: no link is used for that. */
  resume: () => void;
  /** The same link again, after a fault that did not spend it: false where there is none to try. */
  again: () => boolean;
  /** The relay asked about is known: pairs through it. */
  confirm: () => void;
  /** Says a fault found before anything was sent, or after the pairing was done. */
  fail: (fault: Fault) => void;
  /**
   * Gives it up and forgets the link: false for the second click of a double one, or a second tap, that landed where
   * the button before it was (a key's press, with no `detail`, is never one of those).
   */
  cancel: (e?: MouseEvent) => boolean;
}

let stood: ((s: PairStage) => void) | null = null;
/** A review build's hand on the screen that is up: any state of it, with nothing asked of anyone. */
export const standPairing = (s: PairStage): void => stood?.(s);

/**
 * `paired`: approved, once for each `start`. `failed`: why it stopped, said in the same step as `fault` is set, so no
 * Cancel comes between the two. `trying`: whether it connects or waits now, said as that changes.
 */
export function usePairing(on: { paired: (got: Config) => void; failed?: (fault: Fault) => void; trying?: (now: boolean) => void }): Pairs {
  const [stage, setStage] = createSignal<PairStage>({ at: "rest" }, { ownedWrite: true });
  if (REVIEW) stood = setStage;
  const { begin, abandon } = oneTry();
  let held: { link: Link; address: string; known: boolean } | null = null;
  let began = 0;
  const stop = (at: PairStage) => {
    if (at.at === "fault" && linkSpent(at.fault)) held = null;
    setStage(at);
    on.trying?.(false);
    if (at.at === "fault") on.failed?.(at.fault);
  };
  const go = async () => {
    const mine = held;
    if (!mine) return;
    const { signal, over } = begin();
    began = performance.now();
    on.trying?.(true);
    setStage({ at: "connecting" });
    if (!mine.known) {
      let asked: RelayAsk | null;
      try {
        asked = await relayAsk(mine.link, mine.address);
      } catch (e) {
        if (over()) return;
        console.warn(`pill.dev: not a pairing link: ${e instanceof Error ? e.message : String(e)}`);
        return stop({ at: "fault", fault: "badLink" });
      }
      if (over()) return;
      if (asked) return stop({ at: "confirm", relay: asked });
    }
    const got = await pairWith(mine.link, mine.address, (expiresAt) => void (over() || setStage({ at: "waiting", expiresAt })), signal);
    if (got === null || over()) return;
    if (typeof got === "string") return stop({ at: "fault", fault: got });
    held = null;
    stop({ at: "paired" });
    on.paired(got);
  };
  onCleanup(() => (held = null));
  return {
    stage,
    fault: () => {
      const s = stage();
      return s.at === "fault" ? s.fault : null;
    },
    start: (link, address) => {
      held = { link, address, known: false };
      void go();
    },
    look: (address) => {
      held = null;
      const { signal, over } = begin();
      began = performance.now();
      on.trying?.(true);
      setStage({ at: "connecting" });
      void ask(address, false, signal).then((got) => {
        if (over()) return;
        if (typeof got === "string") return stop({ at: "fault", fault: got });
        stop({ at: "paired" });
        on.paired(got);
      });
    },
    resume: () => setStage({ at: "paired" }),
    again: () => !!held && (void go(), true),
    confirm: () => {
      if (held) held.known = true;
      void go();
    },
    fail: (fault) => {
      abandon();
      stop({ at: "fault", fault });
    },
    cancel: (e) => {
      if (e && e.detail > 0 && e.timeStamp - began < UNREAD_MS) return false;
      abandon();
      held = null;
      stop({ at: "rest" });
      return true;
    },
  };
}
