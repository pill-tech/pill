// A frame as bytes on the line: two header bytes (the version, the flags),
// then one JSON object, raw DEFLATE (RFC 1951, as the hub's `flate2` writes
// it) when bit 0 of the flags is set: either way, and never a client's frame
// that may carry a secret (`mayDeflate`). On a line whose welcome said
// `binary_bytes`, a frame that carries a file's bytes carries them as they are
// (`FLAG_BINARY`): the JSON's length (u32, big-endian), the JSON, the bytes. Inflated here, at once and in the same
// task, with `fflate`: no `Blob`, no stream, no trip through the browser's
// own decompressor (WebKit's `DecompressionStream` costs a hop per chunk).

import { Inflate, deflateSync } from "fflate";

import { SECRET_ARGS, carriesSecret, keptOffDevice } from "./disk.js";
import { FLAG_BINARY, FLAG_DEFLATE, VERSION, readHub, writeFrame } from "./frames.js";
import type { ClientFrame, Get, HubFrame, Json } from "./frames.js";

/** How far a message from the hub may inflate (`sync.md`, "The line"). */
export const MAX_INFLATED = 16 * 1024 * 1024;

/**
 * How much of a deflated body is fed to the inflater at a time. DEFLATE grows at most about 1032 times, so one slice
 * inflates to about 8 MiB at worst: a message past `most` is stopped within a slice, never inflated whole first, and
 * what a bomb makes the inflater hold before it is stopped is at most `most` and one slice's worth more (about 8 MiB).
 */
const SLICE = 8 * 1024;

/**
 * A client's frame of at least this many bytes of JSON is deflated when that makes it smaller, as fast as it goes: what
 * the hub does with its own (`pill-sync`'s `Packing::default`). Every hub reads a deflated frame.
 */
export const DEFLATE_OVER = 512;
const DEFLATE_LEVEL = 1;
/**
 * Past this many bytes a frame goes as it is. Deflating holds up all else its thread does, a tenth of a second for this
 * much of a file's base64; and a hub closes the line on one that inflates past what it takes, which is far more.
 */
export const DEFLATE_MOST = 2 * 1024 * 1024;

export class LineError extends Error {}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

/** Bytes as base64: the runtime's own where it has one, else a piece at a time (one call over all would overflow). */
export function base64Of(bytes: Uint8Array): string {
  const own = (bytes as Uint8Array & { toBase64?: () => string }).toBase64;
  if (typeof own === "function") return own.call(bytes);
  let bin = "";
  const STEP = 0x8000;
  for (let i = 0; i < bytes.length; i += STEP) bin += String.fromCharCode(...bytes.subarray(i, i + STEP));
  return btoa(bin);
}

/** The bytes a command carries as they are (`attachment.upload`'s `data` given as bytes), if any. */
export function bytesOf(frame: ClientFrame): Uint8Array | null {
  if (frame.t !== "cmd") return null;
  const data = (frame.args as { data?: unknown } | null | undefined)?.data;
  return data instanceof Uint8Array ? data : null;
}

/** Commands that carry a file's bytes: kept off the device for their size, not for a secret (`keptOffDevice`). */
const FILE_COMMANDS: readonly string[] = ["attachment.upload", "wiki.asset_upload", "picture.upload"];

/**
 * What a read may ask for (`what`) and be deflated: those that grow long and carry no secret. Any other goes as it is,
 * one not known here included: a View's sign-in (`sidebar_page_auth`) carries a key or a cookie jar, and what is typed
 * or pasted into a terminal (`terminal_input`) or a desktop taken over (`cua_input`) may be a password or a private key.
 */
const DEFLATED_READS: ReadonlySet<string> = new Set(["read", "board_read", "threads", "items", "dictation_transcribe", "dictation_chunk"]);

/** Reads by name that may carry Settings' unlock (`pill_proto::vault::guarded_read`). */
const GUARDED_READS: readonly string[] = ["secrets.list", "secret.history"];

/** Whether a name is one of the vault's own, one not known here yet included. */
const ofVault = (name: string) => name.startsWith("vault.") || name.startsWith("secret.");

/** Whether a command is one of the vault's, or answers an ask (`pill_proto::vault::guarded_command`). */
const guardedCommand = (name: string) => ofVault(name) || name === "ask.answer" || name === "ask.answer_many";

/** Fields that hold a secret wherever they are in a frame: every secret argument, and what holds others' by name. */
const SECRET_FIELDS: ReadonlySet<string> = new Set([...SECRET_ARGS, "secrets", "env", "headers", "authorization", "extra_headers", "credential", "cookie", "cookies"]);

/** Whether a field of `value`, however deep, is one of `SECRET_FIELDS` and holds something. */
function holdsSecretField(value: unknown): boolean {
  const left: unknown[] = [value];
  while (left.length) {
    const v = left.pop();
    if (!v || typeof v !== "object" || ArrayBuffer.isView(v)) continue;
    for (const [k, inner] of Object.entries(v)) {
      if (inner === undefined || inner === null || inner === "") continue;
      if (!Array.isArray(v) && SECRET_FIELDS.has(k.toLowerCase())) return true;
      if (typeof inner === "object") left.push(inner);
    }
  }
  return false;
}

/**
 * Whether a command waits for its line's welcome (`Engine.hubSeen`): one of the vault's, one that carries a secret
 * (`carriesSecret`), and one with a field, at any depth, that a secret goes in. Any other goes with the hello.
 */
export function cmdWaitsForWelcome(name: string, args: unknown): boolean {
  return ofVault(name) || carriesSecret(name, args) || holdsSecretField(args);
}

/**
 * Whether a read waits for its line's welcome: what is typed into a terminal may be a password, and all else asked of
 * that one terminal waits with it, in order (a hub that answered `terminal_subscribe` would be typed to); a read the
 * hub guards; and one with a field, at any depth, that a secret goes in. A View's sign-in is refused instead
 * (`givesSignIn`).
 */
export function readWaitsForWelcome(frame: Get): boolean {
  if (frame.what === "terminal_input" || typeof (frame as { terminal_id?: unknown }).terminal_id === "string") return true;
  if (frame.what === "read" && (GUARDED_READS.includes(frame.name) || ofVault(frame.name))) return true;
  return holdsSecretField(frame);
}

/**
 * Whether a client's frame may be deflated: how small one gets says something of what is in it, so one that may carry a
 * secret never is (as the hub's `encode_wiped`). Only a command or a read may, no other kind, one not known here
 * included: a hello, a pairing, a secret form's and a push's registration each carry a token. And of those, none the hub
 * guards (`guarded_command`, `guarded_read`), no command kept off the device for a secret (`disk.ts`), no read but
 * those named (`DEFLATED_READS`), and none with a field, at any depth, that a secret goes in.
 */
export function mayDeflate(frame: ClientFrame): boolean {
  if (frame.t === "cmd") {
    const { name, args } = frame;
    if (guardedCommand(name)) return false;
    if (FILE_COMMANDS.includes(name) ? carriesSecret(name, args) : keptOffDevice(name, args)) return false;
    return !holdsSecretField(args);
  }
  if (frame.t === "get") {
    if (!DEFLATED_READS.has(frame.what)) return false;
    const name = (frame as { name?: unknown }).name;
    if (typeof name === "string" && (GUARDED_READS.includes(name) || guardedCommand(name))) return false;
    return !holdsSecretField(frame);
  }
  return false;
}

/**
 * A client's frame as a message: `1, 0` and the JSON's bytes, or `1, FLAG_DEFLATE` and the JSON deflated, when it is
 * long enough (`DEFLATE_OVER`), that makes it smaller and it may be (`mayDeflate`). A command whose `data` is bytes
 * (`bytesOf`): on a `binary` line (its welcome said `binary_bytes`) `1, FLAG_BINARY`, the JSON's length, the JSON without `data`, then
 * the bytes; on any other its `data` in base64, as ever.
 */
export function encode(frame: ClientFrame, binary = false): Uint8Array<ArrayBuffer> {
  const raw = bytesOf(frame);
  if (raw && frame.t === "cmd") {
    const { data: _data, ...rest } = frame.args as Record<string, Json>;
    if (!binary) return encode({ ...frame, args: { ...rest, data: base64Of(raw) } });
    const json = encoder.encode(writeFrame({ ...frame, args: rest }));
    const out = new Uint8Array(6 + json.length + raw.length);
    out[0] = VERSION;
    out[1] = FLAG_BINARY;
    new DataView(out.buffer).setUint32(2, json.length);
    out.set(json, 6);
    out.set(raw, 6 + json.length);
    return out;
  }
  const json = encoder.encode(writeFrame(frame));
  let body: Uint8Array = json;
  if (json.length >= DEFLATE_OVER && json.length <= DEFLATE_MOST && mayDeflate(frame)) {
    const deflated = deflateSync(json, { level: DEFLATE_LEVEL });
    if (deflated.length < json.length) body = deflated;
  }
  const out = new Uint8Array(body.length + 2);
  out[0] = VERSION;
  out[1] = body === json ? 0 : FLAG_DEFLATE;
  out.set(body, 2);
  return out;
}

/**
 * Raw DEFLATE inflated, synchronously. Throws `LineError` past `most` bytes, or for a body that is not DEFLATE or is
 * cut short. Bytes after the final block are not read: they cannot change the frame, which is all in the stream (one
 * message is one frame), and the hub's `flate2` never writes any.
 */
export function inflate(body: Uint8Array, most: number = MAX_INFLATED): Uint8Array {
  const parts: Uint8Array[] = [];
  let size = 0;
  const inflater = new Inflate((chunk) => {
    size += chunk.length;
    if (size > most) throw new LineError(`a message inflates past ${most} bytes`);
    if (chunk.length) parts.push(chunk);
  });
  try {
    if (body.length === 0) inflater.push(body, true);
    for (let at = 0; at < body.length; at += SLICE) {
      const end = Math.min(body.length, at + SLICE);
      // The last slice is final: a stream that has not ended by then is cut short, and fflate says so.
      inflater.push(body.subarray(at, end), end === body.length);
    }
  } catch (e) {
    if (e instanceof LineError) throw e;
    throw new LineError(`a message does not inflate: ${(e as Error).message}`);
  }
  if (parts.length === 1) return parts[0]!;
  const out = new Uint8Array(size);
  let at = 0;
  for (const part of parts) {
    out.set(part, at);
    at += part.length;
  }
  return out;
}

/** What a message from the hub says, and how long reading it took. */
export interface Read {
  frame: HubFrame;
  /** Bytes on the line, and of JSON. */
  wire: number;
  json: number;
}

/**
 * A hub's message as a frame, read in the same task. Throws `LineError` when it cannot be read. `binary`: the line's
 * welcome said `binary_bytes`, so a binary message (`FLAG_BINARY`) is read; on any other it is refused, as the hub
 * never sends one there.
 */
export function decodeSync(message: ArrayBuffer | Uint8Array, most = MAX_INFLATED, binary = false): Read {
  const bytes = message instanceof Uint8Array ? message : new Uint8Array(message);
  if (bytes.length < 2) throw new LineError("a message has at least 2 bytes");
  if (bytes[0] !== VERSION) throw new LineError(`version ${bytes[0]} of the frames is not one this reader knows`);
  const flags = bytes[1]!;
  if (flags === FLAG_BINARY) {
    if (!binary) throw new LineError("a binary message on a line that did not say binary_bytes");
    return decodeBinary(bytes);
  }
  if ((flags & ~FLAG_DEFLATE) !== 0) throw new LineError(`flags ${flags} are not ones this reader knows`);
  let body = bytes.subarray(2);
  if (flags & FLAG_DEFLATE) body = inflate(body, most);
  let parsed: unknown;
  try {
    parsed = JSON.parse(decoder.decode(body));
  } catch (e) {
    throw new LineError(`a message is not JSON: ${(e as Error).message}`);
  }
  return { frame: readFrame(parsed), wire: bytes.length, json: body.length };
}

/**
 * A parsed message as the hub's frame: one whose fields are not what its kind holds (a piece that is no object) is
 * `LineError`, so the line closes as on any message it cannot read rather than throwing past it.
 */
function readFrame(parsed: unknown): HubFrame {
  try {
    return readHub(parsed);
  } catch (e) {
    throw new LineError(`a message is not a frame this reader knows: ${(e as Error).message}`);
  }
}

/**
 * A binary message (`FLAG_BINARY`): its JSON, then a file's bytes as they are. Only a read's answer (an
 * `attachment.file` piece: its answer's `bytes`, in place of `bytes_b64`) or a machine's file piece (`files` with a
 * `piece`: the piece's `bytes`, in place of `base64`) carries them, a view of the message.
 */
function decodeBinary(bytes: Uint8Array): Read {
  if (bytes.length < 6) throw new LineError("a binary message has at least 6 bytes");
  const len = new DataView(bytes.buffer, bytes.byteOffset + 2, 4).getUint32(0);
  if (6 + len > bytes.length) throw new LineError("a binary message's JSON runs past its end");
  const json = bytes.subarray(6, 6 + len);
  let parsed: unknown;
  try {
    parsed = JSON.parse(decoder.decode(json));
  } catch (e) {
    throw new LineError(`a message is not JSON: ${(e as Error).message}`);
  }
  const frame = readFrame(parsed);
  const tail = bytes.subarray(6 + len);
  const isObject = (v: unknown): boolean => typeof v === "object" && v !== null && !Array.isArray(v);
  if (frame.t === "read_got" && isObject(frame.answer)) (frame.answer as Record<string, unknown>).bytes = tail;
  else if (frame.t === "files" && isObject(frame.piece)) (frame.piece as Record<string, unknown>).bytes = tail;
  else throw new LineError("only a read's answer or a file's piece carries bytes after it");
  return { frame, wire: bytes.length, json: len };
}

/** A hub's message as a frame. Throws (rejects with) `LineError` when it cannot be read. */
export async function decode(message: ArrayBuffer | Uint8Array, most = MAX_INFLATED, binary = false): Promise<Read> {
  return decodeSync(message, most, binary);
}
