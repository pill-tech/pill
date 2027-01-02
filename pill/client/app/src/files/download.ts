// Saving a file to the device, one way for every screen: a file on a machine, one the hub keeps, a deliverable, a CSV a
// View made. Each place used to click a detached `<a download>` of its own, which works on a desktop browser only.
//
//   - The iOS and Android apps (`platform.files.nativeSave`): their web views ignore `<a download>`. The hub's address
//     (`/files/stream/<ticket>`) is fetched by the app itself, straight to disk, none of it held in the page; bytes the
//     page already holds go over in 512 KiB pieces. iOS then shows its share sheet (Save to Files, AirDrop…); Android
//     10+ writes into Downloads, older Android shares it.
//   - An iPhone or iPad in Safari or the installed PWA (iPadOS says it is a Mac: told apart by its touch points): the
//     PWA has no download bar, and a link clicked after a wait (a ticket made, bytes read) is dropped with no word. A
//     file up to `IOS_SHARE_MAX_BYTES` goes to the share sheet as a File; one the sheet refuses because the tap is too
//     long ago (`NotAllowedError`) waits in a toast whose Save opens it on the next tap. A larger one is never read into
//     the page: Safari's own download manager takes the hub's address (`target=_blank`).
//   - Everywhere else (a desktop browser, the desktop app): a link attached to the page, clicked, taken off; a `blob:`
//     address let go a minute later.

import { cleanFileName, getPlatform, isStreamFileUrl } from "../platform/index";
import type { FileSaveResult, PlatformBridge } from "../platform/index";
// The toasts are loaded when one is first shown, never imported here: `kit/Toast` reads the page's route as it loads,
// and a screen drawn on the server (the Deliverable Surface) imports this module.
import type { ToastOptions } from "../kit/Toast";
import { localFileOf } from "../deliverables/localBytes";
import { blobOf } from "../md/imageRef";
import { HEIF, MEDIA, PICTURE, entryOf, extOf } from "./fileLinks";
import { BAR_DELAY_MS, isStop, readBody, throttled } from "./progress";
import type { OnProgress, StreamProgress } from "./progress";
import "../i18n/catalogs/en/files";
import { t } from "../i18n/t";
// Never `./stream` (nor `../sync` through it): a screen drawn on the server (the Deliverable Surface) imports this, and
// the line's module reads the page as it loads. Saving by a ticket is `streamSave.ts`'s `saveStreamTarget`, which calls here.

/**
 * The most an iPhone or iPad reads into the page to hand the share sheet: past it, Safari downloads it itself. Also the
 * most any browser reads to save a file under a name the hub would not give it (`readNamed`).
 */
export const IOS_SHARE_MAX_BYTES = 80 * 1024 * 1024;
/** How long a `blob:` address stays after its link is clicked: the download has its bytes by then. */
export const BLOB_REVOKE_MS = 60_000;
/** How long an app's own save runs before "Preparing…" is shown (and a transfer that has no bytes yet its bar). */
export const PREPARING_DELAY_MS = 300;
/** How long a file held for the next tap is kept. */
export const HELD_FILE_MS = 5 * 60_000;
/** How long after a tap a link may still be clicked for it (WebKit drops a download clicked later). */
export const GESTURE_FRESH_MS = 500;
/** A ticket's address older than this is made again before its link is clicked (a ticket lasts 120s from its last read). */
export const TICKET_FRESH_MS = 90_000;

/** The toasts a save shows: one of each at a time. */
export const PREPARING_TOAST = "download-preparing";
export const READY_TOAST = "download-ready";

/**
 * How a save ended: `saved` (a link clicked, or written to Downloads), `shared` (through the share sheet),
 * `cancelled` (the sheet put away), `pending` (waiting on a tap in its toast), `failed`.
 */
export type SaveOutcome = "saved" | "shared" | "cancelled" | "pending" | "failed";

/** What a save asks of the page, so tests drive it with no page. */
export interface DownloadEnv {
  platform: () => PlatformBridge;
  navigator: () => NavigatorLike | undefined;
  matchMedia: ((q: string) => { matches: boolean }) | undefined;
  document: () => DocumentLike | undefined;
  fetch: ((url: string, init?: RequestInit) => Promise<Response>) | undefined;
  now: () => number;
  setTimeout: (fn: () => void, ms: number) => unknown;
  clearTimeout: (t: unknown) => void;
  createObjectURL: (b: Blob) => string;
  revokeObjectURL: (url: string) => void;
  toast: (opts: ToastOptions) => void;
  updateToast: (id: string, patch: Partial<ToastOptions>) => void;
  dismissToast: (id: string) => void;
}

export interface NavigatorLike {
  userAgent?: string;
  maxTouchPoints?: number;
  standalone?: boolean;
  userActivation?: { isActive?: boolean };
  share?: (data: { files?: File[]; title?: string }) => Promise<void>;
  canShare?: (data: { files?: File[]; title?: string }) => boolean;
}

export interface AnchorLike {
  href: string;
  download: string;
  rel: string;
  target: string;
  hidden?: boolean;
  click(): void;
  remove?(): void;
}

export interface DocumentLike {
  createElement(tag: "a"): AnchorLike;
  body?: { append(el: AnchorLike): void } | null;
}

type Toasts = typeof import("../kit/Toast");
let toasts: Toasts | null = null;
/** What was asked of the toasts and waits for them to load. */
let waiting = 0;

/**
 * Runs `run` with the toasts: at once when they are loaded, so a transfer's bar is down before whoever it failed for
 * says so in a toast of their own. Until then, and behind anything still waiting, in the order it was asked.
 *
 * So a page's first bar can still go up, and down, behind a failure said meanwhile. That is let be: the app's entry has
 * the module loaded, so the wait is a few milliseconds (4 measured, under 1 after), once a page, and begins only as the
 * bar's own delay ends; the read would have to fail inside it, and its failure is said all the same.
 */
function withToasts(run: (m: Toasts) => void): void {
  if (toasts && !waiting) return run(toasts);
  waiting++;
  void import("../kit/Toast").then(
    (m) => {
      toasts = m;
      waiting--;
      run(m);
    },
    () => void waiting--,
  );
}

function defaultEnv(): DownloadEnv {
  const g = globalThis as unknown as {
    navigator?: NavigatorLike;
    matchMedia?: (q: string) => { matches: boolean };
    document?: DocumentLike;
    fetch?: typeof fetch;
  };
  return {
    platform: getPlatform,
    navigator: () => g.navigator,
    matchMedia: typeof g.matchMedia === "function" ? (q) => g.matchMedia!(q) : undefined,
    document: () => g.document,
    fetch: typeof g.fetch === "function" ? (url, init) => g.fetch!(url, init) : undefined,
    now: () => Date.now(),
    setTimeout: (fn, ms) => setTimeout(fn, ms),
    clearTimeout: (t) => clearTimeout(t as ReturnType<typeof setTimeout>),
    createObjectURL: (b) => URL.createObjectURL(b),
    revokeObjectURL: (url) => URL.revokeObjectURL(url),
    toast: (opts) => withToasts((m) => void m.toast(opts)),
    updateToast: (id, patch) => withToasts((m) => void m.updateToast(id, patch)),
    dismissToast: (id) => withToasts((m) => m.dismissToast(id)),
  };
}

let env: DownloadEnv | null = null;
const E = (): DownloadEnv => (env ??= defaultEnv());

/** Puts parts of a test's page in place of the real one; the returned function puts the page back. */
export function setDownloadEnv(patch: Partial<DownloadEnv>): () => void {
  env = { ...E(), ...patch };
  // A new page: no toast of the old one's is still up.
  preparingShown = 0;
  readyExpire = null;
  return () => void (env = null);
}

// ------------------------------------------------------------------ the device

/** An iPhone, an iPod or an iPad, iPadOS's included (it says it is a Mac, and has touch points no Mac has). */
export function isAppleTouch(nav: NavigatorLike | undefined = E().navigator()): boolean {
  const ua = nav?.userAgent ?? "";
  return /iPhone|iPad|iPod/i.test(ua) || (/Macintosh/i.test(ua) && (nav?.maxTouchPoints ?? 0) > 1);
}

/** The installed web app (home screen), where Safari's download bar is not. */
export function isStandalonePwa(nav: NavigatorLike | undefined = E().navigator()): boolean {
  if (nav?.standalone === true) return true;
  try {
    return !!E().matchMedia?.("(display-mode: standalone)").matches;
  } catch {
    return false;
  }
}

/** Types by a name's ending past what the viewers know (`fileLinks`). */
const MORE_TYPES: Record<string, string> = {
  txt: "text/plain",
  md: "text/markdown",
  csv: "text/csv",
  json: "application/json",
  html: "text/html",
  htm: "text/html",
  xml: "application/xml",
  zip: "application/zip",
  gz: "application/gzip",
  tar: "application/x-tar",
  "7z": "application/x-7z-compressed",
  rar: "application/vnd.rar",
  docx: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
  xlsx: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
  pptx: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
  doc: "application/msword",
  xls: "application/vnd.ms-excel",
  ppt: "application/vnd.ms-powerpoint",
  rtf: "application/rtf",
  tif: "image/tiff",
  tiff: "image/tiff",
  step: "model/step",
  stp: "model/step",
  iges: "model/iges",
  igs: "model/iges",
  dxf: "image/vnd.dxf",
  dwg: "image/vnd.dwg",
  glb: "model/gltf-binary",
  gltf: "model/gltf+json",
  stl: "model/stl",
  obj: "model/obj",
  ply: "model/ply",
};

/** Other names a CAD file's or a 3D model's type goes by, each as `MORE_TYPES` has it. */
const CAD_TYPES: Record<string, string> = {
  "application/step": "model/step",
  "application/iges": "model/iges",
  "application/dxf": "image/vnd.dxf",
  "image/x-dxf": "image/vnd.dxf",
  "image/dxf": "image/vnd.dxf",
  "image/x-dwg": "image/vnd.dwg",
  "image/dwg": "image/vnd.dwg",
  "application/sla": "model/stl",
};

const GENERIC = "application/octet-stream";

/** The type a name's ending says; none for an ending the tables have no type for. */
const typeOfEnding = (e: string): string | undefined => entryOf(PICTURE, e) ?? entryOf(MEDIA, e)?.mime ?? entryOf(HEIF, e) ?? entryOf(MORE_TYPES, e);

/** A file's type: the one given unless it is none or the generic one, else what its name's ending says, else generic. */
export function inferMime(name: string, mime?: string | null): string {
  const given = typeof mime === "string" ? mime.trim().toLowerCase() : "";
  if (given && given !== GENERIC) return given;
  return typeOfEnding(extOf(name)) ?? GENERIC;
}

/** A type alone, lower case, its parameters (`; charset=utf-8`) dropped. */
const bareType = (mime: string): string => mime.split(";")[0]!.trim().toLowerCase();

/** Endings files really carry, past those the tables above have. */
const MORE_ENDINGS = (
  "jfif jpe bmp ico svgz apng jxl psd ai eps dng raw mkv avi mpg mpeg ogv 3gp m4b m4r mpga aif aiff midi " +
  "xlsm xlsb xltx xltm xlt xlam docm dotx dotm dot wbk pptm potx potm pot ppsx ppsm pps ppam sldx sldm ods odt odp epub markdown tsv ndjson jsonl sarif " +
  "p21 stpz stpx stpnc ifc 3mf dwt dws dwf vrm sldprt sldasm f3d fcstd blend fbx usdz mtl tgz"
).split(" ");
const ENDINGS: ReadonlySet<string> = new Set([...[PICTURE, MEDIA, HEIF, MORE_TYPES].flatMap((t) => Object.keys(t)), ...MORE_ENDINGS]);

/**
 * Types whose files go by many endings: any a name carries is its own. Text is code too, a zip is an `.apk` or a `.jar`,
 * a 7z a `.cb7`, a RAR's volumes `.r00` on, a camera's HEIC an `.HIF`; and the hub tells a kept file's type by its first
 * bytes (`sniff.rs`), so a camera's raw is a TIFF or an MP4 (`DSC_0001.NEF`, `IMG_0001.CR3`) and a UTF-16 `out.log` may
 * be an MP3.
 */
const ANY_ENDING = /^(?:text\/.+|audio\/.+|video\/.+|image\/(?:jpeg|tiff|hei[cf])|application\/(?:json|xml|zip|gzip|x-tar|x-7z-compressed|vnd\.rar))$/;

/** An archive's type, by its name or its first bytes (`sniff.rs`). */
const ARCHIVE = /^application\/(?:zip|gzip|x-tar|x-7z-compressed|vnd\.rar)$/;
/** The endings an archive is split under. */
const ARCHIVE_ENDINGS: ReadonlySet<string> = new Set(["7z", "zip", "rar", "tar", "gz", "tgz"]);
/**
 * A split archive's part (`photos.001`, `photos.zip.002`), which joins the others by its number. From `.100` up, or of
 * more digits (`photos.7z.0001`, `photos.7z.1000`), only after an archive's own ending: else it is a version, a year or
 * a title's number (`Build 4.120`, `Results.csv.2026`, `Report No.123`).
 */
function isPart(name: string, type: string): boolean {
  const m = ARCHIVE.test(type) ? /^(.+)\.(\d{3,5})$/.exec(name) : null;
  return !!m && (/^0\d\d$/.test(m[2]!) || ARCHIVE_ENDINGS.has(extOf(m[1]!)));
}

/**
 * Whether what follows a name's last dot is its file's ending: never a number (`Bracket v1.2`, `Plan 2026.12`) but a
 * split archive's part, nor other words of a title, and a suffix not known here (`Bracket.final`) only for a type that
 * goes by many endings. As a deliverable's card tells its kind (`officeFormats.ts` `deliverableExt`): one that says
 * STEP is saved as a `.step`.
 */
function hasEnding(name: string, type: string): boolean {
  if (isPart(name, type)) return true;
  const e = extOf(name);
  return /^[a-z0-9]{1,10}$/.test(e) && /[a-z]/.test(e) && (ENDINGS.has(e) || ANY_ENDING.test(type));
}

/**
 * A name with its type's ending, when it has none of its own (a diagram titled "Flow", saved as an SVG). Never plain
 * text's: a `Dockerfile` or a `LICENSE` has no ending by right, on every device.
 */
function nameFor(name: string, mime: string): string {
  const given = bareType(mime);
  if (given === GENERIC || given === "text/plain") return name;
  const base = Object.hasOwn(CAD_TYPES, given) ? CAD_TYPES[given]! : given;
  if (hasEnding(name, base)) return name;
  for (const table of [PICTURE, HEIF, MORE_TYPES]) for (const [ext, type] of Object.entries(table)) if (type === base) return `${name}.${ext}`;
  for (const [ext, m] of Object.entries(MEDIA)) if (m.mime === base) return `${name}.${ext}`;
  return name;
}

/** Every type the tables above have an ending for. */
const TYPED: ReadonlySet<string> = new Set([...ENDINGS].flatMap((e) => typeOfEnding(e) ?? []));

/**
 * The type a save is handed over as: the file's own, but plain bytes where its name has an ending that isn't that type's
 * (`Title.sldx` typed `.pptx`, `IMG_0001.CR3` typed MP4, `main.rs` typed Markdown, `photos.001`). Android's Downloads
 * adds the type's ending to such a name (`IMG_0001.CR3.mp4`), as it and Chrome's save of a `blob:` do to plain text not
 * named `.txt` (`Dockerfile.txt`). A type and an ending both unknown here (`.xltx` typed as the template it is) are
 * taken to agree.
 */
function handedType(name: string, mime: string): string {
  const given = bareType(mime);
  const e = extOf(name);
  if (given === "text/plain") return e === "txt" ? mime : GENERIC;
  const type = Object.hasOwn(CAD_TYPES, given) ? CAD_TYPES[given]! : given;
  const said = typeOfEnding(e);
  if (said === type || !hasEnding(name, type)) return mime;
  return said || TYPED.has(type) || ANY_ENDING.test(type) ? GENERIC : mime;
}

/** The types an app's save is given: `handedType`'s, and the file's own for a share sheet, which never renames it. */
function nativeTypes(name: string, mime: string): { mime: string; shareMime?: string } {
  const handed = handedType(name, mime);
  return handed === mime ? { mime } : { mime: handed, shareMime: bareType(mime) };
}

/** How a save runs here. */
type Route = "native" | "apple" | "desktop";

function routeOf(p: PlatformBridge): Route {
  if (p.files?.nativeSave) return "native";
  if (p.kind === "web" && isAppleTouch()) return "apple";
  return "desktop";
}

const errName = (e: unknown): string => (e && typeof e === "object" && typeof (e as { name?: unknown }).name === "string" ? (e as { name: string }).name : "");

// ------------------------------------------------------------------ toasts

/** How many saves show "Preparing…" now: one toast for all, taken down once the last is ready. */
let preparingShown = 0;

/**
 * Shows "Preparing…" once an app's own save runs past `PREPARING_DELAY_MS`; the returned function takes it down (or
 * never shows it). Bytes Pill reads itself say how far they have got instead (`transfer`).
 */
function preparing(name: string): () => void {
  const e = E();
  let shown = false;
  let timer: unknown = e.setTimeout(() => {
    timer = null;
    shown = true;
    preparingShown++;
    E().toast({ id: PREPARING_TOAST, text: t("files.save.preparing", { name }), loading: true, duration: 0 });
  }, PREPARING_DELAY_MS);
  return () => {
    if (timer !== null) e.clearTimeout(timer);
    timer = null;
    if (shown && --preparingShown <= 0) {
      preparingShown = 0;
      E().dismissToast(PREPARING_TOAST);
    }
    shown = false;
  };
}

/** Bytes Pill is reading for a download, with its toast: how far it has got, and its Cancel. */
export interface Transfer {
  onProgress: OnProgress;
  /** Cancelled from its toast: what reads the bytes stops at its next piece. */
  stopped: () => boolean;
  signal: AbortSignal;
  /** The bytes are in, or the read ended some other way: the toast goes. */
  done: () => void;
  /** Its toast up again, where the person put it away (Download pressed once more): its figures and Cancel are back. */
  raise: () => void;
}

/** Transfers so far, for each one's own toast. */
let transfers = 0;

/**
 * A download whose bytes Pill reads itself (over the line, for the share sheet, into a Blob): a toast of its own with a
 * bar that fills as they come in and Cancel, once it has run `BAR_DELAY_MS`; one that says nothing of its bytes yet
 * waits `PREPARING_DELAY_MS`, so asking for an address flashes none. Put away (×), it stays away and the read goes on,
 * until it is asked for again (`raise`).
 * A file the browser or the app saves by itself has its own progress, and never one of these.
 */
export function transfer(name: string): Transfer {
  const e = E();
  const id = `download-progress-${++transfers}`;
  const ctl = new AbortController();
  let at: StreamProgress = { loaded: 0, total: null };
  let shown = false;
  let over = false;
  let early = false;
  /** Put away by the person. */
  let away = false;
  const show = () => {
    if (over || shown || away) return;
    shown = true;
    E().toast({
      id,
      text: t("files.save.downloading", { name }),
      icon: "i-dl",
      duration: 0,
      progress: at,
      actions: [{ label: t("files.save.cancel"), run: cancel }],
      onDismiss: () => {
        shown = false;
        away = true;
      },
    });
  };
  const timers = [
    e.setTimeout(() => {
      early = true;
      if (at.loaded > 0) show();
    }, BAR_DELAY_MS),
    e.setTimeout(show, PREPARING_DELAY_MS),
  ];
  const done = () => {
    if (over) return;
    over = true;
    move.stop();
    for (const t of timers) e.clearTimeout(t);
    if (shown) E().dismissToast(id);
  };
  const cancel = () => {
    ctl.abort();
    done();
  };
  const move = throttled(
    (p) => {
      if (shown) E().updateToast(id, { progress: p });
      else if (early) show();
    },
    undefined,
    { now: () => Date.now(), set: (fn, ms) => e.setTimeout(fn, ms), clear: (t) => e.clearTimeout(t) },
  );
  return {
    onProgress: (p) => {
      if (over) return;
      at = p;
      move(p);
    },
    stopped: () => ctl.signal.aborted,
    signal: ctl.signal,
    done,
    raise: () => {
      // Never put away: up already, or still in its first moment, where its own timers bring it.
      if (!away) return;
      away = false;
      show();
    },
  };
}

function failedToast(name: string): void {
  E().toast({ text: t("files.save.couldntSave", { name }), tone: "fault" });
}

/**
 * A toast that stays until tapped (or `HELD_FILE_MS`): its action runs inside the tap, so what WebKit allows only on a
 * tap (the share sheet, a download) is allowed. One at a time: a newer one takes its place.
 */
/** The expiry of the toast holding a file for a tap: one at a time, as the toast is. */
let readyExpire: unknown = null;

function readyToast(name: string, label: string, run: () => void): void {
  const e = E();
  if (readyExpire !== null) e.clearTimeout(readyExpire);
  const expire = (readyExpire = e.setTimeout(() => {
    if (readyExpire === expire) readyExpire = null;
    E().dismissToast(READY_TOAST);
  }, HELD_FILE_MS));
  const stop = () => {
    e.clearTimeout(expire);
    if (readyExpire === expire) readyExpire = null;
  };
  E().toast({
    id: READY_TOAST,
    text: t("files.save.ready", { name }),
    icon: "i-dl",
    duration: 0,
    actions: [
      {
        label,
        primary: true,
        run: () => {
          stop();
          run();
        },
      },
    ],
    onDismiss: stop,
  });
}

// ------------------------------------------------------------------ links

/** Clicks a link attached to the page (a detached one is ignored by some browsers), then takes it off. */
function clickLink(url: string, name: string, newTab = false): void {
  const doc = E().document();
  if (!doc) return;
  const a = doc.createElement("a");
  a.href = url;
  a.download = name;
  a.rel = "noopener noreferrer";
  if (newTab) a.target = "_blank";
  a.hidden = true;
  doc.body?.append(a);
  a.click();
  a.remove?.();
}

/**
 * Saves bytes by a `blob:` link, let go `BLOB_REVOKE_MS` later. One opened in a tab of its own (`newTab`) is typed as
 * plain bytes: a `blob:` page has the app's origin, and an SVG or a page drawn there would run as the app. So is a file
 * whose name's ending isn't its type's (`handedType`), and bytes of no type, which a browser may take for text.
 */
function clickBlob(blob: Blob, name: string, newTab = false): SaveOutcome {
  const e = E();
  let url: string;
  try {
    const plain = newTab || !blob.type || handedType(name, blob.type) === GENERIC;
    url = e.createObjectURL(plain && blob.type !== GENERIC ? new Blob([blob], { type: GENERIC }) : blob);
  } catch {
    return "failed";
  }
  clickLink(url, name, newTab);
  e.setTimeout(() => e.revokeObjectURL(url), BLOB_REVOKE_MS);
  return "saved";
}

/** Whether an address is the page's own (a link to it saves under `download`; another origin's may be ignored). */
function sameOrigin(url: string): boolean {
  const loc = (globalThis as { location?: { origin?: unknown } }).location;
  const page = typeof loc?.origin === "string" && loc.origin !== "null" ? loc.origin : null;
  try {
    return !!page && new URL(url, page).origin === page;
  } catch {
    return false;
  }
}

const isHttp = (url: string) => /^https?:\/\//i.test(url);

/** Thrown by `readUrl` when what it reads is over its most. */
class OverMost extends Error {}

/**
 * An `http(s)` address's bytes, read into the page: a hub address only when its answer is the file (`stream.ts`
 * `isFileAnswer`), and never more than `most`: refused by its length before any is read where it says one, else read a
 * piece at a time and let go the moment it passes `most` (a chunked answer says no length). Never a `blob:` or `data:`
 * address: the app's `connect-src` allows neither (`heldBytes` reads those). `via`: the transfer its toast follows,
 * whose Cancel lets go of the read (`AbortError`).
 */
async function readUrl(url: string, most = Infinity, via?: Transfer): Promise<Blob> {
  const f = E().fetch;
  if (!f || !isHttp(url)) throw new Error("not read");
  const hub = isStreamFileUrl(url);
  const res = await f(url, { cache: "no-store", credentials: hub || !sameOrigin(url) ? "omit" : "same-origin", referrerPolicy: "no-referrer", ...(via ? { signal: via.signal } : {}) });
  // The hub's file, never a page in front of it answering its path (`stream.ts` `isFileAnswer`).
  if (hub ? !(res.ok && !!res.headers.get("content-disposition")) : !res.ok) throw new Error(`${res.status}`);
  const said = res.headers.get("content-length");
  const length = said !== null && /^\d+$/.test(said.trim()) ? Number(said) : null;
  if (length !== null && length > most) {
    await res.body?.cancel().catch(() => {});
    throw new OverMost();
  }
  // A piece at a time (folded into the Blob as they come, `readBody`): said to its toast, let go past the most or by
  // its Cancel.
  return readBody(res, { most, over: () => new OverMost(), ...(via ? { onProgress: via.onProgress, signal: via.signal } : {}) });
}

/**
 * A `data:` address's bytes, decoded here (base64, or percent-escaped bytes), typed as it says; null when it is not one
 * or is malformed. Never fetched: the app's `connect-src` allows no `data:`.
 */
export function decodeDataUrl(url: string): Blob | null {
  const m = /^data:([^,]*),(.*)$/is.exec(url);
  if (!m) return null;
  const meta = m[1]!.split(";").map((p) => p.trim());
  const base64 = meta.slice(1).some((p) => p.toLowerCase() === "base64");
  const type = meta[0] || "text/plain";
  const body = m[2]!;
  try {
    let bytes: Uint8Array;
    if (base64) {
      const bin = atob(decodeURIComponent(body).replace(/\s+/g, ""));
      bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
    } else {
      // Percent escapes are bytes; anything else is its UTF-8.
      const out: number[] = [];
      const enc = new TextEncoder();
      for (let i = 0; i < body.length; ) {
        if (body[i] === "%" && /^[0-9a-f]{2}$/i.test(body.slice(i + 1, i + 3))) {
          out.push(parseInt(body.slice(i + 1, i + 3), 16));
          i += 3;
        } else {
          const cp = body.codePointAt(i)!;
          const ch = String.fromCodePoint(cp);
          out.push(...enc.encode(ch));
          i += ch.length;
        }
      }
      bytes = Uint8Array.from(out);
    }
    return new Blob([bytes as BlobPart], { type });
  } catch {
    return null;
  }
}

/**
 * Bytes an address names that are already here: a `data:` address decoded, a `blob:` or `local:` one held (a
 * deliverable's, `localFileOf`; a picture's or a file's opened in Review, `imageRef.blobOf`).
 */
function heldBytes(url: string): Blob | null {
  if (/^data:/i.test(url)) return decodeDataUrl(url);
  if (/^(blob|local):/i.test(url)) return localFileOf(url) ?? blobOf(url);
  return null;
}

// ------------------------------------------------------------------ the share sheet (iPhone, iPad)

/** The File the share sheet takes for these bytes: typed, else (a type the sheet refuses) as generic bytes; null when neither. */
function shareable(blob: Blob, name: string, mime: string): File | null {
  const nav = E().navigator();
  if (typeof nav?.share !== "function" || typeof nav.canShare !== "function" || typeof File !== "function") return null;
  // The type alone (`text/csv`, never `text/csv;charset=utf-8`): the sheet refuses one with parameters.
  const base = mime.split(";")[0]!.trim() || GENERIC;
  for (const type of base === GENERIC ? [GENERIC] : [base, GENERIC]) {
    try {
      const file = new File([blob], name, { type });
      if (nav.canShare({ files: [file] })) return file;
    } catch {
      // Refused outright: the next type, or none.
    }
  }
  return null;
}

/** Opens the share sheet with a file; a tap too long ago holds it for the next (`readyToast`). */
async function shareFile(file: File, name: string): Promise<SaveOutcome> {
  const nav = E().navigator()!;
  try {
    await nav.share!({ files: [file], title: name });
    return "shared";
  } catch (e) {
    const why = errName(e);
    if (why === "AbortError") return "cancelled";
    if (why === "NotAllowedError") {
      readyToast(name, t("files.save.save"), () =>
        void nav.share?.({ files: [file], title: name }).catch((err) => {
          if (errName(err) !== "AbortError") failedToast(name);
        }),
      );
      return "pending";
    }
    return "failed";
  }
}

/** Bytes on an iPhone or iPad: the share sheet, else a link Safari opens in a tab of its own. */
async function appleSaveBlob(blob: Blob, name: string, mime: string): Promise<SaveOutcome> {
  const file = blob.size <= IOS_SHARE_MAX_BYTES ? shareable(blob, name, mime) : null;
  if (file) {
    const got = await shareFile(file, name);
    if (got !== "failed") return got;
  }
  return clickBlob(blob, name, true);
}

/**
 * A hub address on an iPhone or iPad handed to Safari to download (never read into the page): clicked at once while the
 * tap still counts, else from a toast's Download, its address made again first when it is too old.
 */
function appleHandOff(url: string, name: string, started: number, remint?: () => Promise<string | null>): SaveOutcome {
  const e = E();
  const active = e.navigator()?.userActivation?.isActive;
  if (e.now() - started <= GESTURE_FRESH_MS && active !== false) {
    clickLink(url, name, true);
    return "saved";
  }
  let at = url;
  let made = e.now();
  const offer = () =>
    readyToast(name, t("files.save.download"), () => {
      if (!remint || e.now() - made <= TICKET_FRESH_MS) return clickLink(at, name, true);
      // Too old to trust: made again, and offered again for a fresh tap.
      void remint().then(
        (next) => {
          if (!next) return failedToast(name);
          at = next;
          made = e.now();
          offer();
        },
        () => failedToast(name),
      );
    });
  offer();
  return "pending";
}

// ------------------------------------------------------------------ the apps

/**
 * How an app's own save went: `busy` when it failed for the app refusing it `BUSY`: a sheet of its own already up (or
 * on its way), or, for bytes sent in pieces, `fileSaveBegin` finding as many saves open at once as it takes.
 */
export interface NativeSave {
  outcome: SaveOutcome;
  busy: boolean;
}

/** A native save run with "Preparing…" until the app is ready, and a word once it is in Downloads. */
async function viaNative(name: string, work: (onReady: () => void) => Promise<FileSaveResult>): Promise<NativeSave> {
  const done = preparing(name);
  let r: FileSaveResult;
  try {
    r = await work(done);
  } catch {
    r = { outcome: "failed" };
  } finally {
    done();
  }
  if (r.outcome === "saved") E().toast({ text: t("files.save.savedToDownloads", { name }), tone: "ok", icon: "i-check" });
  return { outcome: r.outcome, busy: r.outcome === "failed" && r.busy === true };
}

async function nativeSaveBlob(blob: Blob, name: string, mime: string): Promise<SaveOutcome> {
  return (await viaNative(name, (onReady) => E().platform().files.saveBlob({ blob, name, ...nativeTypes(name, mime), onReady }))).outcome;
}

// ------------------------------------------------------------------ saving

/** What a file's save is given: its bytes (or words), its name and its type. */
export interface FileData {
  data: Blob | Uint8Array | ArrayBuffer | string;
  name: string;
  mime?: string;
}

/** Saves bytes the page holds. A failure is said in a toast; a cancel is not. */
export async function saveFileData({ data, name, mime }: FileData): Promise<SaveOutcome> {
  const given = cleanFileName(name);
  const type = inferMime(given, mime || (data instanceof Blob ? data.type : undefined));
  const clean = nameFor(given, type);
  const blob = data instanceof Blob ? data : new Blob([data as BlobPart], { type });
  const route = routeOf(E().platform());
  let got: SaveOutcome;
  try {
    got = route === "native" ? await nativeSaveBlob(blob, clean, type) : route === "apple" ? await appleSaveBlob(blob, clean, type) : clickBlob(blob, clean);
  } catch {
    got = "failed";
  }
  if (got === "failed") failedToast(clean);
  return got;
}

export interface DirectUrlOptions {
  mime?: string;
  /** Its size, when known (an iPhone reads none over `IOS_SHARE_MAX_BYTES` into the page). */
  size?: number;
  /** The address's answer says `attachment` (a ticket made to save by): a link to it saves, never navigates. */
  attachment?: boolean;
  /** When the tap that asked for it was (`Date.now()`); left out, now. */
  started?: number;
  /** Makes the address again, when it may have run out before a later tap. */
  remint?: () => Promise<string | null>;
  /** The bytes another way (over the line), when the app could not fetch the address itself. */
  fallbackRead?: () => Promise<Blob>;
}

/**
 * Saves the file at an address: the hub's (`/files/stream/<ticket>`), the page's own, or a `blob:` or `data:` one. A
 * failure is said in a toast; a cancel is not.
 */
export async function saveDirectUrl(url: string, name: string, opts: DirectUrlOptions = {}): Promise<SaveOutcome> {
  const e = E();
  const started = opts.started ?? e.now();
  const given = cleanFileName(name);
  const type = inferMime(given, opts.mime || /^data:([^;,]+)/i.exec(url)?.[1]);
  const clean = nameFor(given, type);
  const route = routeOf(e.platform());
  if (!isHttp(url)) {
    // Bytes already here are saved as bytes, never fetched (the app's `connect-src` allows no `blob:` nor `data:`).
    const held = heldBytes(url);
    if (held) return saveFileData({ data: held, name, mime: opts.mime || held.type });
    // A `blob:` address this device made but does not hold: a link to it, which a browser saves from its own memory.
    // The apps' web views ignore such a link, and their bytes are handed over by a screen's own `save` instead.
    if (/^blob:/i.test(url) && route !== "native") {
      clickLink(url, clean, route === "apple");
      return "saved";
    }
    failedToast(clean);
    return "failed";
  }
  let got: SaveOutcome = "failed";
  try {
    if (route === "native") {
      if (isStreamFileUrl(url)) {
        const r = await viaNative(clean, (onReady) => e.platform().files.saveFromUrl({ url, name: clean, ...nativeTypes(clean, type), onReady }));
        got = r.outcome;
        // Refused because a sheet is already up: reading it over the line would only meet the same refusal.
        if (got === "failed" && opts.fallbackRead && !r.busy) got = await nativeSaveBlob(await opts.fallbackRead(), clean, type);
      } else {
        const blob = await transferring(clean, (via) => readUrl(url, Infinity, via));
        const t = inferMime(clean, opts.mime || blob.type);
        got = await nativeSaveBlob(blob, nameFor(clean, t), t);
      }
    } else if (route === "apple") {
      got = await appleSaveUrl(url, clean, type, started, opts);
    } else if (sameOrigin(url) || opts.attachment) {
      // The hub's answer names the file by its title, and a browser takes that name over the link's: where the title
      // had no ending and its type gave one, the file is read here and saved under its whole name.
      const named = clean !== given && isStreamFileUrl(url) ? await readNamed(url, clean, opts.size) : null;
      if (named) got = clickBlob(named, clean);
      else {
        clickLink(url, clean);
        got = "saved";
      }
    } else {
      // Another origin's address that may say `inline`: read here and saved as bytes, so the app is never left for it.
      got = await transferring(clean, (via) => readUrl(url, Infinity, via)).then(
        (blob) => clickBlob(blob, nameFor(clean, inferMime(clean, opts.mime || blob.type))),
        async (why: unknown) => {
          if (isStop(why)) throw why;
          // Not read here: the bytes another way, else a tab of its own (never the app's).
          if (opts.fallbackRead) return clickBlob(await opts.fallbackRead(), clean);
          clickLink(url, clean, true);
          return "saved" as const;
        },
      );
    }
  } catch (e) {
    // Cancelled from its toast: nothing is saved, and nothing is said of it.
    got = isStop(e) ? "cancelled" : "failed";
  }
  if (got === "failed") failedToast(clean);
  return got;
}

/** Runs `read` with a transfer's toast up, taken down however it ends. */
async function transferring<T>(name: string, read: (via: Transfer) => Promise<T>): Promise<T> {
  const via = transfer(name);
  try {
    return await read(via);
  } finally {
    via.done();
  }
}

/** A hub file's bytes up to `IOS_SHARE_MAX_BYTES`, said as they are read; null past it, or not read. Cancelled, it throws. */
async function readNamed(url: string, name: string, size?: number): Promise<Blob | null> {
  if (size !== undefined && size > IOS_SHARE_MAX_BYTES) return null;
  try {
    return await transferring(name, (via) => readUrl(url, IOS_SHARE_MAX_BYTES, via));
  } catch (e) {
    if (isStop(e)) throw e;
    return null;
  }
}

/**
 * An `http(s)` address on an iPhone or iPad: up to `IOS_SHARE_MAX_BYTES` read first and shared. A larger one, or one
 * that cannot be read, is handed to Safari to download, only when its answer says `attachment` (an `inline` one would be
 * drawn in a tab, not saved); else its bytes another way (`fallbackRead`), shared, or it failed.
 */
async function appleSaveUrl(url: string, name: string, mime: string, started: number, opts: DirectUrlOptions): Promise<SaveOutcome> {
  const nav = E().navigator();
  const sheet = typeof nav?.share === "function" && typeof nav.canShare === "function";
  const small = opts.size === undefined || opts.size <= IOS_SHARE_MAX_BYTES;
  if (small && (sheet || !opts.attachment)) {
    const blob = await readNamed(url, name);
    if (blob) {
      const t = opts.mime ? mime : inferMime(name, blob.type);
      return appleSaveBlob(blob, nameFor(name, t), t);
    }
  }
  if (!opts.attachment) {
    if (!opts.fallbackRead) return "failed";
    const blob = await opts.fallbackRead();
    const t = opts.mime ? mime : inferMime(name, blob.type);
    return appleSaveBlob(blob, nameFor(name, t), t);
  }
  return appleHandOff(url, name, started, opts.remint);
}

/** Whether this device saves natively (the iOS and Android apps): the hub's address is then the app's to fetch. */
export function savesNatively(): boolean {
  return routeOf(E().platform()) === "native";
}

/** Now, as saves count it (`Date.now()`, a test's own clock). */
export const saveClock = (): number => E().now();

/**
 * The app fetches the hub's address itself, straight to disk: "Preparing…" until it is ready, a word once it is in
 * Downloads. `failed` (it could not fetch it) says nothing: the caller has another way to the bytes. Refused `busy`
 * (a sheet of the app's already up), it is said here: any other way to the bytes would only meet the same refusal.
 */
export async function saveUrlNatively(url: string, name: string, mime?: string): Promise<NativeSave> {
  const given = cleanFileName(name);
  const type = inferMime(given, mime);
  const clean = nameFor(given, type);
  const r = await viaNative(clean, (onReady) => E().platform().files.saveFromUrl({ url, name: clean, ...nativeTypes(clean, type), onReady }));
  if (r.busy) failedToast(clean);
  return r;
}
