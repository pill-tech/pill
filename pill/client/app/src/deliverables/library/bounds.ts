// What a file may cost the Library before anything opens it. A tile reads files nobody asked to see yet, so each is held
// to what it says of itself first: a picture to its points, an archive and an Office file to what they unpack to, a model
// to what it draws, JSON to how long it is laid out. A small file that says it is vast is said by its kind. Pure.

import { ascii, pictureSize } from "./pictureSize";
import type { Size } from "./pictureSize";

export { pictureSize };

/** The most points a picture is decoded at (a 61-megapixel camera's, 256 MB of memory): past it a tile shows its kind. */
export const PIXELS_MOST = 64_000_000;
/** Past this a picture is decoded with no other beside it, however few bytes it came in. */
export const PIXELS_ALONE = 12_000_000;
/** The most points a canvas of the Library's holds: a tile's picture is about 390,000. */
export const CANVAS_MOST = 4_000_000;

/**
 * The most bytes a tile reads of a picture, and of a table. Opened, a picture is read whole, whatever its size; a CSV, TSV
 * or JSON Lines table past `DATA_WHOLE_MOST` (32 MiB) shows only its first `DATA_WINDOW` (8 MiB, `adapters/safety.ts`).
 */
export const PICTURE_MOST = 32 << 20;
export const DATA_MOST = 32 << 20;

/** A file refused for its size, said or found. */
export class TooLarge extends Error {}

/** `s` held to `most` characters, whitespace at its cut end left off: what a tile is given to draw is never the file's length. */
export const clip = (s: string, most: number): string => (s.length > most ? s.slice(0, most).trimEnd() : s);

/** `s` with each half of a character that was cut in two (an emoji's, `clip`) as U+FFFD: JSON with such a half in it is not read outside JavaScript. */
export const wellFormed = (s: string): string => {
  const its = s as string & { toWellFormed?(): string };
  // Safari before 16.4 has not got it.
  return its.toWellFormed ? its.toWellFormed() : s.replace(/[\uD800-\uDBFF][\uDC00-\uDFFF]|[\uD800-\uDFFF]/g, (c) => (c.length === 2 ? c : "\uFFFD"));
};

/** What an archive's directory says it unpacks to, and what an Office file (a zip) may before an engine is given it. */
export const OFFICE_UNPACKED_MOST = 512 << 20;
export const unpacksTo = (entries: readonly { size: number }[]): number => entries.reduce((n, e) => n + e.size, 0);

/** The most characters JSON is laid out to. */
const LAID_MOST = 8_000_000;
/**
 * Whether JSON laid out two spaces a step stays within `most`: a few KB nested deep, with a list at the bottom, come to
 * gigabytes of spaces. One pass, strings passed over.
 */
export function laysOut(text: string, most = LAID_MOST): boolean {
  let depth = 0;
  let spaces = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    if (c === 34) {
      for (i++; i < text.length && text.charCodeAt(i) !== 34; i++) if (text.charCodeAt(i) === 92) i++;
    } else if (c === 91 || c === 123) spaces += 2 * ++depth + 1;
    else if (c === 93 || c === 125) spaces += 2 * --depth + 1;
    else if (c === 44) spaces += 2 * depth + 1;
    if (spaces + text.length > most) return false;
  }
  return true;
}

// ------------------------------------------------------------------------------------------------------ models

/** The most a model's numbers take together, the faces it draws (one mesh stood in many places counts each time), its parts. */
const MODEL_NUMBERS_MOST = 256 << 20;
const FACES_MOST = 12_000_000;
const PARTS_MOST = 20_000;

const WIDE: Record<string, number> = { 5120: 1, 5121: 1, 5122: 2, 5123: 2, 5125: 4, 5126: 4 };
const PARTS: Record<string, number> = { SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4, MAT2: 4, MAT3: 9, MAT4: 16 };

/** What a `.glb` calls its two parts: `JSON` and `BIN`, as the numbers their letters are. */
const [GLB_JSON, GLB_BIN] = [0x4e4f534a, 0x004e4942];

type Obj = Record<string, unknown>;
// The loader takes `"0"` for a number and `{"0": …}` for a list, as the language does. Here either is a damaged model: what
// is passed over as neither would be counted for nothing, and then drawn.
const list = (v: unknown): Obj[] => {
  if (v === undefined) return [];
  if (!Array.isArray(v)) throw new Error("A damaged model");
  return v.map((x) => (x && typeof x === "object" ? (x as Obj) : {}));
};
const num = (v: unknown): number => {
  if (v === undefined) return 0;
  if (typeof v !== "number" || !(v >= 0)) throw new Error("A damaged model");
  return v;
};

/**
 * A glTF's own JSON and, in a `.glb`, the bytes beside it. A `.glb` is its JSON, then at most one run of bytes, then its
 * end, and nothing else: the loader goes by the last JSON it comes to, so with a second one it is not this that is drawn.
 */
function gltfOf(bytes: Uint8Array): { doc: Obj; bin: Uint8Array | null } {
  if (!ascii(bytes, 0, "glTF")) return { doc: JSON.parse(new TextDecoder().decode(bytes)) as Obj, bin: null };
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (v.getUint32(8, true) !== bytes.length) throw new Error("A cut model, or one with more after it");
  const parts: Uint8Array[] = [];
  for (let at = 12; at < bytes.length; ) {
    const [size, kind] = [v.getUint32(at, true), v.getUint32(at + 4, true)];
    if (kind !== [GLB_JSON, GLB_BIN][parts.length] || at + 8 + size > bytes.length) throw new Error("A damaged model");
    parts.push(bytes.subarray(at + 8, at + 8 + size));
    at += 8 + size;
  }
  if (!parts.length) throw new Error("A model of nothing");
  return { doc: JSON.parse(new TextDecoder().decode(parts[0])) as Obj, bin: parts[1] ?? null };
}

/** `table`'s own entry under `k`, never one every object has (`toString`), which is no number. */
const entry = (table: Record<string, number>, k: unknown, other: number): number => (Object.hasOwn(table, String(k)) ? table[String(k)]! : other);

function gltfFits(bytes: Uint8Array): boolean {
  const { doc, bin } = gltfOf(bytes);
  // The loader gives a picture it holds a `blob:` address of its own (`parseModel` lets those by). One the file names
  // would be the app's.
  if ([...list(doc.buffers), ...list(doc.images)].some((x) => typeof x.uri === "string" && /^\s*blob:/i.test(x.uri))) return false;
  const [accessors, meshes, nodes, views] = [list(doc.accessors), list(doc.meshes), list(doc.nodes), list(doc.bufferViews)];
  if (accessors.length > PARTS_MOST || nodes.length > PARTS_MOST || meshes.length > PARTS_MOST) return false;
  // An accessor with nothing behind it is made of noughts, as many as it says: a line of JSON for gigabytes.
  let numbers = 0;
  for (const a of accessors) numbers += num(a.count) * entry(PARTS, a.type, 16) * entry(WIDE, a.componentType, 4);
  if (!(numbers <= MODEL_NUMBERS_MOST)) return false;
  const countOf = (at: unknown): number => (at === undefined ? 0 : num(accessors[num(at)]?.count));
  const faces = meshes.map((m) => list(m.primitives).reduce((n, p) => n + countOf(p.indices ?? (p.attributes as Obj | undefined)?.POSITION) / 3, 0));
  let drawn = 0;
  for (const n of nodes) {
    if (n.mesh === undefined) continue;
    const stood = ((n.extensions as Obj | undefined)?.EXT_mesh_gpu_instancing as Obj | undefined)?.attributes as Obj | undefined;
    let times = 1;
    if (stood && typeof stood === "object") for (const at of Object.values(stood)) times = Math.max(times, countOf(at));
    drawn += (faces[num(n.mesh)] ?? 0) * times;
  }
  if (!(drawn <= FACES_MOST)) return false;
  const buffers = list(doc.buffers);
  const read = new Map<number, Uint8Array | null>();
  /** A buffer's bytes: the ones beside the JSON, or written in an address. Null for one that is elsewhere, never fetched. */
  const bufferOf = (i: number): Uint8Array | null => {
    if (!read.has(i)) {
      const uri = buffers[i]?.uri;
      read.set(i, typeof uri === "string" ? dataHead(uri, uri.length) : i === 0 ? bin : null);
    }
    return read.get(i)!;
  };
  let points = 0;
  for (const image of list(doc.images)) {
    let own: Uint8Array | null = null;
    if (image.bufferView !== undefined) {
      const from = views[num(image.bufferView)];
      own = (from && bufferOf(num(from.buffer))?.subarray(num(from.byteOffset), num(from.byteOffset) + num(from.byteLength))) ?? null;
      // Named elsewhere: never fetched, so never decoded.
    } else if (typeof image.uri !== "string" || !/^\s*data:/i.test(image.uri)) continue;
    const size = own ? pictureSize(own) : typeof image.uri === "string" ? addressSize(image.uri.replace(/[\t\n\r]+/g, "").trim()) : null;
    if (!size) return false;
    points += size.w * size.h;
  }
  return points <= PIXELS_MOST;
}

/** Whether a model may be parsed and drawn for a tile, by what its header or its JSON says. Throws on one that is damaged. */
export function modelFits(ext: string, bytes: Uint8Array): boolean {
  if (ext === "glb" || ext === "gltf") return gltfFits(bytes);
  if (ext === "stl") {
    if (bytes.length < 84 || ascii(bytes, 0, "solid")) return true;
    const faces = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength).getUint32(80, true);
    return 84 + faces * 50 <= bytes.length;
  }
  if (ext === "ply") {
    // Each thing it says it holds takes a byte at the least: more of them than bytes, or of nothing at all, is no model.
    const lines = new TextDecoder("latin1").decode(bytes.subarray(0, 65_536)).split(/\r\n?|\n/);
    // A line of its own ends it, never the word in a comment; one that does not end here is not read further.
    const end = lines.indexOf("end_header");
    if (end < 0) return false;
    let [count, has] = [0, true];
    for (const whole of lines.slice(0, end)) {
      const line = whole.trim();
      if (/^element\b/.test(line)) {
        const said = /^element\s+\S+\s+(\d+)(?:\s|$)/.exec(line.slice(0, 200));
        if (!has || !said) return false;
        [count, has] = [Number(said[1]), Number(said[1]) === 0];
        if (count > bytes.length) return false;
      } else if (line.startsWith("property")) has = true;
    }
    return has;
  }
  return true;
}

// ------------------------------------------------------------------------------------------------------ data: addresses

/** The size of a picture in a `data:` address: from its first bytes, or, past a camera's long notes, from all of them. */
export function addressSize(uri: string): Size | null {
  const [head, whole] = [dataHead(uri), () => dataHead(uri, uri.length)];
  return head && (pictureSize(head) ?? pictureSize(whole() ?? head));
}

/** The first bytes of a picture in a `data:` address, enough for its size; null when it is not one, or does not read. */
export function dataHead(uri: string, most = 262_144): Uint8Array | null {
  const comma = uri.indexOf(",");
  if (!/^data:/i.test(uri) || comma < 0 || comma > 200) return null;
  try {
    if (/;\s*base64\s*$/i.test(uri.slice(5, comma))) {
      const body = unescapeSome(uri.slice(comma + 1, comma + 1 + Math.ceil(most / 3) * 4)).replace(/[^A-Za-z0-9+/]/g, "");
      // Two or three letters at its end stand for a byte or two more; one stands for nothing.
      return bytesOf(atob(body.length % 4 === 1 ? body.slice(0, -1) : body));
    }
    const plain = uri.slice(comma + 1, comma + 1 + most).replace(/[^\0-\x7f]+/g, encodeURIComponent);
    return bytesOf(unescapeSome(plain));
  } catch {
    return null;
  }
}
function bytesOf(chars: string): Uint8Array {
  const out = new Uint8Array(chars.length);
  for (let i = 0; i < chars.length; i++) out[i] = chars.charCodeAt(i);
  return out;
}
/** Percent escapes read as the bytes they are, one cut or wrong left as it stands. */
const unescapeSome = (s: string): string => s.replace(/%([0-9a-f]{2})/gi, (_, h: string) => String.fromCharCode(parseInt(h, 16)));
