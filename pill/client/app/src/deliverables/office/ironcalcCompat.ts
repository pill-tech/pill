// A workbook's bytes as IronCalc (`@ironcalc/wasm-xlsx` 0.9.1) can read them. Its importer opens `xl/styles.xml` by that
// exact name and takes the first of six sections there without looking: a stylesheet that leaves one out, as ECMA-376
// §18.8.39 lets it, traps the WebAssembly, and so do no fonts, fills or borders in theirs; no cell formats, or a styles
// part that is missing or named otherwise, is refused. What is missing is put in, in a copy only IronCalc is given: the
// file itself is never changed. Everything else of the zip is copied as it stands, nothing unpacked.
//
// Never throws: bytes that are no zip, a ZIP64 or damaged one, or a stylesheet that can't be read are given back as
// they came, for IronCalc to say what it makes of them.

import { crc32 } from "../archive/crc32";
import { zipRead, type ZipEntry } from "../library/pack";

const STYLES = "xl/styles.xml";
const WORKBOOK = "xl/workbook.xml";
const WORKBOOK_RELS = "xl/_rels/workbook.xml.rels";
/** The most of each read, unpacked: a stylesheet grown over years of pasting is a few MB. */
const STYLES_MOST = 32 << 20;
const RELS_MOST = 4 << 20;

// ------------------------------------------------------------------------------------------------- the stylesheet

/** A stylesheet's sections, in the order the schema has them. */
const ORDER = ["numFmts", "fonts", "fills", "borders", "cellStyleXfs", "cellXfs", "cellStyles", "dxfs", "tableStyles", "colors", "extLst"];

/** The sections IronCalc reads unasked, each as a plain workbook has it; `filled`, one it needs something in. */
const NEEDED: readonly { name: string; filled: boolean; xml: string }[] = [
  { name: "fonts", filled: true, xml: '<fonts count="1"><font><sz val="11"/><name val="Calibri"/></font></fonts>' },
  { name: "fills", filled: true, xml: '<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>' },
  { name: "borders", filled: true, xml: '<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>' },
  { name: "cellStyleXfs", filled: false, xml: '<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>' },
  { name: "cellXfs", filled: true, xml: '<cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs>' },
  { name: "cellStyles", filled: false, xml: '<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>' },
];

const NO_STYLES = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?><styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"/>';

interface Section {
  name: string;
  from: number;
  to: number;
  children: number;
}

interface Sheet {
  /** The root's namespace prefix with its colon, or nothing. */
  prefix: string;
  sections: Section[];
  /** Where the root's closing tag starts; of a root closed in its own tag, where its `/>` does. */
  close: number;
  selfClosed: boolean;
}

/** Where the tag at `from` ends (its `>`), quoted values passed over; -1 when it does not. */
function tagEnd(xml: string, from: number): number {
  for (let i = from + 1; i < xml.length; i++) {
    const c = xml[i];
    if (c === ">") return i;
    if (c === '"' || c === "'") {
      i = xml.indexOf(c, i + 1);
      if (i < 0) return -1;
    }
  }
  return -1;
}

/** A stylesheet's sections, comments and the like passed over in one pass; null for what is no stylesheet. */
function sectionsOf(xml: string): Sheet | null {
  const sections: Section[] = [];
  let prefix: string | null = null;
  let depth = 0;
  for (let at = xml.indexOf("<"); at >= 0; ) {
    const past = xml.startsWith("<!--", at) ? "-->" : xml.startsWith("<![CDATA[", at) ? "]]>" : xml.startsWith("<?", at) ? "?>" : null;
    if (past) {
      const end = xml.indexOf(past, at + (past === "-->" ? 4 : 2));
      if (end < 0) return null;
      at = xml.indexOf("<", end + past.length);
      continue;
    }
    const end = tagEnd(xml, at);
    // A document type is nothing a stylesheet has.
    if (end < 0 || xml[at + 1] === "!") return null;
    if (xml[at + 1] === "/") {
      depth--;
      if (depth === 1) sections[sections.length - 1]!.to = end + 1;
      if (depth <= 0) return prefix === null ? null : { prefix, sections, close: at, selfClosed: false };
    } else {
      const selfClosed = xml[end - 1] === "/";
      const [, pre = "", name = ""] = /^([^\s/>:]+:)?([^\s/>]+)/.exec(xml.slice(at + 1, Math.min(end, at + 256))) ?? [];
      if (depth === 0) {
        if (name !== "styleSheet") return null;
        prefix = pre;
        if (selfClosed) return { prefix, sections, close: end - 1, selfClosed };
      } else if (depth === 1) sections.push({ name, from: at, to: end + 1, children: 0 });
      else if (depth === 2) sections[sections.length - 1]!.children++;
      if (!selfClosed) depth++;
    }
    at = xml.indexOf("<", end + 1);
  }
  return null;
}

/** `xml` with the sections IronCalc needs, each where the schema has it: itself when it has them all, null when it is no stylesheet. */
export function completeStyles(xml: string): string | null {
  const sheet = sectionsOf(xml);
  if (!sheet) return null;
  const edits: { from: number; to: number; text: string }[] = [];
  for (const need of NEEDED) {
    // IronCalc reads the first of a name.
    const had = sheet.sections.find((s) => s.name === need.name);
    if (had && (had.children > 0 || !need.filled)) continue;
    const text = need.xml.replace(/<(\/?)/g, `<$1${sheet.prefix}`);
    const next = sheet.sections.find((s) => ORDER.indexOf(s.name) > ORDER.indexOf(need.name));
    edits.push(had ? { from: had.from, to: had.to, text } : { from: next?.from ?? sheet.close, to: next?.from ?? sheet.close, text });
  }
  if (!edits.length) return xml;
  // Several at one place stay in the schema's order: the sort keeps it.
  edits.sort((a, b) => a.from - b.from);
  let out = "";
  let at = 0;
  for (const e of edits) {
    if (sheet.selfClosed && !at) out = `${xml.slice(0, sheet.close)}>`;
    else if (!sheet.selfClosed) out += xml.slice(at, e.from);
    out += e.text;
    at = e.to;
  }
  return sheet.selfClosed ? `${out}</${sheet.prefix}styleSheet>${xml.slice(sheet.close + 2)}` : out + xml.slice(at);
}

// ------------------------------------------------------------------------------------------------- the zip

/** An entry, and where its record stands in the directory. */
interface Entry extends ZipEntry {
  encrypted: boolean;
  from: number;
  to: number;
}

interface Directory {
  at: number;
  entries: Entry[];
}

const END_BYTES = 22;
const CENTRAL_BYTES = 46;
const LOCAL_BYTES = 30;
const viewOf = (b: Uint8Array) => new DataView(b.buffer, b.byteOffset, b.byteLength);

/** A zip's directory, read to its end; null for anything but a plain zip of one part (ZIP64 too, whose end stands elsewhere). */
function directoryOf(bytes: Uint8Array): Directory | null {
  const v = viewOf(bytes);
  let end = bytes.length - END_BYTES;
  const least = Math.max(0, end - 0xffff);
  while (end >= least && !(v.getUint32(end, true) === 0x06054b50 && end + END_BYTES + v.getUint16(end + 20, true) === bytes.length)) end--;
  if (end < least) return null;
  const count = v.getUint16(end + 10, true);
  const at = v.getUint32(end + 16, true);
  // The directory runs right up to its end record: then every place in it is from the file's first byte.
  if (v.getUint32(end + 4, true) !== 0 || count === 0xffff || at + v.getUint32(end + 12, true) !== end) return null;
  const entries: Entry[] = [];
  let p = at;
  for (let i = 0; i < count; i++) {
    if (p + CENTRAL_BYTES > end || v.getUint32(p, true) !== 0x02014b50) return null;
    const nameTo = p + CENTRAL_BYTES + v.getUint16(p + 28, true);
    const to = nameTo + v.getUint16(p + 30, true) + v.getUint16(p + 32, true);
    if (to > end) return null;
    entries.push({
      name: new TextDecoder().decode(bytes.subarray(p + CENTRAL_BYTES, nameTo)),
      encrypted: (v.getUint16(p + 8, true) & 1) !== 0,
      method: v.getUint16(p + 10, true),
      packed: v.getUint32(p + 20, true),
      size: v.getUint32(p + 24, true),
      at: v.getUint32(p + 42, true),
      from: p,
      to,
    });
    p = to;
  }
  return p === end ? { at, entries } : null;
}

/** The entry so named: to the letter, else in any case, as a package's parts are. */
const entryNamed = (zip: Directory, name: string): Entry | undefined =>
  zip.entries.filter((e) => e.name === name).at(-1) ?? zip.entries.find((e) => e.name.toLowerCase() === name.toLowerCase());

/** An entry's text, at most `most` of it; null when it can't be read, or is not UTF-8. */
async function textOf(bytes: Uint8Array, e: Entry, most: number): Promise<string | null> {
  const raw = e.encrypted ? null : await zipRead(bytes, e, most);
  return raw && new TextDecoder("utf-8", { fatal: true }).decode(raw);
}

/** The part a workbook's relationships name as its styles, as a zip entry's name. */
function stylesTarget(rels: string): string | null {
  for (const [tag] of rels.matchAll(/<(?:[\w.-]+:)?Relationship\s[^>]*>/g)) {
    const said = (name: string) => new RegExp(`\\s${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`).exec(tag)?.slice(1).find((x) => x !== undefined) ?? "";
    if (!said("Type").endsWith("/relationships/styles") || said("TargetMode") === "External") continue;
    const path: string[] = [];
    for (const step of (said("Target").startsWith("/") ? said("Target") : `xl/${said("Target")}`).split("/")) {
      if (step === "..") path.pop();
      else if (step && step !== ".") path.push(step);
    }
    return path.join("/");
  }
  return null;
}

/**
 * The zip with `styles` as its `xl/styles.xml`, in place of the entries `gone`. Every other entry is copied as it stands,
 * from its header to where the next one starts (what a streamed one says of its sizes after it is in there too), and the
 * part is added after them. Null where entries share a place, or one has none: what is whose can't be told.
 */
function withStyles(bytes: Uint8Array, zip: Directory, gone: ReadonlySet<Entry>, styles: Uint8Array): Uint8Array | null {
  const placed = [...zip.entries].sort((a, b) => a.at - b.at);
  const kept: { e: Entry; to: number; now: number }[] = [];
  // Bytes put before the first entry stay before it.
  const lead = placed[0]?.at ?? 0;
  let partAt = lead;
  for (const [i, e] of placed.entries()) {
    const to = placed[i + 1]?.at ?? zip.at;
    if (to < e.at + LOCAL_BYTES) return null;
    if (gone.has(e)) continue;
    kept.push({ e, to, now: partAt });
    partAt += to - e.at;
  }
  const name = new TextEncoder().encode(STYLES);
  const dirAt = partAt + LOCAL_BYTES + name.length + styles.length;
  const dirBytes = kept.reduce((n, { e }) => n + e.to - e.from, CENTRAL_BYTES + name.length);
  if (kept.length + 1 >= 0xffff || dirAt + dirBytes >= 0xffffffff) return null;
  const out = new Uint8Array(dirAt + dirBytes + END_BYTES);
  const v = viewOf(out);
  /** What a local header and the directory both say of the part: stored, dated as early as a zip can say. */
  const head = (at: number) => {
    v.setUint16(at, 20, true);
    v.setUint16(at + 8, 0x21, true);
    v.setUint32(at + 10, crc32(styles), true);
    v.setUint32(at + 14, styles.length, true);
    v.setUint32(at + 18, styles.length, true);
    v.setUint16(at + 22, name.length, true);
  };
  out.set(bytes.subarray(0, lead));
  let p = dirAt;
  for (const { e, to, now } of kept) {
    out.set(bytes.subarray(e.at, to), now);
    out.set(bytes.subarray(e.from, e.to), p);
    v.setUint32(p + 42, now, true);
    p += e.to - e.from;
  }
  v.setUint32(partAt, 0x04034b50, true);
  head(partAt + 4);
  out.set(name, partAt + LOCAL_BYTES);
  out.set(styles, partAt + LOCAL_BYTES + name.length);
  v.setUint32(p, 0x02014b50, true);
  v.setUint16(p + 4, 20, true);
  head(p + 6);
  v.setUint32(p + 42, partAt, true);
  out.set(name, p + CENTRAL_BYTES);
  p += CENTRAL_BYTES + name.length;
  v.setUint32(p, 0x06054b50, true);
  v.setUint16(p + 8, kept.length + 1, true);
  v.setUint16(p + 10, kept.length + 1, true);
  v.setUint32(p + 12, dirBytes, true);
  v.setUint32(p + 16, dirAt, true);
  return out;
}

async function compatible(bytes: Uint8Array): Promise<Uint8Array | null> {
  const zip = directoryOf(bytes);
  if (!zip || !entryNamed(zip, WORKBOOK)) return null;
  const rels = entryNamed(zip, WORKBOOK_RELS);
  const target = stylesTarget((rels && (await textOf(bytes, rels, RELS_MOST))) ?? "");
  const used = (target !== null && entryNamed(zip, target)) || entryNamed(zip, STYLES);
  const xml = used ? await textOf(bytes, used, STYLES_MOST) : NO_STYLES;
  const whole = xml === null ? null : completeStyles(xml);
  if (whole === null || (whole === xml && used?.name === STYLES)) return null;
  // Whatever else has the name IronCalc opens goes with the part replaced: one entry has it.
  return withStyles(bytes, zip, new Set(zip.entries.filter((e) => e === used || e.name === STYLES)), new TextEncoder().encode(whole));
}

/** `bytes` as IronCalc can read them: themselves when it can already (or nothing here helps), else a copy. */
export async function ensureIronCalcCompatibleXlsx(bytes: Uint8Array): Promise<Uint8Array> {
  try {
    return (await compatible(bytes)) ?? bytes;
  } catch {
    return bytes;
  }
}

// ------------------------------------------------------------------------------------------------- reading one

/** Said by `load` of bytes not looked at yet. */
class NotReady extends Error {
  constructor(readonly bytes: Uint8Array) {
    super("the workbook is not ready to be read");
  }
}

/**
 * `open` for a `CalcCore`, each workbook made readable before it is opened. Looking at one waits on the browser's
 * inflater and a `CalcCore` does not wait, so `load` stops a calculation at bytes not looked at, and `run` looks and
 * runs it again. So only a workbook that is read costs anything: an edit typed into the model held looks at none, and
 * one that turns out to need the file read again still has it made ready.
 */
export function compatibleReader<M>(open: (bytes: Uint8Array) => M): { load: (bytes: Uint8Array) => M; run: <T>(calc: () => T) => Promise<T> } {
  const ready = new WeakMap<Uint8Array, Uint8Array>();
  return {
    load(bytes) {
      const as = ready.get(bytes);
      if (!as) throw new NotReady(bytes);
      return open(as);
    },
    async run(calc) {
      for (;;) {
        try {
          return calc();
        } catch (e) {
          if (!(e instanceof NotReady)) throw e;
          ready.set(e.bytes, await ensureIronCalcCompatibleXlsx(e.bytes));
        }
      }
    },
  };
}
