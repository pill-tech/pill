// An archive's specimen: what is in it, read from its own directory. A zip's is at its end, a tar's is a header before
// each file; neither is unpacked, and a gzipped tar is read past as it comes, held nowhere. Names are words to show and
// nothing more: no path is followed. Pure but for the browser's own inflater (`inflate.ts`).

import { clip, unpacksTo } from "./bounds";
import { inflate, inflated } from "./inflate";
import type { PackEntry, Specimen } from "./specimen";

type Pack = Extract<Specimen, { k: "pack" }>;

/** The most entries read (a source tree's zip can hold tens of thousands), and the rows a tile shows. */
const ENTRIES_MOST = 20_000;
const ROWS_MOST = 7;
/** The most of an entry's path read, and the most of a name shown. */
const NAME_MOST = 1_024;
const SHOWN_MOST = 160;

export interface ZipEntry {
  name: string;
  size: number;
  packed: number;
  method: number;
  /** Where its local header is. */
  at: number;
}

const view = (b: Uint8Array) => new DataView(b.buffer, b.byteOffset, b.byteLength);

/** A zip's entries, by its central directory; null when the bytes are no whole zip. */
export const zipEntries = (bytes: Uint8Array): ZipEntry[] | null => directory(bytes)?.entries ?? null;

/** A number a zip has no room for here: what stands in its place says to look elsewhere (ZIP64). */
const ELSEWHERE = 0xffffffff;

/**
 * What a zip unpacks to, by its directory. Null when that does not say: no zip, an empty one, a directory that was not
 * read to its end, or one whose numbers are kept elsewhere. What can't be told is never taken for small.
 */
export function zipUnpacks(bytes: Uint8Array): number | null {
  const got = directory(bytes);
  if (!got?.entries.length || got.entries.length !== got.count || got.count === 0xffff) return null;
  if (got.entries.some((e) => e.size === ELSEWHERE || e.packed === ELSEWHERE || e.at === ELSEWHERE)) return null;
  return unpacksTo(got.entries);
}

/** A zip's directory: its entries, as many as are read, and how many it says it has. */
function directory(bytes: Uint8Array): { entries: ZipEntry[]; count: number } | null {
  const v = view(bytes);
  let end = bytes.length - 22;
  const least = Math.max(0, end - 65_536);
  while (end >= least && v.getUint32(end, true) !== 0x06054b50) end--;
  if (end < least || end < 0) return null;
  let at = v.getUint32(end + 16, true);
  const count = v.getUint16(end + 10, true);
  const n = Math.min(count, ENTRIES_MOST);
  const out: ZipEntry[] = [];
  for (let i = 0; i < n; i++) {
    if (at + 46 > bytes.length || v.getUint32(at, true) !== 0x02014b50) break;
    const [name, extra, note] = [v.getUint16(at + 28, true), v.getUint16(at + 30, true), v.getUint16(at + 32, true)];
    if (at + 46 + name > bytes.length) break;
    out.push({ name: new TextDecoder().decode(bytes.subarray(at + 46, at + 46 + Math.min(name, NAME_MOST))), size: v.getUint32(at + 24, true), packed: v.getUint32(at + 20, true), method: v.getUint16(at + 10, true), at: v.getUint32(at + 42, true) });
    at += 46 + name + extra + note;
  }
  return { entries: out, count };
}

/** One entry's bytes, at most `most` of them whatever it says its size is; null when it can't be read (another method, a cut file). */
export async function zipRead(bytes: Uint8Array, e: ZipEntry, most: number): Promise<Uint8Array | null> {
  const v = view(bytes);
  if (e.size > most || e.at + 30 > bytes.length || v.getUint32(e.at, true) !== 0x04034b50) return null;
  const from = e.at + 30 + v.getUint16(e.at + 26, true) + v.getUint16(e.at + 28, true);
  const raw = bytes.subarray(from, from + e.packed);
  if (raw.length !== e.packed) return null;
  if (e.method === 0) return raw.length > most ? null : raw.slice();
  if (e.method !== 8) return null;
  return inflated(raw, "deflate-raw", most).catch(() => null);
}

/**
 * A tar read as it comes, a piece at a time: its headers are kept, and what is between them is counted past and let go,
 * so an archive of any length costs its directory. `push` says whether there is more to read.
 */
function tarReader() {
  const out: { name: string; size: number }[] = [];
  const block = new Uint8Array(512);
  let [held, pass, long] = [0, 0, ""];
  /** What is left of a long name, which is an entry of its own before the one it names, and what was read of it. */
  let naming: Uint8Array | null = null;
  let named = 0;
  let seen = false;
  const word = (b: Uint8Array, at: number, n: number) => {
    let end = at;
    while (end < at + n && b[end]) end++;
    return new TextDecoder().decode(b.subarray(at, end));
  };
  /** A header's size: octal, or past 8 GB a number of its own form. -1 for what is neither: nothing after it is known. */
  const sizeIn = (b: Uint8Array): number => {
    if (b[124]! & 0x80) {
      let n = b[124]! & 0x7f;
      for (let i = 125; i < 136; i++) n = n * 256 + b[i]!;
      return n <= Number.MAX_SAFE_INTEGER ? n : -1;
    }
    const said = word(b, 124, 12).trim();
    return !said ? 0 : /^[0-7]+$/.test(said) ? parseInt(said, 8) : -1;
  };
  const header = (b: Uint8Array): boolean => {
    if (!b[0]) return false;
    if (!seen && word(b, 257, 5) !== "ustar") return false;
    seen = true;
    const size = sizeIn(b);
    if (size < 0) return false;
    const kind = String.fromCharCode(b[156] || 48);
    if (kind === "L") (naming = new Uint8Array(Math.min(size, NAME_MOST))), (named = 0);
    else if (kind === "0" || kind === "5") {
      const [name, prefix] = [word(b, 0, 100), word(b, 345, 155)];
      out.push({ name: (long || (prefix ? `${prefix}/` : "") + name) + (kind === "5" && !name.endsWith("/") ? "/" : ""), size });
      long = "";
    }
    // A pax header says nothing shown here: passed over as a file's own bytes are.
    pass = Math.ceil(size / 512) * 512;
    return out.length < ENTRIES_MOST;
  };
  return {
    /** Null when what came first is no tar header. */
    entries: () => (seen ? out : null),
    push(chunk: Uint8Array): boolean {
      for (let at = 0; at < chunk.length; ) {
        if (pass > 0) {
          const n = Math.min(pass, chunk.length - at);
          if (naming) {
            const part = chunk.subarray(at, at + Math.min(n, naming.length - named));
            naming.set(part, named);
            named += part.length;
          }
          pass -= n;
          at += n;
          if (!pass && naming) (long = word(naming, 0, naming.length)), (naming = null);
          continue;
        }
        const n = Math.min(512 - held, chunk.length - at);
        block.set(chunk.subarray(at, at + n), held);
        held += n;
        at += n;
        if (held < 512) break;
        held = 0;
        if (!header(block)) return false;
      }
      return true;
    },
  };
}

/** A tar's entries, header by header; null when its first block is no tar header. */
export function tarEntries(bytes: Uint8Array): { name: string; size: number }[] | null {
  const tar = tarReader();
  tar.push(bytes);
  return tar.entries();
}

/**
 * A gzipped tar's entries, read as it is unpacked and never held: null when it is no tar, which is known by its first
 * block. Throws past `most` bytes unpacked (a few KB that come to gigabytes), or once `signal` says stop.
 */
export async function tarGzEntries(bytes: Uint8Array, most: number, signal?: AbortSignal): Promise<{ name: string; size: number }[] | null> {
  const tar = tarReader();
  await inflate(bytes, "gzip", most, (piece) => tar.push(piece), signal);
  return tar.entries();
}

/** What nobody put in an archive on purpose. */
const LITTER = /(^|\/)(__MACOSX|\.DS_Store|Thumbs\.db|desktop\.ini)(\/|$)/;

/** The archive as a person would see it opened: its top level, folders first, each with what it holds. */
export function readPack(entries: readonly { name: string; size: number }[], size: number): Pack {
  const files = entries.filter((e) => !e.name.endsWith("/") && !LITTER.test(e.name)).map((e) => ({ path: e.name.replace(/\\/g, "/").split("/").filter((p) => p && p !== "."), size: e.size })).filter((e) => e.path.length);
  // One folder holding everything is the archive's own name over again: opened.
  let depth = 0;
  while (files.length && files.every((f) => f.path.length > depth + 1 && f.path[depth] === files[0]!.path[depth])) depth++;
  const top = new Map<string, PackEntry>();
  for (const f of files) {
    const name = f.path[depth]!;
    const folder = f.path.length > depth + 1;
    const was = top.get(name);
    if (was) (was.size += f.size), was.files++;
    else top.set(name, { name, size: f.size, folder, files: 1 });
  }
  const all = [...top.values()].sort((a, b) => Number(b.folder) - Number(a.folder) || b.size - a.size);
  return { k: "pack", entries: all.slice(0, ROWS_MOST).map((e) => ({ ...e, name: clip(e.name, SHOWN_MOST) })), files: files.length, size };
}
