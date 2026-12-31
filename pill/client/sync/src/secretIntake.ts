// The `pill.link/secret` form's line to the hub (wiki `security/native-vault-cards-and-secret-forms` 3.3, VC-3). A
// secret intake link is `https://<relay>/secret/<hub_id>#k=<hub key>&t=<token>`; the relay answers its path with a 303
// to this app's `/secret?relay=<origin>&hub=<id>`, and the fragment stays in the browser. Each ask is a line of its
// own, end to end with the hub whose Ed25519 key the link names (`relaySocket`), as a pairing is: one `get_spec` or one
// `submit`, answered `secret_intake_reply`, then closed. It is never a device's line: no hello, no token of a device,
// no feed, no copy.
//
// Nothing is kept. The value goes into one frame, in memory, and out; this module writes to no storage (`disk.ts`,
// `localStorage`, `sessionStorage`, IndexedDB), logs nothing, and gives back only the hub's answer, which holds no value.

import { RELAY_DIAL_MOST, relaySocket } from "./relay.js";
import { hubIdFromKey } from "./pill_link/tunnel.js";
import type { TunnelOptions } from "./relay.js";
import type { CardShareChoice, Json, SecretIntakeKept, SecretIntakeReply, SecretIntakeSpec } from "./frames.js";
import { decode, encode } from "./wire.js";
import type { SecretPayload } from "./vault.js";

/** pill.link: the relay a secret link goes through with no question asked. */
export const SECRET_DEFAULT_RELAY = "https://pill.link";

/** A secret intake link, read: through a relay (its hub's Ed25519 key) or straight to the hub's own address. */
export type SecretLink =
  | { mode: "relay"; relayUrl: string; hubId: string; hubKey: string; token: string }
  | { mode: "direct"; feedUrl: string; hubKey: string; token: string };

/** Why a link is not a secret link, in a word the form shows. */
export class SecretLinkError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "SecretLinkError";
  }
}

/** Why an ask got no answer it could use: `refused`, the hub said no (its words in `message`); else not reached. */
export class SecretIntakeError extends Error {
  constructor(
    message: string,
    readonly refused: boolean,
    /** Set where the link is still good after the refusal (a wrong Vault password): the form again, its tries counted down.
     *  Null does not say it is spent ({@link submitVaultUnlock}). */
    readonly spec: SecretIntakeSpec | null = null,
  ) {
    super(message);
    this.name = "SecretIntakeError";
  }
}

const HUB_ID = /^[a-z2-7]{32}$/;
const RELAY_KEY = /^[A-Za-z0-9_-]{43}$/;
const DIRECT_KEY = /^hpk_[A-Za-z0-9_-]{8,128}$/;
/** An intake token as the hub mints it: `sit_` and 64 lowercase hex digits (256 bits). Never a pairing token. */
export const INTAKE_TOKEN = /^sit_[0-9a-f]{64}$/;

function isLoopback(host: string): boolean {
  const h = host.toLowerCase().replace(/^\[|\]$/g, "");
  return h === "localhost" || h === "::1" || /^127(\.\d{1,3}){3}$/.test(h);
}

/**
 * The link the `/secret` page was opened at: the redirect's `relay` and `hub` (the query) and the fragment's `k` and
 * `t`, each checked. A relay must be https (plain http only on this machine), with no name or password; a hub id 32
 * of `a-z2-7`; a relay key 43 of base64url. With no relay in the query, an `hpk_` key names the hub that served this
 * page (`origin`): its own feed. Throws a {@link SecretLinkError} for anything else, before anything is dialled.
 */
export function secretLinkOf(parts: { relay?: string | null; hub?: string | null; k?: string | null; t?: string | null; origin?: string | null }): SecretLink {
  const k = (parts.k ?? "").trim();
  const t = (parts.t ?? "").trim();
  if (!k || !t) throw new SecretLinkError("Link incomplete");
  if (!INTAKE_TOKEN.test(t)) throw new SecretLinkError("Link malformed");
  const relay = (parts.relay ?? "").trim();
  if (!relay) {
    if (!DIRECT_KEY.test(k)) throw new SecretLinkError("Link incomplete");
    const origin = (parts.origin ?? "").trim();
    let at: URL;
    try {
      at = new URL(origin);
    } catch {
      throw new SecretLinkError("Link malformed");
    }
    if (at.protocol !== "https:" && !(at.protocol === "http:" && isLoopback(at.hostname))) throw new SecretLinkError("Not https");
    return { mode: "direct", feedUrl: `${at.protocol === "https:" ? "wss:" : "ws:"}//${at.host}/`, hubKey: k, token: t };
  }
  const hub = (parts.hub ?? "").trim();
  if (!HUB_ID.test(hub)) throw new SecretLinkError("Hub id malformed");
  if (!RELAY_KEY.test(k)) throw new SecretLinkError("Hub key malformed");
  let url: URL;
  try {
    url = new URL(relay);
  } catch {
    throw new SecretLinkError("Relay malformed");
  }
  if (url.username || url.password) throw new SecretLinkError("Relay malformed");
  if (url.protocol !== "https:" && !(url.protocol === "http:" && isLoopback(url.hostname))) throw new SecretLinkError("Relay not https");
  return { mode: "relay", relayUrl: url.origin, hubId: hub, hubKey: k, token: t };
}

/**
 * The link read (`secretLinkOf`) and its hub bound to its key: through a relay, the hub id the address names must be
 * the one the key gives (`hubIdFromKey`), as a pairing link's is, before anything is shown as where it goes or dialled.
 * Throws a {@link SecretLinkError} for a key that names another hub.
 */
export async function verifiedSecretLink(parts: Parameters<typeof secretLinkOf>[0]): Promise<SecretLink> {
  const link = secretLinkOf(parts);
  if (link.mode !== "relay") return link;
  let id: string;
  try {
    id = await hubIdFromKey(link.hubKey);
  } catch {
    throw new SecretLinkError("Hub key malformed");
  }
  if (id !== link.hubId) throw new SecretLinkError("Key is for another hub");
  return link;
}

/** The relay a link must be confirmed for before it dials: any but pill.link; null for pill.link or a direct link. */
export function secretRelayToConfirm(link: SecretLink): { relay: string; hub: string } | null {
  if (link.mode !== "relay" || link.relayUrl === SECRET_DEFAULT_RELAY) return null;
  return { relay: link.relayUrl, hub: link.hubId };
}

export interface SecretIntakeOptions {
  /** How long to wait for the hub's answer: by default as long as a relay line may take to open, and a little more. */
  within?: number;
  /** The WebSocket to dial with: by default the relay's (a relay link) or the global one (a direct link). */
  socketClass?: typeof WebSocket;
  tunnel?: TunnelOptions;
}

type Ask = { op: "get_spec" } | { op: "submit"; label?: string; payload: SecretPayload | CardShareAnswer | string; deny?: boolean; use_recovery_key?: boolean };

/**
 * One ask on a line of its own: the frame sent once the line is open, the hub's `secret_intake_reply` awaited, the
 * line closed. Resolves with the reply when it says `ok`; rejects with a {@link SecretIntakeError}, `refused` with the
 * hub's words when it says no (a used or expired token, another hub's key, too many forms open at once), not `refused`
 * when it was not reached.
 */
export function secretIntake(link: SecretLink, ask: Ask, opts: SecretIntakeOptions = {}): Promise<SecretIntakeReply> {
  const within = opts.within ?? RELAY_DIAL_MOST + 10_000;
  const Socket = opts.socketClass ?? (link.mode === "relay" ? relaySocket({ relayUrl: link.relayUrl, hubKey: link.hubKey }, { maxMessage: 1024 * 1024, maxQueued: 1024 * 1024, ...opts.tunnel }) : WebSocket);
  const url = link.mode === "relay" ? `${link.relayUrl}/secret/${link.hubId}` : link.feedUrl;
  const base = { t: "secret_intake" as const, token: link.token, hub_key: link.hubKey };
  // Held only until the line opens: the frame is built then, sent, and the ask (the value in it) let go at once, so
  // nothing here keeps it past the send (the caller's own reference is its own to drop).
  let pending: Ask | null = ask;
  // The parameter let go too: a closure here never reaches the value through it.
  ask = undefined as unknown as Ask;
  const frame = () => {
    const a = pending!;
    pending = null;
    return a.op === "get_spec" ? { ...base, op: "get_spec" as const } : { ...base, op: "submit" as const, ...(a.label ? { label: a.label } : {}), payload: a.payload as Json, ...(a.deny ? { deny: true } : {}), ...(a.use_recovery_key ? { use_recovery_key: true } : {}) };
  };
  return new Promise((resolve, reject) => {
    let done = false;
    let socket: WebSocket;
    const end = (fn: () => void) => {
      if (done) return;
      done = true;
      clearTimeout(timer);
      fn();
      try {
        socket.close();
      } catch {
        // closed already
      }
    };
    const unreached = (why: string) => end(() => reject(new SecretIntakeError(why, false)));
    const timer = setTimeout(() => unreached("Hub unreachable"), within);
    try {
      socket = new Socket(url);
    } catch (e) {
      clearTimeout(timer);
      reject(new SecretIntakeError(e instanceof Error ? e.message : String(e), false));
      return;
    }
    socket.binaryType = "arraybuffer";
    socket.onopen = () => {
      if (pending) socket.send(encode(frame()));
    };
    // Messages still being read: a close that comes while the hub's reply is decoded waits for it, so a reply that
    // arrived (a secret kept, its token spent) is never said as a line that closed first.
    let reading: Promise<unknown> = Promise.resolve();
    socket.onmessage = (event) => {
      reading = decode(event.data as ArrayBuffer).then(
        ({ frame: got }) => {
          if (got.t === "secret_intake_reply") {
            if (got.ok) end(() => resolve(got));
            else end(() => reject(new SecretIntakeError(got.error || "Refused", true, got.spec ?? null)));
          } else if (got.t === "bye") end(() => reject(new SecretIntakeError(got.reason || "Refused", true)));
        },
        (err: unknown) => unreached(err instanceof Error ? err.message : String(err)),
      );
    };
    socket.onerror = () => void reading.then(() => unreached("Hub unreachable"));
    socket.onclose = () => void reading.then(() => setTimeout(() => unreached("Line closed"), 50));
  });
}

/** What the link asks for: its title, who asks, the kind and fields to draw. */
export async function getSecretSpec(link: SecretLink, opts: SecretIntakeOptions = {}): Promise<SecretIntakeSpec> {
  const r = await secretIntake(link, { op: "get_spec" }, opts);
  if (!r.spec) throw new SecretIntakeError("No spec", true);
  return r.spec;
}

/** Sends the secret, once: resolves with where it was kept (its name, kind, label and safe metadata). */
export async function submitSecret(link: SecretLink, body: { label?: string; payload: SecretPayload }, opts: SecretIntakeOptions = {}): Promise<SecretIntakeKept> {
  const r = await secretIntake(link, { op: "submit", ...(body.label ? { label: body.label } : {}), payload: body.payload }, opts);
  if (!r.kept) throw new SecretIntakeError("Not kept", true);
  return r.kept;
}

/** What unlocks one item from a link: the Vault password, or the recovery key; or a no, with neither. */
export type VaultUnlockWith = { password: string } | { recovery_key: string } | { deny: true };

/**
 * Answers a `vault_unlock` link: resolves once it is unlocked for its one use, or said no to. A wrong password rejects
 * with a {@link SecretIntakeError} whose `spec` says how many tries are left: the hub closed that line, and the next call
 * opens another with the same token. A refusal with no `spec` is not always a link that is spent; its words say which
 * (`vaultRefusal`, the app's `early.ts`). Not read just then, too many forms open at once, or the frame not there in the
 * time the hub gives a line's first (`unread`): nothing was tried, and the link is as good as it was. Too many tries with
 * links that are good no more (`wait`): that says nothing of this one, which may be tried again. Any other is taken as the
 * link's end.
 */
export async function submitVaultUnlock(link: SecretLink, how: VaultUnlockWith, opts: SecretIntakeOptions = {}): Promise<SecretIntakeKept> {
  const ask: Ask = "deny" in how ? { op: "submit", payload: "", deny: true } : "recovery_key" in how ? { op: "submit", payload: how.recovery_key, use_recovery_key: true } : { op: "submit", payload: how.password };
  const r = await secretIntake(link, ask, opts);
  if (!r.kept) throw new SecretIntakeError("Not unlocked", true);
  return r.kept;
}

/**
 * Sets the Vault password from a `vault_password_setup` link: resolves with the recovery key, which the hub tells this
 * once and never again.
 */
export async function submitVaultPasswordSetup(link: SecretLink, password: string, opts: SecretIntakeOptions = {}): Promise<{ recoveryKey: string }> {
  const r = await secretIntake(link, { op: "submit", payload: password }, opts);
  if (!r.kept?.recovery_key) throw new SecretIntakeError("Not set", true);
  return { recoveryKey: r.kept.recovery_key };
}

/** What a card's share is answered with: its choice, and on a yes the password its link gets, where one was typed. */
export type CardShareAnswer = { choice: CardShareChoice; password?: string };

/**
 * Answers a `card_approve` link: resolves once the hub has the answer (`kept.meta`: the choice, and whether a password
 * was set). One the hub does not take rejects with a {@link SecretIntakeError} whose `spec` says the link is still good.
 * A refusal with none leaves it as it was where the hub could not read the share just then, had too many forms open at
 * once or did not have the frame in time (`unread`), or tells of too many tries (`wait`), as for {@link submitVaultUnlock}.
 * Any other is taken as the link's end: most often the share was answered or withdrawn elsewhere, or the link expired.
 */
export async function submitCardShare(link: SecretLink, answer: CardShareAnswer, opts: SecretIntakeOptions = {}): Promise<SecretIntakeKept> {
  const r = await secretIntake(link, { op: "submit", payload: { choice: answer.choice, ...(answer.password ? { password: answer.password } : {}) } }, opts);
  if (!r.kept) throw new SecretIntakeError("Not answered", true);
  return r.kept;
}
