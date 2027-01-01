// Markdown as pill.dev draws it: Pierre's `@pierre/words` (round 40, the
// owner's primitives), through its DOM renderer, so no React. A message that
// is still arriving is passed whole on each update; the renderer patches only
// what changed, completes unfinished syntax while it streams, and fades the
// newest words in (not under reduced motion). Code blocks are highlighted by
// `@pierre/highlights` with pill.dev's Ink and Paper theme (16a's
// `pill-theme.mjs`), loaded on first need: until then a block shows plain.
// The renderer itself (its parser is WebAssembly) is its own chunk, asked for
// as the app starts, so the first screen does not wait for it; text drawn
// before it is ready shows as plain lines and is rendered once it is.

import { createEffect, createMemo, createSignal, getOwner, onSettled, runWithOwner, untrack } from "solid-js";
import type { Owner } from "solid-js";
import { render } from "@solidjs/web";
import type { JSX } from "@solidjs/web";
import type { HtmlOptions, PluginConfig, createDomRenderer, createHtmlRenderer } from "@pierre/words/html";
import "@pierre/words/styles.css";
import "../design/thread-reading.css";
import { FILE_HASH, fileHref, filesHashOf, filesPlaceOf, isFileHref, isPillFileHref, parseFileHash } from "../files/threadFile";
import type { PictureNotesTo } from "../files/threadFile";
import { imageRef, imageSrc, imgHook, mayDraw } from "./imageRef";
import type { PictureMode } from "./imageRef";
import { markLists } from "./lists";
import { caretIn, cellHook, todoHook } from "./ownWay";
import { hubWikiReader, imageCacheState, inlineImages, resetImageCache, setAttachmentReader, setWikiAssetReader } from "./LocalImage";
import { webHref } from "./webLinks";
import { hashRefLinks, markEntities, refreshChip, resayChips } from "../attach/entityMarks";
import { entityLeft } from "../attach/entities";
import { the } from "../sync";
import { CopyButton, WrapButton } from "../kit/Code";
import { isRtl, onPageTurn } from "../kit/pageWay";
import { announce } from "../shell/Announcer";
import { codeStop } from "./codeStop";
import { lessMotion } from "../appearance/motion";
import { activePalette, activePaletteKey, onPalette } from "../appearance/active";
import { keptFormatter, resetWordsCache, wordsCacheState } from "./wordsCache";
import { prefsInForce } from "../appearance/store";
import { heldEnd } from "../thread/heldEnd";
import { activeLocale } from "../i18n/store";
import { bodyLangs } from "./bodyLang";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/threadBoot";

type Renderer = ReturnType<typeof createDomRenderer>;
/** The renderer that draws on the page, and the formatter it draws from (`keptFormatter` stands before it). */
interface Make {
  dom: typeof createDomRenderer;
  html: typeof createHtmlRenderer;
}

// The renderer, asked for once; `make()` is set when it is here.
const [make, setMake] = createSignal<Make | null>(null);
let asked: Promise<unknown> | undefined;
/** Starts loading the renderer; called as the app starts, and by the first text drawn. */
export function loadWords(): void {
  asked ??= import("@pierre/words/html").then((m) => setMake({ dom: m.createDomRenderer, html: m.createHtmlRenderer })).catch(() => (asked = undefined));
}

/**
 * Links to the web and mail as they are. A link to a file (a path, `file:`, or one the hub wrote for a file on a node,
 * `pill-file://<node>/<path>`) becomes the app's own fragment, made a Files address once drawn (`linkFiles`), wherever
 * it is read: a thread, an ask, a notice (DELIVERABLES_UNIFIED_SPEC 2.5). Anything else is dropped (javascript:, data:). A picture's source is never
 * an address: with `pictures`, one where the thread runs or that the hub keeps is the app's own fragment for
 * `LocalImage` (`imageRef.ts`); any other, remote ones first, is dropped with its `<img>`.
 */
function urlTransform(files: boolean, pictures: PictureMode | null = null, project: () => boolean = () => false) {
  return (url: string, key: "href" | "src"): string | null => {
    if (key === "src") return pictures ? imageSrc(url, pictures, project()) : null;
    if (/^(https?:|mailto:|#)/i.test(url)) return url;
    return files && (isFileHref(url) || isPillFileHref(url)) ? fileHref(url) : null;
  };
}

// A file's link is never followed as an address, wherever it ends up: the thread it is in opens it, and anywhere
// else its fragment would only take the app to Home.
if (typeof document !== "undefined") {
  document.addEventListener("click", (e) => {
    if ((e.target as Element | null)?.closest?.(`a[href^="${FILE_HASH}"]`)) e.preventDefault();
  });
}

/** Text in a thread, whose files open from it. */
const inThread = (el: HTMLElement) => !!el.closest(".th");
/** In a thread's turns (`.th .msgs`): where a reply reads flat and whole (design/thread-reading.css), its figures set to
 * the end and its long code cut with Show all. Never the wiki, a notice, an ask's screen or a page beside the thread. */
export const inReply = (el: HTMLElement): boolean => !!el.closest(".th .msgs");

/** The links hinted "Open in Files", to say it again in another language (`resayFiles`). */
const hinted = new WeakSet<HTMLAnchorElement>();
const hint = (a: HTMLAnchorElement): void => {
  a.title = t("threadBoot.md.openInFiles");
  hinted.add(a);
};
function resayFiles(root: HTMLElement): void {
  for (const a of root.querySelectorAll<HTMLAnchorElement>("a[title]")) if (hinted.has(a)) hint(a);
}

/**
 * A link to a file its writer made goes to Files (DELIVERABLES_UNIFIED_SPEC 2.5): a real link to the file's Files
 * address (`#/files/<machine>/<path>`, its folder with the file in the reader), so it opens in a new tab like any
 * other, hinted "Open in Files". It looks like the thread's own links: no chip, no icon. A link whose machine or
 * folder is not known yet keeps the app's fragment, and the thread opens it in Files once it is (`Thread.tsx`).
 *
 * Words that only look like a file's name or path are text, plain or set as code: no link, no role, no tab stop.
 */
function linkFiles(root: HTMLElement, thread: string | undefined): void {
  const threaded = inThread(root);
  for (const a of root.querySelectorAll<HTMLAnchorElement>(`a[href^="${FILE_HASH}"]`)) {
    const to = parseFileHash(a.getAttribute("href") ?? "");
    const at = to ? filesPlaceOf(thread ?? null, to.path, to.node) : null;
    if (at) {
      hint(a);
      a.setAttribute("href", filesHashOf(at.node, at.path));
    } else if (threaded) hint(a);
    // Outside a thread (an ask, a notice) nothing can make the path whole later: the link is its words, as text (an
    // anchor with no address is no link: no role, no tab stop; the renderer still owns the node it drew).
    else {
      a.removeAttribute("href");
      a.removeAttribute("title");
    }
  }
}

/**
 * A table scrolls sideways inside its own box, never the reply around it. The renderer builds each update's HTML
 * afresh from the text, so a table is wrapped once however often it is drawn, streaming or not.
 */
export const tableHook = (html: string): string => `<div class="pz-tw" data-scroll-x>${html}</div>`;

/** Characters drawn about twice as wide as a Latin letter: Hangul, CJK, full-width forms, emoji. */
const WIDE: ReadonlyArray<readonly [number, number]> = [
  [0x1100, 0x115f],
  [0x2e80, 0xa4cf],
  [0xac00, 0xd7a3],
  [0xf900, 0xfaff],
  [0xfe30, 0xfe4f],
  [0xff00, 0xff60],
  [0xffe0, 0xffe6],
  [0x1f300, 0x1faff],
  [0x20000, 0x3fffd],
];

/**
 * How wide a cell's words run, in Latin letters: a wide character (CJK, full-width, emoji) counts as two. Counting
 * stops once it reaches `upTo`: a cell only needs to know whether it passes a threshold, and is marked on every paint.
 */
export function cellWidth(text: string, upTo = Infinity): number {
  let n = 0;
  for (const ch of text) {
    const c = ch.codePointAt(0) ?? 0;
    // Below U+1100 (Latin, Greek, Cyrillic, Hebrew, Arabic...) nothing is wide.
    n += c < 0x1100 ? 1 : WIDE.some(([a, b]) => c >= a && c <= b) ? 2 : 1;
    if (n >= upTo) return n;
  }
  return n;
}

/** A cell at least this wide reads as a sentence or a long path: it keeps a readable width and wraps within it. */
export const PROSE_AT = 23;
/** Inline code wider than this may break inside its cell; a shorter token (a name, a port, a version) never does. */
const LONG_CODE = 28;

/**
 * What a table cell holds: `prose` (a sentence or a long path: a readable width, wrapped within it, the table
 * scrolling when the sentences do not fit) or `nowrap` (a status, a version, a port, a number: kept whole). Every
 * cell is one or the other, so none is left to be squeezed. Markdown tables and a reply's table block share it.
 */
export const cellKind = (text: string): "prose" | "nowrap" => (cellWidth(text.trim(), PROSE_AT) >= PROSE_AT ? "prose" : "nowrap");

/**
 * Each table cell marked by what it holds (`cellKind`), and inline code longer than a short token marked as free to
 * break inside its cell. Marked again on each paint, as cells stream in.
 */
export function markCells(root: HTMLElement): void {
  for (const td of root.querySelectorAll<HTMLElement>(".pz-tw td")) {
    const kind = cellKind(td.textContent ?? "");
    if (td.dataset.cell !== kind) td.dataset.cell = kind;
    for (const c of td.querySelectorAll<HTMLElement>("code")) {
      const long = cellWidth(c.textContent ?? "", LONG_CODE + 1) > LONG_CODE;
      if (long !== c.hasAttribute("data-long")) c.toggleAttribute("data-long", long);
    }
  }
}

/** A figure: a number with its sign, currency, unit or percent (`$45.00`, `-3%`, `1.2 s`, `14/18`). */
const FIGURE = /^[\s(]*[-+−±~≈<>]?\s*[$€£¥₹]?\s*\d[\d.,\s/:]*\s*(?:%|[a-zA-Zµ]{1,3})?[\s)]*$/;
/** Digits in dotted parts that are no amount: an address or a version (`10.20.4.7`, `1.2.3`), never `1.234.567`. */
const DOTTED = /\d\.\d+\.\d/;
const GROUPED = /^\D*\d{1,3}(?:\.\d{3})+(?:,\d+)?\D*$/;
export const isFigure = (text: string): boolean => FIGURE.test(text.trim()) && (!DOTTED.test(text) || GROUPED.test(text));

/** Each table's columns of figures, marked with their heading, so they are set to the end, digit under digit. */
export function markFigures(root: HTMLElement): void {
  for (const table of root.querySelectorAll<HTMLTableElement>(".pz-tw table")) {
    const rows = [...table.querySelectorAll<HTMLTableRowElement>("tbody > tr")];
    const heads = [...table.querySelectorAll<HTMLElement>("thead th")];
    heads.forEach((th, i) => {
      const cells = rows.map((r) => r.cells[i]).filter((c): c is HTMLTableCellElement => !!c && !!(c.textContent ?? "").trim());
      const on = i > 0 && cells.length > 1 && cells.every((c) => isFigure(c.textContent ?? ""));
      for (const c of [th, ...rows.map((r) => r.cells[i])]) if (c && c.hasAttribute("data-fig") !== on) c.toggleAttribute("data-fig", on);
    });
  }
}

/**
 * A table's box wider than its pane can be scrolled from the keyboard: it takes the focus and is named, as WebKit
 * (the Mac app, an iPad) never focuses a scroller by itself. One that fits is left out of the tab order. Read after
 * layout; a markdown table's box (`.pz-tw`), a reply's table block (`.vts`) and a wiki diagram's frame alike. `name`:
 * what it is read as, "Scrollable table" unless said.
 */
export function focusScroller(box: HTMLElement, name = t("threadBoot.md.scrollableTable")): void {
  const wide = box.scrollWidth > box.clientWidth + 1;
  if (wide && box.getAttribute("aria-label") !== name && box.getAttribute("tabindex") === "0") box.setAttribute("aria-label", name);
  if (wide === (box.getAttribute("tabindex") === "0")) return;
  if (wide) {
    box.setAttribute("tabindex", "0");
    box.setAttribute("role", "region");
    box.setAttribute("aria-label", name);
  } else {
    box.removeAttribute("tabindex");
    box.removeAttribute("role");
    box.removeAttribute("aria-label");
  }
}

/** Every markdown table's box under `root`, as `focusScroller` says. */
export function focusTables(root: HTMLElement): void {
  for (const box of root.querySelectorAll<HTMLElement>(".pz-tw")) focusScroller(box);
}

/** Every surface's words: a table in its own scroller, a to-do's words in their own order (`ownWay.ts`). */
const HOOKS = { table: tableHook, li: todoHook };
/**
 * While the page reads right to left, each cell's words in their own order too, whichever way they read themselves. Left
 * to right that changes nothing that is drawn, and a long table has a cell's isolate for every one of its cells, near
 * half of all it draws: so there it has none (`readOptions`).
 */
const CELLS = { td: cellHook, th: cellHook };

const BASE: HtmlOptions = {
  // Copy (and Wrap) are the kit's in every code block's header, put there by `markCode`: never the renderer's own.
  controls: { code: { copy: false, download: false } },
  lineNumbers: true,
  urlTransform: urlTransform(true),
  // Pictures in an agent's words are not fetched: a remote picture can tell its owner who read it.
  disallowedElements: ["img"],
  components: HOOKS,
};

/**
 * In a thread: a picture where the thread runs, or one the hub keeps, is drawn in place (`LocalImage`). The renderer
 * still never draws an `<img>`: its hook turns each into an empty placeholder, and drops any other.
 */
const PICTURES: HtmlOptions = {
  controls: BASE.controls,
  lineNumbers: true,
  urlTransform: urlTransform(true, "thread"),
  components: { img: imgHook, ...HOOKS },
};

/**
 * With no thread (a deliverable, a notice, an ask's context, a page an ask brings): only what the hub keeps is drawn in
 * place, an attachment, and a wiki's picture while the words name its project (`project`, read on each paint). A file
 * names nothing here and any remote picture is dropped, as everywhere; a link to a file is as `BASE` makes it.
 */
const hubPictures = (project: () => boolean): HtmlOptions => ({
  controls: BASE.controls,
  lineNumbers: true,
  urlTransform: urlTransform(true, "hub", project),
  components: { img: imgHook, ...HOOKS },
});

/**
 * On a wiki page: only the wiki's own pictures (`pill-wiki-asset://was_…`) are drawn in place, read with the page's
 * project; a file has no thread to open from, so a link to one is dropped, as is any other picture.
 */
const WIKI: HtmlOptions = {
  // Copy is the kit's (K1, ruling 31: it answers in the button), put in each block's header by `markCode`.
  controls: { code: { copy: false, download: false } },
  lineNumbers: true,
  urlTransform: urlTransform(false, "wiki"),
  components: { img: imgHook, ...HOOKS },
};

/** Words of a page on the web (`base`, its address, read on each paint): its links lead to pages alone, never to a file or into the app (`webLinks.ts`). */
const webWords = (base: () => string): HtmlOptions => ({ ...BASE, urlTransform: (url: string, key: "href" | "src") => (key === "src" ? null : webHref(url, base())) });

/** A code block's language, as its fence said it; none for a bare fence, which the renderer names "text". */
export const langOf = (block: HTMLElement): string => {
  const lang = (block.getAttribute("data-language") ?? "").trim();
  return lang.toLowerCase() === "text" ? "" : lang;
};

/**
 * A code block's controls in its header: Wrap (long lines wrap instead of scrolling sideways, kept per block in `wraps`
 * by its place among the words' blocks, so a repaint keeps it; until one is pressed, as the member has every block,
 * `all`) and the kit's Copy, named "Copy code".
 */
function CodeControls(props: { block: HTMLElement; wraps: Map<number, boolean>; at: number; all: () => boolean; say?: (words: string) => void; refold?: () => void }): JSX.Element {
  const [own, setOwn] = createSignal(props.wraps.get(props.at));
  const on = () => own() ?? props.all();
  const toggle = () => {
    const next = !on();
    setOwn(next);
    props.wraps.set(props.at, next);
    props.block.toggleAttribute("data-wrap", next);
    codeStop(props.block.querySelector<HTMLElement>(":scope > pre"), next);
    // Wrapped, its lines stand taller (or shorter again): cut or whole is read anew before the press is drawn.
    props.refold?.();
  };
  return (
    <>
      <WrapButton wrapped={on} onToggle={toggle} />
      <CopyButton text={() => props.block.querySelector("pre code")?.textContent ?? ""} label={t("threadBoot.md.copyCode")} say={props.say} />
    </>
  );
}

/**
 * Fenced code as the kit's code block, in every surface's words (K1; rulings 24 and 31; UNIFIED_SPEC 7.9): the
 * renderer's header keeps the language, and the kit's Wrap and Copy (`CodeControls`) are put at its end. Copy answers
 * in place, its icon a check for two seconds, with a polite "Copied" and no toast; a failure is the kit's one toast.
 * Wrap is a toggle, kept per block (`wraps`, by the block's place; one never pressed is as `all` says, the member's choice
 * in Settings) and said again on every paint as `data-wrap`. The
 * block's `pre` scrolls sideways inside its frame, a tab stop named "Code, <language>" (none while wrapped: `codeStop`); a bare fence (the renderer's
 * "text") is named, and headed, "Code". `say`: where Copy says "Copied" (`CopyButton`). `refold`: told after each press
 * of Wrap, as the block's height changed (`foldCode`). Run after every paint: a block the renderer drew again is given its controls
 * again, and one it dropped lets them go (`mounted`). They are drawn under `owner`, the words' own: a paint runs in an
 * effect's callback, where a root of nobody's halts Solid's development runtime.
 */
export function markCode(root: HTMLElement, mounted: Map<HTMLElement, () => void>, owner: Owner | null, wraps: Map<number, boolean>, say?: (words: string) => void, all: () => boolean = () => false, refold?: () => void): void {
  for (const [host, stop] of mounted) {
    if (root.contains(host) && host.querySelector(":scope > .u-copy") && host.querySelector(":scope > .u-wrap")) continue;
    stop();
    mounted.delete(host);
  }
  let at = -1;
  for (const block of root.querySelectorAll<HTMLElement>('[data-markdown="code-block"]')) {
    at++;
    // Wrapped as it was left, whatever the renderer drew the block again with.
    const wrapped = wraps.get(at) ?? all();
    if (block.hasAttribute("data-wrap") !== wrapped) block.toggleAttribute("data-wrap", wrapped);
    const lang = langOf(block);
    const pre = block.querySelector<HTMLElement>(":scope > pre");
    const name = lang ? t("threadBoot.md.codeIn", { lang }) : t("threadBoot.md.code");
    if (pre) {
      codeStop(pre, wrapped);
      if (pre.getAttribute("role") !== "group") pre.setAttribute("role", "group");
      if (pre.getAttribute("aria-label") !== name) pre.setAttribute("aria-label", name);
    }
    const head = block.querySelector<HTMLElement>(':scope > [data-markdown="code-header"]');
    const said = head?.firstElementChild as HTMLElement | null | undefined;
    if (!lang && said && said !== head?.lastElementChild && said.textContent !== name) said.textContent = name;
    // The header's second part holds the controls: empty, as the renderer draws none here.
    const host = head?.lastElementChild as HTMLElement | null | undefined;
    if (!host || host === head?.firstElementChild || mounted.has(host)) continue;
    host.classList.add("u-code-ctl");
    // Under the words' owner, as a picture drawn in place is (`inlineImages`): the buttons live as long as the header
    // part they sit in.
    const n = at;
    const stop = runWithOwner(owner, () => render(() => <CodeControls block={block} wraps={wraps} at={n} all={all} say={say} refold={refold} />, host))!;
    mounted.set(host, stop);
  }
}

/** A fenced block, as the renderer draws it. */
const CODE_BLOCK = '[data-markdown="code-block"]';

/** A block hiding fewer lines than this is shown whole: a button to reveal four lines is worth less than the lines. */
const HIDDEN_LEAST = 8;
/** How much of a cut block's foot fades out (px; design/thread-reading.css, the mask on `[data-cut]>pre`): no line in it is read. */
const CUT_FADE = 56;
/** Said by a block as Show less cuts it again: the thread it stands in keeps its top on screen (thread/follow.ts, by this name). */
const FOLDED = "pill:folded";
/** Within this of its end a pane no follow holds is at it (as `thread/follow.ts` `NEAR_END`): nobody reads back up in it. */
const AT_END = 8;

/**
 * How far down each code block (by its place) a reader who scrolled up from the thread's end has on screen, in pixels
 * from the top of its lines. Read just before a reply's last words are drawn, while its blocks are still whole. Empty
 * for a thread that follows the reply on: asked of its follow (`heldEnd`), as on a slow page the end can be a piece or
 * two below the screen, not caught up with yet. A reader at the end with a press held on the thread is not followed, so
 * what is under the pointer is read too.
 */
export function readBlocks(root: HTMLElement): Map<number, number> {
  const on = new Map<number, number>();
  const pane = root.closest<HTMLElement>(".msgs");
  if (!pane || (heldEnd(pane) ?? pane.scrollHeight - pane.scrollTop - pane.clientHeight <= AT_END)) return on;
  const view = pane.getBoundingClientRect();
  [...root.querySelectorAll<HTMLElement>(CODE_BLOCK)].forEach((block, n) => {
    const at = block.querySelector<HTMLElement>(":scope > pre")?.getBoundingClientRect();
    if (at && at.top < view.bottom && at.bottom > view.top) on.set(n, Math.min(at.bottom, view.bottom) - at.top);
  });
  return on;
}

/** How a code block is drawn: whole, cut, or as the stylesheet has it. */
const FOLDS = ["data-whole", "data-cut"] as const;

/** How each code block is drawn, by its place: read before the renderer draws again, for `putFolds`. */
export const foldsOf = (root: HTMLElement): (string | undefined)[] =>
  [...root.querySelectorAll<HTMLElement>(CODE_BLOCK)].map((block) => FOLDS.find((f) => block.hasAttribute(f)));

/**
 * Each code block the renderer left neither cut nor whole drawn as it was (`foldsOf`), until it is next measured, its Show
 * all or Show less (`whole`: the blocks shown whole on asking) under it again in the same paint: left for the frame, it
 * was gone from the page until then, and a press or a script that came first found no button. No layout is read.
 */
export function putFolds(root: HTMLElement, was: readonly (string | undefined)[], whole: Set<number>): void {
  if (!was.some(Boolean)) return;
  [...root.querySelectorAll<HTMLElement>(CODE_BLOCK)].forEach((block, n) => {
    const fold = was[n];
    if (fold && !FOLDS.some((f) => block.hasAttribute(f))) block.setAttribute(fold, "");
    const cut = block.hasAttribute("data-cut");
    // One whole only for being a few lines over has nothing to press.
    if (cut || (whole.has(n) && block.hasAttribute("data-whole"))) putMore(root, block, whole, !cut);
  });
}

/** A long block's button, put at its foot (or the one there said again): Show less where it is `open`, else Show all. */
function putMore(root: HTMLElement, block: HTMLElement, whole: Set<number>, open: boolean): void {
  let more = block.querySelector<HTMLButtonElement>(":scope > .pz-more");
  if (!more) {
    more = document.createElement("button");
    more.type = "button";
    more.className = "pz-more";
    // Its block's place as it is now, read on the press: a block added or taken away above it since moves its place.
    more.addEventListener("click", () => {
      const now = [...root.querySelectorAll<HTMLElement>(CODE_BLOCK)].indexOf(block);
      if (now < 0) return;
      const less = whole.delete(now);
      if (!less) whole.add(now);
      foldCode(root, whole);
      // Never for one left whole: its lines no longer reach past the cut (Wrap turned off since it was opened).
      if (less && block.hasAttribute("data-cut")) block.dispatchEvent(new CustomEvent(FOLDED, { bubbles: true }));
    });
    block.append(more);
  }
  const lines = () => (block.querySelector(":scope > pre")?.querySelector("code")?.textContent ?? "").replace(/\n$/, "").split("\n").length;
  const says = open ? t("threadBoot.md.showLess") : t("threadBoot.md.showAllLines", { n: String(lines()) });
  if (more.textContent !== says) more.textContent = says;
  more.setAttribute("aria-expanded", open ? "true" : "false");
}

/** A code block as `foldCode` reads it: its place, whether it is shown whole, how tall it is held, the lines it hides. */
interface Folding {
  n: number;
  block: HTMLElement;
  pre: HTMLElement;
  open: boolean;
  held: number;
  hidden: number;
}

/**
 * A long code block says how long it is: cut at its height with "Show all 41 lines" under it, in place of a scroller
 * inside the thread's own that ended on what looked like the last line and caught the wheel on its way past. `whole`: the
 * blocks shown whole, by their place, so a repaint keeps them. Measured once laid out, never on a paint; measured again
 * as Wrap is pressed and as the pane is resized (`Words`), so a wrapped block never turns back into a scroller.
 *
 * In passes over all the blocks, each only reading the page or only writing to it, so a reply of many blocks is laid out
 * once for them all (twice where some were cut or whole before), never once a block.
 *
 * `live`: the words are still arriving. How long a block will be is not known yet, so it is drawn whole as it grows and
 * is cut (or not) once, when the words are all in: never snapped to the cut height as its eighth line over comes. A
 * block not laid out (its pane hidden) is left as it is until it is shown.
 *
 * `reading`: what a reader scrolled up has on screen as the words come to their end (`readBlocks`). A block whose lines
 * past the cut, or in the fade above it, are among it stays whole, with Show less: the lines being read are never taken
 * away, nor dimmed.
 */
export function foldCode(root: HTMLElement, whole: Set<number>, live = false, reading?: ReadonlyMap<number, number>): void {
  const growing: HTMLElement[] = [];
  const blocks: Folding[] = [];
  // Read: which blocks are to be measured, and how tall each whole one stands.
  let at = -1;
  for (const block of root.querySelectorAll<HTMLElement>(CODE_BLOCK)) {
    const n = ++at;
    const pre = block.querySelector<HTMLElement>(":scope > pre");
    if (!pre) continue;
    const open = whole.has(n);
    if (live && !open && !block.hasAttribute("data-cut")) {
      if (!block.hasAttribute("data-whole")) growing.push(block);
      continue;
    }
    if (!open && !pre.clientHeight) continue;
    blocks.push({ n, block, pre, open, held: !open && block.hasAttribute("data-whole") ? block.offsetHeight : 0, hidden: 0 });
  }
  // Write: measured neither cut nor whole, as a cut block draws no padding under its lines, so one on the edge read as
  // cut would come out whole, and the next time cut again. A whole one is held as tall as it is meanwhile: shorter for
  // the reading, it would clamp the scroll of a thread at its end.
  for (const block of growing) block.setAttribute("data-whole", "");
  for (const { block, open, held } of blocks) {
    if (open) continue;
    if (held) block.style.minHeight = `${held}px`;
    block.removeAttribute("data-whole");
    block.removeAttribute("data-cut");
  }
  // Read: the lines each hides, and whether the reader is among them.
  for (const b of blocks) {
    if (b.open) continue;
    const view = b.pre.clientHeight;
    b.hidden = Math.round((b.pre.scrollHeight - view) / (parseFloat(getComputedStyle(b.pre).lineHeight) || 18));
    if (b.hidden < HIDDEN_LEAST || (reading?.get(b.n) ?? 0) <= Math.max(0, view - CUT_FADE)) continue;
    whole.add(b.n);
    b.open = true;
  }
  // Write: each drawn cut or whole, with its button, and let go of.
  for (const { block, open, held, hidden } of blocks) {
    const long = open || hidden >= HIDDEN_LEAST;
    // A few lines over: shown whole, with nothing to press.
    block.toggleAttribute("data-whole", open || (hidden > 0 && !long));
    block.toggleAttribute("data-cut", long && !open);
    if (held) block.style.minHeight = "";
    if (long) putMore(root, block, whole, open);
    else block.querySelector(":scope > .pz-more")?.remove();
  }
}

// The code highlighter, once: every renderer made before it is ready is
// given it when it is, and drawn again (a change of options only applies to
// what is drawn next).
let plugins: PluginConfig | undefined;
let loading: Promise<void> | undefined;
/** The palette `plugins` were made of: another one chosen, they are made again and what is drawn is drawn again. */
let made = "";
const live = new Map<Renderer, Drawn>();
/** Words on the page: their root, how they are read (`options`) but for the page's way and the highlighter, and the way they were last read for. */
interface Drawn {
  paint: () => void;
  options: HtmlOptions;
  root: HTMLElement;
  rtl: boolean;
}
/** `options` with the highlighter, if it is here, and the cells' isolates, if the page reads right to left (`rtl`). */
const readOptions = (options: HtmlOptions, rtl: boolean): HtmlOptions => ({ ...options, ...(rtl ? { components: { ...options.components, ...CELLS } } : {}), ...(plugins ? { plugins } : {}) });
/** Words read the way the page reads now. The renderer makes its HTML anew when the names of its hooks change, as they do with the page's way. */
function readAgain(r: Renderer, d: Drawn): void {
  d.rtl = isRtl();
  r.configure(readOptions(d.options, d.rtl));
}
function highlighter(): void {
  const key = activePaletteKey();
  if ((plugins && made === key) || loading) return;
  loading = Promise.all([import("@pierre/words/highlights"), import("../design/pill-theme.mjs")])
    .then(([{ createHighlightsPlugin }, theme]) => {
      const p = activePalette();
      made = activePaletteKey();
      plugins = { code: createHighlightsPlugin({ themes: { light: theme.buildPierreTheme(p, "light").zed, dark: theme.buildPierreTheme(p, "dark").zed }, defaultColor: "light-dark()" } as never) };
      loading = undefined;
      // Another palette chosen meanwhile: made again of that one, and drawn once.
      if (made !== activePaletteKey()) return highlighter();
      for (const [r, d] of live) {
        readAgain(r, d);
        d.paint();
      }
    })
    .catch(() => (loading = undefined));
}

// Drawn code takes on another palette where it stands; words with no code never load the highlighter for it.
onPalette(() => plugins && highlighter());
/** How long words are drawn again for before the page is let go on (ms): a long table stands in hundreds of parts. */
const TURN_SLICE = 40;
let turning: ReturnType<typeof setTimeout> | undefined;
/**
 * The words with a table that stand on screen, as the browser last told of them. Kept, not measured as the page turns:
 * to measure words in a part of a long document the browser skips (`content-visibility`) is to have it style and lay out
 * that part, and any words at all the whole page the new way, before a cell of it is drawn again and it is all to do anew.
 */
const onScreen = new Set<Element>();
let screen: IntersectionObserver | undefined;
function watchScreen(root: HTMLElement): void {
  if (typeof IntersectionObserver !== "function") return;
  screen ??= new IntersectionObserver((entries) => {
    for (const e of entries) {
      if (e.isIntersecting) onScreen.add(e.target);
      else onScreen.delete(e.target);
    }
  });
  screen.observe(root);
}
function unwatchScreen(root: HTMLElement): void {
  screen?.unobserve(root);
  onScreen.delete(root);
}
/** The page turned: words with cells in them are drawn again for the way it reads now, those on screen first, a slice at a time. */
function turned(): void {
  clearTimeout(turning);
  const later: [Renderer, Drawn][] = [];
  const first: [Renderer, Drawn][] = [];
  for (const [r, d] of live) {
    if (d.rtl === isRtl()) continue;
    // No cell drawn yet: only what comes next is read the new way.
    if (!d.root.querySelector("td, th")) {
      readAgain(r, d);
      continue;
    }
    (onScreen.has(d.root) ? first : later).push([r, d]);
  }
  const left = [...first, ...later];
  let n = 0;
  const go = () => {
    const from = performance.now();
    while (n < left.length && performance.now() - from < TURN_SLICE) {
      const [r, d] = left[n++]!;
      // Gone since, or drawn again already as the highlighter came.
      if (live.get(r) !== d || d.rtl === isRtl()) continue;
      readAgain(r, d);
      d.paint();
    }
    turning = n < left.length ? setTimeout(go) : undefined;
  };
  go();
}
onPageTurn(turned);

const FADE = { animation: "fadeIn", duration: 180 } as const;

/** A fenced block in the text: the highlighter is worth loading. */
const hasCode = (text: string) => text.includes("```") || text.includes("~~~");

/** The same things given again: nothing that reads them has anything to do. */
const sameGiven = <T extends object>(a: T, b: T): boolean => (Object.keys(b) as (keyof T)[]).every((k) => a[k] === b[k]);

/**
 * Markdown text: an agent's message, a page, an ask's context. `live` while
 * it is still arriving (it completes unfinished syntax and fades new words
 * in); `id` keeps generated ids apart between renders on one screen.
 */
/**
 * `wiki`: the wiki of the page the words are (a project's id, or `contact:` and a contact's), whose pictures they draw. `onPaint`: told the words' root after
 * each paint (and again once it is laid out), to mark what the renderer drew.
 *
 * `hubImages`: words read with no thread (a deliverable, a notice, an ask's context, a page an ask brings) draw the
 * pictures the hub keeps (`PictureMode` `hub`): an attachment, and a wiki's picture only with `project`, the project
 * the words belong to, whose wiki it is read from. `stillImages`: such a picture is only drawn, with no button to open it
 * (Review's own page, where opening one would put it in the page's place).
 */
export function Words(props: {
  text: string;
  live?: boolean;
  id?: string;
  class?: string;
  thread?: string;
  messageable?: boolean;
  wiki?: string;
  hubImages?: boolean;
  project?: string;
  stillImages?: boolean;
  /**
   * The words are a page's on the web: its address, "" where that is not known. Its relative and `#` links are read from
   * it, and none is a file's or the app's own (`webLinks.ts`). Left out, links are as they always were.
   */
  web?: string;
  /**
   * Where notes on a picture opened from these words go (`LocalImage` `noteTo`): an ask's answer, a page's own notes, a
   * Markdown deliverable's notes, or a thread's draft; null, only shown. Left out, as the words' kind always said.
   */
  noteTo?: PictureNotesTo;
  onPaint?: (root: HTMLElement) => void;
  /** The language of the text these words are a part of (a reply, cut at the blocks in it): `bodyLang` of it whole. Left out, their own. */
  lang?: () => string | undefined;
  /** What stands in the words' place until the renderer is here: their plain words (a title's), never raw markdown. */
  plain?: string;
}): JSX.Element {
  let root!: HTMLDivElement;
  let r: Renderer | undefined;
  loadWords();
  let gone = false;
  // Everything the caller gives is read here, in these words' own computations, and nowhere else: a prop given as a
  // condition (`text={shut() ? "" : words()}`) makes a memo as it is read, which Solid's development runtime refuses in
  // a ref and in an effect's callback, where a paint runs (PRIMITIVE_IN_EFFECT_CALLBACK, which halts the app). `words` is
  // new each time the text or `live` is told again, and that alone paints them; the rest is taken up by the next paint.
  const words = createMemo(() => ({ text: props.text, live: !!props.live }));
  const given = createMemo(
    () => ({
      id: props.id,
      thread: props.thread,
      messageable: props.messageable !== false,
      wiki: props.wiki,
      hubImages: !!props.hubImages,
      project: props.project ?? "",
      stillImages: !!props.stillImages,
      web: props.web,
      noteTo: props.noteTo,
      onPaint: props.onPaint,
      plain: props.plain,
    }),
    { equals: sameGiven },
  );
  // Both as last told, as plain values: what a paint, a frame and the highlighter's arrival read.
  let told = untrack(() => ({ ...given(), ...words() }));
  // Drawn with the element itself, so nothing that measures it as it mounts finds it empty.
  const first = told.plain ?? told.text;
  // A thread's pictures, drawn in place; with no thread (a page, an ask) there are none. Drawn under these words' own
  // owner, taken here: they are mounted from a paint, which runs in an effect's callback, where there is none.
  const owner = getOwner();
  let pictures: ReturnType<typeof inlineImages> | undefined;
  // A table's box and its table, watched: as the pane narrows or widens, or the table grows inside a box already at
  // the pane's width (a font arriving, a picture in a cell), whether it scrolls (and so takes the focus) changes. A
  // reply's code blocks too: a wrapped one is as tall as its pane is narrow, so whether it is cut changes (`fold`). A
  // box, table or block a new paint replaced is let go. The watch is also how each box is first read, and read again
  // after a paint (`watchSizes`): it tells of a box once it is laid out, and of one in a part of a long document the
  // browser skips (`content-visibility`) only as that part nears the screen. Its width asked for here instead would have
  // the browser style and lay out every such part as it is added, most of the time a long table took to draw.
  let sizes: ResizeObserver | undefined;
  const watched = new Set<Element>();
  const watchSizes = () => {
    if (gone || !root || (!watched.size && !root.querySelector(LAID))) return;
    if (typeof ResizeObserver !== "function") return focusTables(root);
    sizes ??= new ResizeObserver((entries) => {
      if (gone || !root) return;
      const blocks = entries.filter((e) => e.target.matches(CODE_BLOCK));
      if (blocks.length < entries.length) focusTables(root);
      if (!told.live && blocks.some((e) => foldedAt.get(e.target) !== sizeOf(e.target))) refold();
    });
    const now = new Set<Element>(folds() ? root.querySelectorAll(CODE_BLOCK) : []);
    const boxes = root.querySelectorAll(".pz-tw");
    if (boxes.length) watchScreen(root);
    for (const box of boxes) {
      now.add(box);
      // Watched afresh, so it is told of again though its size is the same: a paint takes off what it did not write.
      if (watched.delete(box)) sizes.unobserve(box);
      const table = box.querySelector(":scope > table, :scope > [data-markdown=table]");
      if (table) now.add(table);
    }
    for (const el of watched) {
      if (now.has(el)) continue;
      sizes.unobserve(el);
      watched.delete(el);
    }
    for (const el of now) {
      if (watched.has(el)) continue;
      sizes.observe(el);
      watched.add(el);
    }
  };
  // The rows of the tasks and threads these words show as chips, watched while they are drawn: a task that moves
  // (Queued, In progress, Done) or a thread that starts or stops running is drawn anew in place. A chip a new paint
  // dropped lets its row go.
  const rows = new Map<string, () => void>();
  const watchChips = () => {
    if (gone || !root) return;
    const want = new Set<string>();
    for (const el of root.querySelectorAll<HTMLElement>(".ech[data-entity][data-kind]")) {
      const kind = el.dataset.kind;
      if (kind === "item" || kind === "thread") want.add(`${kind}\u0001${el.dataset.entity}`);
    }
    for (const [key, stop] of rows) {
      if (want.has(key)) continue;
      stop();
      rows.delete(key);
    }
    for (const key of want) {
      if (rows.has(key)) continue;
      const [kind, id] = key.split("\u0001") as [string, string];
      const redraw = () => {
        if (gone || !root) return;
        for (const el of root.querySelectorAll<HTMLElement>(`.ech[data-entity="${id}"]`)) refreshChip(el);
      };
      // A task's or thread's row that leaves the device's copy (a task closed, a thread removed): its chips ask the hub
      // what it is now, its card too, so they say how it ended, and are drawn again.
      let had = false;
      try {
        rows.set(
          key,
          the().watchRow(kind, id, (row, pending) => {
            if (row) had = true;
            else if (had && !pending) {
              had = false;
              void entityLeft(id, true).then(redraw);
            }
            redraw();
          }),
        );
      } catch {
        // No sync yet (a test mount without the app): the chip keeps what it was drawn with.
      }
    }
  };
  // The kit's Wrap and Copy in each code block (`markCode`), by the header part they sit in; each block's Wrap kept by
  // its place among the words' blocks, so a repaint (the highlighter arriving, more words streaming in) keeps it.
  const copies = new Map<HTMLElement, () => void>();
  const wraps = new Map<number, boolean>();
  const whole = new Set<number>();
  const wrapAll = createMemo(() => prefsInForce().code_wrap === true);
  // A thread's reply only (`inReply`): its long code is cut with Show all.
  const folds = () => !told.wiki && inReply(root);
  // Each code block's size as last folded: a resize the fold itself made is not measured again.
  const foldedAt = new WeakMap<Element, string>();
  const sizeOf = (el: Element) => `${(el as HTMLElement).offsetWidth}x${(el as HTMLElement).offsetHeight}`;
  // What a reader scrolled up had on screen as the last words came (`readBlocks`), for the fold that follows them.
  let arriving = false;
  let reading: Map<number, number> | undefined;
  const fold = () => {
    if (gone || !root || !folds()) return;
    foldCode(root, whole, told.live, reading);
    // Still arriving, nothing was measured and nothing is on a resize: folded once the words are all in.
    if (told.live) return;
    reading = undefined;
    for (const block of root.querySelectorAll(CODE_BLOCK)) foldedAt.set(block, sizeOf(block));
  };
  // Folded again in the next frame, once however many blocks changed size: never inside the resize watch, whose own
  // change of a block's height would be told as a loop.
  let refolding = 0;
  const refold = () => {
    refolding ||= requestAnimationFrame(() => {
      refolding = 0;
      fold();
    });
  };
  const code = () => {
    // A wiki page's Copy says "Copied" itself; elsewhere (a thread's column, which holds no live region) the announcer does.
    if (!gone && root) markCode(root, copies, owner, wraps, told.wiki ? undefined : announce, wrapAll, fold);
  };
  // The member's choice changed: every block they did not set by hand follows where it stands, and is folded again (one
  // cut before and after stands as tall either way, so no resize tells of it).
  createEffect(wrapAll, () => (code(), refold()), { defer: true });
  onSettled(() => () => {
    gone = true;
    for (const stop of copies.values()) stop();
    copies.clear();
    for (const stop of rows.values()) stop();
    rows.clear();
    sizes?.disconnect();
    sizes = undefined;
    watched.clear();
    if (root) unwatchScreen(root);
    if (refolding) cancelAnimationFrame(refolding);
    refolding = 0;
    pictures?.dispose();
    pictures = undefined;
    if (!r) return;
    live.delete(r);
    r.disconnect();
    r = undefined;
  });
  // The renderer is here: the words are drawn by it from now on.
  const begin = (m: Make) => {
    root.textContent = "";
    root.classList.remove("plain");
    const { thread, wiki } = told;
    const web = told.web !== undefined;
    let hub: HtmlOptions | null = null;
    // A picture reads whose it is as it is drawn and as it is opened, in computations and presses of its own: from
    // `given`, so it follows a change. What a paint asks is read from `told`.
    if (web) pictures = undefined;
    else if (wiki) pictures = inlineImages(() => "", () => false, owner, () => given().wiki ?? wiki);
    else if (thread && inThread(root)) pictures = inlineImages(() => given().thread ?? thread, () => given().messageable, owner, undefined, { noteTo: () => given().noteTo });
    else if (told.hubImages) {
      hub = hubPictures(() => !!told.project);
      // Only what the hub keeps, checked again for each placeholder: a file or a wiki picture with no project is never
      // read, however its placeholder came to be. Read with no thread, its notes on no draft.
      pictures = inlineImages(() => "", () => false, owner, () => given().project, {
        still: told.stillImages,
        noteTo: () => given().noteTo,
        keep: (src) => {
          const ref = imageRef(src);
          return !!ref && mayDraw(ref, "hub", !!told.project);
        },
      });
    }
    const options: HtmlOptions = {
      ...(web ? webWords(() => told.web ?? "") : wiki ? WIKI : (hub ?? (pictures ? PICTURES : BASE))),
      ...(told.id ? { idPrefix: `${told.id}-` } : {}),
    };
    // How these words are read, for what is kept of them (`wordsCache.ts`): the options above by name, and whether a
    // project's wiki pictures may be drawn, as that is asked on each paint.
    const kind = () => (web ? `web ${told.web ?? ""}` : wiki ? "wiki" : hub ? `hub${told.project ? "+" : ""}` : pictures ? "thread" : "words");
    const rtl = isRtl();
    const made = readOptions(options, rtl);
    r = m.dom(root, made, keptFormatter(kind, made, m.html));
    r.connect();
    live.set(r, { paint: () => paint(), options, root, rtl });
    paint();
  };
  // What the words name, as chips (`attach/entityMarks.ts`); marked again once ids read late resolve.
  const marks = () => {
    // Ids resolved after the paint are made chips then, and the cells holding them sized again: a table that overflows
    // once titles stand for ids takes its place in the tab order.
    if (!gone && root) markEntities(root, () => (marks(), root && (markCells(root), watchSizes())));
    watchChips();
  };
  // Once laid out (the next frame, asked for once however many paints came before it): a wiki page's code blocks given
  // their Copy again, the tables watched, which says whether each scrolls (and so takes the focus), and `onPaint` told
  // again. What the renderer drew is marked as it is drawn (`paint`): it patches its DOM there and then,
  // and nothing adds to it before this frame (its fades only unwrap the words they wrapped), so the chips, links, cells
  // and lists are not looked for twice. Only for words with something to read once laid out: most of a thread's have no
  // code, no table and no `onPaint`, and a frame asked for each would be one more per turn as a fling draws them.
  const LAID = '[data-markdown="code-block"], .pz-tw';
  const lays = () => !!told.onPaint || watched.size > 0 || !!root.querySelector(LAID);
  let laid = 0;
  const layout = () => {
    laid = 0;
    if (gone || !root) return;
    code();
    // A thread's reply only (`inReply`), read once it is on the page.
    if (!told.wiki && inReply(root)) markFigures(root);
    fold();
    watchSizes();
    told.onPaint?.(root);
  };
  onSettled(() => () => {
    if (laid) cancelAnimationFrame(laid);
    laid = 0;
  });
  const paint = () => {
    if (gone) return;
    if (!r) {
      if (root) root.textContent = told.plain ?? told.text;
      return;
    }
    // An entity the hub linked is drawn from its in-app form: the renderer keeps no `pill-ref://` address.
    const text = told.web === undefined ? hashRefLinks(told.text) : told.text;
    const streaming = told.live;
    if (hasCode(text)) highlighter();
    // Once, as the reply ends, and before its last words are drawn: the thread is still where the reader has it.
    if (arriving && !streaming && folds()) reading = readBlocks(root);
    arriving = streaming;
    const folded = !streaming && folds() ? foldsOf(root) : [];
    // The renderer takes each block's fold off and then, in the same call, the focus from a `pre` or a button in it:
    // Chrome lays the page out there and then, which with the block at its cut height would throw a thread at its end up
    // to the block's top. So a block it leaves unmarked is drawn whole until its fold is back (thread-reading.css): said
    // on the words' root, which it leaves alone, and with no layout read.
    if (streaming ? folds() : folded.includes("data-whole")) root.setAttribute("data-drawing", "");
    r.update(text, streaming, streaming, streaming && !lessMotion() ? FADE : false, "block");
    if (streaming) caretIn(root);
    linkFiles(root, told.thread);
    code();
    // The renderer takes off what it did not write, so each block is said whole (or cut) again at once: left for the
    // frame, whatever read the layout first would find the reply that much shorter and clamp the thread's scroll. The
    // last write too: a reply all in is measured once laid out (`layout`), its blocks drawn as they were until then.
    if (streaming) fold();
    else putFolds(root, folded, whole);
    root.removeAttribute("data-drawing");
    // Chips first: the cells are then sized by the titles they show.
    marks();
    markCells(root);
    if (!told.wiki && inReply(root)) markFigures(root);
    markLists(root);
    pictures?.sync(root);
    told.onPaint?.(root);
    if (!laid && lays()) laid = requestAnimationFrame(layout);
  };
  // Plain until the renderer is here; then rendered, and kept up to date. One effect, so `told` is always the newest by
  // the time anything is drawn.
  createEffect(
    () => ({ make: make(), words: words(), given: given() }),
    (to, was) => {
      told = { ...to.given, ...to.words };
      if (to.make && !r && root) begin(to.make);
      if (to.words !== was?.words) paint();
    },
  );
  // The app's own words among these (a chip's state, a code block's name and its button) are written as they are painted:
  // said again where they stand as the app changes its language.
  const again = () => void (!gone && root && (resayFiles(root), resayChips(root), code(), fold(), watchSizes()));
  createEffect(activeLocale, again, { defer: true });
  // As the text streams in, it is looked at again only while its first characters still change (`bodyLangs`).
  const langNow = bodyLangs();
  const lang = createMemo(() => (props.lang ? props.lang() : langNow(props.text)));
  return (
    <div
      ref={(el) => (root = el)}
      class={`pz-w${make() ? "" : " plain"}${props.hubImages && !props.wiki ? " pz-hi" : ""}${props.class ? ` ${props.class}` : ""}`}
      data-markdown="root"
      lang={lang()}
    >
      {first}
    </div>
  );
}

// For the tests only: words drawn in `el` as a thread's reply is (`thread`, `messageable`), their text changed from
// outside; and how attachments are read.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillWords?: unknown }).__pillWords = {
    mount(el: HTMLElement, first: { text: string; live?: boolean; thread?: string; messageable?: boolean; class?: string; hubImages?: boolean; project?: string; wiki?: string; stillImages?: boolean; web?: string; noteTo?: PictureNotesTo }) {
      let set: ((p: typeof first) => void) | null = null;
      let cur = first;
      const stop = render(() => {
        const [p, setP] = createSignal(first, { ownedWrite: true });
        set = setP;
        return <Words text={p().text} live={p().live} thread={p().thread} messageable={p().messageable} class={first.class} hubImages={first.hubImages} project={p().project} wiki={first.wiki} stillImages={first.stillImages} web={p().web} noteTo={p().noteTo} />;
      }, el);
      return {
        set: (next: Partial<typeof first>) => {
          cur = { ...cur, ...next };
          set?.(cur);
        },
        stop,
      };
    },
    setAttachmentReader,
    /** Every wiki picture read from now on, as `[wiki, asset]` in `__wikiAsked`, then read from the hub as ever. */
    watchWikiAssets() {
      const asked: Array<[string, string]> = [];
      (globalThis as { __wikiAsked?: unknown }).__wikiAsked = asked;
      setWikiAssetReader((wiki, asset) => {
        asked.push([wiki, asset]);
        return hubWikiReader(wiki, asset);
      });
      return true;
    },
    resetImageCache,
    imageCacheState,
    resetWordsCache,
    wordsCacheState,
  };
}
