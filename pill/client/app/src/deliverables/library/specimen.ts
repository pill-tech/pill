// What a file in the Library shows of itself: its specimen. A file is read once, as its tile comes near the screen, into
// one small plain object (a few lines of words, ten rows, sixty peaks, one picture the size it is drawn), and everything
// that was opened to read it is let go. The tile draws the object, never the file: no editor, player, frame or canvas is
// mounted in the Library, however many files it lists.

import { kindFor } from "../adapters/routing";
import { deliverableExt, extensionOf, officeKindOf, type ExtSubject } from "../office/officeFormats";
import { isReleaseMediaType } from "../release/releaseTypes";

/** The families a specimen is composed for. One idea each: a sheet of paper, a ledger, a contact strip, a waveform. */
export type Family = "prose" | "ledger" | "code" | "diff" | "picture" | "sound" | "film" | "folio" | "deck" | "site" | "model" | "pack" | "release" | "plain";

/** Archives whose contents are listed from their own directory, nothing in them unpacked. */
const PACK_EXT = new Set(["zip", "tar", "tgz", "jar", "whl", "vsix", "epub", "cbz", "crx", "xpi", "ipa", "apk"]);
/** Apple's documents: a zip that keeps a picture of its own first page. */
const IWORK_EXT = new Set(["key", "pages", "numbers"]);

export function familyOf(name: string, type = ""): Family {
  if (isReleaseMediaType(type)) return "release";
  const ext = extensionOf(name);
  const office = officeKindOf(type, ext);
  if (office) return office === "spreadsheet" ? "ledger" : office === "presentation" ? "deck" : "prose";
  if (ext === "rtf" || /^(text|application)\/rtf\b/.test(type)) return "prose";
  if (PACK_EXT.has(ext) || /\.tar\.gz$/i.test(name) || /^application\/(x-)?(zip|tar|gtar)\b/.test(type)) return "pack";
  if (IWORK_EXT.has(ext)) return ext === "key" ? "deck" : "folio";
  switch (kindFor(type, ext)) {
    case "pdf":
      return "folio";
    case "image":
      return "picture";
    case "audio":
      return "sound";
    case "video":
      return "film";
    case "model3d":
      return "model";
    case "html":
      return "site";
    case "diff":
      return "diff";
    case "markdown":
      return ext === "mmd" || ext === "mermaid" ? "code" : "prose";
    case "data":
      return "ledger";
    case "code":
      // Plain words are read as words; a log is read as lines.
      return ext === "txt" || (!ext && /^text\/plain\b/.test(type)) ? "prose" : "code";
    default:
      return "plain";
  }
}

/** A file's family, by its name with the ending its own path or its type gives it where the name has none (`Launch brief`). */
export const familyIn = (d: ExtSubject, ext = deliverableExt(d)): Family => familyOf(ext && !d.name.toLowerCase().endsWith(`.${ext}`) ? `${d.name}.${ext}` : d.name, d.media_type);

export interface ProseBlock {
  t: "h" | "p" | "li" | "quote" | "code" | "row";
  text: string;
  /** A list item's own number or bullet; a ticked task is `done`. */
  mark?: string;
  done?: boolean;
  /** A table's row, its first (the head) marked. */
  cells?: string[];
  head?: boolean;
}

export interface LedgerColumn {
  name: string;
  /** Its cells, as the file writes them, one a row. */
  cells: string[];
  numeric: boolean;
  /** Each number's share of the column's largest, `[0, 1]`: the bar behind it. Only the column that leads has them. */
  bars?: number[];
}

export type Tone = "" | "k" | "s" | "n" | "f" | "c" | "p";
export interface CodeLine {
  /** Its runs of one tone: words, keyword, string, number, name, comment, property. */
  runs: { t: Tone; s: string }[];
  indent: number;
  /** A change's line: added, removed, a hunk's or a file's head. */
  sign?: "+" | "-" | "@" | "f";
}

export interface PackEntry {
  name: string;
  size: number;
  folder: boolean;
  /** How many files a folder holds. */
  files: number;
}

export type Specimen =
  | { k: "prose"; title: string; blocks: ProseBlock[]; words: number; paper: "page" | "note" | "typed"; rtl: boolean }
  /** `more`: it has more rows than were read to be counted. */
  | { k: "ledger"; columns: LedgerColumn[]; rows: number; more: boolean; sheets: number; total: boolean }
  | { k: "code"; lang: string; lines: CodeLine[]; count: number }
  | { k: "diff"; lines: CodeLine[]; added: number; removed: number; files: number }
  /** `clear`: artwork on nothing. `edge`: its rim is the tone of one of the app's pages, which it would melt into. */
  | { k: "picture"; src: string; w: number; h: number; fit: "cover" | "mat"; mat: string; clear: boolean; edge: "" | "ink" | "paper" }
  | { k: "sound"; peaks: number[]; seconds: number; real: boolean }
  | { k: "film"; src: string; seconds: number; w: number; h: number; edge: "" | "ink" | "paper" }
  | { k: "folio"; src: string; pages: number; ratio: number }
  | { k: "deck"; src: string; next: string[]; slides: number; ratio: number }
  | { k: "site"; title: string; src: string; blurb: string }
  | { k: "model"; src: string; faces: number }
  | { k: "pack"; entries: PackEntry[]; files: number; size: number }
  /** `web`: a site put live, by the address it is at. */
  | { k: "release"; name: string; version: string; platform: string; icon: string; web?: true }
  /** What nothing here can draw, said plainly: what kind of file it is, its size, and a print made of its own bytes. */
  | { k: "plain"; ext: string; format: string; size: number; print: number[] };

/** The pictures a specimen holds (`blob:` addresses of this app's own small copies): let go with it. */
export function picturesOf(s: Specimen): string[] {
  const all = s.k === "deck" ? [s.src, ...s.next] : "src" in s ? [s.src] : [];
  return all.filter((u) => u.startsWith("blob:"));
}

/** How much a specimen's own addresses hold (`data:`, a drawing written out in one), in characters. */
export function heldAt(s: Specimen): number {
  const all = s.k === "deck" ? [s.src, ...s.next] : s.k === "release" ? [s.icon] : "src" in s ? [s.src] : [];
  return all.reduce((n, u) => n + (u.startsWith("data:") ? u.length : 0), 0);
}

const count = (n: number, one: string, many = `${one}s`): string => `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;

/** Seconds as a player says them: `0:08`, `12:40`, `1:02:09`. */
export function clock(seconds: number): string {
  const s = Math.max(0, Math.round(Number.isFinite(seconds) ? seconds : 0));
  const [h, m, r] = [Math.floor(s / 3600), Math.floor((s % 3600) / 60), s % 60];
  return h ? `${h}:${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}` : `${m}:${String(r).padStart(2, "0")}`;
}

/** The one measure a tile says of its file: how long, how many, how large. "" when there is none worth saying. */
export function measureOf(s: Specimen, sizeWords: (n: number) => string): string {
  switch (s.k) {
    case "prose":
      return s.words ? count(s.words, "word") : "";
    case "ledger":
      return s.sheets > 1 ? count(s.sheets, "sheet") : s.more ? `${s.rows.toLocaleString("en-US")}+ rows` : count(s.rows, "row");
    case "code":
      return s.lang;
    case "diff":
      return `+${s.added} \u2212${s.removed}`;
    case "picture":
      return s.w && s.h ? `${s.w} × ${s.h}` : "";
    case "sound":
    case "film":
      return s.seconds > 0 ? clock(s.seconds) : "";
    case "folio":
      return s.pages ? count(s.pages, "page") : "";
    case "deck":
      return s.slides ? count(s.slides, "slide") : "";
    case "site":
      return "Web page";
    case "model":
      return s.faces ? count(s.faces, "face") : "";
    case "pack":
      return count(s.files, "file");
    case "release":
      return s.platform;
    case "plain":
      return s.size ? sizeWords(s.size) : "";
  }
}
