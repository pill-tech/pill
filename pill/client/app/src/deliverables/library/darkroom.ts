// Where a file with something to look at is opened, once, to make the one small picture its tile shows. Whatever opens
// it (a decoder, a player, pdf.js, the Office engine, a WebGL context) is this module's own, never a view's, works on one
// file at a time and is let go: at once where it is cheap to make again, after a few idle seconds where it is not. What
// comes out is a picture of the size it is drawn, so a 40-megapixel photo, a 300-page PDF and a film cost a tile the same.
//
// The app's safety rules hold here as in the adapters (`adapters/safety.ts`): an SVG and a web page are only ever drawn
// as a picture from a `data:` address, where no script runs and nothing is fetched, and only as `still.ts` wrote them out
// again (what could ask is gone); that is done apart from the app where the browser has a thread for it, and stopped there
// if it takes too long (`offstage.ts`), and here where it has none, what is drawn counted first; a model loads nothing but itself; every read is bounded, and
// so is what a file says it opens to (`bounds.ts`): its points, its faces, what it unpacks to. An Office file is opened
// by the app's own engine first, which holds it to its bounds as it unpacks it: what that refuses, nothing here opens. A
// picture made for a tile that is no longer wanted is let go by the sitting that made it (`Sitter.hold`).

import { sniff, SVG, svgUrl } from "../../md/imageRef";
import { decodeDataUri, imageMime, isGzip, SVG_MOST, waveformFits, WAVEFORM_DECODE_MOST, WAVEFORM_RATE } from "../adapters/safety";
import { textOf } from "../adapters/shared";
import { OfficeEngineClient } from "../office/engineClient";
import { sheetParsed } from "../office/sheetEditorModel";
import { isRefusal, isWasmCrash, sharedOfficeWasm } from "../office/wasmClient";
import type * as ThreeNS from "three";
import { CANVAS_MOST, modelFits, OFFICE_UNPACKED_MOST, PICTURE_MOST, pictureSize, PIXELS_ALONE, PIXELS_MOST, TooLarge } from "./bounds";
import { inflated } from "./inflate";
import { foretold, oneByOne, passing, Slow, SLOW_MS, Unread, within } from "./keep";
import { BARS, edgeOf, hangOf, lookOf, shapeOf, TILE_RATIO, type Look } from "./look";
import { offstage, type Stage } from "./offstage";
import { zipEntries, zipRead, zipUnpacks } from "./pack";
import type { Specimen } from "./specimen";
import { drawingStill, SITE_H, SITE_W, siteStill, sizedTo, type Drawing } from "./still";

/** The widest a tile's picture is kept, in device pixels: a tile is at most about 360 CSS pixels, on a 2x screen. */
const PRINT_W = 720;
const PRINT_H = 540;

/** What a sitting is given to read a file by. */
export interface Sitter {
  name: string;
  ext: string;
  mime: string;
  /** The live revision's address: a stream's on this origin, or one held on this device. */
  url: string;
  /** Whether the address is read a part at a time by whoever asks (a stream of this origin), never whole first. */
  streams: boolean;
  size: number;
  signal: AbortSignal;
  /** Its bytes, at most `most`; throws `TooLarge` past it. */
  bytes(most: number): Promise<Uint8Array>;
  /** Keeps a picture made for this file (`blob:`) until the sitting ends; throws, and lets it go, once it has. */
  hold(url: string): string;
  /** Runs what draws a file someone else drew, timed: one that holds the app up is known, and not drawn again (`slowly`). */
  timed<T>(run: () => Promise<T>): Promise<T>;
  /** It took too long where it held up nothing, and was stopped: known from then on too. */
  late(): void;
}

const stopped = (s: AbortSignal): void => {
  if (s.aborted) throw new DOMException("Aborted", "AbortError");
};

/** The longest one file may hold an engine: past it the engine is let go with the file, and the next has a new one. */
const SITTING_MOST_MS = 30_000;

/** Something heavy kept a few seconds past its last use, then let go. */
function kept<T>(make: () => Promise<T> | T, drop: (t: T) => void, idleMs: number) {
  let thing: Promise<T> | null = null;
  let line: Promise<unknown> = Promise.resolve();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const letGo = () => {
    const t = thing;
    thing = null;
    void t?.then(drop, () => undefined);
  };
  /** Runs `use` with it, one at a time, in the order asked. A use that fails lets it go: the next starts afresh. */
  return <R>(signal: AbortSignal, use: (t: T) => Promise<R>): Promise<R> => {
    const run = line.then(async () => {
      // Its tile went while it waited: nothing is opened for it.
      stopped(signal);
      clearTimeout(timer);
      try {
        return await within(SITTING_MOST_MS, async () => use(await (thing ??= Promise.resolve(make()))));
      } catch (e) {
        if (!(e instanceof DOMException && e.name === "AbortError")) letGo();
        throw e;
      } finally {
        timer = setTimeout(letGo, idleMs);
      }
    });
    line = run.catch(() => undefined);
    return run;
  };
}

/**
 * The one drawing, page or model being drawn, the others behind it: a drawing is timed, and never for the time another
 * took. A model is not (`timed`): the first of them starts the 3D engine, which says nothing of the file.
 */
let easel: Promise<unknown> = Promise.resolve();
function atEasel<T>(s: Sitter, draw: () => Promise<T>, timed = true): Promise<T> {
  const run = easel.then(() => {
    stopped(s.signal);
    const drawn = () => within(SITTING_MOST_MS, draw);
    return timed ? s.timed(drawn) : drawn();
  });
  easel = run.catch(() => undefined);
  return run;
}

/** Draws apart from the app (`offstage`): null where this browser can't, and the file is to be drawn at the easel. */
async function drawnApart<T>(s: Sitter, draw: (stage: Stage) => Promise<T>): Promise<T | null> {
  try {
    return await offstage(s.signal, draw);
  } catch (e) {
    if (e instanceof Slow) s.late();
    throw e;
  }
}

// ------------------------------------------------------------------------------------------------------ prints

/** Draws all of a picture `w` by `h` from `x`, `y`. */
type Paint = (ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number) => Promise<void> | void;
const paintOf =
  (src: CanvasImageSource): Paint =>
  (ctx, x, y, w, h) =>
    ctx.drawImage(src, x, y, w, h);
/** The same of what is open in the frame: its points alone come back. */
const paintFrom =
  (stage: Stage): Paint =>
  async (ctx, x, y, w, h) => {
    const points = await stage.paint(ctx.canvas.width, ctx.canvas.height, x, y, w, h);
    try {
      ctx.drawImage(points, 0, 0);
    } finally {
      points.close();
    }
  };

function canvasOf(w: number, h: number): [HTMLCanvasElement, CanvasRenderingContext2D] {
  // A shape no tile has (a slide a mile tall): refused before it is given the memory.
  if (!(w * h <= CANVAS_MOST && w < 16_384 && h < 16_384)) throw new TooLarge();
  const c = document.createElement("canvas");
  c.width = Math.max(1, Math.round(w));
  c.height = Math.max(1, Math.round(h));
  const ctx = c.getContext("2d", { willReadFrequently: w * h <= 64 * 64 });
  if (!ctx) throw new Error("No canvas");
  ctx.imageSmoothingQuality = "high";
  return [c, ctx];
}

/** A canvas as a small picture of this app's own making (`blob:`), its memory let go. */
async function print(s: Sitter, c: HTMLCanvasElement, clear: boolean): Promise<string> {
  const as = (type: string, q?: number) => new Promise<Blob | null>((r) => c.toBlob(r, type, q));
  let blob: Blob | null;
  try {
    blob = await as("image/webp", 0.88);
    // A browser that writes no WebP gives a PNG: right for a clear ground, large for a photo.
    if (blob && blob.type !== "image/webp" && !clear) blob = (await as("image/jpeg", 0.88)) ?? blob;
  } finally {
    c.width = c.height = 0;
  }
  if (!blob) throw new Error("No picture");
  return s.hold(URL.createObjectURL(blob));
}

async function imageFrom(url: string): Promise<HTMLImageElement> {
  const img = new Image();
  img.decoding = "async";
  img.src = url;
  await img.decode();
  return img;
}

async function lookAt(paint: Paint, w: number, h: number): Promise<Look | null> {
  const k = 48 / Math.max(w, h);
  const [c, ctx] = canvasOf(Math.max(4, w * k), Math.max(4, h * k));
  await paint(ctx, 0, 0, c.width, c.height);
  try {
    return lookOf(ctx.getImageData(0, 0, c.width, c.height).data, c.width, c.height);
  } catch {
    // A browser that won't read a canvas an SVG was drawn on: nothing is known of it.
    return null;
  }
}

/** An SVG's own size, from its box or its width and height: a drawing with neither is taken as square. */
function svgSize(bytes: Uint8Array): { w: number; h: number } {
  const head = new TextDecoder().decode(bytes.subarray(0, 16_384));
  const tag = /<svg\b[^>]*>/i.exec(head)?.[0] ?? "";
  const box = /\bviewBox\s*=\s*["']\s*[-\d.e]+[\s,]+[-\d.e]+[\s,]+([\d.e]+)[\s,]+([\d.e]+)/i.exec(tag);
  const side = (k: string) => Number(new RegExp(`\\s${k}\\s*=\\s*["']\\s*([\\d.]+)(?:px)?\\s*["']`, "i").exec(tag)?.[1]);
  const [w, h] = box ? [Number(box[1]), Number(box[2])] : [side("width"), side("height")];
  return w > 0 && h > 0 && w <= 1e6 && h <= 1e6 ? { w, h } : { w: 512, h: 512 };
}

/** What is drawn as many times as this or more is tried small first: anything less is soon drawn, whatever it is. */
const TRIED_FROM = 3_000;

/** Whether a drawing is drawn before it holds up the app, by trials of it (`foretold`). `w` by `h`: how large it will be drawn. */
async function soonDrawn(s: Sitter, svg: string, drawn: number, w: number, h: number): Promise<boolean> {
  if (drawn < TRIED_FROM) return true;
  const trial = async (side: number): Promise<number> => {
    // Its own copy each time: a browser keeps what it made of one.
    const begun = performance.now();
    const img = await imageFrom(svgUrl(new TextEncoder().encode(sizedTo(svg, side))));
    stopped(s.signal);
    // Laid out as it is opened, which takes as long at any size.
    if (performance.now() - begun > SLOW_MS) return Infinity;
    const k = side / Math.max(w, h);
    const [c, ctx] = canvasOf(w * k, h * k);
    const from = performance.now();
    try {
      ctx.drawImage(img, 0, 0, c.width, c.height);
      ctx.getImageData(0, 0, 1, 1);
    } catch {
      // A browser that won't read a canvas an SVG was drawn on does not say when it was: `slowly` alone is left to.
      return 0;
    }
    return performance.now() - from;
  };
  return foretold(trial, PRINT_W / 7.5, Math.max(w, h));
}

/** A drawing's file as letters. */
function lettersOf(bytes: Uint8Array): string {
  if (bytes.length > SVG_MOST) throw new TooLarge();
  // In the letters it says it is in, where they are ones a browser reads: it is written out again in UTF-8.
  const said = /^[^<]*<\?xml[^>]*?\bencoding\s*=\s*["']([\w.:-]+)/i.exec(new TextDecoder("latin1").decode(bytes.subarray(0, 512)))?.[1];
  try {
    // A file that says it is in UTF-16 in letters that are not is in UTF-8, as a browser has it.
    return new TextDecoder(said && !/^utf-?16/i.test(said) ? said : "utf-8").decode(bytes);
  } catch {
    return new TextDecoder().decode(bytes);
  }
}

/** A drawing's file as it may be drawn here (`drawingStill`), whole: with a picture left out of it, it is not that file. */
function drawable(text: string): Drawing {
  const got = drawingStill(text);
  if (!got || got.short) throw new TooLarge();
  return { ...got, svg: sizedTo(got.svg, PRINT_W) };
}

/** Very large pictures are decoded one at a time, however few bytes they came in: each can take a quarter of a gigabyte. */
let alone: Promise<unknown> = Promise.resolve();
function decoded(s: Sitter, bytes: Uint8Array): Promise<ImageBitmap> {
  const type = imageMime(s.ext, s.mime);
  // Named a drawing and not one: no browser is left to decide what it is.
  if (type === SVG) throw new Error("Not a drawing");
  // One that does not say its size is never opened to find out.
  const size = pictureSize(bytes);
  if (!size || size.w * size.h > PIXELS_MOST) throw new TooLarge();
  const points = size.w * size.h;
  const open = () => (stopped(s.signal), createImageBitmap(new Blob([bytes as BlobPart], { type })));
  if (points <= PIXELS_ALONE) return open();
  const run = alone.then(open);
  alone = run.catch(() => undefined);
  return run;
}

export async function sitPicture(s: Sitter): Promise<Specimen> {
  let bytes = await s.bytes(PICTURE_MOST);
  if (isGzip(bytes)) bytes = await inflated(bytes, "gzip", SVG_MOST, s.signal);
  stopped(s.signal);
  if (sniff(bytes) !== SVG) {
    const src = await decoded(s, bytes);
    try {
      return await hung(s, paintOf(src), src.width, src.height);
    } finally {
      src.close();
    }
  }
  const text = lettersOf(bytes);
  const { w, h } = svgSize(bytes);
  const apart = await drawnApart(s, async (stage) => {
    if (!(await stage.open("drawing", text, PRINT_W)).drawn) throw new TooLarge();
    return hung(s, paintFrom(stage), w, h, 8);
  });
  if (apart) return apart;
  // Counting a drawing is timed with drawing it: either could be made to take for ever.
  return atEasel(s, async () => {
    const { svg, drawn, asIs } = drawable(text);
    if (!(await soonDrawn(s, svg, drawn, PRINT_W, PRINT_H))) throw new TooLarge();
    const url = svgUrl(new TextEncoder().encode(svg));
    const img = await imageFrom(url);
    return hung(s, paintOf(img), w, h, 8, asIs).catch((e: unknown) => {
      if (e instanceof TooLarge || s.signal.aborted) throw e;
      return { k: "picture", src: url, w: Math.round(w), h: Math.round(h), fit: "mat", mat: "", clear: true, edge: "" };
    });
  });
}

/** A picture as its tile hangs it, `w` by `h` of its own and drawn at most `larger` than that. `asIs`: with its margin. */
async function hung(s: Sitter, paint: Paint, w: number, h: number, larger = 1, asIs = false): Promise<Specimen> {
  const look = await lookAt(paint, w, h);
  const hang = hangOf(w, h, look);
  // The artwork without its clear margin, so a small mark on a large canvas is hung as large as a large one.
  const cut = look?.clear && !asIs ? look.box : { x: 0, y: 0, w: 1, h: 1 };
  const [sw, sh] = [w * cut.w, h * cut.h];
  const k = Math.min(larger, hang.fit === "cover" ? Math.max(PRINT_W / sw, PRINT_H / sh) : Math.min(PRINT_W / sw, PRINT_H / sh));
  const [c, ctx] = canvasOf(sw * k, sh * k);
  await paint(ctx, -w * cut.x * k, -h * cut.y * k, w * k, h * k);
  return { k: "picture", src: await print(s, c, !!look?.clear), w: Math.round(w), h: Math.round(h), ...hang, clear: !!look?.clear, edge: edgeOf(look) };
}

// ------------------------------------------------------------------------------------------------------ media

/** A player's own facts, once it knows them, and the player let go. */
async function withPlayer<R>(kind: "audio" | "video", url: string, signal: AbortSignal, use: (el: HTMLVideoElement) => Promise<R>): Promise<R> {
  stopped(signal);
  const el = document.createElement(kind) as HTMLVideoElement;
  let stop: () => void = () => undefined;
  el.muted = true;
  el.preload = kind === "audio" ? "metadata" : "auto";
  el.playsInline = true;
  try {
    await new Promise<void>((ok, no) => {
      const timer = setTimeout(() => no(new Unread("Not read in time")), 12_000);
      const end = (f: () => void) => () => (clearTimeout(timer), f());
      el.addEventListener(kind === "audio" ? "loadedmetadata" : "loadeddata", end(ok), { once: true });
      el.addEventListener("error", end(() => no(new Error("Not playable"))), { once: true });
      stop = end(() => no(new DOMException("Aborted", "AbortError")));
      signal.addEventListener("abort", stop, { once: true });
      el.src = url;
      el.load();
    });
    return await use(el);
  } finally {
    signal.removeEventListener("abort", stop);
    el.removeAttribute("src");
    el.load();
  }
}

/** The most of a recording that does not say how long it is that is decoded: at a voice note's rate, a few minutes. */
const UNTIMED_MOST = 1 << 20;

export async function sitSound(s: Sitter): Promise<Specimen> {
  const seconds = await withPlayer("audio", s.url, s.signal, async (el) => (Number.isFinite(el.duration) ? el.duration : 0)).catch((e: unknown) => {
    if (e instanceof DOMException) throw e;
    return 0;
  });
  const Ctx = (globalThis as { OfflineAudioContext?: typeof OfflineAudioContext }).OfflineAudioContext;
  if (Ctx && (seconds ? waveformFits(seconds) : s.size <= UNTIMED_MOST) && s.size <= WAVEFORM_DECODE_MOST) {
    try {
      const bytes = await s.bytes(seconds ? WAVEFORM_DECODE_MOST : UNTIMED_MOST);
      stopped(s.signal);
      const sound = await new Ctx(1, 1, WAVEFORM_RATE).decodeAudioData(bytes.slice().buffer);
      return { k: "sound", peaks: shapeOf(sound.getChannelData(0), BARS), seconds: seconds || sound.duration, real: true };
    } catch (e) {
      if (e instanceof DOMException && e.name === "AbortError") throw e;
      // Too long to decode, or in a form this browser only plays: its length alone.
    }
  }
  if (!seconds) throw new Error("Not a recording this browser reads");
  return { k: "sound", peaks: [], seconds, real: false };
}

export function sitFilm(s: Sitter): Promise<Specimen> {
  return withPlayer("video", s.url, s.signal, async (el) => {
    const seconds = Number.isFinite(el.duration) ? el.duration : 0;
    const [w, h] = [el.videoWidth, el.videoHeight];
    if (!w || !h) throw new Error("No picture");
    const seek = (t: number) =>
      new Promise<void>((ok) => {
        const done = () => (clearTimeout(timer), s.signal.removeEventListener("abort", done), ok());
        const timer = setTimeout(done, 4_000);
        el.addEventListener("seeked", done, { once: true });
        s.signal.addEventListener("abort", done, { once: true });
        el.currentTime = t;
      });
    // A film often opens on black, or on a title fading in: of a few moments, the one with the most in it.
    let best = { t: 0, score: -1 };
    for (const at of seconds > 0 ? [0.12, 0.35, 0.6, 0.82] : [0]) {
      stopped(s.signal);
      await seek(at * seconds);
      const [c, ctx] = canvasOf(32, 18);
      ctx.drawImage(el, 0, 0, c.width, c.height);
      const { spread, light } = lookOf(ctx.getImageData(0, 0, c.width, c.height).data, c.width, c.height);
      const score = spread + Math.min(light, 255 - light) * 0.25;
      if (score > best.score) best = { t: at * seconds, score };
    }
    await seek(best.t);
    stopped(s.signal);
    // Drawn to cover its tile; a strip of a film no longer than twice that.
    const k = Math.min(1, Math.max(PRINT_W / w, PRINT_H / h), (PRINT_W * 2) / w, (PRINT_W * 2) / h);
    const [c, ctx] = canvasOf(w * k, h * k);
    ctx.drawImage(el, 0, 0, c.width, c.height);
    const edge = edgeOf(await lookAt(paintOf(c), c.width, c.height));
    return { k: "film", src: await print(s, c, false), seconds, w, h, edge };
  });
}

// ------------------------------------------------------------------------------------------------------ PDF

type Pdfjs = typeof import("pdfjs-dist");
/** Past this a PDF on this origin is read a part at a time; one held elsewhere is read whole to `PDF_WHOLE_MOST`. */
const PDF_WHOLE = 2 << 20;
const PDF_WHOLE_MOST = 24 << 20;

/**
 * pdf.js with a worker of the Library's own. A reader shares one worker port among its documents and must never open one
 * while another is let go (`PdfAdapter` `openAfterTeardowns`): here nothing of a reader's is touched.
 */
const pdfDesk = kept(
  async () => {
    const [p, w] = await Promise.all([import("pdfjs-dist"), import("pdfjs-dist/build/pdf.worker.min.mjs?worker")]);
    const port = new w.default({ name: "pill-library-pdf" });
    return { p: p as Pdfjs, port, worker: new p.PDFWorker({ port } as unknown as ConstructorParameters<Pdfjs["PDFWorker"]>[0]) };
  },
  ({ port, worker }) => {
    worker.destroy();
    port.terminate();
  },
  8_000,
);

export async function sitFolio(s: Sitter): Promise<Specimen> {
  if (s.ext !== "pdf" && s.ext) return cover(s, "folio");
  const ranged = s.streams && s.size > PDF_WHOLE;
  const data = ranged ? null : await s.bytes(PDF_WHOLE_MOST);
  return pdfDesk(s.signal, async ({ p, worker }) => {
    stopped(s.signal);
    const opts = { worker, enableXfa: false, disableAutoFetch: true, disableStream: true, maxImageSize: PIXELS_MOST } as const;
    const task = p.getDocument(data ? { ...opts, data } : { ...opts, url: new URL(s.url, location.href).href, rangeChunkSize: 65_536 });
    // Its tile gone, it stops where it is: what it reads, and what it draws.
    const stop = () => void task.destroy().catch(() => undefined);
    s.signal.addEventListener("abort", stop, { once: true });
    try {
      const doc = await task.promise;
      stopped(s.signal);
      const page = await doc.getPage(1);
      const base = page.getViewport({ scale: 1 });
      const vp = page.getViewport({ scale: PRINT_W / base.width });
      // A receipt's roll is as long as it likes: the tile shows its head.
      const [c] = canvasOf(vp.width, Math.min(vp.height, vp.width * 1.5));
      await page.render({ canvas: c, viewport: vp }).promise;
      const pages = doc.numPages;
      page.cleanup();
      return { k: "folio", src: await print(s, c, false), pages, ratio: base.width / base.height } satisfies Specimen;
    } catch (e) {
      stopped(s.signal);
      throw e;
    } finally {
      s.signal.removeEventListener("abort", stop);
      await task.destroy().catch(() => undefined);
    }
  });
}

// ------------------------------------------------------------------------------------------------------ Office

/** The most of an Office file read for a tile. */
const OFFICE_MOST = 32 << 20;

/** An Office file's bytes, once it says it unpacks to no more than an engine is given here. One that does not say is refused. */
export async function officeBytes(s: Sitter): Promise<Uint8Array> {
  const bytes = await s.bytes(OFFICE_MOST);
  const whole = zipUnpacks(bytes);
  if (whole === null || whole > OFFICE_UNPACKED_MOST) throw new TooLarge();
  return bytes;
}

/** The app's own engine is one, and answers a few files at once: one that stops it takes the others' answers with it. */
export const askOffice = oneByOne(isWasmCrash);

/**
 * What the app's own engine says of a file before another opens it. It unpacks the file whole and holds it to its bounds
 * as it goes, whatever the file says of itself, so its refusal is the last word (as is a file that stops it, alone:
 * `askOffice`). Any other failure (the engine did not start) is of the moment.
 */
function vetted<T>(ask: () => Promise<T>): Promise<T> {
  return askOffice(ask).catch((e: unknown) => {
    throw isRefusal(e) || isWasmCrash(e) ? e : new Unread("The Office engine did not start");
  });
}

/** The engine that lays out sheets and slides: one worker for the Library, a file at a time. */
const officeDesk = kept(
  () => new OfficeEngineClient(),
  (e) => e.destroy(),
  8_000,
);

/** The most of a sheet's rows read, to be counted, and the last row a sheet can have. */
const ROWS_READ = 5_000;
const ROW_LAST = 1_048_575;

/**
 * A sheet's first rows as the workbook shows them (its formats and formulas read), how many rows hold something (`more`:
 * of the first `ROWS_READ`, and there are others past them) and how many sheets it has.
 */
export async function openWorkbook(s: Sitter): Promise<{ grid: string[][]; rows: number; more: boolean; sheets: number }> {
  const bytes = await officeBytes(s);
  const can = await vetted(() => sharedOfficeWasm().inspectCapabilities(bytes));
  if (can.kind !== "xlsx" || can.level === "unsupported") throw new Error("Not a workbook this opens");
  stopped(s.signal);
  return officeDesk(s.signal, async (e) => {
    stopped(s.signal);
    const info = await e.open(bytes.slice().buffer, { name: s.name });
    const shown = info.xlsx?.sheets.filter((x) => !x.hidden) ?? [];
    const first = shown.find((x) => x.index === info.xlsx?.active) ?? shown[0];
    if (!first) throw new Error("Not a workbook");
    // `xlsx.load` only starts a sheet's parse; the engine says when it is done (`sheetEditorModel.ts` `sheetParsed`).
    const whole = await sheetParsed(e as unknown as Parameters<typeof sheetParsed>[0], first.index);
    if (!whole) stopped(s.signal);
    // To the row before its last number.
    const block = (await e.call("xlsx.block", first.index, 0, ROWS_READ)).rows as unknown as { r: number; cells: [number, string, ...unknown[]][] }[];
    const grid: string[][] = [];
    let last = 0;
    for (const row of block) {
      const said = row.cells.filter(([, v]) => String(v ?? "").trim());
      if (!said.length) continue;
      last++;
      if (row.r < 60) {
        while (grid.length < row.r) grid.push([]);
        const cells: string[] = [];
        for (const [c, v] of said) if (c < 60) cells[c] = String(v);
        grid[row.r] = Array.from(cells, (v) => v ?? "");
      }
    }
    const past = shown.length > 1 ? 0 : (await e.call("xlsx.stats", first.index, { r0: ROWS_READ, c0: 0, r1: ROW_LAST, c1: 16_383 })).count;
    return { grid, rows: last, more: !whole || past > 0, sheets: shown.length };
  });
}

/**
 * Whether a slide's drawing may be read at all. Its photographs are written in it whole, so a slide of one is many times a
 * drawing's most: they are held to their points (`Held`), and the drawing itself to `SVG_MOST`. A picture past that is left out of it.
 */
const slideFits = (svg: string): boolean => svg.length <= OFFICE_MOST && svg.replace(/data:[^"]*/g, "").length <= SVG_MOST;

/** A slide's drawing as it may be drawn here. */
function slideOf(svg: string): Drawing {
  const got = drawingStill(svg);
  if (!got) throw new TooLarge();
  return { ...got, svg: sizedTo(got.svg, PRINT_W) };
}

/** A presentation's first slide, and the three after it, each drawn by the engine and kept small. */
export async function sitDeck(s: Sitter): Promise<Specimen> {
  if (s.ext === "key") return cover(s, "deck");
  const own = await officeBytes(s);
  // As the editor does: placeholders that take their place from a layout are given one before they are drawn.
  // None is given where it draws as it is; a refusal is no such answer.
  const bytes = (await vetted(() => sharedOfficeWasm().renderCopy(own))) ?? own;
  return officeDesk(s.signal, async (e) => {
    stopped(s.signal);
    const info = await e.open(bytes.slice().buffer as ArrayBuffer, { name: s.name });
    const deck = info.pptx;
    if (!deck) throw new Error("Not a presentation");
    const shown = deck.slides.filter((x) => !x.hidden);
    const draw = async (index: number, width: number): Promise<string> => {
      const made = await e.call("pptx.svg", index);
      if (!slideFits(made)) throw new TooLarge();
      const apart = await drawnApart(s, async (stage) => {
        if (!(await stage.open("slide", made, PRINT_W)).drawn) throw new TooLarge();
        return print(s, await onPaper(paintFrom(stage), width), false);
      });
      return apart ?? atEasel(s, () => slide(made, width));
    };
    const onPaper = async (paint: Paint, width: number): Promise<HTMLCanvasElement> => {
      const [c, ctx] = canvasOf(width, (width * deck.h) / deck.w);
      ctx.fillStyle = "#fff";
      ctx.fillRect(0, 0, c.width, c.height);
      await paint(ctx, 0, 0, c.width, c.height);
      return c;
    };
    const slide = async (made: string, width: number): Promise<string> => {
      const still = slideOf(made);
      if (!(await soonDrawn(s, still.svg, still.drawn, width, (width * deck.h) / deck.w))) throw new TooLarge();
      const svg = new TextEncoder().encode(still.svg);
      const c = await onPaper(paintOf(await imageFrom(svgUrl(svg))), width);
      // Read by `toBlob`: a browser that keeps a drawn SVG to itself gives the drawing's own address instead.
      return print(s, c, false).catch((x: unknown) => {
        if (s.signal.aborted || svg.length > SVG_MOST) throw x;
        return svgUrl(svg);
      });
    };
    const first = shown[0] ?? deck.slides[0];
    if (!first) throw new Error("No slides");
    const src = await draw(first.index, PRINT_W);
    const next: string[] = [];
    for (const x of shown.slice(1, 4)) {
      stopped(s.signal);
      next.push(
        await draw(x.index, 200).catch((e: unknown) => {
          if (e instanceof Slow) throw e;
          return "";
        }),
      );
    }
    return { k: "deck", src, next: next.filter(Boolean), slides: shown.length || deck.count, ratio: deck.w / deck.h };
  });
}

/** An Apple document's own picture of its first page (`preview.jpg`), as Finder shows it. */
async function cover(s: Sitter, as: "folio" | "deck"): Promise<Specimen> {
  const bytes = await s.bytes(OFFICE_MOST);
  const entry = zipEntries(bytes)
    ?.filter((e) => /(^|\/)(preview|thumbnail)\.jpe?g$/i.test(e.name))
    .sort((a, b) => b.size - a.size)[0];
  const jpg = entry && (await zipRead(bytes, entry, PICTURE_MOST));
  if (!jpg) throw new Error("No picture of its own");
  const src = await decoded({ ...s, ext: "jpg", mime: "image/jpeg" }, jpg);
  const ratio = src.width / src.height;
  const [c, ctx] = canvasOf(Math.min(PRINT_W, src.width), Math.min(PRINT_W, src.width) / ratio);
  ctx.drawImage(src, 0, 0, c.width, c.height);
  src.close();
  const at = await print(s, c, false);
  return as === "deck" ? { k: "deck", src: at, next: [], slides: 0, ratio } : { k: "folio", src: at, pages: 0, ratio };
}

// ------------------------------------------------------------------------------------------------------ web pages

const SITE_MOST = 3 << 20;

export async function sitSite(s: Sitter): Promise<Specimen> {
  const html = textOf(await s.bytes(SITE_MOST));
  /** What it calls itself: said, where it was read before its time was up. */
  const said: { words?: Site } = {};
  try {
    const apart = await drawnApart(s, async (stage) => {
      const { drawn, title, blurb } = await stage.open("site", html);
      const words = (said.words = siteOf(s, title, blurb));
      return drawn ? sitePrint(s, words, paintFrom(stage)) : words;
    });
    if (apart) return apart;
  } catch (e) {
    if (s.signal.aborted || passing(e) || !said.words) throw e;
    return said.words;
  }
  return atEasel(s, async () => {
    const { svg, title, blurb, drawn } = siteStill(html);
    const bare = siteOf(s, title, blurb);
    if (!svg || !(await soonDrawn(s, svg, drawn, SITE_W, SITE_H))) return bare;
    const url = svgUrl(new TextEncoder().encode(svg));
    const img = await imageFrom(url).catch(() => null);
    return img ? sitePrint(s, bare, paintOf(img), url) : bare;
  });
}

type Site = Extract<Specimen, { k: "site" }>;
const siteOf = (s: Sitter, title: string, blurb: string): Site => ({ k: "site", title: title || s.name.replace(/\.[a-z]+$/i, ""), src: "", blurb });

/** `bare` with its picture. `url`: its address, where a browser that keeps a drawn page to itself may be given that. */
async function sitePrint(s: Sitter, bare: Site, paint: Paint, url?: string): Promise<Specimen> {
  // One flat colour is a page that shows itself only by script: its words say more.
  const look = await lookAt(paint, SITE_W, SITE_H);
  if (look && look.spread < 1.2) return bare;
  const [c, ctx] = canvasOf(SITE_W, SITE_H);
  await paint(ctx, 0, 0, SITE_W, SITE_H);
  const src = await print(s, c, false).catch((e: unknown) => {
    if (s.signal.aborted || !url) throw e;
    return url;
  });
  return { ...bare, src };
}

// ------------------------------------------------------------------------------------------------------ models

type Three = typeof import("three");
const MODEL_MOST = 48 << 20;
/** The points of a model's outline looked at to frame it. */
const OUTLINE_MOST = 60_000;

const engine3d = () => Promise.all([import("three"), import("three/examples/jsm/environments/RoomEnvironment.js")]);

/** WebGL for the Library: one context, lit as a studio, let go once no model has asked for it in a while. */
const studio = kept(
  async () => {
    const [T, { RoomEnvironment }] = await engine3d();
    const renderer = new T.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: true, powerPreference: "low-power" });
    try {
      renderer.setPixelRatio(1);
      renderer.setSize(PRINT_W, PRINT_H, false);
      renderer.outputColorSpace = T.SRGBColorSpace;
      renderer.toneMapping = T.ACESFilmicToneMapping;
      const pmrem = new T.PMREMGenerator(renderer);
      const room = new RoomEnvironment();
      const lit = pmrem.fromScene(room, 0.04);
      room.dispose();
      pmrem.dispose();
      return { T, renderer, lit, env: lit.texture };
    } catch (e) {
      // A browser holds few contexts at once: one that could not be lit is given back, never left to be collected.
      renderer.dispose();
      renderer.forceContextLoss();
      throw e;
    }
  },
  ({ renderer, lit }) => {
    lit.dispose();
    renderer.dispose();
    renderer.forceContextLoss();
  },
  6_000,
);

/** A model from its own bytes, as `Model3dAdapter` parses one: what it embeds is read here, anything it names elsewhere refused. */
async function parseModel(T: Three, ext: string, bytes: Uint8Array): Promise<ThreeNS.Object3D> {
  const manager = new T.LoadingManager();
  // The glTF loader gives each picture in a `.glb` a `blob:` address of its own; a model that names one was refused (`modelFits`).
  const gltf = ext === "glb" || ext === "gltf";
  manager.setURLModifier((u) => (u.startsWith("data:") || (gltf && u.startsWith("blob:")) ? u : "data:,"));
  const clay = () => new T.MeshStandardMaterial({ color: 0xb2b5ac, metalness: 0.05, roughness: 0.6, side: T.DoubleSide });
  const buffer = bytes.slice().buffer as ArrayBuffer;
  if (ext === "stl") {
    const { STLLoader } = await import("three/examples/jsm/loaders/STLLoader.js");
    const geo = new STLLoader(manager).parse(buffer);
    geo.computeVertexNormals();
    // A print's bed is its floor: what a slicer calls up is up.
    geo.rotateX(-Math.PI / 2);
    return new T.Mesh(geo, clay());
  }
  if (ext === "obj") {
    const { OBJLoader } = await import("three/examples/jsm/loaders/OBJLoader.js");
    const group = new OBJLoader(manager).parse(new TextDecoder().decode(bytes));
    group.traverse((o) => {
      if ((o as ThreeNS.Mesh).isMesh) (o as ThreeNS.Mesh).material = clay();
    });
    return group;
  }
  if (ext === "ply") {
    const { PLYLoader } = await import("three/examples/jsm/loaders/PLYLoader.js");
    const geo = new PLYLoader(manager).parse(buffer);
    if (!geo.index) return new T.Points(geo, new T.PointsMaterial({ size: 0.01, vertexColors: !!geo.getAttribute("color") }));
    if (!geo.getAttribute("normal")) geo.computeVertexNormals();
    const m = clay();
    m.vertexColors = !!geo.getAttribute("color");
    return new T.Mesh(geo, m);
  }
  const { GLTFLoader } = await import("three/examples/jsm/loaders/GLTFLoader.js");
  const loader = new GLTFLoader(manager);
  let opened = 0;
  loader.register((parser) => {
    parser.textureLoader = new T.TextureLoader(manager);
    const files = parser.fileLoader;
    files.load = ((url: string, onLoad?: (d: ArrayBuffer) => void, _p?: unknown, onError?: (e: unknown) => void) => {
      try {
        const b = decodeDataUri(url, MODEL_MOST - opened);
        opened += b.byteLength;
        queueMicrotask(() => onLoad?.(b.slice().buffer as ArrayBuffer));
      } catch (e) {
        queueMicrotask(() => onError?.(e));
      }
    }) as unknown as typeof files.load;
    return { name: "pill_local_only" };
  });
  return new Promise((ok, no) => loader.parse(buffer, "", (g) => ok(g.scene), no));
}

export async function sitModel(s: Sitter): Promise<Specimen> {
  const bytes = await s.bytes(MODEL_MOST);
  if (!modelFits(s.ext, bytes)) throw new TooLarge();
  // Over the line before its turn comes: no drawing waits for that.
  await within(SITTING_MOST_MS, engine3d);
  return atEasel(s, () => modelPrint(s, bytes), false);
}

function modelPrint(s: Sitter, bytes: Uint8Array): Promise<Specimen> {
  return studio(s.signal, async ({ T, renderer, env }) => {
    stopped(s.signal);
    // Taken back by the browser (too many open, a sleeping phone): a fresh one is made for the next try.
    if (renderer.getContext().isContextLost()) throw new Unread("The 3D view stopped");
    const model = await parseModel(T, s.ext, bytes);
    const scene = new T.Scene();
    try {
      stopped(s.signal);
      scene.environment = env;
      scene.environmentIntensity = 0.45;
      const key = new T.DirectionalLight(0xffffff, 2.4);
      const rim = new T.DirectionalLight(0xffffff, 1.1);
      scene.add(key, key.target, rim, rim.target, model);
      model.updateMatrixWorld(true);
      const box = new T.Box3().setFromObject(model);
      const mid = box.getCenter(new T.Vector3());
      const size = box.getSize(new T.Vector3());
      const r = Math.max(size.length() / 2, 1e-6);
      // Three quarters round and a little from above: the view that says most of a shape.
      const from = new T.Vector3(Math.sin(0.62) * Math.cos(0.4), Math.sin(0.4), Math.cos(0.62) * Math.cos(0.4));
      key.position.copy(mid).add(new T.Vector3(-1.2, 2.2, 1.6).multiplyScalar(r));
      key.target.position.copy(mid);
      rim.position.copy(mid).add(new T.Vector3(2, 0.6, -1.8).multiplyScalar(r));
      rim.target.position.copy(mid);
      const cam = new T.PerspectiveCamera(28, TILE_RATIO, r / 50, r * 60);
      // Framed by its own outline, not by a ball round it: a long thin part fills the tile as a round one does.
      const pts: ThreeNS.Vector3[] = [];
      let faces = 0;
      model.traverse((o) => {
        const m = o as ThreeNS.Mesh;
        const pos = m.geometry?.getAttribute("position");
        if (!pos) return;
        if (m.isMesh) faces += Math.floor((m.geometry.index?.count ?? pos.count) / 3);
        // A model of a great many parts is framed by the first of them and the box round them all.
        if (pts.length > OUTLINE_MOST) return;
        const step = Math.max(1, Math.floor(pos.count / 600));
        for (let i = 0; i < pos.count; i += step) pts.push(new T.Vector3().fromBufferAttribute(pos, i).applyMatrix4(m.matrixWorld));
      });
      // Its turntable: as wide as the model is round its own middle and a little more, and framed with it.
      if (pts.length > OUTLINE_MOST) for (let i = 0; i < 8; i++) pts.push(new T.Vector3(i & 1 ? box.min.x : box.max.x, i & 2 ? box.min.y : box.max.y, i & 4 ? box.min.z : box.max.z));
      const foot = pts.reduce((n, p) => Math.max(n, Math.hypot(p.x - mid.x, p.z - mid.z)), r * 0.2);
      const table = foot * 1.14;
      for (let i = 0; i < 48; i++) pts.push(new T.Vector3(mid.x + Math.cos((i / 24) * Math.PI) * table, box.min.y, mid.z + Math.sin((i / 24) * Math.PI) * table));
      const look = mid.clone();
      let far = r / Math.sin((14 * Math.PI) / 180);
      const v = new T.Vector3();
      for (let turn = 0; turn < 5; turn++) {
        cam.position.copy(look).addScaledVector(from, far);
        cam.lookAt(look);
        cam.updateMatrixWorld(true);
        let [x0, x1, y0, y1] = [Infinity, -Infinity, Infinity, -Infinity];
        for (const p of pts) {
          v.copy(p).project(cam);
          (x0 = Math.min(x0, v.x)), (x1 = Math.max(x1, v.x)), (y0 = Math.min(y0, v.y)), (y1 = Math.max(y1, v.y));
        }
        if (!(x1 > x0) && !(y1 > y0)) break;
        // Its outline's middle brought to the tile's, a little over it: the plate is under it.
        const half = far * Math.tan((14 * Math.PI) / 180);
        const [cx, cy] = [(x0 + x1) / 2, (y0 + y1) / 2 - 0.04];
        look.addScaledVector(new T.Vector3().setFromMatrixColumn(cam.matrixWorld, 0), cx * half * TILE_RATIO);
        look.addScaledVector(new T.Vector3().setFromMatrixColumn(cam.matrixWorld, 1), cy * half);
        far *= Math.max((x1 - x0) / 1.6, (y1 - y0) / 1.42);
      }
      cam.position.copy(look).addScaledVector(from, far);
      cam.lookAt(look);
      cam.updateMatrixWorld(true);
      renderer.render(scene, cam);
      if (renderer.getContext().isContextLost()) throw new Unread("The 3D view stopped");
      // The turntable and the model's shadow on it, in the same perspective.
      const [c, ctx] = canvasOf(PRINT_W, PRINT_H);
      const floor = new T.Vector3(mid.x, box.min.y, mid.z);
      const spot = (dx: number, dz: number) => v.set(floor.x + dx, floor.y, floor.z + dz).project(cam) && ([((v.x + 1) / 2) * PRINT_W, ((1 - v.y) / 2) * PRINT_H] as const);
      const disc = (radius: number) => {
        ctx.beginPath();
        for (let i = 0; i <= 72; i++) ctx.lineTo(...spot(Math.cos((i / 36) * Math.PI) * radius, Math.sin((i / 36) * Math.PI) * radius));
        ctx.closePath();
      };
      ctx.fillStyle = "rgb(128 130 120 / .15)";
      disc(table);
      ctx.fill();
      ctx.filter = "blur(14px)";
      ctx.fillStyle = "rgb(10 11 9 / .42)";
      disc(foot * 0.86);
      ctx.fill();
      ctx.filter = "none";
      ctx.drawImage(renderer.domElement, 0, 0, PRINT_W, PRINT_H);
      return { k: "model", src: await print(s, c, true), faces } satisfies Specimen;
    } finally {
      model.traverse((o) => {
        const m = o as ThreeNS.Mesh;
        m.geometry?.dispose();
        for (const mat of Array.isArray(m.material) ? m.material : m.material ? [m.material] : []) {
          for (const x of Object.values(mat)) if (x && typeof x === "object" && (x as ThreeNS.Texture).isTexture) (x as ThreeNS.Texture).dispose();
          mat.dispose();
        }
      });
      scene.clear();
    }
  });
}
