// When a file in the Library is read, and what is kept of it. A tile asks as it comes near the screen and stops asking as
// it leaves: a fling past two hundred files opens the few it comes to rest on. At most a few files are read at once, the
// heavy ones (a PDF, a deck, a film, a model) one at a time; a read whose tile has gone is dropped before it starts and
// stopped if it has. The specimen it gives is kept by its live revision, so scrolling back draws at once; past a bound
// the ones longest unseen go, their pictures with them.

import { fetchBounded, textOf } from "../adapters/shared";
import { isGzip, PREVIEW_MOST, TEXT_MOST } from "../adapters/safety";
import { readData } from "../adapters/tabular";
import { rangeReadOf } from "../adapters/longText";
import { fileAddressOf, TOO_LARGE_TO_SHOW } from "../hubBridge";
import { dropLocalFile, holdLocalFile, localFileOf } from "../localBytes";
import { deliverableExt } from "../office/officeFormats";
import { sharedOfficeWasm } from "../office/wasmClient";
import { providerNameOf } from "../providerUrl";
import { parseReleasePayload, releasePlatformLabel, versionSummary, webDeployEnvLabel, webDeployStatusLabel } from "../release/releaseTypes";
import type { DeliverableDetail, DeliverableRecord, DeliverableRevisionRecord } from "../types";
import { DATA_MOST, TooLarge } from "./bounds";
import { readCode, readDiff } from "./code";
import { askOffice, officeBytes, openWorkbook, sitDeck, sitFilm, sitFolio, sitModel, sitPicture, sitSite, sitSound, type Sitter } from "./darkroom";
import { laneOf, passing, shelf, slowly, tray, turns, Unread, watch } from "./keep";
import { goesOn, readLedger, sheetTable } from "./ledger";
import { readPack, tarEntries, tarGzEntries, zipEntries } from "./pack";
import { readPlain } from "./plain";
import { readMarkdown, readText, readWord, rtfText } from "./prose";
import { familyIn, type Family, type Specimen } from "./specimen";

// ------------------------------------------------------------------------------------------------ one file

/** The most of an archive read for its directory; past it, it is said by its kind and size. */
const PACK_MOST = 48 << 20;
/** The most a gzipped one is unpacked, passed over and never held. */
const PACK_UNPACKED_MOST = 512 << 20;
/** A film or a recording on another origin is read whole into this device to be played: only one this small, for a tile. */
const COPY_MOST = 32 << 20;

/** The start of a text file, at most `most` bytes, whatever its size: a log of 2 GB is read by its first lines. */
async function opening(s: Sitter, most: number): Promise<string> {
  if (s.size <= most) return textOf(await s.bytes(most));
  const got = await rangeReadOf(s.url, s.signal)(0, most);
  return textOf(got.bytes);
}

async function sit(family: Family, s: Sitter): Promise<Specimen> {
  switch (family) {
    case "prose": {
      if (s.ext === "rtf" || /rtf/.test(s.mime)) return { ...readText(rtfText(new TextDecoder("latin1").decode(await s.bytes(TEXT_MOST))), s.name), paper: "page" };
      if (/^do[ct]/.test(s.ext) || /wordprocessing|msword/.test(s.mime)) {
        const bytes = await officeBytes(s);
        const got = await askOffice(() => sharedOfficeWasm().inspectDocument(bytes));
        if (!got.document) throw new Error("Not a document");
        return readWord(got.document, s.name);
      }
      const t = await opening(s, PREVIEW_MOST);
      const read = s.ext === "txt" || (!s.ext && !/markdown/.test(s.mime)) ? readText(t, s.name) : readMarkdown(t, s.name);
      // Words are counted over the whole of it, or not said.
      return s.size > PREVIEW_MOST ? { ...read, words: 0 } : read;
    }
    case "ledger": {
      if (/^xl/.test(s.ext) || /spreadsheet|ms-excel/.test(s.mime)) {
        const book = await openWorkbook(s);
        const table = sheetTable(book.grid);
        // Its head is no row of it; past the ones read there is one more at the least.
        return readLedger(table, Math.max(table.rows.length, book.more ? book.rows : book.rows - 1), book.sheets, book.more);
      }
      const json = /json|sarif/.test(s.ext + s.mime);
      const bytes = await s.bytes(json ? 8 << 20 : DATA_MOST);
      const data = readData(bytes, s.ext, s.name, s.mime);
      if (!data) return readPlain(s.name, s.ext, s.size, bytes.subarray(0, HEAD));
      // JSON that is a list of like things is a table; any other is read as it is written.
      if (json && (data.table.rows.length < 3 || data.table.columns.length < 2)) return readCode(textOf(bytes), s.ext ? s.name : `${s.name}.json`);
      return readLedger(data.table, data.table.rows.length, 1, goesOn(data.table));
    }
    case "code":
      return readCode(await opening(s, PREVIEW_MOST), s.name);
    case "diff":
      return readDiff(await opening(s, TEXT_MOST));
    case "picture":
      return sitPicture(s);
    case "sound":
      return sitSound(s);
    case "film":
      return sitFilm(s);
    case "folio":
      return sitFolio(s);
    case "deck":
      return sitDeck(s);
    case "site":
      return sitSite(s);
    case "model":
      return sitModel(s);
    case "pack": {
      const bytes = await s.bytes(PACK_MOST);
      const entries = zipEntries(bytes) ?? (isGzip(bytes) ? await tarGzEntries(bytes, PACK_UNPACKED_MOST, s.signal) : tarEntries(bytes));
      if (!entries?.length) return readPlain(s.name, s.ext, s.size, bytes.subarray(0, HEAD));
      return readPack(entries, s.size);
    }
    case "release": {
      const r = parseReleasePayload(JSON.parse(textOf(await s.bytes(1 << 20))));
      if (!r) return readPlain(s.name, s.ext, s.size);
      if (r.kind === "web_deploy") return { k: "release", name: r.target_domain ?? r.name, version: webDeployEnvLabel(r.environment), platform: webDeployStatusLabel(r.status), icon: "", web: true };
      return { k: "release", name: r.name, version: versionSummary(r), platform: releasePlatformLabel(r), icon: r.icon_png_base64 ? `data:image/png;base64,${r.icon_png_base64}` : "" };
    }
    case "plain":
      return readPlain(s.name, s.ext, s.size, await firstBytes(s));
  }
}

/** How much of a file nothing draws is read: enough for its kind and its print. */
const HEAD = 65_536;
/** A file's first bytes, whatever its size. */
async function firstBytes(s: Sitter): Promise<Uint8Array> {
  return s.size <= HEAD ? s.bytes(HEAD) : (await rangeReadOf(s.url, s.signal)(0, HEAD)).bytes;
}

type Address = Awaited<ReturnType<typeof fileAddressOf>>;
/** Where a deliverable's file is read. Over a relay it is read as this is asked: no more of it than a card shows, and no further once its tile has gone. */
const hubs = (d: DeliverableRecord, head: DeliverableRevisionRecord | null, signal: AbortSignal): Promise<Address> => fileAddressOf(d, head, undefined, { stopped: () => signal.aborted, card: true });

/** A file read into its specimen: its live revision alone, never a proposal's. What can't be drawn is said by its kind. */
async function readSpecimen(d: DeliverableRecord, head: DeliverableRevisionRecord | null, signal: AbortSignal, addressOf: typeof hubs): Promise<Specimen> {
  const ext = deliverableExt(d);
  const family = familyIn(d, ext);
  let size = head?.byte_size ?? 0;
  const key = specimenKey(d, head);
  let address: Address;
  try {
    address = await addressOf(d, head, signal);
  } catch (e) {
    if (e instanceof Error && e.message === TOO_LARGE_TO_SHOW) return readPlain(d.name, ext, size);
    throw e;
  }
  // A page has no revision to say its size: the bytes held for it do.
  if (!head) size = localFileOf(address.url)?.size ?? size;
  const drop: string[] = address.local ? [address.url] : [];
  const made = tray();
  try {
    if (signal.aborted) throw new DOMException("Aborted", "AbortError");
    // A player can't load another origin's address under the page's policy: a small file is read here first.
    if (address.crossOrigin && (family === "film" || family === "sound")) {
      if (size > COPY_MOST) return readPlain(d.name, ext, size);
      const got = await fetchBounded(address.url, COPY_MOST, signal);
      if (got.s === "big") return readPlain(d.name, ext, size);
      if (got.s !== "ok") throw new Unread(got.s === "no" ? got.why : "Not read");
      address = { url: holdLocalFile(new Blob([got.bytes as BlobPart], { type: d.media_type }), { type: d.media_type }), local: true };
      drop.push(address.url);
    }
    const url = address.url;
    const bytes = async (most: number): Promise<Uint8Array> => {
      if (size > most) throw new TooLarge();
      const got = await fetchBounded(url, most, signal);
      if (got.s === "ok") return got.bytes;
      throw got.s === "big" ? new TooLarge() : new Unread(got.s === "no" ? got.why : "Not read");
    };
    const sitter: Sitter = { name: d.name, ext, mime: d.media_type.split(";")[0]!.trim().toLowerCase(), url, streams: !address.local && !address.crossOrigin, size, signal, bytes, hold: made.hold, timed: (run) => slow.during(key, run), late: () => slow.mark(key) };
    try {
      const told = slow.told(key);
      if (told === "begun") throw new Unread("Being drawn in another tab");
      if (told === "slow" || underWay.shut(key)) return readPlain(d.name, ext, size, await firstBytes(sitter));
      const read = await underWay.during(key, () => sit(family, sitter));
      made.keep(read);
      return read;
    } catch (e) {
      made.spill();
      if (signal.aborted || passing(e)) throw e;
      // Too large, damaged, or in a form nothing here reads: said by what it is, never an empty tile. Its first bytes
      // are read for that; when even they can't be, it was the line and not the file.
      return readPlain(d.name, ext, size, await firstBytes(sitter));
    }
  } finally {
    for (const u of drop) dropLocalFile(u);
  }
}

// ------------------------------------------------------------------------------------------------ asking

const line = turns();
const kept = shelf();
const underWay = watch(() => globalThis.sessionStorage ?? null);
const slow = slowly(() => globalThis.localStorage ?? null);
// Left, reloaded or put away, the app may end with files half read, and none of them stopped it.
const rest = (yes: boolean) => (underWay.rest(yes), slow.rest(yes));
globalThis.addEventListener?.("pagehide", () => rest(true));
globalThis.addEventListener?.("pageshow", () => rest(false));
globalThis.document?.addEventListener("visibilitychange", () => rest(document.hidden));
if (globalThis.document?.hidden) rest(true);

/** What a specimen is kept under: the file, and the revision that is live. */
export const specimenKey = (d: Pick<DeliverableRecord, "id" | "rev">, head: Pick<DeliverableRevisionRecord, "id"> | null): string => `${d.id}|${head?.id ?? `r${d.rev}`}`;

/** A file that could not be reached, said by its kind alone. */
const unreached = (d: DeliverableRecord, head: DeliverableRevisionRecord | null): Specimen => {
  const product = providerNameOf(d);
  return product ? { k: "plain", ext: "", format: product, size: 0, print: [] } : readPlain(d.name, deliverableExt(d), head?.byte_size ?? 0);
};

/** When a file that could not be reached is tried again, while its tile is near the screen. */
const AGAIN_MS = [4_000, 15_000, 60_000];

/** Keeps `ask`, to be called once as the list is next read (every so often, line lost or not); the function returned forgets it. */
export type Missed = (ask: () => void) => () => void;

/** Hears a specimen. `fresh`: it was read for this asker, not kept from before. `reached`: false for a file's kind alone, given until it can be read. */
export type Heard = (s: Specimen, fresh: boolean, reached: boolean) => void;

/**
 * A file's specimen, from the shelf or read in its turn. `on` hears it, or its kind alone until it can be reached, unless the asker has let go: the function returned stops a read that is waiting or under way, and
 * lets go of the specimen drawn. One the line still fails after the last of `AGAIN_MS` is left to `missed`, to be read
 * once more as the list is next read. One that is `Unread` by then (refused, or out of time in its engine) is not: the
 * list is read however the file does, and it would be opened again for as long as its tile is near.
 */
export function askSpecimen(detail: Pick<DeliverableDetail, "deliverable" | "head">, on: Heard, missed?: Missed, addressOf = hubs): () => void {
  const { deliverable: d, head } = detail;
  const key = specimenKey(d, head);
  const ctl = new AbortController();
  let letGo: (() => void) | null = null;
  const give = (fresh: boolean) => {
    const got = kept.hold(key);
    if (!got) return false;
    letGo = got.letGo;
    on(got.s, fresh, true);
    return true;
  };
  let tries = 0;
  let again: ReturnType<typeof setTimeout> | undefined;
  let forget: (() => void) | undefined;
  const read = (): void =>
    void line
      // Kept as it is read, asked for still or not: one whose tile left at the last moment is there when it is back.
      .take(laneOf(familyIn(d), head?.byte_size ?? 0), ctl.signal, () => readSpecimen(d, head, ctl.signal, addressOf).then((s) => kept.keep(key, s)))
      .then(() => void (ctl.signal.aborted || give(true)))
      .catch((e: unknown) => {
        if (ctl.signal.aborted) return;
        // Not reached (its machine away, the line down): its kind, drawn but never kept, and read again while it is looked at.
        if (!tries) on(unreached(d, head), true, false);
        if (tries < AGAIN_MS.length) again = setTimeout(read, AGAIN_MS[tries++]);
        else if (!(e instanceof Unread)) forget = missed?.(read);
      });
  if (!give(false)) read();
  return () => {
    ctl.abort();
    clearTimeout(again);
    forget?.();
    letGo?.();
  };
}

/** What the list says of a page an agent wrote: `ext` is what it is written in. */
export interface PageAsked {
  id: string;
  name: string;
  ext: string;
  revs: number;
}
const PAGE_TYPE: Record<string, string> = { html: "text/html", txt: "text/plain", md: "text/markdown" };

/**
 * A page's specimen: its words, which `read` gives, held on this device as the file they are opened as (`DeliverableView`)
 * and read by the same rules and to the same bounds as any other file's.
 */
export function askPage(page: PageAsked, read: () => Promise<string>, on: Heard, missed?: Missed): () => void {
  const type = PAGE_TYPE[page.ext] ?? "text/plain";
  const name = page.name.toLowerCase().endsWith(`.${page.ext}`) ? page.name : `${page.name}.${page.ext}`;
  const file: DeliverableRecord = { id: page.id, name, media_type: type, source: { kind: "artifact", attachment: "" }, scope: "owner", revision_count: page.revs, archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: page.revs, created_rev: 0 };
  return askSpecimen({ deliverable: file, head: null }, on, missed, async () => ({ url: holdLocalFile(new Blob([await read()], { type }), { type }), local: true }));
}
