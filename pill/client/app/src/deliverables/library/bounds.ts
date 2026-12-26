// What a file may cost the Library before anything opens it. A tile reads files nobody asked to see yet, so each is held
// to what it says of itself first: a picture to its points, an archive and an Office file to what they unpack to, a model
// to what it draws, JSON to how long it is laid out. A small file that says it is vast is said by its kind. Pure.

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

const ascii = (b: Uint8Array, at: number, s: string): boolean => {
  for (let i = 0; i < s.length; i++) if (b[at + i] !== s.charCodeAt(i)) return false;
  return true;
};

type Size = { w: number; h: number };
const larger = (a: Size | null, b: Size): Size => (a && a.w * a.h >= b.w * b.h ? a : b);
const PNG = "\x89PNG\r\n\x1a\n";

/** A GIF's size: its screen's, or its largest frame's, which a browser makes room for whatever the screen says. */
function gifSize(b: Uint8Array, v: DataView): Size | null {
  const table = (flags: number): number => (flags & 0x80 ? 3 << ((flags & 7) + 1) : 0);
  /** Past a run of blocks, each its length and then that many bytes, to the empty one that ends it. */
  const past = (at: number): number => {
    while (b[at]) at += b[at]! + 1;
    return at + 1;
  };
  let [w, h, frames] = [v.getUint16(6, true), v.getUint16(8, true), 0];
  for (let at = 13 + table(b[10]!); at < b.length; ) {
    if (b[at] === 0x21) at = past(at + 2);
    else if (b[at] === 0x2c && at + 9 < b.length) {
      w = Math.max(w, v.getUint16(at + 1, true) + v.getUint16(at + 5, true));
      h = Math.max(h, v.getUint16(at + 3, true) + v.getUint16(at + 7, true));
      frames++;
      at = past(at + 11 + table(b[at + 9]!));
    } else break;
  }
  // With no frame read there is nothing to go by: a screen of 1 by 1 says nothing of the frame after it.
  return frames ? { w, h } : null;
}

/** An icon's size: its largest picture's, each a PNG or a bitmap that says its own, whatever the icon's list says of it. */
function iconSize(b: Uint8Array, v: DataView): Size | null {
  let most: Size | null = null;
  const n = v.getUint16(4, true);
  for (let i = 0; i < n; i++) {
    const at = v.getUint32(6 + i * 16 + 12, true);
    const own = ascii(b, at, PNG) ? pictureSize(b.subarray(at)) : { w: Math.abs(v.getInt32(at + 4, true)), h: Math.abs(v.getInt32(at + 8, true)) };
    if (!own) return null;
    most = larger(most, own);
  }
  return most;
}

/** A picture's own size, from its header alone; null for a form not known here, a header that is cut, or one of no size. */
export function pictureSize(b: Uint8Array): Size | null {
  const size = sizeIn(b);
  return size && size.w > 0 && size.h > 0 ? size : null;
}

function sizeIn(b: Uint8Array): Size | null {
  const v = new DataView(b.buffer, b.byteOffset, b.byteLength);
  try {
    // Its size is its first part's, always. Browsers differ on a file with another before it: some read past that to the
    // real one, so what stands here instead is no size.
    if (ascii(b, 0, PNG)) return v.getUint32(8) === 13 && ascii(b, 12, "IHDR") ? { w: v.getUint32(16), h: v.getUint32(20) } : null;
    if (ascii(b, 0, "GIF8")) return gifSize(b, v);
    if (ascii(b, 0, "\0\0\x01\0") || ascii(b, 0, "\0\0\x02\0")) return iconSize(b, v);
    if (ascii(b, 0, "BM")) return v.getUint32(14, true) === 12 ? { w: v.getUint16(18, true), h: v.getUint16(20, true) } : { w: Math.abs(v.getInt32(18, true)), h: Math.abs(v.getInt32(22, true)) };
    if (ascii(b, 0, "RIFF") && ascii(b, 8, "WEBP")) {
      if (ascii(b, 12, "VP8X")) return { w: 1 + (v.getUint32(24, true) & 0xffffff), h: 1 + (v.getUint32(26, true) >>> 8) };
      if (ascii(b, 12, "VP8L")) {
        const bits = v.getUint32(21, true);
        return { w: 1 + (bits & 0x3fff), h: 1 + ((bits >>> 14) & 0x3fff) };
      }
      return { w: v.getUint16(26, true) & 0x3fff, h: v.getUint16(28, true) & 0x3fff };
    }
    if (b[0] === 0xff && b[1] === 0xd8) {
      for (let at = 2; at + 9 < b.length; ) {
        if (b[at] !== 0xff) return null;
        const mark = b[at + 1]!;
        if (mark === 0xff) at++;
        else if (mark >= 0xc0 && mark <= 0xcf && mark !== 0xc4 && mark !== 0xc8 && mark !== 0xcc) return { w: v.getUint16(at + 7), h: v.getUint16(at + 5) };
        else at += 2 + (mark === 0x01 || (mark >= 0xd0 && mark <= 0xd8) ? 0 : Math.max(2, v.getUint16(at + 2)));
      }
      return null;
    }
    if (ascii(b, 4, "ftyp")) {
      // AVIF and HEIC: the largest of the sizes it gives (its whole, among its parts and its thumbnail).
      let most: Size | null = null;
      for (let at = 8; at + 16 <= Math.min(b.length, 262_144); at++) {
        if (b[at] !== 0x69 || !ascii(b, at, "ispe")) continue;
        most = larger(most, { w: v.getUint32(at + 8), h: v.getUint32(at + 12) });
      }
      return most;
    }
  } catch {
    // Cut before its size.
  }
  return null;
}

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
