// Vendored from https://github.com/pill-tech/pill-link web/src/tunnel.ts at commit 77ad9c1 (see README.md).
// pill.link tunnel client for browsers (and Node 22+): opens an end-to-end
// encrypted stream to a Pill hub through a relay that cannot read it.
//
// The wire format is docs/protocol.md; web/test/vectors.json (made by the
// Rust implementation) pins every byte. X25519, Ed25519, SHA-256 and HKDF
// come from WebCrypto; ChaCha20-Poly1305 from ./chacha20poly1305.ts. Where
// WebCrypto lacks X25519 or Ed25519 (`NotSupportedError`: Chromium before 133
// or 137, as many Android WebViews, Safari before 17, Firefox before 130),
// ./curve25519.ts does them instead.
//
// Version 2 (`PLK2`, pill-link-crypto's crate docs): the hello offers up to
// 512 KiB fragments, the hub answers the size both ends use (what its way to
// the device carries: 256 KiB or 16 KiB through an older relay, and at most
// 256 KiB from an older hub, which clamps the offer), and frames are AES-256-GCM in WebCrypto (hardware
// AES), sealed and opened asynchronously but in order: nonces are taken as
// frames are sent or arrive, and each arriving frame starts opening at once.
// A hub that knows only version 1 refuses the hello (4000 before any reply):
// the tunnel is opened again with a version 1 hello, and that hub gets
// version 1 hellos for the next hour. A hub may also answer a version 2
// hello with a signed version 1 reply, taken as such.
//
// Version 3 (`PLK3`) is version 2 with this side's first messages sealed into
// the hello, to a short-lived key the hub gave it on an earlier stream
// (`TunnelOptions.early`). A hub that no longer has that key does the handshake
// all the same, and is sent them again.
// And a relay known to take it is given the hello in the WebSocket upgrade
// itself (`TunnelOptions.carry`), a round trip sooner.
//
//   const link = await parsePairingLink(location.href);
//   const tunnel = await PillLinkTunnel.connect(link.relay, link.hubKey);
//   tunnel.send(JSON.stringify({ t: "pair", token: link.token, name: "Pixel 9" }));
//   for (let m = await tunnel.recv(); m !== null; m = await tunnel.recv()) { … }

import { open as aeadOpen, seal as aeadSeal } from "./chacha20poly1305.js";
import { ed25519VerifyStrict, isAlgorithmUnsupported, x25519, x25519PublicKey } from "./curve25519.js";

export const MAGIC = new Uint8Array([0x50, 0x4c, 0x4b, 0x31]); // "PLK1"
export const MAGIC_V2 = new Uint8Array([0x50, 0x4c, 0x4b, 0x32]); // "PLK2"
export const MAGIC_V3 = new Uint8Array([0x50, 0x4c, 0x4b, 0x33]); // "PLK3"
/** The most early data a version 3 hello carries, sealed, and the most messages in it. */
export const MAX_EARLY = 4096;
export const MAX_EARLY_MESSAGES = 16;
/** A hub's short-lived key for early messages, and its name (8 bytes), as the hub gave them on a stream it proved itself on. */
export interface EarlyKey {
  id: Uint8Array;
  key: Uint8Array;
}
/** The subprotocol a relay answers when it passed on the hello that came with the upgrade. */
export const CARRIED_PROTOCOL = "pill-link";
export const KIND_FINAL = 0;
export const KIND_MORE = 1;
export const KIND_CLOSE = 2;
export const MAX_FRAGMENT = 16 * 1024;
/** The largest sealed frame: kind, a full fragment and the 16-byte tag. */
export const MAX_SEALED = 1 + MAX_FRAGMENT + 16;
/** The largest fragment version 2 offers (and the hub may agree). */
export const MAX_FRAGMENT_V2 = 512 * 1024;
/** The largest sealed frame of version 2. */
export const MAX_SEALED_V2 = 1 + MAX_FRAGMENT_V2 + 16;
export const DEFAULT_MAX_MESSAGE = 16 * 1024 * 1024;
/** The most received-but-unread bytes a tunnel holds before it fails. */
export const DEFAULT_MAX_QUEUED = 32 * 1024 * 1024;
/** The longest close reason, in UTF-8 bytes (what fits a WebSocket close frame). */
export const MAX_REASON = 123;

const HELLO = 1;
const REPLY = 2;
const REPLY_LEN = 101;
const REPLY_V2_LEN = 105;
const REPLY_V3_LEN = 106;
const encoder = new TextEncoder();
/** Keeps a leading U+FEFF: a close's reason is read back exactly as `sanitizeReason` let it go (the default drops one). */
const decoder = new TextDecoder("utf-8", { ignoreBOM: true });
const strictDecoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

/** Bytes backed by a plain ArrayBuffer, as WebCrypto and WebSocket take them. */
export type Bytes = Uint8Array<ArrayBuffer>;

/** A copy of `bytes` in its own ArrayBuffer. */
export function copy(bytes: Uint8Array): Bytes {
  return new Uint8Array(bytes);
}

/** Why a tunnel failed. `code` is a close code from docs/protocol.md when the relay gave one. */
export class TunnelError extends Error {
  readonly code: number;
  constructor(message: string, code = 0) {
    super(message);
    this.name = "TunnelError";
    this.code = code;
  }
}

/**
 * The hub's handshake reply is not signed by the key this side was given: whoever answered is not that hub.
 * `code` is 4001, "the hub could not prove its key".
 */
export class HubKeyMismatchError extends TunnelError {
  constructor() {
    super("the hub's signature does not match its key", 4001);
    this.name = "HubKeyMismatchError";
  }
}

// ---------------------------------------------------------------- encoding

export function concat(...parts: Uint8Array[]): Bytes {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let at = 0;
  for (const part of parts) {
    out.set(part, at);
    at += part.length;
  }
  return out;
}

export function base64urlEncode(bytes: Uint8Array): string {
  let binary = "";
  for (const b of bytes) binary += String.fromCharCode(b);
  return btoa(binary).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

export function base64urlDecode(text: string): Bytes {
  if (!/^[A-Za-z0-9_-]*$/.test(text) || text.length % 4 === 1) throw new TunnelError("not base64url");
  const binary = atob(text.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((text.length + 3) % 4));
  return Uint8Array.from(binary, (c) => c.charCodeAt(0));
}

function base32Lower(bytes: Uint8Array): string {
  const alphabet = "abcdefghijklmnopqrstuvwxyz234567";
  let out = "";
  let buffer = 0;
  let bits = 0;
  for (const b of bytes) {
    buffer = (buffer << 8) | b;
    bits += 8;
    while (bits >= 5) {
      out += alphabet[(buffer >>> (bits - 5)) & 31];
      bits -= 5;
    }
  }
  if (bits > 0) out += alphabet[(buffer << (5 - bits)) & 31];
  return out;
}

async function sha256(...parts: Uint8Array[]): Promise<Bytes> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", concat(...parts)));
}

// ---------------------------------------------------------------- identity

const P = (1n << 255n) - 19n;
/** The order of the Ed25519 base point. */
const L = (1n << 252n) + 27742317777372353535851937790883648493n;
/** The curve's d: -121665 / 121666 mod p. */
const D = 37095705934669439343138083508754565189542113879843219016388785533085940283555n;
/** An order-8 point's y; the other is P - this. */
const Y_ORDER_8 = 0x7a03ac9277fdc74ec6cc392cfa53202a0f67100d760b3cba4fd84d3d706a17c7n;
/**
 * The y-coordinates of Ed25519's eight small-order points: the identity
 * (y = 1), the order-2 point (y = -1), the two order-4 points (y = 0) and
 * the four order-8 points. With the sign bit, their eight encodings are
 * 01 00…00, ec ff…ff 7f, 00 00…00, 00 00…80, c7 17…03 7a, c7 17…03 fa,
 * 26 e8…fc 05 and 26 e8…fc 85.
 */
const SMALL_ORDER_Y = [1n, P - 1n, 0n, Y_ORDER_8, P - Y_ORDER_8];

function littleEndian(bytes: Uint8Array, maskTop: boolean): bigint {
  let n = 0n;
  for (let i = bytes.length - 1; i >= 0; i--) {
    const b = i === bytes.length - 1 && maskTop ? bytes[i]! & 0x7f : bytes[i]!;
    n = (n << 8n) | BigInt(b);
  }
  return n;
}

function modPow(base: bigint, exponent: bigint, modulus: bigint): bigint {
  let result = 1n;
  let b = base % modulus;
  let e = exponent;
  while (e > 0n) {
    if (e & 1n) result = (result * b) % modulus;
    b = (b * b) % modulus;
    e >>= 1n;
  }
  return result;
}

/**
 * Whether 32 bytes are a usable Ed25519 point encoding: canonical (y below
 * p) and not one of the small-order points (which "verify" signatures they
 * never made under some implementations). Used for a hub's key (as the Rust
 * side's HubKey::from_bytes) and for a signature's R (as ed25519-dalek's
 * verify_strict). WebCrypto does not promise to refuse either.
 */
export function isUsablePoint(bytes: Uint8Array): boolean {
  if (bytes.length !== 32) return false;
  const y = littleEndian(bytes, true);
  return y < P && !SMALL_ORDER_Y.includes(y);
}

/**
 * Whether 32 bytes decode to a point on Ed25519 (some x exists for y), as
 * ed25519-dalek's point decompression: x^2 = (y^2 - 1) / (d y^2 + 1) must
 * be a square mod p.
 */
export function isOnCurve(bytes: Uint8Array): boolean {
  if (bytes.length !== 32) return false;
  const y = littleEndian(bytes, true);
  if (y >= P) return false;
  const y2 = (y * y) % P;
  const u = (y2 - 1n + P) % P;
  const v = (D * y2 + 1n) % P;
  const x2 = (u * modPow(v, P - 2n, P)) % P;
  return x2 === 0n || modPow(x2, (P - 1n) / 2n, P) === 1n;
}

/** Whether a signature's S (32 bytes, little-endian) is a canonical scalar (below L). */
export function isCanonicalScalar(bytes: Uint8Array): boolean {
  return bytes.length === 32 && littleEndian(bytes, false) < L;
}

/**
 * Whether 32 bytes are an Ed25519 key a hub could hold: a usable point
 * (`isUsablePoint`) that is on the curve (`isOnCurve`). Stricter than the
 * Rust side's `HubKey::from_bytes` (dalek's `decompress` and `is_weak`),
 * which takes an on-curve key written with y >= p: this side refuses it.
 * Safe, since a real hub key is always written canonically.
 */
export function isUsableHubKey(bytes: Uint8Array): boolean {
  return isUsablePoint(bytes) && isOnCurve(bytes);
}

/** The 32 bytes of a hub key (43 characters of unpadded base64url). */
export function decodeHubKey(hubKey: string): Bytes {
  if (hubKey.length !== 43) throw new TunnelError("a hub key is 43 characters of base64url");
  const bytes = base64urlDecode(hubKey);
  if (bytes.length !== 32 || base64urlEncode(bytes) !== hubKey) throw new TunnelError("bad hub key");
  if (!isUsablePoint(bytes) || !isOnCurve(bytes)) throw new TunnelError("not a usable hub key");
  return bytes;
}

/** The id a relay routes the hub with `hubKey` by. */
export async function hubIdFromKey(hubKey: string): Promise<string> {
  const digest = await sha256(encoder.encode("pill-link/v1/hub-id"), decodeHubKey(hubKey));
  return base32Lower(digest.subarray(0, 20));
}

export interface PairingLink {
  /** The relay's origin, such as https://pill.link, and any base path. */
  relay: string;
  hubId: string;
  hubKey: string;
  /** Pill's pairing token, for the hub only (sent inside the tunnel). */
  token?: string;
}

/**
 * The canonical origin of an http(s) or ws(s) address, as the Rust side
 * makes it: scheme http or https, host lower-cased, default port dropped,
 * no user info. Anything after the host is ignored.
 */
export function canonicalOrigin(address: string): string {
  const text = address.trim();
  const schemeAt = text.indexOf("://");
  if (schemeAt < 0) throw new TunnelError("no scheme");
  const scheme = text.slice(0, schemeAt).toLowerCase();
  const [name, defaultPort] =
    scheme === "https" || scheme === "wss" ? ["https", 443] : scheme === "http" || scheme === "ws" ? ["http", 80] : ["", 0];
  if (!name) throw new TunnelError("not an http(s) or ws(s) address");
  const rest = text.slice(schemeAt + 3);
  const end = rest.search(/[/?#\\]/);
  const authority = (end < 0 ? rest : rest.slice(0, end)).toLowerCase();
  if (authority.includes("@")) throw new TunnelError("user info is not allowed");
  let host: string;
  let port: string | undefined;
  if (authority.startsWith("[")) {
    const close = authority.indexOf("]");
    const inside = authority.slice(1, close);
    if (close < 0 || !/^[0-9a-f:.]+$/.test(inside)) throw new TunnelError("bad host");
    host = `[${inside}]`;
    const after = authority.slice(close + 1);
    if (after) {
      if (!after.startsWith(":")) throw new TunnelError("bad port");
      port = after.slice(1);
    }
  } else {
    const colon = authority.indexOf(":");
    host = colon < 0 ? authority : authority.slice(0, colon);
    port = colon < 0 ? undefined : authority.slice(colon + 1);
    if (!/^[a-z0-9._-]+$/.test(host)) throw new TunnelError("bad host");
  }
  let suffix = "";
  if (port !== undefined) {
    if (!/^[0-9]{1,5}$/.test(port)) throw new TunnelError("bad port");
    const n = Number(port);
    if (n < 1 || n > 65535) throw new TunnelError("bad port");
    if (n !== defaultPort) suffix = `:${n}`;
  }
  const origin = `${name}://${host}${suffix}`;
  if (origin.length > 255) throw new TunnelError("origin too long");
  return origin;
}

/** Strict percent-decoding: `%` starts two hex digits, `+` is a plus, and the result must be UTF-8. */
function percentDecode(text: string): string {
  const bytes: number[] = [];
  for (let i = 0; i < text.length; i++) {
    if (text[i] === "%") {
      const hex = text.slice(i + 1, i + 3);
      if (!/^[0-9a-fA-F]{2}$/.test(hex)) throw new TunnelError("bad percent-encoding");
      bytes.push(parseInt(hex, 16));
      i += 2;
    } else {
      bytes.push(text.charCodeAt(i));
    }
  }
  try {
    return strictDecoder.decode(new Uint8Array(bytes));
  } catch {
    throw new TunnelError("bad percent-encoding");
  }
}

/**
 * Reads `https://<relay>/pair/<hub_id>#k=<hub_key>&t=<token>`. Refused when
 * the key is missing or belongs to another hub than the path names, before
 * any token is spent.
 *
 * The rules match the Rust `PairingLink::parse` exactly: a plain ASCII
 * http(s) link with no user info, whose path ends in the segments `pair`
 * and the hub id (one trailing `/` allowed); the segments before it
 * (letters, digits, `-._~`) are kept as the relay's base path. The query is
 * ignored. In the fragment, `k` and `t` may each appear once; their values
 * are percent-decoded (`+` stays `+`).
 */
export async function parsePairingLink(href: string): Promise<PairingLink> {
  const text = href.trim();
  if (!/^[\x21-\x7e]+$/.test(text) || text.includes("\\")) throw new TunnelError("not a plain ASCII link");
  const hashAt = text.indexOf("#");
  if (hashAt < 0) throw new TunnelError("no #k= fragment");
  const address = text.slice(0, hashAt);
  const fragment = text.slice(hashAt + 1);
  const schemeAt = address.indexOf("://");
  if (schemeAt < 0) throw new TunnelError("no scheme");
  const scheme = address.slice(0, schemeAt).toLowerCase();
  if (scheme !== "https" && scheme !== "http") throw new TunnelError("not an http(s) link");
  const rest = address.slice(schemeAt + 3);
  const pathAt = rest.search(/[/?]/);
  const host = pathAt < 0 ? rest : rest.slice(0, pathAt);
  let origin: string;
  try {
    origin = canonicalOrigin(`${scheme}://${host}`);
  } catch {
    throw new TunnelError("bad host");
  }
  let path = pathAt < 0 ? "" : rest.slice(pathAt);
  const query = path.indexOf("?");
  if (query >= 0) path = path.slice(0, query);
  if (!path.startsWith("/")) throw new TunnelError("no /pair/<hub_id> path");
  path = path.slice(1);
  if (path.endsWith("/")) path = path.slice(0, -1);
  const segments = path.split("/");
  if (segments.length < 2 || segments[segments.length - 2] !== "pair") throw new TunnelError("no /pair/<hub_id> path");
  const hubId = segments[segments.length - 1]!;
  if (!/^[a-z2-7]{32}$/.test(hubId)) throw new TunnelError("bad hub id");
  const prefix = segments.slice(0, -2);
  if (prefix.some((s) => s === "" || s === "." || s === ".." || !/^[A-Za-z0-9._~-]+$/.test(s))) {
    throw new TunnelError("bad path");
  }
  const relay = prefix.length > 0 ? `${origin}/${prefix.join("/")}` : origin;

  let hubKey: string | undefined;
  let token: string | undefined;
  for (const part of fragment.split("&")) {
    const eq = part.indexOf("=");
    if (eq < 0) continue;
    const name = part.slice(0, eq);
    if (name !== "k" && name !== "t") continue;
    if ((name === "k" ? hubKey : token) !== undefined) throw new TunnelError("k= or t= appears twice");
    const value = percentDecode(part.slice(eq + 1));
    if (name === "k") hubKey = value;
    else token = value;
  }
  if (hubKey === undefined) throw new TunnelError("no k= in the link");
  if ((await hubIdFromKey(hubKey)) !== hubId) throw new TunnelError("the key is for another hub");
  return { relay, hubId, hubKey, token: token || undefined };
}

/** `wss://<relay>/v1/tunnel/<hub_id>`. */
export function tunnelUrl(relay: string, hubId: string): string {
  const base = relay.trim().replace(/\/+$/, "");
  const ws = base.replace(/^https:/i, "wss:").replace(/^http:/i, "ws:");
  if (!/^wss?:\/\/[^/]/i.test(ws)) throw new TunnelError("bad relay address");
  return `${ws}/v1/tunnel/${hubId}`;
}

/**
 * A close reason as the Rust side sends it: control characters dropped,
 * then cut to 123 UTF-8 bytes without splitting a character.
 */
export function sanitizeReason(reason: string): string {
  let out = "";
  let bytes = 0;
  for (const c of reason) {
    const code = c.codePointAt(0) ?? 0;
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) continue;
    const size = encoder.encode(c).length;
    if (bytes + size > MAX_REASON) break;
    out += c;
    bytes += size;
  }
  return out;
}

// ---------------------------------------------------------------- handshake

function nonce(counter: bigint): Uint8Array {
  const out = new Uint8Array(12);
  new DataView(out.buffer).setBigUint64(4, counter);
  return out;
}

const MAX_COUNTER = (1n << 64n) - 1n;

/** What a frame seals: its kind, then its data, in a buffer of its own (the one copy made of what is sent). */
function framed(kind: number, data: Uint8Array): Bytes {
  const out = new Uint8Array(1 + data.length);
  out[0] = kind;
  out.set(data, 1);
  return out;
}

/** What `Opener.open` gives: a frame's kind and data. */
export interface Opened {
  kind: number;
  data: Uint8Array;
}

/**
 * Seals frames in one direction: version 1 with `seal` (ChaCha20-Poly1305, in this task), version 2 (`aes` given)
 * with `sealAsync` only (AES-256-GCM in WebCrypto). `sealAsync` takes the frame's nonce at once, so frames sealed one
 * after another are in that order whenever each is done. Either copies `data` before it returns: it is the caller's again.
 */
export class Sealer {
  private readonly key: Uint8Array;
  private readonly aes: CryptoKey | null;
  /** The most data one frame carries. */
  readonly maxFragment: number;
  private counter = 0n;
  constructor(key: Uint8Array, aes: CryptoKey | null = null, maxFragment: number = MAX_FRAGMENT) {
    this.key = key;
    this.aes = aes;
    this.maxFragment = maxFragment;
  }
  /** Whether frames seal asynchronously (version 2). */
  get async(): boolean {
    return this.aes !== null;
  }
  private next(data: Uint8Array): bigint {
    if (data.length > this.maxFragment) throw new TunnelError("fragment too large");
    if (this.counter === MAX_COUNTER) throw new TunnelError("nonce counter exhausted");
    return this.counter++;
  }
  seal(kind: number, data: Uint8Array): Bytes {
    if (this.aes) throw new TunnelError("a version 2 session seals with sealAsync");
    const counter = this.next(data);
    return aeadSeal(this.key, nonce(counter), framed(kind, data), MAGIC);
  }
  sealAsync(kind: number, data: Uint8Array): Promise<Bytes> {
    if (!this.aes) {
      try {
        return Promise.resolve(this.seal(kind, data));
      } catch (e) {
        return Promise.reject(e);
      }
    }
    let counter: bigint;
    try {
      counter = this.next(data);
    } catch (e) {
      return Promise.reject(e);
    }
    const plaintext = framed(kind, data);
    return crypto.subtle
      .encrypt({ name: "AES-GCM", iv: nonce(counter) as Bytes, additionalData: MAGIC_V2, tagLength: 128 }, this.aes, plaintext)
      .then((sealed) => new Uint8Array(sealed));
  }
}

/**
 * Opens frames in one direction: version 1 with `open`, version 2 with `openAsync` (which takes the frame's nonce at
 * once: call it in the order frames came). The first frame that fails ends it.
 */
export class Opener {
  private readonly key: Uint8Array;
  private readonly aes: CryptoKey | null;
  readonly maxFragment: number;
  private counter = 0n;
  private dead = false;
  constructor(key: Uint8Array, aes: CryptoKey | null = null, maxFragment: number = MAX_FRAGMENT) {
    this.key = key;
    this.aes = aes;
    this.maxFragment = maxFragment;
  }
  get async(): boolean {
    return this.aes !== null;
  }
  private failed(): TunnelError {
    this.dead = true;
    return new TunnelError("frame failed authentication");
  }
  private check(plaintext: Uint8Array | null): Opened {
    if (plaintext === null || plaintext.length === 0 || plaintext[0]! > KIND_CLOSE) throw this.failed();
    return { kind: plaintext[0]!, data: plaintext.subarray(1) };
  }
  open(sealed: Uint8Array): Opened {
    if (this.aes) throw new TunnelError("a version 2 session opens with openAsync");
    if (this.dead) throw new TunnelError("the session is closed");
    const plaintext =
      this.counter === MAX_COUNTER || sealed.length > 1 + this.maxFragment + 16 ? null : aeadOpen(this.key, nonce(this.counter), sealed, MAGIC);
    const opened = this.check(plaintext);
    this.counter++;
    return opened;
  }
  openAsync(sealed: Uint8Array): Promise<Opened> {
    if (!this.aes) {
      try {
        return Promise.resolve(this.open(sealed));
      } catch (e) {
        return Promise.reject(e);
      }
    }
    if (this.dead) return Promise.reject(new TunnelError("the session is closed"));
    if (this.counter === MAX_COUNTER || sealed.length < 17 || sealed.length > 1 + this.maxFragment + 16) return Promise.reject(this.failed());
    const counter = this.counter++;
    return crypto.subtle
      .decrypt({ name: "AES-GCM", iv: nonce(counter) as Bytes, additionalData: MAGIC_V2, tagLength: 128 }, this.aes, sealed as Bytes)
      .then(
        (plain) => this.check(new Uint8Array(plain)),
        () => {
          throw this.failed();
        },
      );
  }
}

export interface Session {
  sealer: Sealer;
  opener: Opener;
  sessionId: Uint8Array;
  /** The handshake's version: 1 (ChaCha20-Poly1305, 16 KiB fragments), or 2 and 3 (AES-256-GCM, `fragment`). */
  version: 1 | 2 | 3;
  /** The most data one frame carries, either way. */
  fragment: number;
  /** The hub read what the hello said early (version 3); if not, it is to be sent again. */
  earlyTaken: boolean;
}

/** Early messages as sealed: each its length (u32) and its bytes. Null when there is none, or too much. */
function packEarly(messages: readonly Uint8Array[]): Bytes | null {
  const size = messages.reduce((n, m) => n + 4 + m.length, 0);
  if (messages.length === 0 || messages.length > MAX_EARLY_MESSAGES || size + 16 > MAX_EARLY) return null;
  return concat(...messages.flatMap((m) => [u32(m.length), m]));
}

const X25519_PKCS8_PREFIX = new Uint8Array([
  0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x6e, 0x04, 0x22, 0x04, 0x20,
]);

async function hkdf(ikm: Bytes, salt: Bytes, info: string, bytes: number): Promise<Bytes> {
  const key = await crypto.subtle.importKey("raw", ikm, "HKDF", false, ["deriveBits"]);
  const bits = await crypto.subtle.deriveBits(
    { name: "HKDF", hash: "SHA-256", salt, info: encoder.encode(info) },
    key,
    bytes * 8,
  );
  return new Uint8Array(bits);
}

/** Big-endian u64. */
function u64(n: number): Bytes {
  const out = new Uint8Array(8);
  new DataView(out.buffer).setBigUint64(0, BigInt(n));
  return out;
}

/** Big-endian u32. */
function u32(n: number): Bytes {
  const out = new Uint8Array(4);
  new DataView(out.buffer).setUint32(0, n >>> 0);
  return out;
}

/** `./curve25519.ts`'s, passed on: what this module's importers have long found here. */
export { isAlgorithmUnsupported };

/** The device's side of the handshake. */
export class Initiator {
  /** The ephemeral X25519 key in WebCrypto; null where WebCrypto lacks X25519 (`secret` holds it instead). */
  private readonly privateKey: CryptoKey | null;
  /** The ephemeral X25519 secret's bytes, where WebCrypto lacks X25519: wiped once `finish()` is done, either way. */
  private secret: Bytes | null;
  private readonly publicKey: Bytes;
  private readonly hubKey: Bytes;
  /** Version 2's offer (the most data per frame this side takes); null: a version 1 hello. */
  private offer: number | null = null;
  /** Version 3's: the whole hello, and the secret shared with the hub's early key (wiped as `secret` is); null: an earlier version. */
  private early: { hello: Bytes; es: Bytes } | null = null;
  /** Set by the first `finish()`: an ephemeral key makes one session, never two. */
  private finished = false;

  private constructor(privateKey: CryptoKey | null, secret: Bytes | null, publicKey: Bytes, hubKey: Bytes) {
    this.privateKey = privateKey;
    this.secret = secret;
    this.publicKey = publicKey;
    this.hubKey = hubKey;
  }

  /**
   * Starts a handshake with the hub whose key the pairing link named: version 1, or version 2 offering fragments of
   * up to `opts.maxFragment` bytes (16 KiB to 512 KiB). With `opts.early`, version 3: `messages` are said in the
   * hello, sealed to `to`, unless they are more than one carries or `to` is no key (`Initiator.version` tells).
   * `opts.now` is this side's clock, which the hub holds them to. `ephemeralSecret` is for test vectors only: never reuse one.
   */
  static async create(hubKey: string, ephemeralSecret?: Uint8Array, opts: { maxFragment?: number; early?: { to: EarlyKey; messages: readonly Uint8Array[] }; now?: number } = {}): Promise<Initiator> {
    const init = await Initiator.make(hubKey, ephemeralSecret);
    if (opts.maxFragment === undefined) return init;
    init.offer = Math.min(MAX_FRAGMENT_V2, Math.max(MAX_FRAGMENT, Math.floor(opts.maxFragment)));
    const packed = opts.early ? packEarly(opts.early.messages) : null;
    if (!packed) return init;
    try {
      await init.sayEarly(opts.early!.to, packed, opts.now ?? Date.now());
    } catch {
      // Nothing is lost but the round trip: the hello goes without them.
    } finally {
      packed.fill(0);
    }
    return init;
  }

  private async sayEarly(to: EarlyKey, packed: Bytes, now: number): Promise<void> {
    if (to.id.length !== 8 || to.key.length !== 32) throw new TunnelError("not an early key");
    const head = concat(MAGIC_V3, new Uint8Array([HELLO]), this.publicKey, u32(this.offer!), u64(now), to.id);
    const es = await this.agree(copy(to.key));
    if (es.every((b) => b === 0)) throw new TunnelError("non-contributory key exchange");
    const salt = await sha256(encoder.encode("pill-link/v3/e2e-early"), this.hubKey, to.key, head);
    const raw = await hkdf(es, salt, "pill-link/v3 early", 32);
    const key = await crypto.subtle.importKey("raw", raw, { name: "AES-GCM" }, false, ["encrypt"]);
    raw.fill(0);
    // A key for this one frame alone, so its nonce is zero.
    const sealed = await crypto.subtle.encrypt({ name: "AES-GCM", iv: new Uint8Array(12), additionalData: head, tagLength: 128 }, key, packed);
    this.early = { hello: concat(head, new Uint8Array(sealed)), es };
  }

  /** The version of the hello this makes. */
  get version(): 1 | 2 | 3 {
    return this.early ? 3 : this.offer !== null ? 2 : 1;
  }

  private static async make(hubKey: string, ephemeralSecret?: Uint8Array): Promise<Initiator> {
    const key = decodeHubKey(hubKey);
    try {
      if (ephemeralSecret) {
        const privateKey = await crypto.subtle.importKey(
          "pkcs8",
          concat(X25519_PKCS8_PREFIX, ephemeralSecret),
          { name: "X25519" },
          true,
          ["deriveBits"],
        );
        const jwk = await crypto.subtle.exportKey("jwk", privateKey);
        return new Initiator(privateKey, null, base64urlDecode(jwk.x ?? ""), key);
      }
      const pair = (await crypto.subtle.generateKey({ name: "X25519" }, false, ["deriveBits"])) as CryptoKeyPair;
      const publicKey = new Uint8Array(await crypto.subtle.exportKey("raw", pair.publicKey));
      return new Initiator(pair.privateKey, null, publicKey, key);
    } catch (e) {
      if (!isAlgorithmUnsupported(e)) throw e;
    }
    // No X25519 in WebCrypto: the secret is kept as bytes (a copy: the caller's are never changed or wiped).
    if (ephemeralSecret && ephemeralSecret.length !== 32) throw new TunnelError("an ephemeral secret is 32 bytes");
    const secret = ephemeralSecret ? copy(ephemeralSecret) : crypto.getRandomValues(new Uint8Array(32));
    return new Initiator(null, secret, x25519PublicKey(secret), key);
  }

  /** The X25519 shared secret with the hub's ephemeral key: WebCrypto's, or ./curve25519.ts's from `secret`. */
  private async agree(hubEphemeral: Bytes): Promise<Bytes> {
    if (this.privateKey === null) {
      if (this.secret === null) throw new TunnelError("the handshake is already finished");
      return x25519(this.secret, hubEphemeral);
    }
    const peer = await crypto.subtle.importKey("raw", hubEphemeral, { name: "X25519" }, false, []);
    try {
      return new Uint8Array(await crypto.subtle.deriveBits({ name: "X25519", public: peer }, this.privateKey, 256));
    } catch {
      throw new TunnelError("non-contributory key exchange");
    }
  }

  /** Whether the hub signed `message` with its key: WebCrypto's Ed25519, or ./curve25519.ts's where it has none. */
  private async verified(signature: Bytes, message: Bytes): Promise<boolean> {
    try {
      const verifyKey = await crypto.subtle.importKey("raw", this.hubKey, { name: "Ed25519" }, false, ["verify"]);
      return await crypto.subtle.verify({ name: "Ed25519" }, verifyKey, signature, message);
    } catch (e) {
      if (!isAlgorithmUnsupported(e)) throw e;
    }
    return ed25519VerifyStrict(this.hubKey, signature, message);
  }

  /**
   * Done with this handshake, finished or not: wipes the ephemeral secret's bytes (where WebCrypto lacks X25519) and
   * refuses a later `finish()`. Safe to call again, and after `finish()`.
   */
  dispose(): void {
    this.finished = true;
    this.wipe();
  }

  private wipe(): void {
    this.secret?.fill(0);
    this.secret = null;
    this.early?.es.fill(0);
  }

  /** The hello to send first: 37 bytes (version 1), 41 (version 2: the offer after the key), or up to 4,153 (version 3). */
  hello(): Bytes {
    if (this.early) return this.early.hello;
    if (this.offer === null) return concat(MAGIC, new Uint8Array([HELLO]), this.publicKey);
    return concat(MAGIC_V2, new Uint8Array([HELLO]), this.publicKey, u32(this.offer));
  }

  /**
   * Checks the hub's reply (its signature against the expected key) and makes the session. To a version 2 hello a
   * hub answers version 2, or version 1 (as signed for version 1: the same as a version 1 handshake).
   */
  async finish(reply: Uint8Array): Promise<Session> {
    if (this.finished) throw new TunnelError("the handshake is already finished");
    this.finished = true;
    const secrets: Uint8Array[] = [];
    try {
      return await this.finishOnce(reply, secrets);
    } finally {
      // Done with the ephemeral secret and the shared one, whatever came of it: wipe these copies (WebCrypto keeps
      // its own, where it holds them).
      for (const bytes of secrets) bytes.fill(0);
      this.wipe();
    }
  }

  /** `finish()`'s work; each secret it holds goes in `secrets`, for `finish()` to wipe. */
  private async finishOnce(reply: Uint8Array, secrets: Uint8Array[]): Promise<Session> {
    // To a version 3 hello, version 3 alone is an answer.
    const early = this.early;
    if (early && (reply.length !== REPLY_V3_LEN || !MAGIC_V3.every((b, i) => reply[i] === b) || reply[4] !== REPLY || reply[41]! > 1)) {
      throw new TunnelError("malformed handshake reply");
    }
    const v2 = this.offer !== null && reply.length === REPLY_V2_LEN && MAGIC_V2.every((b, i) => reply[i] === b) && reply[4] === REPLY;
    if (!early && !v2 && (reply.length !== REPLY_LEN || !MAGIC.every((b, i) => reply[i] === b) || reply[4] !== REPLY)) {
      throw new TunnelError("malformed handshake reply");
    }
    const hubEphemeral = copy(reply.subarray(5, 37));
    const fragment = v2 || early ? new DataView(reply.buffer, reply.byteOffset + 37, 4).getUint32(0) : MAX_FRAGMENT;
    const signature = copy(reply.subarray(early ? 42 : v2 ? 41 : 37));
    // Strict, as ed25519-dalek's verify_strict on the hub's side: R a usable point on the curve and S a canonical
    // scalar, before WebCrypto (or ./curve25519.ts, which checks all of it again) checks the (cofactorless) equation.
    // A signature that fails either never came from the key the link named, so it is the same mismatch as one that
    // does not verify.
    const r = signature.subarray(0, 32);
    if (!isUsablePoint(r) || !isOnCurve(r) || !isCanonicalScalar(signature.subarray(32))) throw new HubKeyMismatchError();
    const v = early ? "v3" : v2 ? "v2" : "v1";
    const th = early
      ? await sha256(encoder.encode("pill-link/v3/e2e-transcript"), this.hubKey, await sha256(early.hello), hubEphemeral, u32(fragment), reply.subarray(41, 42))
      : v2
      ? await sha256(encoder.encode("pill-link/v2/e2e-transcript"), this.hubKey, this.hello(), hubEphemeral, u32(fragment))
      : await sha256(encoder.encode("pill-link/v1/e2e-transcript"), this.hubKey, this.publicKey, hubEphemeral);
    const ok = await this.verified(signature, concat(encoder.encode(`pill-link/${v}/e2e-signature`), th));
    if (!ok) throw new HubKeyMismatchError();
    // Signed, so the hub's own choice: one outside what was offered is refused all the same.
    if ((v2 || early) && (fragment < MAX_FRAGMENT || fragment > this.offer!)) throw new TunnelError("malformed handshake reply");
    const agreed = await this.agree(hubEphemeral);
    secrets.push(agreed);
    if (agreed.every((b) => b === 0)) throw new TunnelError("non-contributory key exchange");
    // What sealed the early messages goes in only when the hub read them: else it may not have had the key.
    const taken = early !== null && reply[41] === 1;
    const shared = taken ? concat(agreed, early.es) : agreed;
    secrets.push(shared);
    const c2h = await hkdf(shared, th, `pill-link/${v} c2h`, 32);
    const h2c = await hkdf(shared, th, `pill-link/${v} h2c`, 32);
    const sessionId = await hkdf(shared, th, `pill-link/${v} sid`, 16);
    // Done with the shared secret: wipe this copy (WebCrypto keeps its own).
    shared.fill(0);
    if (!v2 && !early) return { sealer: new Sealer(c2h), opener: new Opener(h2c), sessionId, version: 1, fragment: MAX_FRAGMENT, earlyTaken: false };
    const aesSeal = await crypto.subtle.importKey("raw", c2h, { name: "AES-GCM" }, false, ["encrypt"]);
    const aesOpen = await crypto.subtle.importKey("raw", h2c, { name: "AES-GCM" }, false, ["decrypt"]);
    c2h.fill(0);
    h2c.fill(0);
    return {
      sealer: new Sealer(c2h, aesSeal, fragment),
      opener: new Opener(h2c, aesOpen, fragment),
      sessionId,
      version: early ? 3 : 2,
      fragment,
      earlyTaken: taken,
    };
  }
}

// ---------------------------------------------------------------- messages

/** Splits a message into sealed frames. */
export function sealMessage(sealer: Sealer, message: Uint8Array): Bytes[] {
  return pieces(sealer, message).map(([kind, piece]) => sealer.seal(kind, piece));
}

/** `sealMessage` for either version: each frame's nonce is taken now, in order; each is sealed when it is done. */
export function sealMessageAsync(sealer: Sealer, message: Uint8Array): Promise<Bytes>[] {
  return pieces(sealer, message).map(([kind, piece]) => sealer.sealAsync(kind, piece));
}

/** A message cut into its fragments, each with its kind. */
function pieces(sealer: Sealer, message: Uint8Array): Array<[number, Uint8Array]> {
  if (message.length === 0) return [[KIND_FINAL, message]];
  const out: Array<[number, Uint8Array]> = [];
  const most = sealer.maxFragment;
  for (let at = 0; at < message.length; at += most) {
    const end = Math.min(at + most, message.length);
    out.push([end === message.length ? KIND_FINAL : KIND_MORE, message.subarray(at, end)]);
  }
  return out;
}

export type TunnelEvent = { type: "message"; data: Uint8Array } | { type: "close"; reason: string };

/** Opens frames and puts messages back together. */
export class MessageOpener {
  private readonly opener: Opener;
  private readonly maxMessage: number;
  private parts: Uint8Array[] = [];
  private size = 0;
  private closed = false;
  constructor(opener: Opener, maxMessage = DEFAULT_MAX_MESSAGE) {
    this.opener = opener;
    this.maxMessage = maxMessage;
  }
  push(sealed: Uint8Array): TunnelEvent | null {
    if (this.closed) throw new TunnelError("the session is closed");
    return this.accept(this.opener.open(sealed));
  }
  /** A frame already opened (`Opener.openAsync`, in the order frames came). */
  accept({ kind, data }: Opened): TunnelEvent | null {
    if (this.closed) throw new TunnelError("the session is closed");
    if (kind === KIND_CLOSE) {
      this.closed = true;
      this.parts = [];
      return { type: "close", reason: decoder.decode(data) };
    }
    if (this.size + data.length > this.maxMessage) {
      this.closed = true;
      throw new TunnelError("message too large");
    }
    this.parts.push(data);
    this.size += data.length;
    if (kind === KIND_MORE) return null;
    const message = this.parts.length === 1 ? this.parts[0]! : concat(...this.parts);
    this.parts = [];
    this.size = 0;
    return { type: "message", data: message };
  }
}

// ---------------------------------------------------------------- tunnel

export interface TunnelOptions {
  /** How long the relay and the hub get to answer the hello, each (default 30 s: a satellite link takes seconds for a round trip). */
  handshakeTimeoutMs?: number;
  /** The largest message taken from the hub (default 16 MiB). */
  maxMessage?: number;
  /**
   * The most received bytes held before `recv()` takes them (default 32 MiB).
   * A browser cannot push back on a WebSocket, so past this the tunnel fails
   * rather than grow.
   */
  maxQueued?: number;
  /** A WebSocket class, where there is no global one. */
  WebSocket?: typeof WebSocket;
  /**
   * Called for each frame from the hub that opened (its seal checked), a
   * piece of a message (`KIND_MORE`) as much as its last: the hub is there
   * while a long message is still coming in, whole only at its end. Never
   * for a frame that did not open.
   */
  onFragment?: () => void;
  /**
   * The handshake to offer: 2 (the default where WebCrypto has AES-GCM: version 2, falling back to 1 with a hub that
   * refuses it) or 1.
   */
  version?: 1 | 2;
  /** The region the relay last said the hub is in (`?r=`): it goes straight there, and elsewhere if the hub has moved. */
  region?: string;
  /**
   * Send the hello in the WebSocket upgrade. Only to a relay that said it takes one (`X-Pill-Relay-Hello`): Chromium
   * fails a WebSocket whose offered subprotocols go unanswered.
   */
  carry?: boolean;
  /**
   * `messages` to say in the hello itself (version 3), asked for as each is made; null for none. `to` is the key this very
   * hub gave for them, on a stream it proved itself on. They reach it once and first, sent again on the stream if it did
   * not read them there, but a relay can play them to it again: say nothing here that must not happen twice.
   */
  early?: { to: EarlyKey; messages: () => readonly Uint8Array[] | null };
  /** Told how a dial that used `carry` or `early` went, for whoever keeps what the relay and the hub can do. */
  told?: (what: DialNews) => void;
}

/**
 * What a dial learned. `carried`: the relay passed on the hello in the upgrade; `uncarried`: it took the upgrade and not
 * the hello (sent as a message then); `unopened`: an upgrade with a hello in it never opened, for that or any other
 * reason; `early_taken`: the hub read what was said early; `early_declined`: it did not (it no longer has the key, or this
 * side's clock is off), and was sent it again; `early_refused`: it knows no version 3 (it was dialled again without).
 */
export type DialNews = "carried" | "uncarried" | "unopened" | "early_taken" | "early_declined" | "early_refused";

/** A frame, and once the session is version 2, its opening (started as it came in). */
type Item = { frame: Uint8Array; opened?: Promise<Opened> } | { closed: { code: number; reason: string } };

/** Hubs that refused a version 2 hello, by `url hubKey` (the url without its query), and when: they get version 1 hellos for an hour. */
const versionOneHubs = new Map<string, number>();
const VERSION_ONE_FOR_MS = 60 * 60 * 1000;

function offersVersionTwo(hub: string, version: 1 | 2 | undefined): boolean {
  if (version === 1) return false;
  if (typeof crypto === "undefined" || typeof crypto.subtle?.encrypt !== "function") return false;
  const now = Date.now();
  // Those whose hour is up are let go: the map never grows past the hubs refused in the last hour.
  for (const [key, at] of versionOneHubs) if (now - at >= VERSION_ONE_FOR_MS) versionOneHubs.delete(key);
  return !versionOneHubs.has(hub);
}

/** A failure that says the hub refused the hello itself (4000 before any reply): a hub that knows only version 1. */
class RefusedHello extends TunnelError {}

/** Received items waiting for `recv()`, bounded in bytes. */
class Inbox {
  readonly items: Item[] = [];
  private bytes = 0;
  overflowed = false;
  private readonly max: number;
  /** Once a version 2 session is up: starts opening a frame (its nonce taken now, in the order frames came). */
  private opening: ((frame: Uint8Array) => Promise<Opened>) | null = null;
  constructor(max: number) {
    this.max = max;
  }
  /** Adds an item; false (and nothing added) when it would pass the bound. */
  push(item: Item): boolean {
    const size = "frame" in item ? item.frame.length : 0;
    if (this.bytes + size > this.max) {
      this.overflowed = true;
      return false;
    }
    this.bytes += size;
    if (this.opening && "frame" in item) item.opened = quiet(this.opening(item.frame));
    this.items.push(item);
    return true;
  }
  /** Opens every frame from now on as it comes, those already waiting first, in order. */
  openWith(opening: (frame: Uint8Array) => Promise<Opened>): void {
    this.opening = opening;
    for (const item of this.items) if ("frame" in item && !item.opened) item.opened = quiet(opening(item.frame));
  }
  shift(): Item | undefined {
    const item = this.items.shift();
    if (item && "frame" in item) this.bytes -= item.frame.length;
    return item;
  }
}

/** `p`, its failure handled here too: one not awaited yet is not an unhandled rejection. */
function quiet<T>(p: Promise<T>): Promise<T> {
  p.catch(() => {});
  return p;
}

/** An end-to-end encrypted stream to a hub. */
export class PillLinkTunnel {
  /** 16 bytes the device and the hub share and the relay does not know. */
  readonly sessionId: Uint8Array;
  private readonly ws: WebSocket;
  private readonly sealer: Sealer;
  private readonly opener: MessageOpener;
  private readonly inbox: Inbox;
  private wake: (() => void) | null = null;
  private waiting = false;
  /** Set once the hub closed the stream on purpose: `recv()` answers null. */
  private ended = false;
  /** Set once the stream failed: every later `recv()` throws it. */
  private failure: TunnelError | null = null;
  /** What the hub said when it closed the stream on purpose. */
  private remoteReason: string | null = null;
  /** Told of each frame from the hub that opened (`TunnelOptions.onFragment`). */
  private readonly onFragment: (() => void) | undefined;
  /** The handshake's version, and the most data one frame carries either way. */
  readonly version: 1 | 2 | 3;
  readonly fragment: number;
  /** What `TunnelOptions.early` gave, when those were this stream's first messages: they are not to be sent again. */
  readonly saidEarly: readonly Uint8Array[] | null;
  /** Version 2: frames sent in order once each is sealed; a failure to seal fails the tunnel. */
  private outbox: Promise<void> = Promise.resolve();

  private constructor(ws: WebSocket, session: Session, inbox: Inbox, maxMessage: number, onFragment: (() => void) | undefined, early: readonly Uint8Array[] | null) {
    this.ws = ws;
    this.onFragment = onFragment;
    this.sealer = session.sealer;
    this.opener = new MessageOpener(session.opener, maxMessage);
    this.sessionId = session.sessionId;
    this.inbox = inbox;
    this.version = session.version;
    this.fragment = session.fragment;
    this.saidEarly = early;
    if (session.opener.async) inbox.openWith((frame) => session.opener.openAsync(frame));
  }

  /** Opens a tunnel to the hub with `hubKey` through `relay` (such as https://pill.link). */
  static async connect(relay: string, hubKey: string, options: TunnelOptions = {}): Promise<PillLinkTunnel> {
    const url = tunnelUrl(relay, await hubIdFromKey(hubKey));
    return PillLinkTunnel.connectUrl(options.region ? `${url}?r=${encodeURIComponent(options.region)}` : url, hubKey, options);
  }

  /**
   * Opens a tunnel at a full `wss://…/v1/tunnel/<hub_id>` address: version 2 where it may, and again with version 1
   * when the hub refuses that hello (`TunnelOptions.version`). With something to say early, version 3 first.
   */
  static async connectUrl(url: string, hubKey: string, options: TunnelOptions = {}): Promise<PillLinkTunnel> {
    // Whatever region is named, it is the same hub.
    const hub = `${url.split("?")[0]!} ${hubKey}`;
    if (!offersVersionTwo(hub, options.version)) return PillLinkTunnel.connectOnce(url, hubKey, options, false);
    const early = options.early?.messages() ?? null;
    if (early) {
      try {
        return await PillLinkTunnel.connectOnce(url, hubKey, options, true, early);
      } catch (e) {
        if (!(e instanceof RefusedHello)) throw e;
        options.told?.("early_refused");
      }
    }
    try {
      return await PillLinkTunnel.connectOnce(url, hubKey, options, true);
    } catch (e) {
      if (!(e instanceof RefusedHello)) throw e;
      versionOneHubs.set(hub, Date.now());
      return PillLinkTunnel.connectOnce(url, hubKey, options, false);
    }
  }

  private static async connectOnce(url: string, hubKey: string, options: TunnelOptions, v2: boolean, early?: readonly Uint8Array[]): Promise<PillLinkTunnel> {
    const WS = options.WebSocket ?? globalThis.WebSocket;
    const timeoutMs = options.handshakeTimeoutMs ?? 30_000;
    const initiator = await Initiator.create(hubKey, undefined, v2 ? { maxFragment: MAX_FRAGMENT_V2, ...(early && options.early ? { early: { to: options.early.to, messages: early } } : {}) } : {});
    try {
      return await PillLinkTunnel.handshake(url, initiator, options, v2, WS, timeoutMs, initiator.version === 3 ? early : undefined);
    } finally {
      // However it ended (a session made, the relay or the hub not answering, a close, a version 2 hello refused):
      // the ephemeral secret is not kept past the attempt.
      initiator.dispose();
    }
  }

  private static async handshake(
    url: string,
    initiator: Initiator,
    options: TunnelOptions,
    v2: boolean,
    WS: typeof WebSocket,
    timeoutMs: number,
    early?: readonly Uint8Array[],
  ): Promise<PillLinkTunnel> {
    const hello = initiator.hello();
    // A version 1 hello is never carried.
    const offers = options.carry === true && v2;
    const ws = offers ? new WS(url, [CARRIED_PROTOCOL, `plk${initiator.version}.${base64urlEncode(hello)}`]) : new WS(url);
    ws.binaryType = "arraybuffer";
    const inbox = new Inbox(options.maxQueued ?? DEFAULT_MAX_QUEUED);
    let notify: (() => void) | null = null;
    let tunnel: PillLinkTunnel | null = null;
    let done = false;
    const finish = (item: Item): void => {
      if (done) return;
      done = true;
      inbox.items.push(item);
      if (tunnel) tunnel.wakeUp();
      else notify?.();
    };
    const push = (item: Item): void => {
      if (done) return;
      if (!inbox.push(item)) {
        finish({ closed: { code: 4029, reason: "too much unread data" } });
        ws.close(4029, "too much unread data");
        return;
      }
      if (tunnel) tunnel.wakeUp();
      else notify?.();
    };
    ws.onmessage = (event: MessageEvent): void => {
      if (typeof event.data === "string") {
        finish({ closed: { code: 4000, reason: "text frame from the relay" } });
        ws.close(4000);
        return;
      }
      const frame = new Uint8Array(event.data as ArrayBuffer);
      // Nothing larger opens (the session's own bound is its opener's), and nothing empty is allowed.
      if (frame.length === 0 || frame.length > (v2 ? MAX_SEALED_V2 : MAX_SEALED)) {
        finish({ closed: { code: 4000, reason: "bad frame from the relay" } });
        ws.close(4000);
        return;
      }
      push({ frame });
    };
    ws.onclose = (event: CloseEvent): void => finish({ closed: { code: event.code, reason: event.reason } });
    ws.onerror = (): void => {};

    const next = (): Promise<Item> =>
      new Promise((resolve, reject) => {
        const timer = setTimeout(() => {
          notify = null;
          reject(new TunnelError("timed out waiting for the hub"));
        }, timeoutMs);
        const check = (): void => {
          const item = inbox.shift();
          if (item) {
            clearTimeout(timer);
            notify = null;
            resolve(item);
          }
        };
        notify = check;
        check();
      });

    await new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => {
        notify = null;
        // Give up on the socket too, so it does not linger half-open.
        ws.close();
        reject(new TunnelError("timed out connecting to the relay"));
      }, timeoutMs);
      ws.onopen = (): void => {
        clearTimeout(timer);
        resolve();
      };
      notify = (): void => {
        const item = inbox.items[0];
        if (item && "closed" in item) {
          clearTimeout(timer);
          reject(new TunnelError(item.closed.reason || "the relay refused the tunnel", item.closed.code));
        }
      };
    }).catch((err: unknown) => {
      if (offers) options.told?.("unopened");
      throw err;
    });
    const carried = offers && ws.protocol === CARRIED_PROTOCOL;
    if (offers) options.told?.(carried ? "carried" : "uncarried");
    if (!carried) ws.send(hello);
    const reply = await next().catch((err: unknown) => {
      ws.close(4000);
      throw err;
    });
    if ("closed" in reply) {
      // A hub that knows only version 1 closes a version 2 hello as malformed: 4000, "handshake failed" (never this
      // side's own 4000 for a bad frame from the relay).
      const Refused = v2 && reply.closed.code === 4000 && reply.closed.reason === "handshake failed" ? RefusedHello : TunnelError;
      throw new Refused(reply.closed.reason || "closed before the handshake", reply.closed.code);
    }
    let session: Session;
    try {
      session = await initiator.finish(reply.frame);
    } catch (err) {
      ws.close(4000, "handshake failed");
      throw err;
    }
    tunnel = new PillLinkTunnel(ws, session, inbox, options.maxMessage ?? DEFAULT_MAX_MESSAGE, options.onFragment, early ?? null);
    // Not read where they were said: said again, ahead of anything else.
    if (early) options.told?.(session.earlyTaken ? "early_taken" : "early_declined");
    if (early && !session.earlyTaken) for (const message of early) tunnel.send(message);
    return tunnel;
  }

  /**
   * The reason the hub gave when it closed the stream on purpose, set once
   * `recv()` has answered `null` for it; `null` before then, when the stream
   * failed instead, or when this side closed it.
   */
  get closeReason(): string | null {
    return this.remoteReason;
  }

  private wakeUp(): void {
    const wake = this.wake;
    this.wake = null;
    wake?.();
  }

  /** Sends one message (bytes, or a string as UTF-8). Version 2 sends its frames as each is sealed, in order. */
  send(message: Uint8Array | string): void {
    if (this.ended || this.failure || this.ws.readyState !== 1) throw new TunnelError("the tunnel is closed");
    const bytes = typeof message === "string" ? encoder.encode(message) : message;
    if (!this.sealer.async) {
      for (const frame of sealMessage(this.sealer, bytes)) this.ws.send(frame);
      return;
    }
    // The bytes may be the caller's to reuse once this returns: every frame has copied its part by then (`sealAsync`).
    const frames = sealMessageAsync(this.sealer, bytes).map(quiet);
    this.after(async () => {
      for (const frame of frames) {
        const sealed = await frame;
        if (this.ws.readyState === 1) this.ws.send(sealed);
      }
    });
  }

  /** Runs `step` once every frame sent before it has gone. A failure fails the tunnel. */
  private after(step: () => Promise<void>): void {
    this.outbox = this.outbox.then(step).catch((e: unknown) => {
      if (this.failure) return;
      const error = e instanceof TunnelError ? e : new TunnelError(String(e));
      this.fail(error, 4000, "could not seal");
      this.wakeUp();
    });
  }

  private fail(error: TunnelError, code: number, reason: string): TunnelError {
    this.failure = error;
    this.ws.close(code, reason);
    return error;
  }

  /**
   * The next message; `null` once the hub closed the stream on purpose.
   * Rejects when the stream was cut short or anything was tampered with,
   * and keeps rejecting with the same error after that. One `recv()` at a
   * time: a second while the first waits is refused.
   */
  async recv(): Promise<Uint8Array | null> {
    if (this.waiting) throw new TunnelError("recv() is already waiting; call it again once it returns");
    this.waiting = true;
    try {
      for (;;) {
        if (this.failure) throw this.failure;
        if (this.ended) return null;
        const item = this.inbox.shift();
        if (!item) {
          await new Promise<void>((resolve) => (this.wake = resolve));
          continue;
        }
        if ("closed" in item) {
          this.failure = new TunnelError(item.closed.reason || "the tunnel was cut", item.closed.code);
          throw this.failure;
        }
        let event: TunnelEvent | null;
        try {
          event = item.opened ? this.opener.accept(await item.opened) : this.opener.push(item.frame);
        } catch (err) {
          const error = err instanceof TunnelError ? err : new TunnelError(String(err));
          throw this.fail(error, 4000, "tampered");
        }
        // The frame opened: it is the hub's, though its message may not be whole yet.
        try {
          this.onFragment?.();
        } catch {
          /* the listener's own trouble is not the stream's */
        }
        if (event === null) continue;
        if (event.type === "close") {
          this.remoteReason = event.reason;
          this.ended = true;
          this.ws.close(1000);
          return null;
        }
        return event.data;
      }
    } finally {
      this.waiting = false;
    }
  }

  /** Closes the stream: the hub reads the end, not a cut. */
  close(reason = ""): void {
    if (this.ended || this.failure) return;
    this.ended = true;
    if (this.ws.readyState === 1) {
      const said = encoder.encode(sanitizeReason(reason));
      if (!this.sealer.async) {
        this.ws.send(this.sealer.seal(KIND_CLOSE, said));
        this.ws.close(1000);
      } else {
        // After every frame sent before it.
        const sealed = quiet(this.sealer.sealAsync(KIND_CLOSE, said));
        this.outbox = this.outbox.then(async () => {
          const frame = await sealed.catch(() => null);
          if (this.ws.readyState === 1) {
            if (frame) this.ws.send(frame);
            this.ws.close(1000);
          }
        });
      }
    }
    this.wakeUp();
  }
}
