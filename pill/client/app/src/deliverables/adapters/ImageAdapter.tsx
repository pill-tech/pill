// Pictures (`kind: "image"`): raster images streamed straight from their address, and SVG shown only as a picture:
// read whole, of any size (an `.svgz` un-gzipped within `svgzMost`, so a gzip bomb never fills memory), told to be an SVG
// by its own bytes, and drawn by `<img>` from a `data:` address made by the app's own `md/imageRef` `fileUrl`. Never a
// `blob:` address (whose origin is the app's: an SVG opened from one in a tab of its own would run as the app), and
// never put into the page as markup. Zoom (with Ctrl or Cmd held, or freely full page, so an inline card never traps
// the page's scroll) and pan (drag), fit to view, 1:1, and an optional checkerboard behind transparency. With the
// surface's Notes open (`notesOpen`, `#19158`), the picture annotates with no mode button: a click (a point) or a drag
// (a box) becomes a `geometry` selector in `[0, 1]` of the picture's own size, while a middle-drag, Space-drag and the
// wheel still pan and zoom. Notes are drawn over it as numbered pins and boxes, counter-scaled by the zoom
// (`--dla-zoom`, `#19441`) so a pin stays legible on a picture fitted at 13%.
//
// The stage is placed out of flow at the view's centre (`translate(-50%, -50%)`, then the pan, then the zoom about its
// own centre), so a picture's own size never sizes the view: a 1344×756 photo in a 152px card's crop is fitted into the
// crop, never pushed below it. Until the picture has its size and its fit, a quiet surface stands where it will be (the
// stage is kept, hidden, so the `<img>` still loads): never an unscaled flash, never an empty view.
//
// A raster drawn from a ticket's address whose `<img>` fails (the network dropped, or the ticket ran out) is minted again
// by the host (`remintFileUrl`, as `MediaAdapter` does), quietly, under the wait: at most once per view until an
// address has loaded the whole picture, and at most `REMINT_MOST` times in a row for addresses that failed soon after they were minted
// (`remint.ts`). One that still fails says the picture didn't load, with Try again (`#38144` M1) and Download. An `<img>` says
// nothing of why it failed, so a format this browser can't draw (`mayDraw`: TIFF, HEIC and JPEG XL outside WebKit, PSD)
// is never minted again: it can't be shown, at once. In a card (whose crop is inert) the notice has no button.
//
// An SVG's bytes are read by the app itself, so its read says why it failed: one refused as a ticket the hub no longer
// has or broken off with no answer (`readRanOut`) is minted again the same way, quietly, under the same guard,
// and one that still fails says the picture didn't load, with Try again (`#38144` Minor 6). Not an SVG, or refused for
// anything else, it can't be shown.
//
// Bytes read here (an SVG's; a raster's over pill.link, which has no address an `<img>` loads) say how far they have got
// once the read has run a moment, with Cancel; cancelled, the picture's kind and size stand in its place, with Load. A
// card's glimpse reads at most `CARD_MOST` of them: past it, the kind and size alone.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { DeliverableAdapter, DeliverableAdapterProps } from "./types";
import { capabilitiesFor, handles } from "./routing";
import { deliverableExt } from "../office/officeFormats";
import { CARD_MOST, SVG, imagePlan, isSvgBytes, svgBytes } from "./safety";
import { dropLocalFile, holdLocalFile, localRangeOf } from "../localBytes";
import { emitIfValid, geometrySelector } from "./selectors";
import { DROPPED, DroppedCard, FileTile, Notice, Streaming, Tool, ToolGroup, ToolSep, fetchBounded, fractionIn, isControl, notesOfKind, useReread, useStream, useViewerSaveState } from "./shared";
import type { ReadBytes, Stream } from "./shared";
import { fileUrl } from "../../md/imageRef";
import { typingIn } from "../../shell/typing";
import { pulls } from "../../kit/pullAway";
import { FIT_NEAR, FIT_PAD, POINT_MOST, backToFit, clampPan, fitZoomFor, marksOnPress, stageTransform, zoomPanFor, zoomStep } from "./imageFit";
import { attachPinch, pinchWheelFactor, type Pinch } from "../pinch";
import { useDeliverableHost } from "../hostContext";
import { reachTracker } from "./pinReach";
import { TICKET_IDLE_MS, isTicketAddress, readRanOut, remintGuard, viewKey } from "./remint";
import { mayDraw } from "./imageDraw";

/** What a picture whose read broke off says. */
const DIDNT_LOAD = "This picture didn’t load";

/**
 * Where the picture stands. `lost`: an SVG whose read of a ticket's address failed as a ticket that ran out does (the
 * hub refused it as one it no longer has, or the read broke off with no answer: `readRanOut`): worth a fresh address,
 * as a raster's failed `<img>` is. Or a raster read over the line that broke off (`Bytes` `dropped`): Try again. Any other "no" (not an SVG, refused for another reason) can't be
 * shown. `tile`: its bytes are not read, as the reader cancelled them (`load`) or a card reads no file that large.
 */
type Src = { s: "wait" } | { s: "ok"; src: string } | { s: "tile"; size: number | null; load: boolean } | { s: "no"; why: string; lost?: boolean };

/**
 * The address the picture is drawn from: its own for rasters, a `data:` one of its checked bytes for SVG. `address` is
 * the file's address read: the host's (`props.fileUrl`), or a fresh one this view minted after the `<img>` failed.
 * `again`: bumped to read an SVG's bytes afresh from the same address (Try again, or a re-mint that gave it back).
 */
function usePictureSrc(props: DeliverableAdapterProps, address: () => string, again: () => number): { src: () => Src } & Pick<Stream, "progress" | "cancel"> {
  // Words, not objects: a record read again (every `REREAD_MS`) is a new `props.deliverable` with the same name and
  // type, and a memo over a new plan object would wake the SVG's decode into `wait` each time (`#38144`,
  // `engineering/solid-2-ui-hazards` §1). These compare by value, so nothing below re-runs until one really changes.
  const ext = createMemo(() => deliverableExt(props.deliverable));
  const mime = createMemo(() => props.deliverable.media_type);
  const via = createMemo(() => imagePlan(ext(), mime()).via);
  const url = createMemo(address);
  /** Read whole, of any size; a card's glimpse no more than a card reads. */
  const read: ReadBytes = (u, signal, onProgress) => fetchBounded(u, untrack(() => props.placement) === "inline" ? CARD_MOST : Infinity, signal, onProgress);
  const svgStream = useStream(() => (via() === "data" ? url() : ""), read, again);
  const svgRead = createMemo(() => (via() === "data" ? svgStream.bytes() : null));
  const [svg, setSvg] = createSignal<Src>({ s: "wait" }, { ownedWrite: true });
  createEffect(
    svgRead,
    (b) => {
      let live = true;
      if (!b) return;
      if (b.s === "wait") return void setSvg({ s: "wait" });
      if (b.s === "big" || b.s === "stopped") return void setSvg({ s: "tile", size: b.size, load: b.s === "stopped" });
      // Its address as it was read (the read in flight is cancelled whenever it changes, so this is the one answered).
      if (b.s === "no") return void setSvg({ s: "no", why: b.why, lost: isTicketAddress(untrack(url)) && readRanOut(b.status, { brokenOff: true }) });
      setSvg({ s: "wait" });
      // An `.svgz` (or any gzipped SVG) is un-gzipped here, within its bound (a card's own is less), before it is looked
      // at: never shown raw.
      svgBytes(b.bytes, untrack(() => props.placement) === "inline")
        .then((bytes) => {
          if (!live) return;
          if (!bytes) return setSvg({ s: "tile", size: b.bytes.byteLength, load: false });
          if (!isSvgBytes(bytes)) return setSvg({ s: "no", why: "This file isn’t an SVG drawing" });
          // `fileUrl` makes an SVG's address `data:`, never `blob:`.
          setSvg({ s: "ok", src: fileUrl(bytes, SVG) });
        })
        .catch(() => live && setSvg({ s: "no", why: "This SVG couldn’t be opened" }));
      return () => void (live = false);
    },
  );
  // A raster held as a range read (a large one over pill.link) has no address an `<img>` loads: its bytes are read here
  // and drawn from a `blob:` of their own, let go with the view.
  const ranged = createMemo(() => via() === "url" && !!localRangeOf(url()));
  const rasterStream = useStream(() => (ranged() ? url() : ""), read, again);
  const rasterRead = createMemo(() => (ranged() ? rasterStream.bytes() : null));
  const [raster, setRaster] = createSignal<Src>({ s: "wait" }, { ownedWrite: true });
  createEffect(rasterRead, (b) => {
    if (!b || b.s === "wait") return void setRaster({ s: "wait" });
    if (b.s === "big" || b.s === "stopped") return void setRaster({ s: "tile", size: b.size, load: b.s === "stopped" });
    if (b.s === "no") return void setRaster({ s: "no", why: b.why, lost: b.dropped });
    const held = holdLocalFile(new Blob([b.bytes as BlobPart]), untrack(() => ({ name: props.deliverable.name, type: mime() })));
    setRaster({ s: "ok", src: held });
    return () => dropLocalFile(held);
  });
  const src = (): Src => {
    if (ranged()) return raster();
    if (via() === "url") return url() ? { s: "ok", src: url() } : { s: "no", why: "This picture has no address to read" };
    return svg();
  };
  return {
    src,
    progress: () => (ranged() ? rasterStream.progress() : via() === "data" ? svgStream.progress() : null),
    cancel: () => (untrack(ranged) ? rasterStream.cancel() : svgStream.cancel()),
  };
}

/** How far a press may move (screen pixels) and still be a click that opens the picture big. */
const EXPAND_SLOP = 6;
/**
 * A click that opened a picture big, and how long after it a press marks nothing: Expanded from an ask or a notice opens
 * with Notes ready, so a double-click's second press would leave a note there. Of the page, not of a view: the picture
 * Expanded may be another mount.
 */
const EXPAND_SETTLE_MS = 500;
let expandedAt = Number.NEGATIVE_INFINITY;

/** Why the `<img>` drew nothing: its address failed (it could be the network, so Try again), or it can't be drawn here. */
type Broken = null | "load" | "draw";

function ImageView(props: DeliverableAdapterProps): JSX.Element {
  useViewerSaveState(props);
  const host = useDeliverableHost();
  /** A fresh address this view minted after its `<img>` failed; null while the host's own is drawn. */
  const [fresh, setFresh] = createSignal<string | null>(null, { ownedWrite: true });
  /** The address read: the fresh one minted here, else the host's. */
  const address = () => fresh() ?? props.fileUrl;
  /** Bumped to read an SVG's bytes again from the same address (a raster's `<img>` is made anew instead). */
  const [again, setAgain] = createSignal(0, { ownedWrite: true });
  const readAgain = () => setAgain((n) => n + 1);
  const { src, progress, cancel } = usePictureSrc(props, address, again);
  const [natural, setNatural] = createSignal<{ w: number; h: number } | null>(null, { ownedWrite: true });
  const [broken, setBroken] = createSignal<Broken>(null, { ownedWrite: true });
  /** A fresh address asked of the host and not come yet: the wait stands, and no `<img>` reads the one that failed. */
  const [minting, setMinting] = createSignal(false, { ownedWrite: true });
  const [zoom, setZoom] = createSignal(1, { ownedWrite: true });
  const [pan, setPan] = createSignal({ x: 0, y: 0 }, { ownedWrite: true });
  const [fitted, setFitted] = createSignal(true, { ownedWrite: true });
  const [checker, setChecker] = createSignal(false, { ownedWrite: true });
  /** Space is held: a drag pans even while Notes annotates. */
  const [spaceHeld, setSpaceHeld] = createSignal(false, { ownedWrite: true });
  /** Notes is open and the file can take notes: a click pins, a drag boxes. */
  const annotating = () => !!props.notesOpen && !props.readOnly && props.placement !== "inline";
  const [drag, setDrag] = createSignal<{ x0: number; y0: number; x1: number; y1: number } | null>(null, { ownedWrite: true });
  /**
   * Compare's slider: the other revision laid over this one in its own frame, cut at a divider (`at`, a share of the
   * width). A drag anywhere on a fitted picture moves it; zoomed in, a drag pans and the divider's own grip moves it.
   */
  const over = () => {
    const w = props.compareWith;
    return props.placement === "compare" && props.compareView === "slider" && w ? w : null;
  };
  const [cut, setCut] = createSignal(50, { ownedWrite: true });
  const [cutting, setCutting] = createSignal(false, { ownedWrite: true });
  const cutTo = (v: number) => setCut(Math.min(100, Math.max(0, Math.round(v * 10) / 10)));
  const cutAt = (clientX: number) => img && cutTo(fractionIn(img, clientX, 0).x * 100);
  let view: HTMLDivElement | undefined;
  let img: HTMLImageElement | undefined;
  const notes = createMemo(() => notesOfKind(props.notes, "geometry"));

  /** The margin kept round the picture, fitted or panned: none in a card's crop. */
  const pad = () => (props.placement === "inline" ? 0 : FIT_PAD);
  const fitZoom = (n = natural()): number => {
    if (!n || !view) return 1;
    // The view's own box (its layout size, never a transformed one): the stage is out of flow, so this is the room.
    return fitZoomFor(n, view.clientWidth, view.clientHeight, pad());
  };
  const fit = () => {
    setZoom(fitZoom());
    setPan({ x: 0, y: 0 });
    setFitted(true);
  };
  const actual = () => {
    setZoom(1);
    setPan({ x: 0, y: 0 });
    setFitted(false);
  };
  /** `p` kept so the picture (of size `n`) stays in the view at zoom `z` (`clampPan`): never pushed out of sight. */
  const panWithin = (p: { x: number; y: number }, z: number, n = untrack(natural)) =>
    n && view ? clampPan(p, z, n, { w: view.clientWidth, h: view.clientHeight }, pad()) : p;
  /**
   * The picture's own size, known now, and what follows from it in the same step: fitted, its fit; zoomed in, the pan
   * kept to it, so a smaller revision that comes in under a pan is in view at once, not from the next gesture.
   */
  const setSize = (n: { w: number; h: number }) => {
    setNatural(n);
    if (untrack(fitted)) setZoom(fitZoom(n));
    else setPan((p) => panWithin(p, untrack(zoom), n));
  };
  const zoomBy = (f: number) => {
    // Two steps in one tick (a key held down): the second goes on from the first.
    flush();
    const least = fitZoom();
    const z0 = untrack(zoom);
    const z1 = zoomStep(z0, f, least);
    // Zoomed out past the fit from above it: the fit. The next step out goes smaller still, as asked.
    if (z0 > least * FIT_NEAR && backToFit(z0, z1, least)) return fit();
    setZoom(z1);
    setPan((p) => panWithin(p, z1));
    setFitted(false);
  };
  /**
   * Zooms to `target` (bounded as a step is), the point of the picture under the client point `cx`, `cy` held under it:
   * a pinch or a wheel zooms where the pointer is, never about the view's centre. The picture stays in the view, and a
   * zoom out that comes back to the fit fits it (so a finger scrolls the page over it again in an ask or a notice).
   */
  const zoomAround = (target: number, cx: number, cy: number) => {
    const z0 = untrack(zoom);
    const least = fitZoom();
    const z1 = zoomStep(z0, target / z0, least);
    // A pinch's start (or its bound met): a fitted picture stays fitted, nothing moves.
    if (z1 === z0) return;
    if (backToFit(z0, z1, least)) return fit();
    if (view) {
      const r = view.getBoundingClientRect();
      // The stage is centred on the view before its pan: the pointer's offset from that centre.
      const ox = cx - (r.left + r.width / 2);
      const oy = cy - (r.top + r.height / 2);
      setPan((p) => panWithin(zoomPanFor(p, z0, z1, ox, oy), z1));
    }
    setZoom(z1);
    setFitted(false);
  };
  // Fit again as the view resizes, while the picture is fitted; else kept in the view it now has.
  const ro =
    typeof ResizeObserver === "function"
      ? new ResizeObserver(() => {
          if (!natural()) return;
          if (fitted()) setZoom(fitZoom());
          else setPan((p) => panWithin(p, untrack(zoom)));
        })
      : null;
  /** An SVG's read that failed for its address (`Src.lost`): minted again below, or the "didn't load" notice. */
  const lost = () => {
    const s = src();
    return s.s === "no" && !!s.lost;
  };
  /** Its bytes not read: cancelled by the reader, or larger than a card's glimpse reads. */
  const tile = () => {
    const s = src();
    return s.s === "tile" ? s : null;
  };
  /**
   * The size a card says in place of a raster its browser could not load by itself (a large one on another origin is not
   * read into this device for a glimpse, `DeliverableView` `mint`).
   */
  const unread = () => (props.placement === "inline" && (props.revision?.byte_size ?? 0) > CARD_MOST ? props.revision!.byte_size : null);
  /** Whether the picture can still be drawn here: it has no "no", or only a lost read (the wait, or Try again). */
  const drawable = () => (src().s !== "no" || lost()) && !tile();
  /** Its tools do nothing until there is a picture to use them on. */
  const idle = () => !natural();
  /**
   * Still opening: the address, or the picture's own size (and so its fit), not known yet (a re-mint under way too, or
   * an SVG's lost read about to be minted again: never a "can't be shown" between).
   */
  const waiting = () => !broken() && drawable() && (minting() || lost() || src().s === "wait" || !natural());
  onCleanup(() => ro?.disconnect());
  /** The address the `<img>` draws, as words: what the picture's own size is reset on, never a refreshed record. */
  const imgUrl = createMemo(() => {
    const s = src();
    return s.s === "ok" ? s.src : "";
  });
  /** A picture's size as drawn: a viewBox-only SVG has none in some browsers (Gecko: 0), so the size drawn, else 300×150. */
  const sizeOf = (el: HTMLImageElement) => ({ w: el.naturalWidth || el.offsetWidth || 300, h: el.naturalHeight || el.offsetHeight || 150 });
  /**
   * The picture already loaded from `u` (a cached raster, a `data:` SVG decoded at once, the same address set again):
   * its size and fit land now, as `onLoad`'s would, since no `load` may come for it. Whether it did.
   */
  const settleLoaded = (el: HTMLImageElement | undefined, u: string): boolean => {
    if (!el || !u || !el.isConnected || !el.complete || el.naturalWidth <= 0 || el.getAttribute("src") !== u) return false;
    setSize(sizeOf(el));
    return true;
  };
  // A new address: its size is unknown until it loads (`onLoad`), unless it already has. Keyed on the address drawn, so
  // a record or revision read again with the same address never wipes a loaded size while the `<img>` keeps its `src`
  // (no second `load` ever came, and the wait stood over the picture for good: `#38144`).
  createEffect(
    imgUrl,
    (u) => {
      setBroken(null);
      if (!settleLoaded(img, u)) setNatural(null);
    },
    { defer: true },
  );

  /** The view shown, as words: re-mints are counted against it, never against an address (which a re-mint changes). */
  const shownView = createMemo(() => viewKey(props.deliverable, props.revision));
  /** Armed again by every `load`: an address that drew the whole picture has proven itself, so a later failure mints. */
  const guard = remintGuard();
  /** When the address drawn was given to this view: a failure sooner than a ticket's idle life is a fast one. */
  let srcSince = Date.now();
  /** Bumped by every re-mint asked and every view or host address change: an answer for an older one is dropped. */
  let mintTurn = 0;
  onCleanup(() => void mintTurn++);
  // Another file or revision starts over: the host's address, an armed guard.
  createEffect(
    shownView,
    () => {
      mintTurn++;
      srcSince = Date.now();
      setMinting(false);
      setBroken(null);
      setFresh(null);
    },
    { defer: true },
  );
  // A newer address from the host than the one minted here is the one drawn. Keyed on the address as words: a record
  // read again with the same address wakes nothing (`#38144`); the host passing on this view's own re-mint keeps it.
  const hostFileUrl = createMemo(() => props.fileUrl);
  createEffect(
    hostFileUrl,
    (url) => {
      const f = untrack(fresh);
      if (f !== null && f !== url) {
        mintTurn++;
        setMinting(false);
        setFresh(null);
      }
      srcSince = Date.now();
    },
    { defer: true },
  );
  /**
   * A fresh address for the picture from the host, drawn by a new `<img>` once it comes (the wait stands meanwhile; the
   * same address back is read again by it). None, or a refusal: the notice; or, for Try again (`orSame`), the address
   * that failed read again by a new `<img>` (which, failing, mints within the guard as ever).
   */
  const remint = (orSame = false) => {
    const turn = ++mintTurn;
    /** The address that failed, and its lost read (an SVG's), as they stand before the host is asked. */
    const was = untrack(address);
    const failed = untrack(lostRead);
    setMinting(true);
    const fail = () => {
      if (turn !== mintTurn) return;
      setMinting(false);
      setBroken("load");
    };
    void host!.remintFileUrl!().then((url) => {
      if (turn !== mintTurn) return;
      if (!url && !orSame) return fail();
      srcSince = Date.now();
      if (url) setFresh(url);
      // The host draws the fresh address before it answers (`remintShown`), so an SVG's bytes are being read from it
      // already: reading again would drop that read for a second one. Read again only where no read is under way: the
      // same address back, none to give, or a newer one the host drew meanwhile whose own read was lost while the wait
      // stood. (A raster's new `<img>` reads by itself.)
      const now = untrack(lostRead);
      if (!url || url === was || (now && now !== failed)) readAgain();
      setMinting(false);
    }, orSame ? () => void (turn === mintTurn && (readAgain(), setMinting(false))) : fail);
  };
  /** The `<img>` failed: a ticket's address is minted again (quietly, within the guard), anything else is the notice. */
  const onImgError = () => {
    const u = untrack(imgUrl);
    if (!isTicketAddress(u)) return void setBroken("draw");
    // A format this browser can't draw failed for its format: minting it again would fail again (`#38144` P2-1).
    if (!untrack(() => mayDraw(deliverableExt(props.deliverable), props.deliverable.media_type))) return void setBroken("draw");
    remintOrSay();
  };
  /** A failed address that a fresh one could cure: minted again, quietly, within the guard; past it, the notice. */
  const remintOrSay = () => {
    const fast = Date.now() - srcSince < TICKET_IDLE_MS;
    if (!host?.remintFileUrl || !guard.take(untrack(shownView), fast)) return void setBroken("load");
    remint();
  };
  // An SVG's read of its address failed as a ticket that ran out does (`#38144` Minor 6): the same quiet re-mint as a
  // raster's `<img>`, under the same guard (armed again by the `load` of the picture drawn from its bytes). Keyed on the
  // failed read itself (one object per answer), so a record read again, or the wait for the mint, wakes nothing.
  const lostRead = createMemo(() => (lost() ? src() : null));
  createEffect(lostRead, (s) => {
    if (!s || untrack(minting)) return;
    // Held here (a range read over the line): there is no address to mint, and Try again reads on from the same one.
    if (isTicketAddress(untrack(address))) remintOrSay();
    else setBroken("load");
  });
  /** Try again, which the guard never stops: a fresh address where the host mints one, else the same one read again (a new `<img>`). */
  const retry = () => {
    // The button goes with the notice: the view keeps the focus, so a keyboard is never dropped to the page (Minor 3).
    view?.focus({ preventScroll: true });
    readAnew();
  };
  const readAnew = () => {
    // The address read (a raster's is the one its `<img>` draws; an SVG's is the one its bytes were read from).
    const u = untrack(address);
    setBroken(null);
    setNatural(null);
    if (host?.remintFileUrl && isTicketAddress(u)) remint(true);
    else readAgain();
  };
  // A picture held as a range read whose line dropped reads on by itself once a new one opens.
  useReread(() => broken() === "load" && !isTicketAddress(address()), address, readAnew);

  /** Safari's gestures and the iPad app's trackpad pinch (`../pinch`), while the view is mounted. */
  let pinchCtl: Pinch | null = null;
  /**
   * The wheel zooms only with Ctrl or Cmd held (a trackpad pinch sends Ctrl), or full page: inline it scrolls the page.
   * Listened to as not passive (`onSettled` below), so a pinch's Ctrl+wheel is cancelled and the browser never zooms the
   * whole app. A pinch follows the fingers (`pinchWheelFactor`); a wheel alone, full page, steps gently. Both zoom where
   * the pointer is. While Safari's own gesture runs, its Ctrl+wheel for the same pinch is cancelled and zooms nothing.
   */
  const onWheel = (e: WheelEvent) => {
    const free = props.placement === "fullpage" || props.placement === "compare";
    if (!e.ctrlKey && !e.metaKey && !free) return;
    if (!e.ctrlKey && !e.metaKey && Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
    e.preventDefault();
    if (pinchCtl?.gesturing()) return;
    const f = e.ctrlKey || e.metaKey ? pinchWheelFactor(e.deltaY, e.deltaMode) : Math.exp(-e.deltaY * 0.0015);
    zoomAround(untrack(zoom) * f, e.clientX, e.clientY);
  };

  let panFrom: { x: number; y: number; px: number; py: number } | null = null;
  /** Fingers on the picture now, by pointer (`#19158` P2-5): two pan and pinch it, and never mark. */
  const fingers = new Map<number, { x: number; y: number }>();
  let pinch: { d: number; mx: number; my: number; z: number; px: number; py: number } | null = null;
  const spread = () => {
    const [a, b] = [...fingers.values()];
    return { d: Math.max(1, Math.hypot(b!.x - a!.x, b!.y - a!.y)), mx: (a!.x + b!.x) / 2, my: (a!.y + b!.y) / 2 };
  };
  /** A press on a pin's finger reach (pinReach.ts): the view takes it, a tap there opens the note. The pin's own press
   *  runs just before the view's. While it may still be a tap, its live mark is not drawn. */
  const [reachHeld, setReachHeld] = createSignal(false, { ownedWrite: true });
  const reach = reachTracker(setReachHeld);
  /** The press now (or last): where it began and how far it went. A click is a press that went nowhere. */
  let press: { x: number; y: number; moved: number } | null = null;
  /** The press was something else (a pinch, a tap on a pin's reach): its click, if any comes, never opens the file. */
  let spent = false;
  /** Every press in the view, before a pin's own handler or the view's: spent until the view takes it (`onDown`). A pin
   *  keeps its press to itself, so one that slides off it and lets go on the picture opens nothing. */
  const onAnyDown = () => void (spent = true);
  const onDown = (e: PointerEvent) => {
    // The card of a picture that didn't load stands in the view: its presses are its own buttons', never captured below
    // (a mouse's click would land on the view). Not every control: a note's pin is a button whose press the view takes.
    if ((e.target as Element | null)?.closest?.(".dlv-fallback")) return;
    const via = reach.take();
    if (e.pointerType !== "touch" || fingers.size === 0) {
      press = { x: e.clientX, y: e.clientY, moved: 0 };
      spent = false;
    }
    if (e.pointerType === "touch") {
      fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (fingers.size >= 2) {
        // A second finger: the press was never a mark, nor the divider's; the two now pan and pinch.
        setCutting(false);
        spent = true;
        setDrag(null);
        panFrom = null;
        const s = spread();
        const p = pan();
        pinch = { ...s, z: zoom(), px: p.x, py: p.y };
        return;
      }
    }
    // One finger on a picture read in place in an ask or a notice (its pin), fitted and not being marked: the page's to
    // scroll (`touch-action: pan-y` there, adapters.css), never a pan of a picture that has nowhere to go. Two fingers
    // still pinch it (above); zoomed in, marking, Expanded or Compare, a finger pans it as ever.
    // Only a pin's frame (`.akp-file`): the panel beside a thread keeps its finger pan.
    if (e.pointerType === "touch" && fingers.size === 1 && props.placement === "panel" && fitted() && !annotating() && (e.currentTarget as Element).closest('.akp-file[data-placement="panel"]')) return;
    // Full screen and fitted, a finger pulls the whole file away (`kit/pullAway.ts`): the picture stays where it is in it.
    if (e.pointerType === "touch" && fingers.size === 1 && (props.placement === "mobile" || props.placement === "fullpage") && fitted() && !annotating() && pulls()) return;
    // One pointer marks or pans; another one held with it (a second mouse button, a pen's) never marks.
    if (!e.isPrimary) return;
    // The main button marks while annotating (Space held pans); the middle button always pans.
    if ((e.button !== 0 && e.button !== 1) || !img) return;
    // A finger's press is the view's already; a mouse's is captured, so a drag off the picture still ends here.
    if (e.pointerType !== "touch") {
      try {
        (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
      } catch {
        // A pointer no longer down: nothing to hold.
      }
    }
    if (e.button === 1) e.preventDefault();
    if (over() && e.button === 0 && (fitted() || (e.target as Element | null)?.closest?.(".dla-cut"))) {
      setCutting(true);
      return void cutAt(e.clientX);
    }
    reach.begin(e.button === 0 ? via : null, e);
    if (marksOnPress(annotating(), e.button, spaceHeld())) {
      if (performance.now() - expandedAt < EXPAND_SETTLE_MS) return;
      const p = fractionIn(img, e.clientX, e.clientY);
      setDrag({ x0: p.x, y0: p.y, x1: p.x, y1: p.y });
    } else {
      const p = pan();
      panFrom = { x: e.clientX, y: e.clientY, px: p.x, py: p.y };
    }
  };
  const onMove = (e: PointerEvent) => {
    if (press && e.isPrimary && (e.buttons !== 0 || e.pointerType === "touch")) press.moved = Math.max(press.moved, Math.hypot(e.clientX - press.x, e.clientY - press.y));
    if (e.pointerType === "touch" && fingers.has(e.pointerId)) {
      fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
      if (pinch && fingers.size >= 2) {
        const s = spread();
        const least = fitZoom();
        const z = zoomStep(pinch.z, s.d / pinch.d, least);
        // Pinched back to the fit, or two fingers resting on a fitted picture: fitted, so one finger scrolls the page again.
        if (z <= least * FIT_NEAR && pinch.z >= least / FIT_NEAR) return fit();
        setZoom(z);
        setPan(panWithin({ x: pinch.px + s.mx - pinch.mx, y: pinch.py + s.my - pinch.my }, z));
        setFitted(false);
        return;
      }
    }
    if (cutting() && over()) return void cutAt(e.clientX);
    reach.move(e);
    const d = drag();
    if (d && img) {
      const p = fractionIn(img, e.clientX, e.clientY);
      setDrag({ ...d, x1: p.x, y1: p.y });
    } else if (panFrom) {
      const to = panWithin({ x: panFrom.px + e.clientX - panFrom.x, y: panFrom.py + e.clientY - panFrom.y }, untrack(zoom));
      const was = untrack(pan);
      // Held at the view's edge: nothing moved, so a fitted picture is fitted still.
      if (to.x === was.x && to.y === was.y) return;
      setPan(to);
      setFitted(false);
    }
  };
  /** A finger lifted, or a press the browser took over (`pointercancel`): a pinch ends; a mark under way is dropped. */
  const lift = (e: PointerEvent): boolean => {
    fingers.delete(e.pointerId);
    if (!pinch) return false;
    if (fingers.size < 2) pinch = null;
    return true;
  };
  const onCancel = (e: PointerEvent) => {
    setCutting(false);
    reach.cancel();
    lift(e);
    panFrom = null;
    setDrag(null);
  };
  const onUp = (e: PointerEvent) => {
    if (cutting()) {
      setCutting(false);
      fingers.delete(e.pointerId);
      return;
    }
    const tap = reach.end(e);
    if (lift(e) || (pinch === null && e.pointerType === "touch" && fingers.size > 0)) {
      panFrom = null;
      setDrag(null);
      return;
    }
    panFrom = null;
    const d = drag();
    setDrag(null);
    // A tap on a pin's reach opens its note (once: `reach` skips the finger's own click), never a point beside it.
    // The view holds a mouse's press (captured), so its click lands on the view, not the pin: spent, never Expand too.
    if (tap) spent = true;
    if (tap) return void props.onNoteSelect(tap);
    if (!d) return;
    // Off the picture altogether: nothing marked.
    const inside = (v: number) => v >= 0 && v <= 1;
    if (!(inside(d.x0) && inside(d.y0)) && !(inside(d.x1) && inside(d.y1))) return;
    const point = Math.abs(d.x1 - d.x0) < POINT_MOST && Math.abs(d.y1 - d.y0) < POINT_MOST;
    emitIfValid(point ? geometrySelector(d.x0, d.y0) : geometrySelector(d.x0, d.y0, d.x1, d.y1), props.onSelectAnchor);
  };
  /**
   * The canvas opens the file big (the host's Expand) on a click: only in the panel (where the bar offers Expand), never
   * while Notes marks it, never for a press that panned (`EXPAND_SLOP`) or pinched, and never on a pin, the notice or a
   * control. A click, not a press: a finger's scroll of a fitted picture in an ask or a notice (`touch-action: pan-y`)
   * sends none, so it still scrolls the page; a finger's tap does, and opens it.
   */
  const canExpand = () => !!host?.expand && !annotating() && !broken() && drawable() && !!natural();
  const onClick = (e: MouseEvent) => {
    if (!canExpand() || e.button !== 0 || e.defaultPrevented || spent) return;
    if (press && (press.moved >= EXPAND_SLOP || Math.hypot(e.clientX - press.x, e.clientY - press.y) >= EXPAND_SLOP)) return;
    const t = e.target as Element | null;
    if (isControl(e.target) || (typeof t?.closest === "function" && t.closest(".dla-pin, .dla-notice, button, a, input, textarea, [role='button']"))) return;
    // Big, and whole: a zoom and a pan of the panel's (whose view the surface may carry along) are not Expanded's.
    fit();
    expandedAt = performance.now();
    host!.expand!();
  };
  // The wheel (not passive) and every other way of pinching (`../pinch`), on the view while it is mounted.
  onSettled(() => {
    const el = view;
    if (!el) return;
    el.addEventListener("wheel", onWheel, { passive: false });
    el.addEventListener("pointerdown", onAnyDown, true);
    const p = attachPinch(el, {
      zoom: () => untrack(zoom),
      zoomAt: zoomAround,
      // A card's crop is a glimpse: the page's pinch, as its wheel is.
      enabled: () => props.placement !== "inline" && !!untrack(natural),
      touchPinching: () => fingers.size >= 2,
      onPinch: () => void (spent = true),
    });
    pinchCtl = p;
    return () => {
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("pointerdown", onAnyDown, true);
      p.detach();
      pinchCtl = null;
    };
  });
  // Space pans while the pointer is over the picture, with no click to focus it first (a click would pin, `#19158` m8).
  let hovered = false;
  createEffect(annotating, (on) => {
    if (!on || typeof window === "undefined") return;
    const down = (e: KeyboardEvent) => {
      if (e.key !== " " || !hovered || typingIn(e.target, { anyField: true }) || isControl(e.target)) return;
      setSpaceHeld(true);
      e.preventDefault();
    };
    const up = (e: KeyboardEvent) => e.key === " " && setSpaceHeld(false);
    window.addEventListener("keydown", down);
    window.addEventListener("keyup", up);
    return () => {
      window.removeEventListener("keydown", down);
      window.removeEventListener("keyup", up);
      setSpaceHeld(false);
    };
  });
  const onKey = (e: KeyboardEvent) => {
    if (isControl(e.target)) return;
    if (e.key === " " && annotating()) {
      // Space held: the next drag pans while Notes annotates.
      setSpaceHeld(true);
      e.preventDefault();
      return;
    }
    if (e.key === "+" || e.key === "=") zoomBy(1.25);
    else if (e.key === "-") zoomBy(0.8);
    else if (e.key === "0") fit();
    else if (e.key === "1") actual();
    else return;
    e.preventDefault();
  };

  const box = (s: { x: number; y: number; w: number; h: number }) => ({ left: `${s.x * 100}%`, top: `${s.y * 100}%`, width: `${s.w * 100}%`, height: `${s.h * 100}%` });
  const dragBox = () => {
    const d = drag();
    if (!d) return null;
    return geometrySelector(d.x0, d.y0, d.x1, d.y1);
  };
  const active = () => (props.activeSelection?.kind === "geometry" ? props.activeSelection : null);

  return (
    <div class="dla dla-image" data-placement={props.placement}>
      <div class="dla-tools" role="toolbar" aria-label="Picture tools">
        {/* The zoom is one capsule, its figure between its two steps; Fit and Actual size stand beside it. */}
        <ToolGroup label="Zoom" stepper>
          <Tool icon="i-zoom-out" label="Zoom out" disabled={idle()} onClick={() => zoomBy(0.8)} />
          <span class="dla-readout dla-zoom" aria-live="polite">
            <bdi dir="ltr">{idle() ? "—" : `${Math.round(zoom() * 100)}%`}</bdi>
          </span>
          <Tool icon="i-zoom-in" label="Zoom in" disabled={idle()} onClick={() => zoomBy(1.25)} />
        </ToolGroup>
        <ToolGroup label="Size">
          <Tool icon="i-fit" label="Fit" pressed={!idle() && fitted()} disabled={idle()} onClick={fit} />
          <Tool icon="i-actual" label="Actual size" disabled={idle()} onClick={actual} />
        </ToolGroup>
        <ToolSep />
        <Tool icon="i-checker" label="Checkerboard" pressed={checker()} disabled={idle()} onClick={() => setChecker((c) => !c)} />
        {/* Width × height, always in that order: a figure isolated left to right, never turned by a right-to-left app
            (the readout itself keeps the bar's direction, so its place at the bar's end does not move). */}
        <Show when={natural()}>
          {(n) => (
            <span class="dla-readout dla-tools-end">
              <bdi dir="ltr">{`${n().w} × ${n().h}`}</bdi>
            </span>
          )}
        </Show>
      </div>
      <div
        class="dla-viewport"
        data-annotating={annotating() && !spaceHeld() ? "" : undefined}
        data-fitted={fitted() ? "" : undefined}
        // A drag here moves the picture or marks it: never the phone's swipe back from the screen's edge (shell/swipeBack.ts).
        data-no-swipe-back={props.placement === "inline" ? undefined : ""}
        // A click opens it big (the panel's Expand): its pointer says so while it is fitted (adapters.css).
        data-expandable={canExpand() ? "" : undefined}
        ref={(el) => {
          view = el;
          ro?.observe(el);
        }}
        tabindex="0"
        role="group"
        aria-label={props.deliverable.name}
        onClick={onClick}
        onPointerDown={onDown}
        onPointerMove={onMove}
        onPointerUp={onUp}
        onPointerCancel={onCancel}
        onPointerEnter={() => (hovered = true)}
        onPointerLeave={() => (hovered = false)}
        onKeyDown={onKey}
        onKeyUp={(e) => e.key === " " && setSpaceHeld(false)}
        onBlur={() => setSpaceHeld(false)}
      >
        <Show
          when={!broken() && drawable()}
          fallback={
            <Show when={!tile() && !(broken() && unread())} fallback={<FileTile kind={deliverableExt(props.deliverable).toUpperCase() || "Picture"} icon="i-image" size={tile()?.size ?? props.revision?.byte_size ?? null} inline={props.placement === "inline"} action={tile()?.load ? { label: "Load picture", run: retry } : undefined} />}>
            <Show
              when={broken() === "load" && drawable()}
              fallback={<Notice title="This picture can’t be shown" detail={src().s === "no" ? (src() as { why: string }).why : "The file isn’t a picture this browser can draw"} />}
            >
              {/* The workbook's own card (`OfficeView`): Try again, then Download. In a thread's card the crop is inert and a
                  tap opens the file (which mints afresh): no button it could never press. */}
              <Show when={props.placement !== "inline"} fallback={<Notice title={DIDNT_LOAD} detail={DROPPED.detail} />}>
                <DroppedCard why={DIDNT_LOAD} retry={retry} />
              </Show>
            </Show>
            </Show>
          }
        >
          <Show when={waiting()}>
            <Streaming name={props.deliverable.name} progress={progress()} onCancel={cancel} inline={props.placement === "inline"} wait={
            <div class="dla-media-wait dla-img-wait" role="status" aria-label="Loading picture">
              <span class="dla-media-wait-i" aria-hidden="true">
                <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round">
                  <rect x="1.75" y="2.75" width="12.5" height="10.5" rx="2" />
                  <circle cx="5.75" cy="6.25" r="1.25" fill="currentColor" stroke="none" />
                  <path d="M2.5 12l3.75-3.75 2.5 2.5 2-2 3 3" />
                </svg>
              </span>
              <span class="dla-media-wait-bar" aria-hidden="true" />
            </div>
            } />
          </Show>
          <Show when={!minting() && imgUrl()}>
            {(u) => (
              <div
                class="dla-stage"
                style={{ transform: stageTransform(pan(), zoom()), "--dla-zoom": String(zoom()) }}
                data-checker={checker() ? "" : undefined}
                data-wait={natural() ? undefined : ""}
              >
                <img
                  ref={(el) => {
                    img = el;
                    // Loaded before its `load` is heard (a cached picture, a `data:` SVG): its size lands a microtask on.
                    queueMicrotask(() => void (img === el && !untrack(natural) && settleLoaded(el, untrack(imgUrl))));
                  }}
                  class="dla-img"
                  // Its box is its natural size once known: a raster's own, an SVG's width and height (or, where the browser
                  // gives a viewBox-only SVG no natural size, the size it drew it at), so the fit and the marks hold.
                  style={natural() ? { width: `${natural()!.w}px`, height: `${natural()!.h}px` } : undefined}
                  src={u()}
                  alt={props.deliverable.name}
                  draggable="false"
                  decoding="async"
                  referrerpolicy="no-referrer"
                  onLoad={(e) => {
                    guard.reset(untrack(shownView));
                    // The size and its fit land together: the stage shows (data-wait gone) already at its fitted zoom.
                    setSize(sizeOf(e.currentTarget as HTMLImageElement));
                  }}
                  onError={onImgError}
                />
                <Show when={natural() && over()}>
                  {(w) => (
                    <>
                      <img class="dla-under" src={w().fileUrl} alt="" draggable="false" decoding="async" referrerpolicy="no-referrer" onError={() => props.onCompareViewLost?.()} style={{ "clip-path": `inset(0 ${100 - cut()}% 0 0)` }} />
                      <span class="dla-cut-word" data-side="before" data-off={cut() < 14 ? "" : undefined}>{`Rev ${w().revision.seq}`}</span>
                      <span class="dla-cut-word" data-side="after" data-off={cut() > 86 ? "" : undefined}>
                        {props.revision ? (props.revision.state === "proposed" ? `Proposed rev ${props.revision.seq}` : `Rev ${props.revision.seq}`) : "Current"}
                      </span>
                      <div
                        class="dla-cut"
                        role="slider"
                        tabindex="0"
                        aria-label={`Rev ${w().revision.seq} shown`}
                        aria-valuemin="0"
                        aria-valuemax="100"
                        aria-valuenow={String(Math.round(cut()))}
                        aria-valuetext={`${Math.round(cut())}%`}
                        style={{ left: `${cut()}%` }}
                        onKeyDown={(e: KeyboardEvent) => {
                          const by = e.shiftKey ? 10 : 2;
                          if (e.key === "ArrowLeft" || e.key === "ArrowDown") cutTo(cut() - by);
                          else if (e.key === "ArrowRight" || e.key === "ArrowUp") cutTo(cut() + by);
                          else if (e.key === "Home") cutTo(0);
                          else if (e.key === "End") cutTo(100);
                          else return;
                          e.preventDefault();
                          e.stopPropagation();
                        }}
                      >
                        <span class="dla-cut-grip" aria-hidden="true">
                          <svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
                            <path d="m9 7-5 5 5 5M15 7l5 5-5 5" />
                          </svg>
                        </span>
                      </div>
                    </>
                  )}
                </Show>
                <div class="dla-marks" aria-hidden="false">
                  {/* Where the slider is offered, Compare is the two pictures: one side's pins would only cover what changed. */}
                  <For each={props.compareView ? [] : notes()}>
                    {(m) => (
                      <button
                        type="button"
                        class="dla-pin"
                        data-shape={m.sel.w === 0 && m.sel.h === 0 ? "point" : "box"}
                        data-selected={props.selectedNoteId === m.note.id ? "" : undefined}
                        data-resolved={m.note.status === "resolved" ? "" : undefined}
                        style={box(m.sel)}
                        aria-label={`Note ${m.n}`}
                        // A press on the painted number or box is the pin's; on its finger reach, the view's.
                        onPointerDown={(e) => reach.pin(e, m.note.id)}
                        // A drag from its reach that a finger's own slop still clicks is the view's drag, never the note.
                        onClick={(e) => reach.click(e) && props.onNoteSelect(m.note.id)}
                      >
                        <span class="dla-pin-n">{m.n}</span>
                      </button>
                    )}
                  </For>
                  <Show when={active()}>{(a) => <span class="dla-sel" data-shape={a().w === 0 && a().h === 0 ? "point" : "box"} style={box(a())} />}</Show>
                  <Show when={!reachHeld() && dragBox()}>{(d) => <span class="dla-sel dla-sel-live" data-shape={d().w === 0 && d().h === 0 ? "point" : "box"} style={box(d())} />}</Show>
                </div>
              </div>
            )}
          </Show>
        </Show>
      </div>
    </div>
  );
}

export const imageAdapter: DeliverableAdapter = {
  id: "builtin.image",
  kind: "image",
  canHandle: handles("image"),
  capabilities: (mime, ext) => capabilitiesFor("image", mime, ext),
  Component: ImageView,
};
