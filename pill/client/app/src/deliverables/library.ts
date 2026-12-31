// What the Deliverables screen lists (`DeliverablesIndex.tsx`), worked out of the hub's `deliverables.list`. Pure (no
// page), so the unit tests read it as it is.

import { pageKindOf, type NormalizedPageKind } from "../asks/pageKind";
import { CAD_EXT, isCadImage, kindFor } from "./adapters/routing";
import { familyIn, type Family } from "./library/specimen";
import { deliverableExt, extensionOf, officeKindOf } from "./office/officeFormats";
import type { ExtSubject } from "./office/officeFormats";
import type { DeliverableRecord } from "./types";
import { archiveFormatOf } from "./archive/formats";
import { archivesOffered } from "./archive/offered";
import "../i18n/catalogs/en/deliverables";
import { t } from "../i18n/t";

/** One thing delivered. */
export interface Delivered {
  key: string;
  id: string;
  name: string;
  kind: Kind;
  /** What it is drawn as in the grid (`library/`), and the sprite's icon it leads with: its own kind of file's. */
  family: Family;
  glyph: string;
  /** Its ending, for a tile that is still being read. */
  ext: string;
  project: string | null;
  thread: string | null;
  /** How many versions it has had. */
  revs: number;
  at: number;
  /** A page an agent wrote (`page_create`), opened as the document it is. */
  page?: boolean;
}

export type Kind = "document" | "page" | "data" | "media" | "code" | "file";
/** The kinds in the order the filter offers them, each with its name and the sprite's icon a row leads with. */
export const KINDS: ReadonlyArray<{ kind: Kind; name: string; icon: string }> = [
  { kind: "document", get name() { return t("deliverables.library.documents"); }, icon: "i-doc" },
  { kind: "page", get name() { return t("deliverables.library.web"); }, icon: "i-globe" },
  { kind: "data", get name() { return t("deliverables.library.data"); }, icon: "i-tbl" },
  { kind: "media", get name() { return t("deliverables.library.media"); }, icon: "i-img" },
  { kind: "code", get name() { return t("deliverables.library.code"); }, icon: "i-code" },
  { kind: "file", get name() { return t("deliverables.library.files"); }, icon: "i-box" },
];
export const iconFor = (kind: Kind): string => KINDS.find((k) => k.kind === kind)!.icon;

const EXT: Record<string, Kind> = {
  md: "document", txt: "document", pdf: "document", docx: "document", doc: "document", pptx: "document", ppt: "document", rtf: "document",
  html: "page", htm: "page",
  csv: "data", tsv: "data", xlsx: "data", xls: "data", json: "data", parquet: "data",
  png: "media", jpg: "media", jpeg: "media", gif: "media", webp: "media", svg: "media", heic: "media", mp4: "media", mov: "media", webm: "media", mp3: "media", wav: "media", m4a: "media",
  diff: "code", patch: "code", js: "code", ts: "code", tsx: "code", py: "code", rs: "code", go: "code", swift: "code", kt: "code", sh: "code", sql: "code", yaml: "code", yml: "code",
  step: "file", stp: "file", iges: "file", igs: "file", dxf: "file", dwg: "file",
};

/**
 * What a file is, by its name first (an agent's `.diff` is often sent as text), then its type. The hub narrows a list by
 * the same rule (`DeliveredKind::of`): both are held to `test/fixtures/delivered-kinds.json`.
 */
export function kindOf(name: string, type = ""): Kind {
  const ext = /\.([a-z0-9]+)$/i.exec(name)?.[1]?.toLowerCase() ?? "";
  // Own keys only: `foo.constructor` ends as a name every object has.
  if (Object.hasOwn(EXT, ext)) return EXT[ext]!;
  if (type.startsWith("text/html")) return "page";
  if (isCadImage(type)) return "file";
  if (/^(image|video|audio)\//.test(type)) return "media";
  if (/csv|json|spreadsheet/.test(type)) return "data";
  if (/^text\/|pdf|word|presentation/.test(type)) return "document";
  return "file";
}

/** Endings whose own icon says more than their filter's: a sound, a film, a model and a deck. */
const GLYPH: Record<string, string> = {
  mp3: "i-speak", wav: "i-speak", m4a: "i-speak", aac: "i-speak", flac: "i-speak", ogg: "i-speak", oga: "i-speak", opus: "i-speak", weba: "i-speak",
  mp4: "i-play", mov: "i-play", webm: "i-play", m4v: "i-play", mkv: "i-play", ogv: "i-play",
  glb: "i-mesh", gltf: "i-mesh", stl: "i-mesh", obj: "i-mesh", ply: "i-mesh", step: "i-mesh", stp: "i-mesh", iges: "i-mesh", igs: "i-mesh",
  pptx: "i-rect", ppt: "i-rect", key: "i-rect",
};

/**
 * The icon a file leads with: its own kind's, else its filter's (`iconFor`). `source` as the record has it: a file its
 * maker titled in words (`Q4 deck`) still ends as the file itself does.
 */
export function glyphFor(name: string, type = "", source?: ExtSubject["source"]): string {
  const ext = deliverableExt({ name, media_type: type, source });
  if (Object.hasOwn(GLYPH, ext)) return GLYPH[ext]!;
  if (type.startsWith("audio/")) return "i-speak";
  if (type.startsWith("video/")) return "i-play";
  if (type.startsWith("model/")) return "i-mesh";
  return iconFor(kindOf(ext ? `file.${ext}` : name, type));
}

/**
 * Whether anything here draws this kind of file, by its name and type alone, before it opens: what the
 * registry answers (`resolveDeliverableAdapter`, held alike by a test) with no adapter loaded to ask it.
 */
export function previewable(name: string, type = "", source?: ExtSubject["source"]): boolean {
  const ext = deliverableExt({ name, media_type: type, source });
  return officeKindOf(type, ext) !== null || kindFor(type, ext) !== null || (archivesOffered() && archiveFormatOf(type, ext) !== null);
}

const FAMILY_GLYPH: Record<Family, string> = {
  prose: "i-doc", ledger: "i-tbl", code: "i-code", diff: "i-diff", picture: "i-img", sound: "i-speak", film: "i-play", folio: "i-book",
  deck: "i-rect", site: "i-globe", model: "i-mesh", pack: "i-box", release: "i-dl", plain: "i-box",
};
/** What a file is in the Library: what it is drawn as there, and that one's icon (a CAD model's too, though nothing draws it). */
function shownAs(d: ExtSubject): Pick<Delivered, "family" | "glyph" | "ext"> {
  const ext = deliverableExt(d) || extensionOf(d.name);
  const family = familyIn(d);
  return { family, glyph: family === "plain" && CAD_EXT.has(ext) ? "i-mesh" : FAMILY_GLYPH[family], ext };
}

const s = (v: unknown): string => (typeof v === "string" ? v : "");

export const ofRecord = (d: DeliverableRecord): Delivered => ({
  key: `d:${d.id}`,
  id: d.id,
  name: d.name,
  kind: kindOf(d.name, d.media_type),
  ...shownAs(d),
  project: d.project ?? null,
  thread: d.thread ?? (d.created_by.kind === "thread" ? s((d.created_by as { thread?: string }).thread) || null : null),
  revs: d.revision_count,
  at: Number(d.updated_at) || 0,
});

/** A page as `deliverables.list { include_pages }` says it. */
export interface DeliveredPage {
  id: string;
  title: string;
  kind?: string;
  project?: string | null;
  thread?: string | null;
  version?: number | null;
  updated_at: number;
}

/** What each kind of page is, as a file: it has no name's ending of its own. */
const PAGE_AS: Record<NormalizedPageKind, Pick<Delivered, "kind" | "family" | "glyph" | "ext">> = {
  html: { kind: "page", family: "site", glyph: "i-globe", ext: "html" },
  markdown: { kind: "document", family: "prose", glyph: "i-doc", ext: "md" },
  text: { kind: "document", family: "prose", glyph: "i-doc", ext: "txt" },
};

export const ofPage = (p: DeliveredPage): Delivered => ({
  key: `p:${p.id}`,
  id: p.id,
  name: p.title,
  ...PAGE_AS[pageKindOf(p.kind)],
  project: p.project ?? null,
  thread: p.thread ?? null,
  revs: p.version ?? 1,
  at: Number(p.updated_at) || 0,
  page: true,
});

/** What is read of a list so far, newest first, and where to read on from (null: it is whole). */
export interface Listing {
  items: Delivered[];
  cursor: string | null;
}

/** The list's one order, as the hub reads it: newest first, then by id. */
const byNewest = (a: Delivered, b: Delivered): number => b.at - a.at || (a.id < b.id ? 1 : a.id > b.id ? -1 : 0);

/** One answer of a hub that pages the list: its deliverables and pages, in the one order. */
export function listingOf(res: { deliverables: readonly DeliverableRecord[]; pages?: readonly DeliveredPage[]; next_cursor?: string | null }): Listing {
  return { items: [...res.deliverables.map(ofRecord), ...(res.pages ?? []).map(ofPage)].sort(byNewest), cursor: res.next_cursor ?? null };
}

/** The next page under what is held. One that moved up since it was held stays where it stands now. */
export function joinOlder(had: Listing, older: Listing): Listing {
  const held = new Set(had.items.map((d) => d.key));
  return { items: [...had.items, ...older.items.filter((d) => !held.has(d.key))].sort(byNewest), cursor: older.cursor };
}

/**
 * The top read again over what is held, as deep as it is loaded: what the new top spans is as it says (one gone from it
 * is gone), what is older stays. So much new that the top no longer reaches what is held leaves a gap between the two:
 * the list starts again from the top, never skipping what lies in it.
 */
export function refreshTop(had: Listing, top: Listing): Listing {
  const last = top.items.at(-1);
  const newest = had.items[0];
  if (!top.cursor || !last || !newest || byNewest(last, newest) < 0) return top;
  const now = new Set(top.items.map((d) => d.key));
  return { items: [...top.items, ...had.items.filter((d) => !now.has(d.key) && byNewest(d, last) > 0)], cursor: had.cursor };
}

/**
 * What a list cut at the newest `most` says of itself, so an older delivery is never taken for one that is not there.
 * Nothing when it is whole (`most` 0). `narrowed`: a search or a kind is chosen; `found`: something of it is shown.
 */
export function partialNote(most: number, narrowed = false, found = true): string {
  if (!most) return "";
  if (!found) return t("deliverables.library.noMatchIn", { n: String(most) });
  return narrowed ? t("deliverables.library.fromNewest", { n: String(most) }) : t("deliverables.library.showingNewest", { n: String(most) });
}

/**
 * Overlapping reads kept in order: called as a read goes out, it gives what to ask as its answer lands, true unless a
 * read that went out later has landed already. A slow read is only dropped for a newer answer, never for a newer ask.
 */
export function inOrder(): () => () => boolean {
  let asked = 0;
  let landed = 0;
  return () => {
    const n = ++asked;
    return () => n > landed && ((landed = n), true);
  };
}

export interface Span {
  key: "today" | "week" | "earlier";
  name: string;
  items: Delivered[];
}

const DAY = 86_400_000;

/** Whether each of `words` (lower case, split at spaces: as the hub reads a search) is in `text`. */
const holds = (text: string, words: readonly string[]): boolean => words.every((w) => text.includes(w));
const wordsOf = (q: string): string[] => q.toLowerCase().split(/\s+/).filter(Boolean);
/** Whether a search finds a file by its name alone, which is all a hub reads of it. */
export const named = (d: Delivered, q: string): boolean => holds(d.name.toLowerCase(), wordsOf(q));

/**
 * Newest first, under Today, This week and Earlier (none drawn empty); `q` (each of its words, as the hub reads it) and
 * `kind` narrow it. `from`: where a file came from in words (its thread's title), so a search finds a file by the work it
 * came out of as well as by its name.
 */
export function spans(all: readonly Delivered[], now: number, q = "", kind: Kind | "all" = "all", from: (d: Delivered) => string = () => ""): Span[] {
  const want = wordsOf(q);
  const shown = all.filter((d) => (kind === "all" || d.kind === kind) && (!want.length || holds(`${d.name}\n${from(d)}`.toLowerCase(), want))).sort(byNewest);
  const start = new Date(now);
  start.setHours(0, 0, 0, 0);
  const today = start.getTime();
  const out: Span[] = [
    { key: "today", name: t("deliverables.library.today"), items: shown.filter((d) => d.at >= today) },
    { key: "week", name: t("deliverables.library.thisWeek"), items: shown.filter((d) => d.at < today && d.at >= today - 6 * DAY) },
    { key: "earlier", name: t("deliverables.library.earlier"), items: shown.filter((d) => d.at < today - 6 * DAY) },
  ];
  return out.filter((x) => x.items.length);
}

/** Where a file stands, once its own record is read. */
export interface Standing {
  /** The live revision's number: never a proposal's, which the list's own count includes. */
  rev: number;
  proposals: number;
  notes: number;
}

/** A file's standing as tokens, the ones that say nothing left out: `Proposal`, `Rev 2`, `3 notes`. */
export function standingTokens(st: Standing | null): { key: "proposal" | "rev" | "notes"; words: string }[] {
  if (!st) return [];
  const out: { key: "proposal" | "rev" | "notes"; words: string }[] = [];
  if (st.proposals > 0) out.push({ key: "proposal", words: st.proposals === 1 ? t("deliverables.rev.proposal") : t("deliverables.rev.proposals", { n: String(st.proposals) }) });
  if (st.rev > 1) out.push({ key: "rev", words: t("deliverables.rev.is", { n: String(st.rev) }) });
  if (st.notes > 0) out.push({ key: "notes", words: st.notes === 1 ? t("deliverables.note.oneNote") : t("deliverables.note.many", { n: String(st.notes) }) });
  return out;
}

/** How the Library is laid out, this device's own choice: the grid until it picks the list. */
export type LibraryView = "grid" | "list";
const VIEW_KEY = "pill.deliverables.view";
export function readLibraryView(): LibraryView {
  try {
    return globalThis.localStorage?.getItem(VIEW_KEY) === "list" ? "list" : "grid";
  } catch {
    return "grid";
  }
}
export function keepLibraryView(v: LibraryView): void {
  try {
    globalThis.localStorage?.setItem(VIEW_KEY, v);
  } catch {
    // Not kept: the grid again next time.
  }
}
