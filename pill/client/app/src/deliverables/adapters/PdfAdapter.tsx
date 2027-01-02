// PDF (`kind: "pdf"`), by `pdfjs-dist` (6.5.438) with its worker bundled by Vite as a local ES worker
// (`?worker`): nothing is fetched from a CDN, and no font, CMap, ICC or WASM address is given, so pdf.js loads nothing
// but the file itself. A stream address is read by HTTP Range a part at a time as pages are drawn (`pdfRange.ts`, a
// range transport that mints its ticket again when it runs out mid-document; `disableStream` and `disableAutoFetch`:
// the whole file is never streamed in), so a 2,000-page PDF shows its first page at once. pdf.js 6 has no `eval` path left to turn off (`isEvalSupported` is gone from
// its options). One page at a time on a high-DPI canvas (at most `MAX_CANVAS_PIXELS`, then scaled up by CSS) with
// pdf.js's selectable text layer over it; page navigation (0-based `page_index` on the wire, 1-based for people), zoom
// 25% to 400% or fit to width, search across the document, the outline reported to the navigator, and true paper (the
// page is never inverted; Dim paper only dims it). Chosen words on a page become a `page` selector with their quote and
// a normalized `rect`, whether Notes is open or not. With the surface's Notes open (`notesOpen`) the page
// itself annotates, with no mode button: a click off the text pins the page, a drag off the text boxes a region.
// A mouse or a trackpad chooses words through `textglide` (`pdfWords.ts`), column by column; a finger, a pen and Firefox
// choose them as the browser does over the text layer.
// Notes are pinned on their page and choosing one goes there.
// Edit (`../pdf`, where a save can land) lends the page to Pill's PDF editor: its own engine (`pill-pdf-wasm`) loads
// then, in a worker of its own, never while reading; each staged edit's bytes are drawn here in place of the
// revision's, drawn aside and copied in so the page never blinks.

import { localFileOf, localRangeOf, type HeldRange } from "../localBytes";
import { useDeliverableHost } from "../hostContext";
import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { PDFDocumentProxy, PDFPageProxy } from "pdfjs-dist";
import type { PdfTextItemLike } from "textglide";
import type { DeliverableAdapter, DeliverableAdapterProps, NormalizedRect, OutlineItem } from "./types";
import { capabilitiesFor, handles } from "./routing";
import { emitIfValid, pageSelector, rectFrom } from "./selectors";
import { FieldClear, Glyph, Notice, Tool, ToolGroup, fractionIn, isControl, notesOfKind } from "./shared";
import { MAX_CANVAS_PIXELS } from "./safety";
import { typingIn } from "../../shell/typing";
import { reachTracker } from "./pinReach";
import { attachPinch, type Pinch } from "../pinch";
import { createPdfSwipe, sidewaysRoom } from "../pdf/pdfSwipe";
import { canvasScale, pdfFindOnAsk } from "./docs";
import { isTicketAddress, rangeMayRemint, readRanOut, remintGuard, sharedRemint, viewKey } from "./remint";
import { RANGE_CHUNK, RangeReader } from "./pdfRange";
import { TEXT_PICK_TOOLS, createPdfWords, inField, itemsMatch, lineBoxes, union, watchGlide } from "./pdfWords";
import { createPdfEditController, isOversizedPdfRevision, readHeldPdfBytes, sharedPdfBytes } from "../pdf/pdfEditController";
import { annotationRows, marksAfter, objectWord, wheelZoom, zoomKey, type PdfAnnotRow, type PdfMarkIn, type Rect, type Rgb } from "../pdf/pdfEditController";
import { PdfChromeTools, PdfEditToolbar, PdfFormFieldSheet, PdfRailToggle, PdfThumbRail, PdfZoomMenu, type ZoomPick } from "../pdf/PdfEditToolbar";
import { PdfPageOverlay } from "../pdf/PdfPageOverlay";
import { PdfPageOrganizer } from "../pdf/PdfPageOrganizer";
import { PdfSignaturePad } from "../pdf/PdfSignaturePad";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";
import "textglide/styles.css";
import "../pdf/pdf-editor.css";

type Pdfjs = typeof import("pdfjs-dist");

export const ZOOM_MIN = 0.25;
export const ZOOM_MAX = 4;
/** The most outline entries reported (a generated PDF can hold tens of thousands). */
const OUTLINE_MOST = 500;
/** The most pages read for their annotations while the PDF is only read (the rail's Annotations list). */
const ANNOT_SCAN_PAGES = 200;
/** A zoom step: the buttons', and Cmd/Ctrl with + or -. */
const ZOOM_STEP = 1.25;

let lib: Promise<Pdfjs> | undefined;
/**
 * pdf.js and its worker, loaded the first time a PDF is opened. The worker is the package's own build, bundled by
 * Vite into the app (`?worker`, an ES module worker, `worker.format: "es"`): one for the session, shared by every
 * document, never loaded from anywhere else.
 */
function pdfjs(): Promise<Pdfjs> {
  lib ??= Promise.all([import("pdfjs-dist"), import("pdfjs-dist/build/pdf.worker.min.mjs?worker")])
    .then(([p, w]) => {
      if (!p.GlobalWorkerOptions.workerPort) p.GlobalWorkerOptions.workerPort = new w.default({ name: "pdfjs" });
      return p;
    })
    .catch((e: unknown) => {
      lib = undefined;
      throw e;
    });
  return lib;
}

/**
 * Loading tasks being destroyed, each by its teardown's promise, when its `destroy()` was called (null while it still
 * waits on opens) and what settles once it is (`begun`, so a document waiting on it times itself from then). pdf.js
 * shares one worker port among every document, and refuses a new one while any task's teardown is still under way ("the
 * worker is being destroyed"): a view opening bytes already in memory (Compare's other side mounted again over cached
 * bytes) would otherwise race the view it replaces.
 */
type Teardown = { began: number | null; begun: Promise<void> };
const destroying = new Map<Promise<void>, Teardown>();
/**
 * An open under way: what settles once it has (either way), and when it last moved: when it began, or when a part it
 * reads by HTTP Range last came in (`progressed`). One reading parts over a slow line is opening, not hung; one let go
 * for hung that reads a part again is tracked again from then.
 */
type Open = { settled: Promise<void>; since: number };
/**
 * Documents opening on that port, each by the promise its open gave (settled, it is let go). The other way round from
 * `destroying`: a teardown begun while another document opens (an edit's earlier draw let go while a newer one, or
 * another view, is mid-open) waits for that open before it destroys, so it never tears the shared worker down under it.
 */
const opening = new Map<Promise<unknown>, Open>();
/**
 * How long a document waits on teardowns, or a teardown on opens, before it goes ahead: one never settling holds none.
 * An open is waited on for at most this long since it last moved (began, or read a part), by every teardown together:
 * one still longer is let go, so a hung open costs the first teardown its wait and no later one anything.
 */
const TEARDOWN_WAIT_MS = 5_000;
/**
 * An open under way, tracked until it settles either way; `progressed` (given to `open`) says it moved. A part in while
 * it is unsettled tracks it again if a teardown let it go for hung meanwhile (`othersOpen`): a later teardown waits on it
 * once more. Settled, it is let go for good: the parts its pages read after it opened track nothing.
 */
function trackOpen<T>(open: (progressed: () => void) => Promise<T> | null): Promise<T> | null {
  let o: Open | undefined;
  let done = false;
  const p: Promise<T> | null = open(() => {
    if (!o || !p || done) return;
    o.since = Date.now();
    opening.set(p, o);
  });
  if (!p) return p;
  const settled = p.then(
    () => undefined,
    () => undefined,
  );
  o = { settled, since: Date.now() };
  opening.set(p, o);
  void settled.then(() => {
    done = true;
    opening.delete(p);
  });
  return p;
}
/**
 * The opens other than `own` (the task's own open, which its teardown is there to end) still waited on at `now`: one
 * that has not moved for `TEARDOWN_WAIT_MS` is past waiting on, and let go here until it reads a part again (`trackOpen`).
 */
function othersOpen(own: unknown, now = Date.now()): Open[] {
  const out: Open[] = [];
  for (const [p, o] of opening) {
    if (p === own) continue;
    if (now - o.since >= TEARDOWN_WAIT_MS) opening.delete(p);
    else out.push(o);
  }
  return out;
}
/**
 * Waits until no document but `own` is opening, at most `TEARDOWN_WAIT_MS`: woken by the first of those opens all
 * settled, the oldest of them past waiting on, or the wait's own bound; each round's timer cleared. Each round reads the
 * clock once: every open it keeps still has wait left at that `now`, so `left` runs out only at the bound, and an open
 * last moved no later than this wait began is let go by then (never kept a millisecond short, then gone ahead without).
 */
async function opensSettled(own: unknown): Promise<void> {
  const until = Date.now() + TEARDOWN_WAIT_MS;
  for (;;) {
    const now = Date.now();
    const others = othersOpen(own, now);
    if (others.length === 0) break;
    const left = Math.min(until, ...others.map((o) => o.since + TEARDOWN_WAIT_MS)) - now;
    if (left <= 0) break;
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([Promise.all(others.map((o) => o.settled)), new Promise<void>((r) => (timer = setTimeout(r, left)))]);
    } finally {
      clearTimeout(timer);
    }
  }
}
function destroyTask(t: { destroy(): Promise<void>; promise?: Promise<unknown> } | undefined): void {
  if (!t) return;
  let begin!: () => void;
  const state: Teardown = { began: null, begun: new Promise<void>((r) => (begin = r)) };
  // One that throws rather than rejects is a teardown that ended.
  const run = async () => ((state.began = Date.now()), begin(), t.destroy());
  // Nothing else opening: called at once, as before. Else once those opens have settled; tracked from now either way,
  // so a document opening meanwhile waits for this teardown in turn.
  const done = (othersOpen(t.promise).length > 0 ? opensSettled(t.promise).then(run) : run()).catch(() => undefined);
  destroying.set(done, state);
  void done.finally(() => destroying.delete(done));
}
/**
 * Opens a document once every teardown under way has ended: `open` runs in the same turn the last one is seen gone, so
 * no teardown begun in between can race it, and its open is tracked from that turn. Bounded: it waits `TEARDOWN_WAIT_MS`
 * from its own call, and from the latest `destroy()` called, so a teardown that spent its own wait on a slow open is
 * never cut off mid-destroy. One still waiting on opens gives no clock until its `destroy()` is called (it is woken
 * then, and times itself from it); past twice the wait from its own call it opens anyway (a failure then says so).
 */
async function openAfterTeardowns<T>(open: (progressed: () => void) => Promise<T> | null): Promise<T | null> {
  const from = Date.now();
  const most = from + 2 * TEARDOWN_WAIT_MS;
  while (destroying.size > 0) {
    const states = [...destroying.values()];
    const waiting = states.filter((s) => s.began === null);
    const until = waiting.length > 0 ? most : Math.min(most, Math.max(from, ...states.map((s) => s.began ?? from)) + TEARDOWN_WAIT_MS);
    const left = until - Date.now();
    if (left <= 0) break;
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      await Promise.race([Promise.all([...destroying.keys()]), ...waiting.map((s) => s.begun), new Promise<void>((r) => (timer = setTimeout(r, left)))]);
    } finally {
      clearTimeout(timer);
    }
  }
  return trackOpen(open);
}

/** A PDF outline's entries as the navigator's, each pointing at its page (0-based) where it names one. */
async function outlineOf(doc: PDFDocumentProxy): Promise<OutlineItem[]> {
  const raw = await doc.getOutline().catch(() => null);
  if (!raw) return [];
  let count = 0;
  const pageOf = async (dest: string | unknown[] | null): Promise<number | null> => {
    try {
      const explicit = typeof dest === "string" ? await doc.getDestination(dest) : dest;
      const ref = Array.isArray(explicit) ? explicit[0] : null;
      // Only a page the file has: a bare number past its end (or a broken one) points nowhere.
      const real = (n: unknown) => (typeof n === "number" && Number.isInteger(n) && n >= 0 && n < doc.numPages ? n : null);
      if (typeof ref === "number") return real(ref);
      if (ref && typeof ref === "object") return real(await doc.getPageIndex(ref as Parameters<PDFDocumentProxy["getPageIndex"]>[0]));
    } catch {
      // A broken destination: the entry is kept, pointing nowhere.
    }
    return null;
  };
  type Raw = { title: string; dest: string | unknown[] | null; items: Raw[] };
  const walk = async (items: Raw[], depth: number): Promise<OutlineItem[]> => {
    const out: OutlineItem[] = [];
    for (const it of items) {
      if (count >= OUTLINE_MOST) break;
      const id = `o${count++}`;
      const page = await pageOf(it.dest);
      const children = it.items?.length ? await walk(it.items, depth + 1) : [];
      out.push({ id, title: it.title || t("deliverables.brief.untitled"), depth, ...(page !== null ? { selector: pageSelector(page) } : {}), ...(children.length ? { children } : {}) });
    }
    return out;
  };
  return walk(raw as Raw[], 1);
}

function PdfView(props: DeliverableAdapterProps): JSX.Element {
  const [doc, setDoc] = createSignal<PDFDocumentProxy | null>(null, { ownedWrite: true });
  const [failed, setFailed] = createSignal<string | null>(null, { ownedWrite: true });
  /** A part of the open document that could not be read (asked again already): the document stays, and Try again
   * reads it once more. */
  const [partLost, setPartLost] = createSignal<(() => void) | null>(null, { ownedWrite: true });
  const [page, setPage] = createSignal(0, { ownedWrite: true });
  /** The PDF's bookmarks: the navigator's outline, and the Thumbnails rail's Outline panel. */
  const [outline, setOutline] = createSignal<OutlineItem[]>([], { ownedWrite: true });
  const [zoom, setZoom] = createSignal(1, { ownedWrite: true });
  const [fitWidth, setFitWidth] = createSignal(true, { ownedWrite: true });
  /** Fit page (the zoom menu's): the whole page in the view, its width and its height. */
  const [fitPage, setFitPage] = createSignal(false, { ownedWrite: true });
  const [width, setWidth] = createSignal(800, { ownedWrite: true });
  const [height, setHeight] = createSignal(600, { ownedWrite: true });
  const [size, setSize] = createSignal<{ w: number; h: number } | null>(null, { ownedWrite: true });
  /** Notes is open and the file can take notes: a click or a drag off the text pins or boxes the page. */
  const annotating = () => !!props.notesOpen && !props.readOnly && props.placement !== "inline" && !edit.active();
  const [drag, setDrag] = createSignal<{ x0: number; y0: number; x1: number; y1: number } | null>(null, { ownedWrite: true });
  const [query, setQuery] = createSignal("");
  const [hits, setHits] = createSignal<number[] | null>(null, { ownedWrite: true });
  const [searching, setSearching] = createSignal(false, { ownedWrite: true });
  /** The tool row's width as last measured (0 before the first measure). */
  const [rowW, setRowW] = createSignal(0, { ownedWrite: true });
  let root: HTMLDivElement | undefined;
  /**
   * A row too narrow for the Find field (a phone, the Side Panel, a tablet upright, a side of Compare) is one line: Find
   * is a glyph at its end, its field drawn under the row while it is asked for (docs.ts `pdfFindOnAsk`).
   */
  const findOnAsk = createMemo(() => pdfFindOnAsk(props.placement, rowW()));
  /** A phone's row leaves out what says nothing yet: Fit width is drawn there once the page is zoomed. */
  const phone = () => props.placement === "mobile";
  const [finding, setFinding] = createSignal(false, { ownedWrite: true });
  /** The field is drawn while it is asked for, and while it still holds a word (typed in a wide row since narrowed). */
  const findOpen = () => finding() || query() !== "";
  /**
   * Thumbnails, beside the page on a wide view of more than one page: collapsed until asked for (the page keeps the
   * room), and put away when the view narrows.
   */
  const [rail, setRail] = createSignal(false, { ownedWrite: true });
  const railRoom = createMemo(() => !phone() && props.placement !== "inline" && props.placement !== "compare" && rowW() >= 720);
  let findField: HTMLInputElement | undefined;
  let view: HTMLDivElement | undefined;
  /** The same element as a signal, for what listens on it: a notice takes the view away, and another is made after. */
  const [viewEl, setViewEl] = createSignal<HTMLDivElement | null>(null, { ownedWrite: true });
  let canvas: HTMLCanvasElement | undefined;
  let textHost: HTMLDivElement | undefined;
  let pageBox: HTMLDivElement | undefined;
  let glideHost: HTMLDivElement | undefined;
  const pages = () => doc()?.numPages ?? 0;
  const notes = createMemo(() => notesOfKind(props.notes, "page"));
  const onPage = createMemo(() => notes().filter((m) => m.sel.page_index === page()));

  // ---------------------------------------------------------------- open
  const host = useDeliverableHost();
  /**
   * One re-mint per view (the file and revision drawn), only for an answer that says the ticket ran out (404, 410), and
   * never reset by the address the re-mint itself gives: an address the hub refuses for good (a peer
   * it doesn't serve) settles on the error after one more try, never mints again and again.
   */
  const guard = remintGuard();
  /** One re-mint of each address that ran out, shared by the document's parts and Edit's whole read. */
  const reminted = sharedRemint();
  /** When the address shown now was taken: its age says whether a refusal is a ticket that idled out, or one refused at once. */
  let takenAt = Date.now();
  /** The view shown, as words: a memo, so a record read again with the same ids is the same view. */
  const shownView = createMemo(() => viewKey(props.deliverable, props.revision));
  /** The reader of the document open now: its address follows its own re-mints. */
  let reader: RangeReader | null = null;
  /** `of`: the view the file is. Once another is shown (a save made here) the host mints that one's address, never this file's. */
  const readerFor = (url: string, of: string): RangeReader => {
    const r: RangeReader = new RangeReader(url, {
      remint: host?.remintFileUrl && isTicketAddress(url) ? () => reminted.ask(r.url, () => host.remintFileUrl!()) : null,
      // An address that served the document past the hub's idle time ran out as tickets do: the guard is armed again,
      // so every long pause is minted again; one that fails as soon as it is minted stops the loop. One Edit's read
      // has minted again already is waited on, and spends nothing.
      mayRemint: (age) => untrack(shownView) === of && (!!reminted.of(r.url) || rangeMayRemint(guard, of, age)),
    });
    return r;
  };
  /** One GET of an address, whole; a refusal carries its status. */
  const fetchWhole = async (url: string): Promise<Uint8Array> => {
    const res = await fetch(url, { credentials: "omit" });
    if (!res.ok) throw Object.assign(new Error(`The PDF did not load (${res.status})`), { status: res.status });
    return new Uint8Array(await res.arrayBuffer());
  };
  /**
   * An address's bytes: held on this device, read from there; else through `sharedPdfBytes`, so the view and Compare
   * share one GET of each address. Only this view's own address (`allowRemint`) is minted again when its ticket ran
   * out: never Compare's other side, whose address this host doesn't mint. The address minted again is read through the
   * cache too, so the view opening it next shares that one GET. `signal`: whoever asked no longer wants it (an open or a
   * diff the fresh address has superseded): nothing more is read for them.
   */
  /** Whole reads of a PDF read by range over pill.link (Compare, Edit): let go once the view is. */
  const wholeReads = new AbortController();
  onCleanup(() => wholeReads.abort());
  const readBytesFor = async (url: string, allowRemint: boolean, signal: AbortSignal = wholeReads.signal): Promise<Uint8Array> => {
    // Held on this device (a Blob, or a PDF read by range over pill.link): read whole only now (Compare, Edit), from the
    // blocks it keeps and on, let go with the view (`wholeReads`); one larger than the engine opens is refused unread.
    const held = await readHeldPdfBytes(url, signal);
    if (held) return held;
    try {
      return await sharedPdfBytes.read(url, () => fetchWhole(url));
    } catch (e) {
      const status = (e as { status?: number })?.status;
      if (!allowRemint || !readRanOut(status) || !host?.remintFileUrl || !isTicketAddress(url)) throw e;
      // The document's own reader may have found the same ticket run out first, and taken the one re-mint: its address is
      // waited on, and read from here too.
      // Else the reader's own rule: an address shown past the hub's idle time ran out as tickets do, so a later pause is
      // minted again too, whoever minted the one before.
      const coming = reminted.of(url);
      if (!coming && !rangeMayRemint(guard, untrack(shownView), Date.now() - takenAt)) throw e;
      const again = await (coming ?? reminted.ask(url, () => host.remintFileUrl!()));
      if (!again) throw e;
      // Superseded while it was minted: whoever opens the fresh address reads it.
      if (signal.aborted) throw new DOMException("Aborted", "AbortError");
      // The file may be read over pill.link by now: its fresh address is then held on this device, and never fetched.
      const moved = await readHeldPdfBytes(again, signal);
      if (moved) return moved;
      if (!isTicketAddress(again)) throw e;
      return sharedPdfBytes.read(again, () => fetchWhole(again));
    }
  };
  let task: ReturnType<Pdfjs["getDocument"]> | undefined;
  /** The range reads of a PDF read over pill.link (`localRangeOf`): let go with the document. */
  let heldReads: AbortController | null = null;
  /**
   * Ends the document open now: nothing it still reads lands or is said, and its shared bytes are let go. Run as it is
   * closed, never as its address changes: one that reads on from a fresh address goes on saying what it reads.
   */
  let endOpen: (() => void) | null = null;
  /** Moves the shared bytes held for the document open now to the address it reads on from. */
  let rehold: ((fresh: string) => void) | null = null;
  /** The view whose file the document open now is: after a save made here, the revision before the one shown. */
  let baseOf: string | null = null;
  /** The document open now has its outline still to give: it is opening, or its bookmarks are being read. */
  let outlining = false;
  /** The document open now is out of sight for good, under staged edits: kept only until it has given its outline. */
  let baseLetGo = false;
  const close = () => {
    const t = task;
    task = undefined;
    outlining = false;
    baseLetGo = false;
    endOpen?.();
    endOpen = null;
    rehold = null;
    // Every part still being read is let go: nothing it read lands.
    reader?.abort();
    reader = null;
    heldReads?.abort();
    heldReads = null;
    // Destroying the loading task destroys its document too, and aborts what it was still reading.
    destroyTask(t);
  };
  onCleanup(close);
  /**
   * Lets go of the revision under the staged edits drawn, with any part of it that was lost: at once, or, its outline
   * still to come, as soon as it has given it (or can't). `fresh`: the same file's new address, read on from till then.
   */
  const letGoBase = (fresh: string | null) => {
    const lost = untrack(partLost);
    setPartLost(null);
    if (!outlining) return close();
    baseLetGo = true;
    if (fresh && isTicketAddress(fresh)) {
      reader?.adopt(fresh);
      rehold?.(fresh);
    }
    // The outline may be waiting on that part: asked for once more.
    lost?.();
  };
  /** The view last opened: an address re-minted for the same view keeps the page. */
  let opened: string | null = null;
  /** Counts the views opened from their start (never an address re-minted, nor a save made here): a note's page is gone to once in each. */
  let viewing = 0;
  /** The document drawn is the staged edits' (`editBytes`) of the view open now, not the revision's own. */
  let editDrawn = false;
  /** The address as words: a memo, so a record read again (a new object, the same address) never opens the file again. */
  const fileUrl = createMemo(() => props.fileUrl);
  createEffect(
    fileUrl,
    (url) => {
      takenAt = Date.now();
      // The address this document's own reader just minted again (a ticket that ran out mid-document): the document
      // stays open, its page where it was, and reads on from the fresh address. One held on this device instead (the file
      // is read over pill.link by now) is no address to fetch: the document is opened again from there, on the same page.
      const r = reader;
      if (isTicketAddress(url) && r && untrack(doc) && untrack(shownView) === opened && baseOf === opened && (r.url === url || r.isReminting)) {
        r.adopt(url);
        rehold?.(url);
        return;
      }
      // The revision a save here made, taken in place by the surface (never remounted): the document drawn is the one
      // that save stored already, so nothing is read again, the page stays where it was, and Edit stays on. Its bytes
      // are held under the new address for Edit and Compare to read from here.
      // (Read only once a document is open: by then the editor below is made.)
      const own = untrack(doc) && untrack(editBytes) ? edit.ownBytes(untrack(() => props.revision)) : null;
      if (url && own) {
        // No edit drawn yet: the document on screen is the revision's own, and stays open, on its page, until one is.
        if (editDrawn) letGoBase(null);
        opened = untrack(shownView);
        if (localFileOf(url) || localRangeOf(url) || untrack(() => props.placement) === "inline") return;
        const keep = sharedPdfBytes.retain(url);
        void sharedPdfBytes.read(url, () => Promise.resolve(own)).catch(() => undefined);
        return () => keep();
      }
      const v = untrack(shownView);
      // Staged edits are drawn, and the same view's address changed: they stay on screen, whole in memory already. Only
      // the revision under them is let go.
      if (url && editDrawn && v === opened) {
        letGoBase(baseOf === v ? url : null);
        return;
      }
      close();
      editDrawn = false;
      setDoc(null);
      setOutline([]);
      setFailed(null);
      setPartLost(null);
      if (v !== opened) {
        viewing++;
        setPage(0);
        setHits(null);
      }
      opened = v;
      baseOf = v;
      if (!url) return void setFailed(t("deliverables.pdf.thisPdfHasNoAddressTo"));
      // Its bytes held while this address is shown: Compare and Edit read them from here, never again.
      // An inline card never Edits or Compares, and stays mounted near the viewport: it holds nothing.
      let release = localFileOf(url) || localRangeOf(url) || untrack(() => props.placement) === "inline" ? null : sharedPdfBytes.retain(url);
      let held = url;
      rehold = (fresh) => {
        if (!release || fresh === held) return;
        release = sharedPdfBytes.rehold(release, held, fresh);
        held = fresh;
      };
      let live = true;
      const superseded = new AbortController();
      endOpen = () => {
        live = false;
        superseded.abort();
        release?.();
      };
      outlining = true;
      /** A part that could not be read: said, or (the document let go) the end of the wait for its outline. */
      const partFailed = (retry: () => void) => {
        if (!live) return;
        if (baseLetGo) return close();
        setPartLost(() => retry);
      };
      pdfjs()
        .then((p) => {
          if (!live) return null;
          // No font, CMap, ICC or WASM address: pdf.js then fetches nothing but the file itself.
          // Bytes held on this device are given as data, never fetched (`localBytes.ts`).
          const local = localFileOf(url);
          if (local) {
            return local.arrayBuffer().then((buf) =>
              openAfterTeardowns(() => {
                if (!live) return null;
                task = p.getDocument({ data: new Uint8Array(buf), enableXfa: false, disableAutoFetch: true, disableStream: true });
                return task.promise;
              }),
            );
          }
          // A PDF over pill.link, read by range over the line: its first block (read as its address was
          // made, 510 KiB) opens it, and pdf.js asks the parts each page needs, from the blocks kept or read now; page 1
          // shows before the rest of a large file is read at all. One no larger than that block opens as data.
          const ranged = localRangeOf(url);
          if (ranged) {
            const ctl = new AbortController();
            heldReads = ctl;
            return ranged.probe(ctl.signal).then(({ size, block0 }) =>
              openAfterTeardowns((progressed) => {
                if (!live || ctl.signal.aborted) return null;
                if (block0.length >= size) {
                  task = p.getDocument({ data: block0.slice(0, size), enableXfa: false, disableAutoFetch: true, disableStream: true });
                  return task.promise;
                }
                task = p.getDocument({ range: rangeTransport(p, heldRangeReader(ranged, ctl), size, block0.slice(), partFailed, progressed), rangeChunkSize: RANGE_CHUNK, enableXfa: false, disableAutoFetch: true, disableStream: true });
                return task.promise;
              }),
            );
          }
          // Compare's side, or an address whose whole bytes are held already (Compare or Edit read them): opened from the
          // shared bytes, one GET of each address for every view of it. A ticket that ran out is minted again once. A
          // Compare side recorded as larger than the engine opens is never read whole: it is read by range, as any view.
          if ((untrack(() => props.placement) === "compare" && !isOversizedPdfRevision(untrack(() => props.revision))) || sharedPdfBytes.has(url)) {
            return readBytesFor(url, true, superseded.signal).then((shared) =>
              openAfterTeardowns(() => {
                if (!live) return null;
                // A copy: pdf.js hands its buffer to its worker, and the shared bytes stay whole for Compare and Edit.
                const buf = shared.slice();
                task = p.getDocument({ data: buf, enableXfa: false, disableAutoFetch: true, disableStream: true });
                return task.promise;
              }),
            );
          }
          // Else a stream address is read a part at a time (`pdfRange.ts`): the first part, then the parts each page
          // needs, its ticket minted again when it runs out. A server that gives it whole gives it as data, held in the
          // shared bytes so Compare and Edit read it from there.
          const r = readerFor(url, v);
          reader = r;
          return r.open().then((src) =>
            openAfterTeardowns((progressed) => {
              if (!live || r.aborted) return null;
              if (src.kind === "whole") {
                if (release) void sharedPdfBytes.read(held, () => Promise.resolve(src.data)).catch(() => undefined);
                task = p.getDocument({ data: src.data.slice(), enableXfa: false, disableAutoFetch: true, disableStream: true });
                return task.promise;
              }
              task = p.getDocument({ range: rangeTransport(p, r, src.total, src.initial, partFailed, progressed), rangeChunkSize: RANGE_CHUNK, enableXfa: false, disableAutoFetch: true, disableStream: true });
              return task.promise;
            }),
          );
        })
        .then(
          (d) => {
            if (!live || !d) return;
            // An edit staged while this opened is drawn already: it stays, never the revision over it.
            if (!editDrawn) setDoc(d);
            void outlineOf(d).then((o) => {
              if (!live) return;
              setOutline(o);
              props.onOutlineChange?.(o);
              outlining = false;
              if (baseLetGo) close();
            });
          },
          (e: unknown) => {
            if (!live) return;
            outlining = false;
            if (baseLetGo) return close();
            // An edit staged while this opened is drawn, whole in memory: it stays, never this notice over it.
            if (editDrawn) return;
            const name = (e as { name?: string })?.name;
            setFailed(name === "PasswordException" ? t("deliverables.pdf.thisPdfIsLockedWithA") : name === "InvalidPDFException" ? t("deliverables.pdf.thisFileIsntAPdfThis") : t("deliverables.pdf.thisPdfCouldntBeOpened"));
          },
        );
    },
  );

  // ---------------------------------------------------------------- size
  const ro =
    typeof ResizeObserver === "function"
      ? new ResizeObserver(() => {
          // A view not laid out (hidden, or detached mid-close) measures 0: kept at its last size, never fitted to nothing.
          if (view && view.clientWidth > 0 && view.clientHeight > 0) {
            setWidth(view.clientWidth);
            setHeight(view.clientHeight);
          }
          if (root) setRowW(root.clientWidth);
        })
      : null;
  onCleanup(() => ro?.disconnect());

  // ---------------------------------------------------------------- words chosen by a mouse
  /** A mouse or a trackpad is here, and a browser textglide works in: false, and every choice of words is the browser's. */
  const [glideHere, setGlideHere] = createSignal(false, { ownedWrite: true });
  onSettled(() => watchGlide(setGlideHere));
  const glideOk = createMemo(() => glideHere() && props.placement !== "inline");
  const words = createPdfWords({
    tool: () => (untrack(edit.active) ? untrack(edit.tool) : null),
    annotating: () => untrack(annotating),
    onWords: onText,
  });
  // One textglide for each document open: another file, or an edit's own bytes, starts with no words chosen.
  createEffect(
    () => [doc(), glideOk()] as const,
    ([d, ok]) => (d && ok && view && pageBox ? words.open(view, pageBox) : undefined),
  );
  // A page turned, or the view moved to another place, lets the words go.
  createEffect(
    () => [page(), props.placement] as const,
    () => words.clear(),
  );

  // ---------------------------------------------------------------- draw
  let rendering: { cancel(): void } | null = null;
  let textLayer: { cancel(): void } | null = null;
  /** The page a swipe turned to, read from its top once it is drawn; null once it is, or for a page reached otherwise. */
  let fromTop: number | null = null;
  /** Called as the old page's pixels go: the view moves to the top with the new page, never the old one's top first. */
  const toTop = (index: number) => {
    if (fromTop === index && view) view.scrollTop = 0;
    fromTop = null;
  };
  /** The words of the page last drawn, read once for its every zoom: the text layer and textglide take the same items. */
  let content: { of: PDFPageProxy; text: ReturnType<PDFPageProxy["getTextContent"]> } | null = null;
  const contentOf = (pg: PDFPageProxy) => {
    if (content?.of === pg) return content.text;
    const text = pg.getTextContent();
    content = { of: pg, text };
    // One that failed is read again by the next draw.
    text.catch(() => content?.text === text && (content = null));
    return text;
  };
  /** The page drawn now: its resources let go once another page is drawn in its place. */
  let shown: PDFPageProxy | null = null;
  onCleanup(() => {
    rendering?.cancel();
    textLayer?.cancel();
    shown?.cleanup();
    shown = null;
  });
  createEffect(
    () => [doc(), page(), fitWidth() ? width() : fitPage() ? `${width()}x${height()}` : zoom(), fitWidth(), fitPage()] as const,
    ([d, index]) => {
      if (!d || !canvas || !textHost || !pageBox) return;
      let live = true;
      rendering?.cancel();
      textLayer?.cancel();
      Promise.all([pdfjs(), d.getPage(index + 1)])
        .then(async ([p, pg]: [Pdfjs, PDFPageProxy]) => {
          if (!live || !canvas || !textHost || !pageBox) return;
          const base = pg.getViewport({ scale: 1 });
          // The view's own room round the page (its stage padding), left out of a fit.
          const pad = view ? getComputedStyle(view) : null;
          const across = pad ? parseFloat(pad.paddingLeft) + parseFloat(pad.paddingRight) || 32 : 32;
          const down = pad ? parseFloat(pad.paddingTop) + parseFloat(pad.paddingBottom) || 32 : 32;
          const fitted = untrack(fitWidth) ? (untrack(width) - across) / base.width : untrack(fitPage) ? Math.min((untrack(width) - across) / base.width, (untrack(height) - down) / base.height) : null;
          const scale = fitted === null ? untrack(zoom) : Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, fitted));
          if (fitted !== null) setZoom(scale);
          const vp = pg.getViewport({ scale });
          // At most `MAX_CANVAS_PIXELS`: past it the canvas is drawn smaller and CSS scales it to the page (iOS Safari
          // draws a larger canvas blank).
          const dpr = canvasScale(vp.width, vp.height, Math.min(3, globalThis.devicePixelRatio || 1), MAX_CANVAS_PIXELS);
          // While editing, each staged edit draws a new document: drawn aside and copied in at once, so the page never
          // blinks white between two edits.
          const aside = untrack(editBytes) !== null && typeof document !== "undefined";
          const target = aside ? document.createElement("canvas") : canvas;
          // By `dir`, never the context: pdf.js opens it first, with its own attributes (`alpha: false`), and they stay.
          target.dir = "ltr";
          target.width = Math.max(1, Math.floor(vp.width * dpr));
          target.height = Math.max(1, Math.floor(vp.height * dpr));
          canvas.style.width = `${Math.floor(vp.width)}px`;
          canvas.style.height = `${Math.floor(vp.height)}px`;
          const userUnit = (vp as { userUnit?: number }).userUnit ?? 1;
          pageBox.style.setProperty("--scale-factor", String(vp.scale));
          pageBox.style.setProperty("--total-scale-factor", String(vp.scale * userUnit));
          pageBox.style.width = `${Math.floor(vp.width)}px`;
          pageBox.style.height = `${Math.floor(vp.height)}px`;
          setSize({ w: vp.width, h: vp.height });
          // Drawn straight to the page's own canvas, whose old pixels its new size has just cleared.
          if (!aside) toTop(index);
          const r = pg.render({ canvas: target, viewport: vp, ...(dpr !== 1 ? { transform: [dpr, 0, 0, dpr, 0, 0] } : {}) });
          rendering = r;
          words.hide();
          textHost.replaceChildren();
          const laying = contentOf(pg).then(async (tc) => {
            if (!live || !textHost) return null;
            const tl = new p.TextLayer({ textContentSource: tc, container: textHost, viewport: vp });
            textLayer = tl;
            await tl.render();
            return { tc, divs: tl.textDivs };
          });
          const [, laid] = await Promise.all([r.promise, laying]);
          if (aside && live && canvas) {
            canvas.width = target.width;
            canvas.height = target.height;
            canvas.getContext("2d")?.drawImage(target, 0, 0);
            toTop(index);
          }
          if (shown && shown !== pg) shown.cleanup();
          shown = pg;
          if (!live) return;
          if (laid && glideHost && itemsMatch(laid.tc.items, laid.divs)) {
            words.show({ page: index + 1, pageElement: pageBox, textLayer: textHost, canvas, overlayHost: glideHost, items: laid.tc.items as readonly PdfTextItemLike[], styles: laid.tc.styles, textDivs: laid.divs });
          }
          markHits();
        })
        .catch((e: unknown) => {
          if ((e as { name?: string })?.name !== "RenderingCancelledException" && live) setFailed(t("deliverables.pdf.thisPageCouldntBeDrawn"));
        });
      return () => void (live = false);
    },
  );

  // ---------------------------------------------------------------- search
  /** Each page's text, read once per document (and kept with the document it is of). */
  let texts: { doc: PDFDocumentProxy; all: Promise<string[]> } | null = null;
  createEffect(doc, () => void (texts = null));
  const pageTexts = (d: PDFDocumentProxy): Promise<string[]> => {
    if (texts?.doc === d) return texts.all;
    const all = (async () => {
      const out: string[] = [];
      for (let i = 1; i <= d.numPages; i++) {
        // A document closed or replaced while it was being read stops being read.
        if (untrack(doc) !== d) throw new Error("The document changed");
        const pg = await d.getPage(i);
        const tc = await pg.getTextContent();
        out.push(tc.items.map((it) => ("str" in it ? it.str : "")).join(" "));
        // Pages read only for their words let go of what they held, except the one on screen.
        if (pg !== shown) pg.cleanup();
      }
      return out;
    })();
    all.catch(() => texts?.doc === d && (texts = null));
    texts = { doc: d, all };
    return all;
  };
  const search = async (dir: 1 | -1) => {
    const d = doc();
    const q = query().trim().toLowerCase();
    if (!d || !q) return void setHits(null);
    setSearching(true);
    try {
      const all = await pageTexts(d).catch(() => null);
      // The document changed while its words were read: what was found is of the old one, and is dropped.
      if (!all || untrack(doc) !== d) return;
      const found = all.flatMap((t, i) => (t.toLowerCase().includes(q) ? [i] : []));
      setHits(found);
      if (found.length === 0) return;
      const now = page();
      const next = dir === 1 ? (found.find((i) => i > now) ?? found[0]!) : ([...found].reverse().find((i) => i < now) ?? found[found.length - 1]!);
      if (next === now) markHits();
      else setPage(next);
    } finally {
      setSearching(false);
    }
  };
  /** Find's glyph, pressed: its field opens and takes the keys; pressed again, it goes and nothing stays found. */
  const toggleFind = () => {
    if (!findOpen()) {
      setFinding(true);
      // Drawn and focused inside the tap itself: iOS raises the keys only for a focus the tap makes, never one a frame
      // later (the app's own way: Sidebar.tsx's rename, MoreSheet.tsx's views).
      flush();
      return void findField?.focus();
    }
    setFinding(false);
    setQuery("");
    setHits(null);
    for (const s of textHost?.querySelectorAll(".highlight") ?? []) s.classList.remove("highlight");
    // Zoomed on a phone's row, Fit width takes the glyph's place as Find goes (adapters.css): the keys go to the page,
    // never lost with a glyph no longer drawn.
    flush();
    if (root?.querySelector<HTMLButtonElement>(".dla-tools-end > .dla-tool")?.offsetWidth === 0) view?.focus({ preventScroll: true });
  };
  /** The current page's text spans holding the query, highlighted. */
  const markHits = () => {
    if (!textHost) return;
    const q = untrack(query).trim().toLowerCase();
    for (const s of textHost.querySelectorAll("span")) s.classList.toggle("highlight", !!q && (s.textContent ?? "").toLowerCase().includes(q));
  };

  // ---------------------------------------------------------------- notes
  // A chosen note goes to its page, once the document is open (a note chosen before it opened is shown when it does), and
  // once only: the same view opened again, or an edit drawn, leaves the reader on the page they turned to.
  let wentTo: string | null = null;
  createEffect(
    () => [props.selectedNoteId, doc()] as const,
    ([id, d]) => {
      if (!id) return void (wentTo = null);
      const to = `${viewing}|${id}`;
      if (!d || to === wentTo) return;
      wentTo = to;
      const m = notes().find((x) => x.note.id === id);
      if (m && m.sel.page_index < d.numPages) setPage(m.sel.page_index);
    },
  );
  const go = (i: number) => setPage(Math.max(0, Math.min(pages() - 1, i)));
  const zoomTo = (z: number) => {
    setFitWidth(false);
    setFitPage(false);
    setZoom(Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, Math.round(z * 100) / 100)));
  };
  /** A choice of the zoom menu: a fit, or a zoom. */
  const pickZoom = (p: ZoomPick) => {
    if (p === "width") return void setFitWidth(true);
    if (p === "page") {
      setFitWidth(false);
      return void setFitPage(true);
    }
    zoomTo(p);
  };
  // A view too narrow for the rail puts it away.
  createEffect(railRoom, (room) => void (!room && setRail(false)));

  /** Cmd/Ctrl +, -, 0 (Fit width) and 1 (100%), as Acrobat's and Preview's, from anywhere in the PDF but a field. */
  const onZoomKey = (e: KeyboardEvent): boolean => {
    if (e.defaultPrevented || e.isComposing || e.keyCode === 229 || typingIn(e.target, { anyField: true })) return false;
    const z = zoomKey(e);
    if (!z) return false;
    e.preventDefault();
    if (z === "in") zoomTo(untrack(zoom) * ZOOM_STEP);
    else if (z === "out") zoomTo(untrack(zoom) / ZOOM_STEP);
    else if (z === "width") pickZoom("width");
    else zoomTo(1);
    return true;
  };

  /**
   * A trackpad's pinch (Ctrl+wheel, as browsers send it) or Ctrl/Cmd with a wheel over the page zooms it, smoothly and
   * held on the point under the pointer; the browser's own zoom of the whole app is kept out. A wheel alone scrolls.
   * The zoom is followed unrounded through the gesture (each step is a fraction of a percent), set once a frame.
   */
  let pinch: { z: number; at: number } | null = null;
  let pinchFrame = 0;
  let anchor: { fx: number; fy: number; x: number; y: number; at: number } | null = null;
  const onWheel = (e: WheelEvent) => {
    if (!(e.ctrlKey || e.metaKey) || !view || !(e.target instanceof Node) || !view.contains(e.target)) return;
    e.preventDefault();
    // Safari sends this Ctrl+wheel for a pinch its own gesture zooms already (`pinchCtl`): cancelled, never zoomed twice.
    if (pinchCtl?.gesturing()) return;
    const now = untrack(zoom);
    // Still in the gesture: a frame not yet drawn, or the zoom where it last set it (rounded to a hundredth).
    const going = !!pinch && (pinchFrame !== 0 || (Math.abs(pinch.z - now) < 0.006 && e.timeStamp - pinch.at < 400));
    const from = going ? pinch!.z : now;
    pinch = { z: wheelZoom(from, e.deltaY, e.deltaMode, ZOOM_MIN, ZOOM_MAX), at: e.timeStamp };
    if (pageBox) {
      const r = pageBox.getBoundingClientRect();
      if (r.width > 0 && r.height > 0) anchor = { fx: (e.clientX - r.left) / r.width, fy: (e.clientY - r.top) / r.height, x: e.clientX, y: e.clientY, at: performance.now() };
    }
    if (pinchFrame) return;
    pinchFrame = requestAnimationFrame(() => {
      pinchFrame = 0;
      if (pinch) zoomTo(pinch.z);
    });
  };
  onCleanup(() => pinchFrame && cancelAnimationFrame(pinchFrame));
  onSettled(() => {
    const el = root;
    if (!el) return;
    // Not passive: only a listener that may cancel the wheel keeps a pinch from zooming the whole app.
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  });
  /**
   * Zooms to `z` held on the client point `x`, `y`, as the Ctrl+wheel does: followed unrounded through the pinch, set once
   * a frame, and the point under the pointer put back under it once the page is drawn at its new size.
   */
  const pinchTo = (z: number, x: number, y: number) => {
    const to = Math.min(ZOOM_MAX, Math.max(ZOOM_MIN, z));
    // No change to draw (at a bound, or under a hundredth): a page fitted to the width stays fitted.
    if (!pinchFrame && Math.abs(to - untrack(zoom)) < 0.005) return;
    pinch = { z: to, at: performance.now() };
    if (pageBox) {
      const r = pageBox.getBoundingClientRect();
      if (r.width > 0 && r.height > 0) anchor = { fx: (x - r.left) / r.width, fy: (y - r.top) / r.height, x, y, at: performance.now() };
    }
    if (pinchFrame) return;
    pinchFrame = requestAnimationFrame(() => {
      pinchFrame = 0;
      if (pinch) zoomTo(pinch.z);
    });
  };
  /** Safari's gestures (a trackpad's pinch, two fingers on an iPad's glass) and the iPad app's trackpad pinch (`../pinch`). */
  let pinchCtl: Pinch | null = null;
  /**
   * A trackpad's sideways swipe over the page turns it (`../pdf/pdfSwipe`): one flick, one page, its momentum spent;
   * a page zoomed past the view's width scrolls sideways first. Every page swipe's wheel is cancelled, at the first and
   * the last page too, so it is never the browser's Back or Forward. Never with Ctrl or Cmd (a pinch), in a card, or
   * while a button is held (a mark or a stroke being drawn).
   */
  const swipe = createPdfSwipe();
  /**
   * Words being typed on the page (a form's field, a text box) put down before a swipe turns it: their blur stages them,
   * and WebKit sends none when the page turned takes a focused field with it. False while a text box stays open (a
   * character it can't set, said on the page): the page then stays too, so nothing typed is lost.
   */
  const typingDown = (): boolean => {
    const el = document.activeElement;
    if (view && el instanceof HTMLElement && el !== view && view.contains(el) && (el.isContentEditable || el.matches("input, textarea, select"))) el.blur();
    flush();
    return !untrack(edit.typing);
  };
  const onSwipe = (e: WheelEvent) => {
    if (e.ctrlKey || e.metaKey || e.defaultPrevented || !view || props.placement === "inline" || e.buttons !== 0 || untrack(drag) || !untrack(doc)) return;
    const room = sidewaysRoom(view, getComputedStyle(view).direction === "rtl");
    const now = untrack(page);
    const r = swipe.feed({ deltaX: e.deltaX, deltaY: e.deltaY, deltaMode: e.deltaMode, timeStamp: e.timeStamp, canScrollLeft: room.left, canScrollRight: room.right, canPrevPage: now > 0, canNextPage: now < untrack(pages) - 1 });
    if (r.prevent) e.preventDefault();
    if (r.action === "none" || !typingDown()) return;
    // The page turned to is read from its top, as Preview's.
    fromTop = now + (r.action === "next" ? 1 : -1);
    go(fromTop);
  };
  /**
   * The view on screen: none while a notice stands in its place, and another element once that clears. What listens on it
   * is let go and put on again with it.
   */
  const viewShown = () => (failed() ? null : viewEl());
  createEffect(viewShown, (el) => {
    if (!el) return;
    el.addEventListener("wheel", onSwipe, { passive: false });
    const p = attachPinch(el, {
      zoom: () => (pinchFrame && pinch ? pinch.z : untrack(zoom)),
      zoomAt: pinchTo,
      enabled: () => props.placement !== "inline" && !!untrack(doc),
      // A mark or a stroke under way was the pinch's first finger: dropped, nothing of it kept.
      onPinch: () => {
        onDragCancel();
        edit.cancelDraft();
      },
    });
    pinchCtl = p;
    return () => {
      el.removeEventListener("wheel", onSwipe);
      p.detach();
      pinchCtl = null;
    };
  });
  // A press in the view may focus it by script (textglide's, the editor's own), which the browser takes for the keyboard's
  // focus: marked, it is not shown as where the keys are (adapters.css), until a key is pressed. A shortcut (Copy) is not
  // the reader moving to the keys.
  createEffect(viewShown, (el) => {
    if (!el) return;
    const pressed = () => el.setAttribute("data-by-pointer", "");
    const keyed = (e: KeyboardEvent) => {
      if (!e.metaKey && !e.ctrlKey && !["Shift", "Alt", "Meta", "Control"].includes(e.key)) el.removeAttribute("data-by-pointer");
    };
    el.addEventListener("pointerdown", pressed, true);
    window.addEventListener("keydown", keyed, true);
    return () => {
      el.removeEventListener("pointerdown", pressed, true);
      window.removeEventListener("keydown", keyed, true);
    };
  });
  // The page drawn at its new size: the point that was under the pointer is put back under it.
  createEffect(size, () => {
    const a = anchor;
    // A newer step of the pinch still waits for its frame: the point is held for the page it draws too.
    if (!pinchFrame) anchor = null;
    if (!a || !view || !pageBox || performance.now() - a.at > 600) return;
    const r = pageBox.getBoundingClientRect();
    view.scrollLeft += r.left + a.fx * r.width - a.x;
    view.scrollTop += r.top + a.fy * r.height - a.y;
  });

  /** The page field's number taken (Enter, or the field left): that page, kept within the document. */
  const jumpTo = (el: HTMLInputElement) => {
    const n = Math.round(Number(el.value));
    if (el.value.trim() !== "" && Number.isFinite(n)) go(n - 1);
    flush();
    el.value = String(untrack(page) + 1);
  };

  // ---------------------------------------------------------------- editing (`../pdf`)
  /** The edited document's bytes, drawn in place of the revision's while editing; null until an edit is staged. */
  const [editBytes, setEditBytes] = createSignal<Uint8Array | null>(null, { ownedWrite: true });
  const edit = createPdfEditController({
    props,
    page,
    go,
    scale: zoom,
    readBytes: (url, signal) => readBytesFor(url, url === untrack(fileUrl), signal),
    showBytes: (b) => setEditBytes(b),
  });
  // A tool that doesn't work on words lets the words chosen go.
  createEffect(
    () => (edit.active() ? edit.tool() : null),
    (t) => void (t && !TEXT_PICK_TOOLS.has(t) && words.clear()),
  );
  // ---------------------------------------------------------------- the rail's Annotations
  /**
   * The file's own annotations read by pdf.js while the PDF is only read (the engine loads for editing alone): page by
   * page while the rail is open, at most `ANNOT_SCAN_PAGES` pages, dropped once the rail closes or the document changes.
   */
  const [readMarks, setReadMarks] = createSignal<PdfAnnotRow[]>([], { ownedWrite: true });
  // A PDF of many pages is read once the rail opens; a one-page PDF (its page read already) at once, so its rail's toggle
  // is offered for its marks alone.
  const scanOf = createMemo(() => {
    const d = doc();
    return d && railRoom() && !edit.active() && (rail() || d.numPages === 1) ? d : null;
  });
  createEffect(scanOf, (d) => {
    setReadMarks([]);
    if (!d) return;
    let live = true;
    void (async () => {
      const found: PdfMarkIn[] = [];
      for (let i = 0; i < Math.min(d.numPages, ANNOT_SCAN_PAGES) && live; i++) {
        // A page that can't be read (a broken dictionary) is passed over: the others are still listed.
        try {
          const pg = await d.getPage(i + 1);
          const vp = pg.getViewport({ scale: 1 });
          for (const a of (await pg.getAnnotations({ intent: "display" })) as { id?: string; subtype?: string; rect?: number[]; contentsObj?: { str?: string }; color?: ArrayLike<number> | null }[]) {
            if (!a.subtype || !a.rect || a.rect.length !== 4) continue;
            // Into page space (y down, the page's turn applied): its two corners through the viewport's matrix.
            const [ta, tb, tc, td, te, tf] = vp.transform as number[];
            const at = (x: number, y: number) => [ta! * x + tc! * y + te!, tb! * x + td! * y + tf!] as const;
            const [x0, y0] = at(a.rect[0]!, a.rect[1]!);
            const [x1, y1] = at(a.rect[2]!, a.rect[3]!);
            const rect: Rect = [Math.min(x0, x1), Math.min(y0, y1), Math.max(x0, x1), Math.max(y0, y1)];
            // pdf.js gives a mark's colour as 0..255 channels.
            const color: Rgb | null = a.color && a.color.length === 3 ? [a.color[0]! / 255, a.color[1]! / 255, a.color[2]! / 255] : null;
            found.push({ id: `${i}:${a.id ?? found.length}`, page: i, subtype: a.subtype, rect, contents: a.contentsObj?.str ?? null, editable: false, color });
          }
        } catch {
          continue;
        }
      }
      if (live) setReadMarks(annotationRows([], found, "file"));
    })().catch(() => undefined);
    return () => void (live = false);
  });
  /**
   * The rail's Annotations: while editing, the file's own marks as the staged steps leave them and every mark placed
   * since; while reading, what pdf.js read. Pages rearranged while editing, the list stands aside as Outline does.
   */
  const annotations = createMemo<PdfAnnotRow[]>(() => {
    if (!edit.active()) return readMarks();
    if (edit.pagesChanged()) return [];
    const i = edit.inspection();
    return annotationRows(edit.objects(), i ? marksAfter(i.annotations, edit.ops()) : []);
  });
  /** The rail has something to show: more than one page, or marks, or bookmarks (a one-page PDF with none has none). */
  const canRail = createMemo(() => pages() > 1 || annotations().length > 0 || outline().length > 0);
  // Its last mark deleted (a one-page PDF): the rail goes, and the keys it held go to the page, never to nothing.
  createEffect(canRail, (ok) => {
    if (ok || !untrack(rail)) return;
    setRail(false);
    const now = typeof document === "undefined" ? null : document.activeElement;
    if (!now || now === document.body || !now.isConnected) view?.focus({ preventScroll: true });
  });
  /** A row pressed: its page, and while editing the mark chosen there (Select taken up, so it shows its handles). */
  const pickAnnotation = (r: PdfAnnotRow) => {
    if (!edit.active() || r.source === "file") return go(r.page);
    if (untrack(edit.tool) !== "select") edit.setTool("select");
    go(r.page);
    // The page shown settles first: a new page shown lets go of whatever was chosen on the old one.
    flush();
    edit.setSelected(r.id);
    flush();
    // In sight in the view alone (never a frame around it scrolled): its box within the view's, with room.
    const el = root?.querySelector<HTMLElement>(`.pdfe-overlay :is([data-obj="${CSS.escape(r.id)}"],[data-mark="${CSS.escape(r.id)}"])`);
    if (!el || !view) return;
    const b = el.getBoundingClientRect();
    const v = view.getBoundingClientRect();
    const room = 16;
    const top = v.top + view.clientTop;
    const left = v.left + view.clientLeft;
    if (b.bottom > top + view.clientHeight - room) view.scrollTop += Math.min(b.bottom - (top + view.clientHeight - room), b.top - (top + room));
    else if (b.top < top + room) view.scrollTop -= top + room - b.top;
    if (b.right > left + view.clientWidth - room) view.scrollLeft += Math.min(b.right - (left + view.clientWidth - room), b.left - (left + room));
    else if (b.left < left + room) view.scrollLeft -= left + room - b.left;
  };
  /** A row's delete (editing): one undo step, as the page's own Delete. */
  const deleteAnnotation = async (r: PdfAnnotRow): Promise<void> => {
    if (untrack(edit.selected) === r.id) edit.setSelected(null);
    if (r.source === "object") {
      const o = untrack(edit.objects).find((x) => x.oid === r.id);
      if (o) await edit.stage({ op: "drop", oid: o.oid }, t("deliverables.pdf.deleteWhat", { what: objectWord(o.op) }));
    } else if (r.source === "mark") await edit.stage({ op: "delete_annots", items: [{ page: r.page, id: r.id }] });
  };

  let editTask: ReturnType<Pdfjs["getDocument"]> | undefined;
  onCleanup(() => destroyTask(editTask));
  createEffect(editBytes, (bytes) => {
    if (!bytes) return;
    let live = true;
    const of = viewing;
    void pdfjs()
      .then((p) =>
        openAfterTeardowns(() => {
          if (!live) return null;
          const t = p.getDocument({ data: bytes.slice(), enableXfa: false, disableAutoFetch: true, disableStream: true });
          return t.promise.then((d) => {
            if (!live) return void destroyTask(t);
            const before = editTask;
            editTask = t;
            // Staged on a view since left for another: never taken for that one's edits.
            editDrawn = of === viewing;
            // The revision failed to open before its edit was drawn: the page is shown in place of that notice.
            if (editDrawn) setFailed(null);
            setDoc(d);
            if (untrack(page) >= d.numPages) setPage(Math.max(0, d.numPages - 1));
            // The document drawn before is let go once the new one has drawn.
            if (before) setTimeout(() => destroyTask(before), 1500);
          });
        }),
      )
      .catch(() => live && edit.setNotice(t("deliverables.pdf.thisEditCouldntBeDrawn")));
    return () => void (live = false);
  });
  // Compare's stepper chooses a change: its page is shown.
  createEffect(
    () => props.activeSelection,
    (s) => {
      if (props.placement === "compare" && s?.kind === "page" && s.page_index !== untrack(page) && s.page_index < untrack(pages)) setPage(s.page_index);
    },
  );

  /** Each line of the words last quoted: their selector keeps one box round them all. */
  const [quoted, setQuoted] = createSignal<{ key: string; lines: readonly NormalizedRect[] } | null>(null, { ownedWrite: true });
  const quote = (sel: ReturnType<typeof pageSelector>, lines: readonly NormalizedRect[]) => {
    setQuoted({ key: JSON.stringify(sel), lines });
    emitIfValid(sel, props.onSelectAnchor);
  };
  /** The browser holds words chosen on this page (a mouse's are set there too). */
  const [browserHas, setBrowserHas] = createSignal(false, { ownedWrite: true });
  onSettled(() => {
    const read = () => {
      const s = getSelection();
      setBrowserHas(!!s && !s.isCollapsed && !!textHost?.contains(s.anchorNode));
    };
    document.addEventListener("selectionchange", read);
    return () => document.removeEventListener("selectionchange", read);
  });
  // The note is placed, or its place let go of in Notes: the words go with it.
  createEffect(
    () => !!props.activeSelection,
    (on, was) => void (was && !on && words.clear()),
  );

  /** Words chosen on the page: a `page` selector with their quote and the box around them. */
  const onUp = () => {
    if (props.readOnly || drag() || !pageBox || edit.active()) return;
    // A mouse's words are said by `words.onDone`: never again by a later press that leaves them chosen (a pin's, the
    // context menu's), whose release finds them in the browser's selection too.
    if (words.gliding() || words.read()) return;
    const sel = typeof getSelection === "function" ? getSelection() : null;
    if (!sel || sel.isCollapsed || sel.rangeCount === 0 || !textHost?.contains(sel.anchorNode)) return;
    const text = sel.toString().trim();
    if (!text) return;
    const box = sel.getRangeAt(0).getBoundingClientRect();
    const a = fractionIn(pageBox, box.left, box.top);
    const b = fractionIn(pageBox, box.right, box.bottom);
    quote(pageSelector(page(), rectFrom(a.x, a.y, b.x, b.y), text), lineBoxes(sel.getRangeAt(0).getClientRects(), pageBox.getBoundingClientRect()));
  };
  // Words a mouse chose: said once, as it lets go. (While editing, the page's overlay takes them.)
  onCleanup(
    words.onDone((pick) => {
      if (props.readOnly || edit.active()) return;
      quote(pageSelector(page(), union(pick.rects), pick.text), pick.rects);
    }),
  );
  /** A press on a pin's finger reach (pinReach.ts): the page takes it (a drag boxes from there), a tap there opens the
   *  note. The pin's own press runs just before the page's. While it may still be a tap, its live box is not drawn. */
  const [reachHeld, setReachHeld] = createSignal(false, { ownedWrite: true });
  const reach = reachTracker(setReachHeld);
  const onDown = (e: PointerEvent) => {
    const via = reach.take();
    // Words keep their own press (a highlight); a press anywhere else on the page pins or boxes it while annotating.
    if (!annotating() || !pageBox || e.button !== 0 || !e.isPrimary || onText(e.target)) return;
    const p = fractionIn(pageBox, e.clientX, e.clientY);
    setDrag({ x0: p.x, y0: p.y, x1: p.x, y1: p.y });
    reach.begin(via, e);
    // A finger keeps the page's own scroll: nothing is captured or prevented, so a swipe stays a
    // scroll, and the browser's taking it over (`pointercancel`) drops the press. A mouse marks at once.
    if (e.pointerType === "touch") return;
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    e.preventDefault();
  };
  /** A press the browser took over for a scroll or a zoom: dropped, never a pin. */
  const onDragCancel = () => {
    reach.cancel();
    setDrag(null);
  };
  const onMove = (e: PointerEvent) => {
    reach.move(e);
    const d = drag();
    if (!d || !pageBox) return;
    const p = fractionIn(pageBox, e.clientX, e.clientY);
    setDrag({ ...d, x1: p.x, y1: p.y });
  };
  const onDragEnd = (e: PointerEvent) => {
    const d = drag();
    const tap = reach.end(e);
    setDrag(null);
    if (!d) return;
    // A tap on a pin's reach opens its note (once: `reach` skips the finger's own click), never the page beside it.
    if (tap) return void props.onNoteSelect(tap);
    const r = rectFrom(d.x0, d.y0, d.x1, d.y1);
    emitIfValid(pageSelector(page(), r.w > 0.002 && r.h > 0.002 ? r : null), props.onSelectAnchor);
  };
  const onKey = (e: KeyboardEvent) => {
    if (onZoomKey(e)) return;
    // A tool that draws on the page has no words to choose: Select all takes none, neither textglide's (which hears the
    // key after this, Shift or not) nor the browser's, with the keys on the page or on a control over it.
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "a" && edit.active() && !TEXT_PICK_TOOLS.has(edit.tool()) && !inField(e.target)) return void e.preventDefault();
    // A button or a field keeps its own keys (arrows in the page field, Space on a button).
    if (isControl(e.target)) return;
    // Escape lets the words go first (or a drag still choosing them), then does what it does around the view.
    if (e.key === "Escape" && !e.defaultPrevented && (words.gliding() || words.read())) {
      words.clear();
      return void e.preventDefault();
    }
    if ((e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "a") {
      if (words.selectAll()) e.preventDefault();
      return;
    }
    if (e.key === "PageDown" || e.key === "ArrowRight") go(page() + 1);
    else if (e.key === "PageUp" || e.key === "ArrowLeft") go(page() - 1);
    else if (e.key === "Home") go(0);
    else if (e.key === "End") go(pages() - 1);
    else return;
    e.preventDefault();
  };
  /** Find's field, its count and its steps: in the view's row, or floating over the page's corner while editing. */
  const findFields = () => (
    <>
      <label class="dla-field">
        <span class="dla-vh">{t("deliverables.pdf.findInThisPdf")}</span>
        <Glyph i="i-search" />
        <input
          ref={(el) => (findField = el)}
          type="search"
          placeholder={t("deliverables.bar.find")}
          enterkeyhint="search"
          autocorrect="off"
          spellcheck="false"
          value={query()}
          onInput={(e) => setQuery((e.currentTarget as HTMLInputElement).value)}
          onKeyDown={(e) => {
            // Escape puts an asked-for field away, as the glyph does, and hands the keys back to the glyph.
            if (e.isComposing || e.keyCode === 229 || e.key !== "Escape" || !findOnAsk()) return;
            e.preventDefault();
            e.stopPropagation();
            toggleFind();
            root?.querySelector<HTMLButtonElement>(".dla-tools-end > .dla-tool")?.focus();
          }}
        />
        <FieldClear />
      </label>
      <Show when={hits()}>{(h) => <span class="dla-readout">{h().length === 0 ? t("deliverables.find.noMatches") : t("deliverables.pdf.pagesFound", { n: String(h().length) })}</span>}</Show>
      <Show when={hits() && hits()!.length > 1}>
        <Tool icon="i-upc" label={t("deliverables.bar.previousMatch")} onClick={() => void search(-1)} />
      </Show>
      <Tool icon="i-down" label={t("deliverables.bar.nextMatch")} disabled={searching() || !query().trim()} onClick={() => void search(1)} />
    </>
  );
  const onFindSubmit = (e: SubmitEvent) => {
    e.preventDefault();
    void search(1);
  };
  const pct = (r: { x: number; y: number; w: number; h: number }) => ({ left: `${r.x * 100}%`, top: `${r.y * 100}%`, width: `${r.w * 100}%`, height: `${r.h * 100}%` });
  const picked = () => (props.activeSelection?.kind === "page" && props.activeSelection.page_index === page() ? props.activeSelection : null);
  /** A region boxed for a note, or Compare's change. Words are never boxed: `noteWords` draws them. */
  const active = () => (picked()?.text_quote ? undefined : picked()?.rect);
  /** The words a note is being written on, line by line, once nothing else shows them chosen. */
  const noteWords = createMemo((): readonly NormalizedRect[] => {
    const s = picked();
    if (!s?.text_quote || !annotating() || browserHas()) return [];
    const q = quoted();
    return q?.key === JSON.stringify(s) ? q.lines : s.rect ? [s.rect] : [];
  });

  /** The page of its count, the zoom and Fit width: the view's row, or the editor's bar while the PDF is edited. */
  const pageTools = () => {
    /** The page field just took the keys from a press: its number stays chosen through the press's release. */
    let chosenOnUp = false;
    return (
      <>
        {/* The page of its count and the zoom, each one capsule: the value between its two steps. */}
        <ToolGroup label={t("deliverables.pdf.pages")} stepper>
          <Tool icon="i-back" label={t("deliverables.pdf.previousPage")} disabled={page() <= 0} onClick={() => go(page() - 1)} />
          {/* "1 of 3" in either app: the number, then its count. */}
          <label class="dla-pageno" dir="ltr">
            <span class="dla-vh">{t("deliverables.page.one")}</span>
            {/* Acrobat's page box: pressed, its number chosen to type over; Enter goes there, Escape leaves it as it was. */}
            <input
              type="number"
              inputmode="numeric"
              enterkeyhint="go"
              min="1"
              max={String(Math.max(1, pages()))}
              readonly={pages() <= 1}
              value={String(page() + 1)}
              onFocus={(e) => {
                (e.currentTarget as HTMLInputElement).select();
                chosenOnUp = true;
              }}
              onMouseUp={(e) => {
                // The press's release may set the caret down: the number is chosen again after it (the release itself is
                // left alone, so nothing it began, such as a held step, is left running).
                const el = e.currentTarget as HTMLInputElement;
                if (chosenOnUp) requestAnimationFrame(() => document.activeElement === el && el.select());
                chosenOnUp = false;
              }}
              onBlur={() => (chosenOnUp = false)}
              onKeyDown={(e) => {
                chosenOnUp = false;
                if (e.isComposing || e.keyCode === 229) return;
                const el = e.currentTarget as HTMLInputElement;
                if (e.key === "Enter") {
                  e.preventDefault();
                  jumpTo(el);
                  view?.focus({ preventScroll: true });
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  e.stopPropagation();
                  el.value = String(untrack(page) + 1);
                  view?.focus({ preventScroll: true });
                }
              }}
              onChange={(e) => jumpTo(e.currentTarget as HTMLInputElement)}
            />
            <span class="dla-readout">{t("deliverables.pdf.ofPages", { n: String(pages() || "…") })}</span>
          </label>
          <Tool icon="i-chev" label={t("deliverables.pdf.nextPage")} disabled={page() >= pages() - 1} onClick={() => go(page() + 1)} />
        </ToolGroup>
        <ToolGroup label={t("deliverables.zoom.zoom")} stepper>
          <Tool icon="i-zoom-out" label={t("deliverables.zoom.out")} disabled={zoom() <= ZOOM_MIN} onClick={() => zoomTo(zoom() / 1.25)} />
          {/* The readout is the zoom menu: Fit width, Fit page and the presets. */}
          <PdfZoomMenu zoom={zoom} fit={() => (fitWidth() ? "width" : fitPage() ? "page" : null)} onPick={pickZoom} host={() => root} />
          <Tool icon="i-zoom-in" label={t("deliverables.zoom.in")} disabled={zoom() >= ZOOM_MAX} onClick={() => zoomTo(zoom() * 1.25)} />
        </ToolGroup>
        {/* On a phone Fit width is drawn while it has something to do: the page fits already until it is zoomed. */}
        <Show when={!(phone() && fitWidth())}>
          <Tool icon="i-fit-w" does="fit-width" label={t("deliverables.pdf.fitWidth")} pressed={fitWidth()} onClick={() => setFitWidth(true)} />
        </Show>
        <Show when={railRoom() && canRail()}>
          <PdfRailToggle open={rail()} onToggle={() => setRail(!rail())} />
        </Show>
        {/* While editing, Find is a glyph at the bar's end: its field floats over the page's corner, never a
            third row. A phone keeps the view's own row, and its Find, while editing. */}
        <Show when={edit.active() && !phone()}>
          <span class="dla-tools-end pdfe-find-tool">
            <Tool icon="i-search" label={t("deliverables.bar.find")} pressed={findOpen()} onClick={toggleFind} />
          </span>
        </Show>
      </>
    );
  };

  return (
    <div
      class="dla dla-pdf"
      data-placement={props.placement}
      data-editing={edit.active() ? "" : undefined}
      // While editing, every drag here is the editor's (a stroke, a box, a mark moved, a row of tools pulled along):
      // never the phone's swipe back from the screen's edge (shell/swipeBack.ts).
      data-no-swipe-back={edit.active() ? "" : undefined}
      // Find is open: on a phone its glyph then keeps the row's end, which Fit width takes otherwise (adapters.css).
      data-finding={findOpen() ? "" : undefined}
      data-find={findOnAsk() ? "ask" : undefined}
      ref={(el) => {
        root = el;
        ro?.observe(el);
        setRowW(el.clientWidth);
      }}
      onKeyDown={onKey}
    >
      {/* Edit only on a PDF that opened (its notice stands alone); edits already made keep Undo and Save. */}
      <Show when={!failed() || edit.phase() !== "off" || edit.dirty()}>
        <PdfChromeTools ctl={edit} />
      </Show>
      <Show when={!failed()} fallback={<Notice title={failed()!} detail={t("deliverables.pdf.openElsewhere")} />}>
        {/* The view's row while the PDF is read; while it is edited, its page and zoom ride the editor's bar (two bars
            at most over the page) and Find waits for the editor to close. */}
        {/* A phone keeps this row at the top while editing: the editor's bars are at its foot. */}
        <Show when={!edit.active() || phone()}>
          <div class="dla-tools" role="toolbar" aria-label={t("deliverables.pdf.pdfTools")}>
            {pageTools()}
            <Show when={findOnAsk()}>
              <span class="dla-tools-end">
                <Tool icon="i-search" label={t("deliverables.bar.find")} pressed={findOpen()} onClick={toggleFind} />
              </span>
            </Show>
            <Show when={!findOnAsk() || findOpen()}>
              <form
                class="dla-search"
                role="search"
                onSubmit={onFindSubmit}
              >
                {findFields()}
              </form>
            </Show>
          </div>
        </Show>
        <PdfEditToolbar ctl={edit} view={phone() ? undefined : pageTools} />
        {/* Thumbnails, the page and, while editing, Pages beside it. */}
        <div class="pdfe-body">
        <Show when={rail() && railRoom() && canRail()}>
          <PdfThumbRail
            doc={doc}
            page={page}
            go={go}
            // Pages rearranged while editing: the bookmarks point at the old pages until Save, so Outline stands aside.
            outline={() => (edit.pagesChanged() ? [] : outline())}
            annotations={annotations}
            chosen={() => (edit.active() ? edit.selected() : null)}
            onPick={pickAnnotation}
            onDelete={deleteAnnotation}
            canDelete={() => edit.canEdit()}
            onClose={() => {
              setRail(false);
              root?.querySelector<HTMLButtonElement>(".pdfe-rail-toggle")?.focus();
            }}
          />
        </Show>
        {/* While editing, Find's field floats over the page's top corner: the bar keeps its two rows. */}
        <Show when={edit.active() && !phone() && findOpen()}>
          <div
            class="pdfe-find"
            onKeyDown={(e) => {
              // Escape puts the field away, as the glyph does, and hands the keys back to the glyph (a narrow row's
              // field does so itself).
              if (e.defaultPrevented || e.isComposing || e.keyCode === 229 || e.key !== "Escape") return;
              e.preventDefault();
              e.stopPropagation();
              toggleFind();
              root?.querySelector<HTMLButtonElement>(".pdfe-find-tool > .dla-tool")?.focus();
            }}
          >
            <form class="dla-search" role="search" onSubmit={onFindSubmit}>
              {findFields()}
            </form>
          </div>
        </Show>
        <div
          class="dla-pdf-view"
          ref={(el) => {
            view = el;
            setViewEl(el);
            ro?.observe(el);
            setWidth(el.clientWidth || 800);
          }}
          tabindex="0"
          role="document"
          aria-label={props.deliverable.name}
        >
          <Show when={!doc()}>
            <p class="dla-wait">{t("deliverables.pdf.openingThePdf")}</p>
          </Show>
          <div
            class="dla-pdf-page"
            // The paper is left to right in any app: pdf.js sets each glyph by its left edge, and a canvas in a right-to-left
            // page sets it by its right (garbled words). Its text layer, pins and marks stand in the same coordinates.
            dir="ltr"
            data-paper={props.dimPaper ? "dim" : "true"}
            data-annotating={annotating() ? "" : undefined}
            // While Notes annotates, a drag boxes the page: never the phone's swipe back from the screen's edge.
            data-no-swipe-back={annotating() ? "" : undefined}
            hidden={!doc()}
            ref={(el) => (pageBox = el)}
            onMouseUp={onUp}
            onPointerDown={onDown}
            onPointerMove={onMove}
            onPointerUp={onDragEnd}
            onPointerCancel={onDragCancel}
          >
            <canvas class="dla-pdf-canvas" ref={(el) => (canvas = el)} aria-hidden="true" />
            <div class="textLayer" ref={(el) => (textHost = el)} />
            <div class="dla-glide" ref={(el) => (glideHost = el)} aria-hidden="true" data-find-skip="" />
            <div class="dla-marks">
              <For each={onPage()}>
                {(m) => (
                  <button
                    type="button"
                    class="dla-pin"
                    data-shape={m.sel.rect ? "box" : "page"}
                    data-selected={props.selectedNoteId === m.note.id ? "" : undefined}
                    data-resolved={m.note.status === "resolved" ? "" : undefined}
                    style={m.sel.rect ? pct(m.sel.rect) : undefined}
                    aria-label={t("deliverables.note.numbered", { n: String(m.n) })}
                    // A press on the painted number or box is the pin's; on its finger reach, the page's.
                    onPointerDown={(e) => reach.pin(e, m.note.id)}
                    // A drag from its reach that a finger's own slop still clicks is the page's box, never the note.
                    onClick={(e) => reach.click(e) && props.onNoteSelect(m.note.id)}
                  >
                    <span class="dla-pin-n">{m.n}</span>
                  </button>
                )}
              </For>
              <Show when={active()}>{(r) => <span class="dla-sel" style={pct(r())} />}</Show>
              <For each={noteWords()}>{(r) => <span class="dla-words" style={pct(r)} />}</For>
              <Show when={!reachHeld() && drag()}>{(d) => <span class="dla-sel dla-sel-live" style={pct(rectFrom(d().x0, d().y0, d().x1, d().y1))} />}</Show>
            </div>
            <Show when={edit.active() && size()}>{(sz) => <PdfPageOverlay ctl={edit} words={words} pageSize={{ width: sz().w / zoom(), height: sz().h / zoom() }} />}</Show>
          </div>
          <Show when={size() && notes().length > 0}>
            <p class="dla-hint">{t("deliverables.pdf.notesOnPage", { notes: notes().length === 1 ? t("deliverables.note.oneNote") : t("deliverables.note.many", { n: String(notes().length) }), n: String(onPage().length) })}</p>
          </Show>
          <Show when={partLost()}>
            {(retry) => (
              <p class="dla-hint dla-lost" role="status">
                <span>{t("deliverables.pdf.partDidntLoad")}</span>
                {" · "}
                <Tool
                  label={t("deliverables.tryAgain")}
                  onClick={() => {
                    const again = retry();
                    setPartLost(null);
                    again();
                  }}
                />
              </p>
            )}
          </Show>
        </div>
        <Show when={edit.active() && edit.organizer()}>
          <PdfPageOrganizer ctl={edit} doc={doc} />
        </Show>
        </div>
      </Show>
      <Show when={edit.padOpen()}>
        <PdfSignaturePad ctl={edit} />
      </Show>
      {/* A small form field under a finger, filled at the foot (Iter 3A). */}
      <Show when={edit.active() && edit.formSheet()}>
        <PdfFormFieldSheet ctl={edit} />
      </Show>
    </div>
  );
}

/**
 * pdf.js's range transport over a `RangeReader`: each part pdf.js asks for is read by range, the address minted again
 * when its ticket ran out, asked again when it failed on the way. A part that still can't be read is said (`failed`,
 * with a way to read every such part again), never left to wait for ever, and the document stays open. Each part that
 * comes in is `progressed`: an open still reading parts is never taken for hung by a teardown waiting on it, and one
 * taken for hung that reads a part again is waited on again by the next. Let go with the document (`abort`).
 */
/** What the range transport reads parts by: a `RangeReader` (an HTTP address), or a PDF read by range over pill.link. */
type PartReader = Pick<RangeReader, "read" | "abort" | "aborted">;

/** A PDF read by range over pill.link (`localRangeOf`) as the transport reads it: `[begin, end)`, let go with `ctl`. */
function heldRangeReader(range: HeldRange, ctl: AbortController): PartReader {
  return {
    read: (begin: number, end: number) => range.readRange(begin, end, ctl.signal),
    abort: () => ctl.abort(),
    get aborted() {
      return ctl.signal.aborted;
    },
  };
}

function rangeTransport(
  p: Pdfjs,
  reader: PartReader,
  total: number,
  initial: Uint8Array,
  failed: (retry: () => void) => void,
  progressed: () => void,
): InstanceType<Pdfjs["PDFDataRangeTransport"]> {
  class ReMintablePdfRangeTransport extends p.PDFDataRangeTransport {
    /** The parts that could not be read, read again by `retry`. */
    private lost: Array<[number, number]> = [];
    private retry = () => {
      const parts = this.lost;
      this.lost = [];
      for (const [b, e] of parts) this.requestDataRange(b, e);
    };
    requestDataRange(begin: number, end: number): void {
      reader.read(begin, end).then(
        (chunk) => {
          if (reader.aborted) return;
          progressed();
          this.onDataRange(begin, chunk);
        },
        () => {
          if (reader.aborted) return;
          this.lost.push([begin, end]);
          failed(this.retry);
        },
      );
    }
    abort(): void {
      reader.abort();
      super.abort();
    }
  }
  return new ReMintablePdfRangeTransport(total, initial);
}

/** Whether a press landed on the page's words (pdf.js's text layer spans), which keep it for a highlight. */
function onText(target: EventTarget | null): boolean {
  const el = target as Element | null;
  return !!el && typeof el.closest === "function" && !!el.closest(".textLayer span, .textLayer br");
}

export const pdfAdapter: DeliverableAdapter = {
  id: "builtin.pdf",
  kind: "pdf",
  canHandle: handles("pdf"),
  capabilities: (mime, ext) => capabilitiesFor("pdf", mime, ext),
  Component: PdfView,
};
