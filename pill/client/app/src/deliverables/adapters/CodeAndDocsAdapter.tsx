// Code, Markdown, diffs and HTML (`kind: "code" | "markdown" | "diff" | "html"`), of any size. Each text is read whole up
// to `TEXT_MOST` (4 MiB); past `HIGHLIGHT_MOST` (2 MiB) it is shown plain, never highlighted whole on the main thread. A
// larger one is shown plain a window at a time (`longText.ts`: 256 KiB, cut after its last whole line), with Load more, to
// its very end, and Download full file in a bar under it. A Markdown document past `PREVIEW_MOST` (1 MiB) opens on its
// Source, its Preview a press away whatever its size: read whole with its progress said, and past `HIGHLIGHT_MOST` drawn a
// part at a time (`splitLong`), so a book of one never holds the page. An HTML page opens on its Preview, read whole of any size with
// its progress said (`Streaming`); its Source is shown a window at a time only when asked for, never in place of the page.
// A read the reader cancels leaves the file's kind and size, with Load. A card reads no more than its first window.
//
// - Code: highlighted by `@pierre/highlights` through Pierre's `@pierre/diffs` file view (the app's own `md/pierre`
//   loader and Ink/Paper themes), line numbers, and a click or shift-click line range as a `code` selector (1-based,
//   inclusive). Notes show as annotations under their last line; choosing one marks it in place, without drawing the
//   file again.
// - Markdown: drawn by the app's own Markdown renderer (`md/Words`, no raw HTML), its ```` ```mermaid ```` blocks drawn
//   by the app's diagram frame (`wiki/Mermaid`: `securityLevel: "stricter"`, in a sandboxed frame, shown back as an
//   `<img>`, never markup). Headings are its outline. Chosen words are a `text` selector: its UTF-16 offsets (spanning
//   exactly the chosen text) only when the source holds the words once, or as many times as the page shows them (then
//   the same copy); otherwise the quote alone, with the words around it as the reader saw them.
// - Diff: a `.diff`/`.patch` drawn file by file by `@pierre/diffs`, unified or split, a line range per file as a `code`
//   selector; a note sits on the side its line is on.
// - HTML: a web page, run in the app's interactive view (`viz/HtmlView`): its script runs in the view's own sandboxed
//   frame (`allow-scripts` alone: an opaque origin with no way to the app, its storage, its cookies or the hub; nothing
//   fetched or loaded, no form sent, no window opened, and closed if it leaves for another page; what is left open in
//   some browsers, `safety.ts` says). No frame is drawn here. A page of the hub's own record
//   (`page:<id>`) was written for that view and is handed over as it is; any other file was written for a browser, so it
//   is handed over with what a browser would have given it (`safety.ts` `previewDoc`) and opens in Light, as a browser
//   opens it. Source shows the markup as code. Its tools are the surface's own (`PageTools`, through `ChromeTools`): in
//   its bar, the row under a narrow bar or a phone's bottom bar, never a second bar over the page.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { DeliverableAdapter, DeliverableAdapterProps, SelectorOf } from "./types";
import { capabilitiesFor, handles } from "./routing";
import { compareTarget, findIn, markChange } from "../compareMark";
import { deliverableExt } from "../office/officeFormats";
import { HIGHLIGHT_MOST, PREVIEW_MOST, TEXT_MOST, linksScripts, previewDoc } from "./safety";
import { AddressGone, TEXT_WINDOW, firstWindow, moreToShow, nextWindow, rangeReadOf, whyNot, whyNotMore, withFreshAddress } from "./longText";
import type { RangeRead, TextView } from "./longText";
import { isTicketAddress, readRanOut } from "./remint";
import { useDeliverableHost } from "../hostContext";
import { HTML_ZOOM_LEAST, HTML_ZOOM_MOST, htmlZoomKey, htmlZoomOf, htmlZoomStep } from "./htmlZoom";
import { attachPinch, pinchWheelFactor, type Pinch } from "../pinch";
import { codeSelector, emitIfValid, snippetHash, textSelector } from "./selectors";
import { PART_CHARS, diffSide, linesOf, markdownOutline, previewParts, renderedOccurrence } from "./docs";
import type { HunkRange } from "./docs";
import { DROPPED, FileTile, Notice, Streaming, Tool, fetchBounded, notesOfKind, sizeWords, textOf, useBytesAgain, useViewerSaveState } from "./shared";
import type { Bytes } from "./shared";
import { throttled } from "../../files/progress";
import type { StreamProgress } from "../../files/progress";
import { ChromeTools, IconTool, ToolGroup, ToolSep } from "../ChromeTools";
import { isOwnSaved, takeNext, useEditSave } from "./editSave";
import { EditNotices, SaveTools } from "./editChrome";
import { TextHistory, isUtf8, keepLineEnds, lfOnly, textLayoutOf, utf8Bytes } from "./textEdit";
import type { TextLayout } from "./textEdit";
import { TextEditor } from "./TextEditor";
import type { TextEditorApi } from "./TextEditor";
import { codeOptions, diffs, followMode, noShadowRing, themeType } from "../../md/pierre";
import { Words } from "../../md/Words";
import { MermaidBlock } from "../../wiki/Mermaid";
import { HtmlView as InteractiveHtmlView, HtmlViewTracks, ViewTrack, type HtmlViewApi, type HtmlViewHost, type HtmlViewStatus, type TrackChoice } from "../../viz/HtmlView";
import { pageViewId } from "../../asks/pageKind";
import { viewIdOf } from "../../files/fileLinks";
import { surfaceReparentRev } from "../surfaceMoves";
import { uniqueImageLabels } from "../imageNoteLabel";
import { pressOf, textNotesOn, useTextMarks } from "../textMarks";
import { lessMotion } from "../../appearance/motion";
import { paletteKey } from "../../appearance/active";
import { prefsInForce } from "../../appearance/store";
import { bodyLang } from "../../viz/bodyLang";
import "../../i18n/catalogs/en/deliverables";
import { t as tr } from "../../i18n/t";

/** A text too large to read whole, as shown so far: none yet while its first window is read; a read that failed says why. */
type Long = { view: TextView | null; busy: boolean; error: string | null };
type TextState = ReturnType<typeof useText>;
/** A text past `TEXT_MOST` read whole after all, for its Preview (`loadWhole`): null until then; `stopped`: cancelled. */
type Whole = { s: "wait" } | { s: "ok"; text: string } | { s: "stopped" } | { s: "no" };

/**
 * A file's text, read whole once per address (bounded), with the notice to show when it can't be; past `most`, read a
 * window at a time instead (`long`, `more`). A read in flight is cancelled when the file changes or the adapter leaves,
 * and what it read then is dropped, never shown in another file. `loadWhole` reads one past `most` whole after all. A window whose address ran out is read again from a
 * fresh one the host makes (`remintFileUrl`): that address is the same file, so nothing shown is read again.
 */
function useText(props: DeliverableAdapterProps, most = TEXT_MOST, seed: Uint8Array | null = null) {
  const host = useDeliverableHost();
  /** The addresses this file's own re-mints gave: the same bytes, so the text shown stays. */
  const adopted = new Set<string>();
  let adopting = false;
  const [address, setAddress] = createSignal(untrack(() => props.fileUrl), { ownedWrite: true });
  createEffect(
    () => props.fileUrl,
    (u) => {
      // The revision a save here made, taken in place by the surface: the editor holds its bytes, nothing is read again
      // (no flash of Opening, the caret, scroll and undo stay).
      if (isOwnSaved(untrack(() => props.deliverable.id), untrack(() => props.revision))) return;
      if (!adopting && !adopted.has(u)) setAddress(u);
    },
    { defer: true },
  );
  // Bytes a save here just made this revision of (`seed`): opened as they are, never read again.
  const { bytes: fetched, progress, cancel, dropped, retry: reread } = useBytesAgain(() => (seed ? "" : address()), most);
  const bytes = (): Bytes => (seed ? { s: "ok", bytes: seed } : fetched());
  const text = createMemo(() => {
    const b = bytes();
    return b.s === "ok" ? textOf(b.bytes) : null;
  });
  const failure = (): string | null => {
    const b = bytes();
    if (b.s === "no") return b.why;
    return null;
  };

  const [long, setLong] = createSignal<Long | null>(null, { ownedWrite: true });
  let ctl: AbortController | undefined;
  onCleanup(() => ctl?.abort());
  const [whole, setWhole] = createSignal<Whole | null>(null, { ownedWrite: true });
  /** How far the read of it whole has got. */
  const [wholeAt, setWholeAt] = createSignal<StreamProgress | null>(null, { ownedWrite: true });
  let wholeCtl: AbortController | undefined;
  onCleanup(() => wholeCtl?.abort());
  const remint = async (): Promise<string | null> => {
    adopting = true;
    try {
      const u = await host!.remintFileUrl!();
      if (u) adopted.add(u);
      return u;
    } finally {
      adopting = false;
    }
  };
  /** Reads with `fn` from the newest address given, and once more from a fresh one when that one ran out. */
  const readAt = <T,>(fn: (url: string) => Promise<T>): Promise<T> => {
    const url = untrack(() => props.fileUrl);
    const fresh = host?.remintFileUrl && isTicketAddress(url) ? remint : undefined;
    return withFreshAddress(url, fresh, fn);
  };
  const read = <T,>(fn: (r: RangeRead) => Promise<T>, signal: AbortSignal): Promise<T> => readAt((u) => fn(rangeReadOf(u, signal)));
  const start = () => {
    ctl?.abort();
    const mine = new AbortController();
    ctl = mine;
    setLong({ view: null, busy: true, error: null });
    read(firstWindow, mine.signal).then(
      (view) => {
        if (ctl === mine && !mine.signal.aborted) setLong({ view, busy: false, error: null });
      },
      (e: unknown) => {
        if (ctl === mine && !mine.signal.aborted) setLong({ view: null, busy: false, error: whyNot(e) });
      },
    );
  };
  createEffect(bytes, (b) => {
    wholeCtl?.abort();
    wholeCtl = undefined;
    setWhole(null);
    if (b.s === "big") {
      start();
      return;
    }
    ctl?.abort();
    ctl = undefined;
    setLong(null);
  });
  /**
   * The next window added on: true once it is on screen; false when there was none to read, or it failed (said in
   * `long`). `landing` runs just before a window read is added on, so the place is taken as the reader left it then.
   */
  const more = async (landing?: () => void): Promise<boolean> => {
    const cur = untrack(long);
    const mine = ctl;
    if (!cur?.view || cur.busy || !mine || !moreToShow(cur.view)) return false;
    const from = cur.view;
    setLong({ view: from, busy: true, error: null });
    try {
      const view = await read((r) => nextWindow(from, r), mine.signal);
      if (ctl !== mine || mine.signal.aborted) return false;
      landing?.();
      setLong({ view, busy: false, error: null });
      return view.loaded > from.loaded;
    } catch (e) {
      if (ctl === mine && !mine.signal.aborted) setLong({ view: from, busy: false, error: whyNotMore(e) });
      return false;
    }
  };
  /** Reads a text past `most` whole, of any size, once: asked again only after it failed or was cancelled. */
  const loadWhole = () => {
    if (wholeCtl) return;
    const mine = new AbortController();
    wholeCtl = mine;
    setWhole({ s: "wait" });
    setWholeAt(null);
    const said = throttled((p) => wholeCtl === mine && void setWholeAt(p));
    readAt(async (u) => {
      const b = await fetchBounded(u, Infinity, mine.signal, said);
      if (b.s === "no" && b.status !== undefined && readRanOut(b.status)) throw new AddressGone(b.status);
      if (b.s !== "ok") throw new Error("Not read");
      return textOf(b.bytes);
    }).then(
      (text) => {
        said.stop();
        if (wholeCtl === mine) setWhole({ s: "ok", text });
      },
      () => {
        said.stop();
        if (wholeCtl !== mine) return;
        wholeCtl = undefined;
        setWhole({ s: "no" });
      },
    );
  };
  /** Cancel: the read let go, and nothing of it kept; `loadWhole` starts it over. */
  const cancelWhole = () => {
    if (untrack(whole)?.s !== "wait") return;
    wholeCtl?.abort();
    wholeCtl = undefined;
    setWhole({ s: "stopped" });
  };
  /** How large a text past `most` is; null for one read whole, or not read yet. */
  const size = (): number | null => {
    const b = bytes();
    return b.s === "big" ? b.size : null;
  };
  /** Whether the text read whole is UTF-8 (only then edited and written back) and began with a byte-order mark. */
  const form = createMemo(() => {
    const b = bytes();
    return b.s === "ok" ? { utf8: isUtf8(b.bytes), bom: b.bytes[0] === 0xef && b.bytes[1] === 0xbb && b.bytes[2] === 0xbf } : null;
  });
  return { text, form, failure, waiting: () => bytes().s === "wait", stopped: () => fetched().s === "stopped", stoppedSize: () => (fetched() as { size?: number | null }).size ?? null, progress, cancel, long, more, retry: start, dropped, reread, size, whole, wholeAt, loadWhole, cancelWhole };
}

/**
 * Where a text editor was as a save made a new revision, and its undo and the text saved: the next mount of the file
 * opens there, and Undo still reaches past the save.
 */
type TextResume = {
  editing: boolean;
  place: ReturnType<TextEditorApi["place"]> | null;
  history: TextHistory;
  saved: string;
  /** `saved` as the file holds it: its own line ends (no byte-order mark). */
  savedRaw: string;
  now: string | null;
  layout: Pick<TextLayout, "bom" | "eol">;
};

/** What a save here handed this mount (`takeNext`): the bytes it saved and where the editor was. */
function useNext(props: DeliverableAdapterProps) {
  const host = useDeliverableHost();
  // Only a mount that may edit takes it (never a card's glimpse, Compare, or a read-only view).
  const edits = untrack(() => !props.readOnly && !!host?.saveSink && props.placement !== "inline" && props.placement !== "compare");
  return takeNext<TextResume>(untrack(() => props.deliverable.id), untrack(() => props.revision), edits);
}

/** How long the drawn text (Preview, the outline) waits after typing before it follows the editor. */
const DRAWN_WAIT_MS = 150;

/**
 * Edit for a text read whole (Markdown, code, plain text): the editor's text, its undo, whether it is saved, and the
 * save itself (`useEditSave`). Editable only where the file may be written here (`saveSink`, not read-only, not a card
 * or Compare) and is UTF-8. Its line ends and byte-order mark are written back as the file had them.
 */
function useTextEdit(props: DeliverableAdapterProps, t: TextState, resume: TextResume | null) {
  const host = useDeliverableHost();
  const history = resume?.history ?? new TextHistory();
  /** The text as read (`\n` line ends), then as last saved; the editor's now. Plain: read right after an edit. */
  let saved: string | null = resume?.saved ?? null;
  /** `saved` with the file's own line ends: each one an edit did not touch is written back as it was. */
  let savedRaw: string | null = resume?.savedRaw ?? null;
  let now: string | null = resume?.now ?? null;
  let layout: Pick<TextLayout, "bom" | "eol"> = resume?.layout ?? { bom: false, eol: "\n" };
  /** Edit (the editor), or the file drawn (Preview, View); a save's next mount reopens as it was. */
  const [editOn, setEditOn] = createSignal(!!resume?.editing, { ownedWrite: true });
  /** The editor's text as drawn (Preview, highlighting, the outline): null while nothing is edited. */
  const [drawn, setDrawn] = createSignal<string | null>(now, { ownedWrite: true });
  const [hist, setHist] = createSignal({ undo: history.canUndo, redo: history.canRedo }, { ownedWrite: true });
  /** Bumped when every edit is dropped: the editor opens afresh on the text as read. */
  const [gen, setGen] = createSignal(1, { ownedWrite: true });
  let api: TextEditorApi | null = null;
  let drawTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(drawTimer));

  // The text as read, once: a fresh address for the same revision reads the same bytes, and edits stay.
  createEffect(
    () => [t.text(), t.form()] as const,
    ([text, form]) => {
      if (text === null || !form || saved !== null) return;
      saved = lfOnly(text);
      savedRaw = text;
      layout = { bom: form.bom, eol: textLayoutOf(text).eol };
    },
  );
  const editable = () =>
    t.text() !== null && !!t.form()?.utf8 && !props.readOnly && !!host?.saveSink && props.placement !== "inline" && props.placement !== "compare";
  const dirty = () => now !== null && saved !== null && now !== saved;
  const flushDrawn = () => {
    clearTimeout(drawTimer);
    setDrawn(now);
  };
  const edit = useEditSave({
    props,
    host,
    editable,
    dirty,
    pending: () => (dirty() ? 1 : 0),
    snapshot: () => {
      const text = now ?? saved ?? "";
      // Only the line ends in what was edited are written as the file's first one; a file that mixes them keeps the rest.
      const raw = keepLineEnds(savedRaw ?? "", text, layout.eol);
      return {
        bytes: utf8Bytes(layout.bom ? `\ufeff${raw}` : raw),
        saved: () => {
          saved = text;
          savedRaw = raw;
        },
      };
    },
    busy: () => api?.composing() ?? false,
    resume: (): TextResume => ({ editing: untrack(editOn), place: untrack(editOn) && api ? api.place() : null, history, saved: saved ?? "", savedRaw: savedRaw ?? "", now, layout }),
    revert: () => {
      now = null;
      history.clear();
      setHist({ undo: false, redo: false });
      flushDrawn();
      setGen((g) => g + 1);
    },
  });
  return {
    editable,
    /** The text to draw: the editor's, else the file's. */
    text: () => drawn() ?? t.text(),
    /** The text the editor opens on. */
    start: () => now ?? (saved !== null ? saved : lfOnly(t.text() ?? "")),
    history,
    hist,
    gen,
    edit,
    dirty: () => {
      hist();
      return dirty();
    },
    flushDrawn,
    api: () => api,
    bind: (a: TextEditorApi) => void (api = a),
    onChange: (text: string) => {
      now = text;
      clearTimeout(drawTimer);
      drawTimer = setTimeout(() => setDrawn(now), DRAWN_WAIT_MS);
      edit.changed();
    },
    onHistory: (undo: boolean, redo: boolean) => setHist({ undo, redo }),
    editOn,
    setEditOn,
    /** Where the editor opens first (a save's next mount), once. */
    at: resume?.place ?? null,
  };
}
type TextEdit = ReturnType<typeof useTextEdit>;

/**
 * The bar's tools for a text that edits: the two modes (Preview or View, and Edit), then Undo, Redo and Save while
 * editing (or while edits wait), as Pill Office has them.
 */
function EditTools(props: { e: TextEdit; label: string; viewWord: string; editing: boolean; onMode: (m: "view" | "edit") => void }): JSX.Element {
  const e = () => props.e;
  return (
    <ChromeTools label={props.label}>
      <ToolGroup label={tr("deliverables.doc.mode")}>
        <IconTool icon="i-eye" label={props.viewWord} pressed={!props.editing} onClick={() => props.onMode("view")} />
        <IconTool icon="i-edit" label={tr("deliverables.edit")} pressed={props.editing} disabled={e().edit.conflict()} onClick={() => props.onMode("edit")} />
      </ToolGroup>
      <Show when={(props.editing || e().dirty()) && !e().edit.conflict()}>
        <ToolSep />
        <SaveTools canUndo={props.editing && e().hist().undo} canRedo={props.editing && e().hist().redo} onUndo={() => e().api()?.undo()} onRedo={() => e().api()?.redo()} />
      </Show>
    </ChromeTools>
  );
}

/** The editor for a text that edits, opened afresh when every edit is dropped; where a save left it, if it did. */
function TextEditPane(props: { e: TextEdit; label: string; code: boolean; onEscape: () => void }): JSX.Element {
  const at = props.e.at;
  return (
    <Show when={props.e.gen()} keyed>
      {(g) => (
        <TextEditor
          initial={props.e.start()}
          label={props.label}
          code={props.code}
          history={props.e.history}
          onChange={props.e.onChange}
          onHistory={props.e.onHistory}
          onEscape={props.onEscape}
          api={props.e.bind}
          at={g === 1 ? at : null}
          // Never on a conflict: it comes as the person types, and a field turned read only drops every key after it
          // without a word. What is typed on is kept with the rest (Download my version, Discard edits), never sent.
          readOnly={!props.e.editable()}
        />
      )}
    </Show>
  );
}

/**
 * How the whole file is saved: the host's own Download (a fresh address that says "attachment", or the bytes held
 * here), the same one its More menu offers. Null where the host has none (the other side of Compare: an older revision
 * the host's Download would not save; a surface with no Download) or where its bar shows Download just above
 * (`downloadInBar`), and Download full file is not offered.
 */
function wholeSaver(host: ReturnType<typeof useDeliverableHost>): (() => void) | null {
  const save = host?.download;
  return save && !host?.downloadInBar?.() ? () => void save() : null;
}

/** How far (px) a text's box may move while a window is read without the reader having moved it (a busy bar's words). */
const SCROLL_NUDGE = 2;
/** The keys that scroll a text's box: a reader pressing one while a window is read has moved on. */
const SCROLL_KEYS = new Set(["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End", " "]);

/** The nearest box around `el` that scrolls up and down (itself first). */
function scrollerOf(el: HTMLElement | undefined): HTMLElement | null {
  for (let at: HTMLElement | null = el ?? null; at; at = at.parentElement) {
    const o = getComputedStyle(at).overflowY;
    if ((o === "auto" || o === "scroll") && at.scrollHeight > at.clientHeight) return at;
  }
  return null;
}

/**
 * A text's windows as drawn, a block each: one added on lays out itself alone, never all that is read above it, so a log
 * read far on stays as quick as its first window. A window that does not end its line (a minified file) goes on in the
 * same block. The same blocks come back for what was drawn already.
 */
function useWindows(text: () => string): () => readonly string[] {
  let seen = "";
  let blocks: string[] = [];
  return createMemo(() => {
    const now = text();
    if (now === seen) return blocks;
    if (seen && now.length > seen.length && now.startsWith(seen)) {
      const added = now.slice(seen.length);
      const last = blocks[blocks.length - 1]!;
      blocks = last.endsWith("\n") ? [...blocks, added] : [...blocks.slice(0, -1), last + added];
    } else blocks = [now];
    seen = now;
    return blocks;
  });
}

/**
 * A text too large to read whole, shown plain a window at a time: the part read so far, and a bar under it with how
 * much that is, Load more (the next window) and Download full file. The bar is outside the text's own scroll, so a
 * window added on lands below what is read and the place, and the button pressed, stay where they were; once there is
 * no more to load here, the focus goes on to Download. A first window that failed says why, with Try again, except in a
 * thread's card (`inline`): its crop is inert and a tap opens the file, so a button there could never be pressed.
 */
function LongText(props: { t: TextState; label: string; opening: string; title: string; download: (() => void) | null; downloading: boolean; inline: boolean }): JSX.Element {
  let pre: HTMLPreElement | undefined;
  let moreButton: HTMLButtonElement | undefined;
  let downloadButton: HTMLButtonElement | undefined;
  const long = () => props.t.long();
  const onMore = async () => {
    if (long()?.busy) return;
    const box = scrollerOf(pre);
    const pressed = box?.scrollTop ?? 0;
    const pressedClientH = box?.clientHeight ?? 0;
    const focused = typeof document !== "undefined" && document.activeElement === moreButton;
    /** Where the reader was as the window landed (taken just before it is added on), and how tall the box was then. */
    let landed: number | null = null;
    let landedClientH = pressedClientH;
    /** The reader scrolled (a wheel, a finger, a press in the text, a scroll key) while the window was read. */
    let userMoved = false;
    const moved = () => void (userMoved = true);
    const movedByKey = (e: KeyboardEvent) => void (SCROLL_KEYS.has(e.key) && (userMoved = true));
    const intents = [
      ["wheel", moved],
      ["touchmove", moved],
      ["pointerdown", moved],
      ["keydown", movedByKey],
    ] as const;
    for (const [type, on] of intents) box?.addEventListener(type, on as EventListener, { passive: true });
    let grew = false;
    try {
      grew = await props.t.more(() => {
        landed = box ? box.scrollTop : null;
        landedClientH = box?.clientHeight ?? pressedClientH;
      });
    } finally {
      for (const [type, on] of intents) box?.removeEventListener(type, on as EventListener);
    }
    // Whatever the read came to (a window added, none left, a failure): a window added keeps the place, and a focus
    // whose button went (nothing more to load here) is handed on, to Download where there is one, else to the text,
    // without scrolling to it. The place is where Load more was pressed, unless the reader read on while the window was
    // read: they scrolled it themselves (`userMoved`), or it moved further than the bar's own words changing can nudge
    // it (`SCROLL_NUDGE`, plus however much taller the box grew as "Loading more…" took fewer lines than the readout,
    // which pulls a box scrolled to its very end up by that much). Then the place is left to them, never written at
    // all, so a reader mid-fling is neither snapped back to the press nor to where the window landed a frame ago (R1-M1).
    requestAnimationFrame(() => {
      if (grew && box && landed !== null && !userMoved && Math.abs(landed - pressed) <= SCROLL_NUDGE + Math.max(0, landedClientH - pressedClientH) && box.scrollTop !== pressed) box.scrollTop = pressed;
      if (!focused || (moreButton && moreButton.isConnected)) return;
      if (downloadButton?.isConnected) downloadButton.focus({ preventScroll: true });
      else pre?.focus({ preventScroll: true });
    });
  };
  /** How much of it is on screen, of how much: `256 KB / 13 MB`, or its size alone once all of it is. */
  const readout = (v: TextView): string => (moreToShow(v) ? `${sizeWords(v.loaded)} / ${sizeWords(v.size)}` : sizeWords(v.size));
  const windows = useWindows(() => long()?.view?.text ?? "");
  return (
    <Show
      when={long()?.view}
      fallback={
        <Show when={long()?.error} fallback={<p class="dla-wait">{props.opening}</p>}>
          {(why) => <Notice title={props.title} detail={why()} action={props.inline ? undefined : { label: tr("deliverables.tryAgain"), run: () => props.t.retry() }} />}
        </Show>
      }
    >
      {(v) => (
        <div class="dla-long">
          <div class="dla-long-scroll" data-scroll-x={plainWraps() === undefined ? "" : undefined}>
            <pre class="out dla-plain" data-wrap={plainWraps()} tabindex="0" role="group" aria-label={props.label} ref={(el) => (pre = el)}>
              <For each={windows()} keyed={false}>
                {(w) => <span class="dla-window">{w()}</span>}
              </For>
            </pre>
          </div>
          <div class="dla-more" role="group" aria-label={tr("deliverables.doc.moreOfThisFile")} aria-busy={long()?.busy ? "true" : undefined}>
            <span class="dla-readout dla-facts dla-more-t" role="status">
              <span>
                <bdi dir="ltr">{readout(v())}</bdi>
              </span>
              <span>{tr("deliverables.doc.plainText")}</span>
            </span>
            <Show when={long()?.error}>{(why) => <span class="dla-more-err" role="alert">{why()}</span>}</Show>
            <span class="dla-more-acts">
              <Show when={moreToShow(v())}>
                <button type="button" class="dla-tool dla-more-b" data-more="" ref={(el) => (moreButton = el)} aria-disabled={long()?.busy ? "true" : undefined} onClick={() => void onMore()}>
                  {tr("deliverables.doc.loadMore", { size: sizeWords(TEXT_WINDOW) })}
                </button>
              </Show>
              <Show when={!!props.download}>
                <button type="button" class="dla-tool dla-more-b" data-download="" ref={(el) => (downloadButton = el)} aria-disabled={props.downloading ? "true" : undefined} onClick={() => props.download?.()}>
                  {tr("deliverables.load.downloadFull")}
                </button>
              </Show>
            </span>
          </div>
        </div>
      )}
    </Show>
  );
}

/** What a file is, in a word: its extension, else its type (`HTML`, `MD`, `text/plain`). */
const kindWord = (adapter: DeliverableAdapterProps): string => deliverableExt(adapter.deliverable).toUpperCase() || adapter.deliverable.media_type;

/** What shows while a text is not read whole: it windowed (`LongText`), the wait, or the notice saying why not. */
function Unread(props: { t: TextState; adapter: DeliverableAdapterProps; opening: string; title: string; tools?: JSX.Element }): JSX.Element {
  const host = useDeliverableHost();
  /** In a card the crop is inert and a tap opens the file: no button it could never press. */
  const inline = () => props.adapter.placement === "inline";
  return (
    <Show
      when={props.t.long()}
      fallback={
        <Show when={!props.t.waiting()} fallback={<Streaming name={props.adapter.deliverable.name} progress={props.t.progress()} onCancel={props.t.cancel} opening={props.opening} inline={inline()} />}>
          <Show when={!props.t.stopped()} fallback={<FileTile kind={kindWord(props.adapter)} size={props.t.stoppedSize()} inline={inline()} action={{ label: tr("deliverables.open.loadFile"), run: () => props.t.reread() }} />}>
          <Show when={props.t.dropped()} fallback={<Notice title={props.title} detail={props.t.failure() ?? undefined} />}>
            <Notice title={DROPPED.title} detail={DROPPED.detail} action={inline() ? undefined : { label: tr("deliverables.tryAgain"), run: () => props.t.reread() }} />
          </Show>
          </Show>
        </Show>
      }
    >
      {props.tools}
      <LongText t={props.t} label={props.adapter.deliverable.name} opening={props.opening} title={props.title} download={wholeSaver(host)} downloading={!!host?.downloading?.()} inline={props.adapter.placement === "inline"} />
    </Show>
  );
}

/**
 * Preview or Source, for a document past `PREVIEW_MOST` of any size, and how large it is: null where what stands under it
 * says so already (its bar as it is read, its Source's own).
 */
function DocTools(props: { label: string; preview: boolean; size: number | null; onPick: (m: "preview" | "source") => void }): JSX.Element {
  return (
    <div class="dla-tools" role="toolbar" aria-label={props.label}>
      <span class="dla-seg">
        <Tool label={tr("deliverables.deploy.preview")} pressed={props.preview} onClick={() => props.onPick("preview")} />
        <Tool label={tr("deliverables.doc.source")} pressed={!props.preview} onClick={() => props.onPick("source")} />
      </span>
      <Show when={props.size}>
        {(n) => (
          <span class="dla-readout">
            <bdi dir="ltr">{sizeWords(n())}</bdi>
          </span>
        )}
      </Show>
    </div>
  );
}

/** How many bytes a text is, as UTF-8. */
const byteLength = (text: string): number => new Blob([text]).size;

/** Whether a text shown plain wraps its long lines: as code does, where the member chose it (Settings, Appearance). */
const plainWraps = (): "" | undefined => (prefsInForce().code_wrap === true ? "" : undefined);

/** Whether a text is small enough to highlight whole. */
const highlightable = (text: string): boolean => text.length <= HIGHLIGHT_MOST;

/** Text past what is highlighted: shown as it is, its size and that it is plain said (`facts: false` where a tool row stands over it). */
function PlainText(props: { text: string; label: string; facts?: boolean }): JSX.Element {
  return (
    <>
      <Show when={props.facts !== false}>
        <p class="dla-hint dla-facts">
          <span>
            <bdi dir="ltr">{sizeWords(byteLength(props.text))}</bdi>
          </span>
          <span>{tr("deliverables.doc.plainText")}</span>
        </p>
      </Show>
      <pre class="out dla-plain" lang={bodyLang(props.text)} data-wrap={plainWraps()} tabindex="0" role="group" aria-label={props.label}>
        {props.text}
      </pre>
    </>
  );
}

/** How far (px) a press of Left or Right scrolls a file's lines: a browser's own step. */
const SIDE_STEP = 40;

type Range = { start: number; end: number };
type PierreView = { cleanUp(): void; setThemeType(t: "dark" | "light"): void; setLineAnnotations(a: never[]): void; rerender(): void };
type LineNoteMark = { note: string; n: number; body: string; resolved: boolean };

/**
 * Notes drawn as annotations under their lines: each note's element kept by its id, so choosing a note marks it in
 * place (no new render, no new highlighting).
 */
function useNoteMarks(adapter: DeliverableAdapterProps) {
  const els = new Map<string, HTMLElement>();
  const make = (m: LineNoteMark): HTMLElement => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "dla-line-note";
    if (untrack(() => adapter.selectedNoteId) === m.note) b.dataset.selected = "";
    if (m.resolved) b.dataset.resolved = "";
    const n = document.createElement("span");
    n.className = "dla-pin-n";
    n.textContent = String(m.n);
    const t = document.createElement("span");
    t.className = "dla-line-note-t";
    t.textContent = m.body.length > 140 ? `${m.body.slice(0, 140)}…` : m.body;
    b.append(n, t);
    b.addEventListener("click", () => adapter.onNoteSelect(m.note));
    els.set(m.note, b);
    return b;
  };
  createEffect(
    () => adapter.selectedNoteId,
    (id) => {
      for (const [note, el] of els) el.toggleAttribute("data-selected", note === id);
    },
  );
  const render = (a: { metadata?: LineNoteMark }) => (a.metadata ? make(a.metadata) : document.createElement("span"));
  return { render, clear: () => els.clear() };
}

// ------------------------------------------------------------------ code

function CodeFile(props: { name: string; text: string; path: string; adapter: DeliverableAdapterProps }): JSX.Element {
  let host: HTMLDivElement | undefined;
  let view: PierreView | undefined;
  /** The notes the view was last drawn with. */
  let drawnMarks: unknown;
  const [drawn, setDrawn] = createSignal(false, { ownedWrite: true });
  const [picked, setPicked] = createSignal<Range | null>(null, { ownedWrite: true });
  const noteEls = useNoteMarks(props.adapter);
  diffs.load();
  followMode(() => view);
  onCleanup(() => {
    view?.cleanUp();
    view = undefined;
  });
  const lineCount = createMemo(() => props.text.split("\n").length);
  // Which notes there are, and where: not which one is chosen (that is marked in place).
  const marks = createMemo(() =>
    notesOfKind(props.adapter.notes, "code")
      .filter((m) => !m.sel.path || m.sel.path === props.path)
      .map((m) => ({
        lineNumber: Math.min(lineCount(), Math.max(1, m.sel.end_line)),
        metadata: { note: m.note.id, n: m.n, body: m.note.body, resolved: m.note.status === "resolved" } as LineNoteMark,
      })),
  );
  const emit = (r: Range) => {
    const lo = Math.min(r.start, r.end);
    const hi = Math.max(r.start, r.end);
    setPicked({ start: lo, end: hi });
    emitIfValid(codeSelector(lo, hi, props.path, snippetHash(linesOf(props.text, lo, hi))), props.adapter.onSelectAnchor);
  };
  /**
   * The keys that scroll the lines sideways: they scroll inside the drawn view (its `[data-code]`, in its shadow root),
   * which never has the keyboard; up and down are this box's own, the browser's to do.
   */
  const sideways = (e: KeyboardEvent) => {
    const by = e.key === "ArrowRight" ? SIDE_STEP : e.key === "ArrowLeft" ? -SIDE_STEP : 0;
    if (!by || !host || e.target !== host || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    const lines = findIn(host, "[data-code]").find((el) => el.scrollWidth > el.clientWidth);
    if (!lines) return;
    e.preventDefault();
    lines.scrollBy({ left: by });
  };
  /** Sets the drawn view's `overflow` in place (`#22245` n5); none until a view is drawn. */
  let setOverflow: ((overflow: "wrap" | "scroll") => void) | undefined;
  /** With Notes open beside it, long lines wrap rather than run off under the rail (`#19158` V4); so they do wherever the
   *  member has long lines wrap (Settings, Appearance). */
  const overflowFor = (notesOpen: boolean) => (notesOpen || prefsInForce().code_wrap === true ? "wrap" : "scroll");
  // The file drawn (and highlighted) when it, its name or read-only change: never for a note, nor for Notes opening.
  createEffect(
    () => [diffs.get(), props.name, props.text, props.adapter.readOnly, paletteKey()] as const,
    ([d, name, text, readOnly]) => {
      if (!d || !host) return;
      view?.cleanUp();
      noteEls.clear();
      setDrawn(false);
      const f = new d.File<LineNoteMark>({
        ...codeOptions(),
        themeType: themeType(),
        disableFileHeader: true,
        overflow: untrack(() => overflowFor(!!props.adapter.notesOpen)),
        onPostRender: (node: HTMLElement, _v: unknown, phase: string) => {
          if (phase === "unmount") return;
          noShadowRing(node);
          setDrawn(true);
        },
        renderAnnotation: noteEls.render,
        ...(readOnly
          ? {}
          : {
              enableLineSelection: true,
              onLineSelectionEnd: (r: { start: number; end: number } | null) => r && emit(r),
            }),
      });
      view = f as unknown as PierreView;
      setOverflow = (overflow) => {
        if ((f.options.overflow ?? "scroll") === overflow) return;
        f.setOptions({ ...f.options, overflow });
        f.rerender();
      };
      f.render({ file: { name, contents: text }, containerWrapper: host, lineAnnotations: (drawnMarks = untrack(marks)) });
    },
  );
  // Notes opened or closed (`#22245` n5): the same view wraps or scrolls in place. Its highlighting is kept (the
  // renderer's cache never keys on `overflow`), and so are its element and the lines picked: no plain-text flash, no
  // jump to the top.
  createEffect(
    () => overflowFor(!!props.adapter.notesOpen),
    (overflow) => setOverflow?.(overflow),
    { defer: true },
  );
  // Compare's stepper on the main side (R8): the changed lines brought into view and marked, once the file is drawn
  // (its lines are in the diff view's shadow root: `markChange` teaches the mark's look there).
  // Keyed on the lines as words: a re-read handing the same change never moves the view back to it (P2-3); outside
  // Compare the marks are let go of (P2-2).
  createEffect(
    () => {
      if (!drawn()) return undefined;
      const target = compareTarget(props.adapter);
      return target?.kind === "code" && (!target.path || target.path === props.path) ? `${target.start_line}:${target.end_line}` : null;
    },
    (key) => {
      if (key === undefined) return;
      queueMicrotask(() => {
        if (!host) return;
        let els: Element[] = [];
        if (key) {
          const [from, to] = key.split(":").map(Number) as [number, number];
          const lo = Math.max(1, Math.min(from, to));
          const hi = Math.min(lineCount(), Math.max(from, to), lo + 500);
          const wanted: string[] = [];
          for (let n = lo; n <= hi; n++) wanted.push(`[data-line="${n}"]`);
          els = findIn(host, wanted.join(","));
        }
        markChange(host, els);
      });
    },
  );
  // Notes added or taken off are drawn in place, without drawing the file again.
  createEffect(marks, (m) => {
    if (!view || m === drawnMarks) return;
    drawnMarks = m;
    noteEls.clear();
    view.setLineAnnotations(m as never[]);
    view.rerender();
  });
  return (
    <div class="dla-code">
      <Show when={picked()}>
        {(p) => <p class="dla-hint">{p().start === p().end ? tr("deliverables.doc.line", { n: String(p().start) }) : tr("deliverables.doc.lines", { from: String(p().start), to: String(p().end) })}</p>}
      </Show>
      {/* The box the file scrolls in, reached by the keyboard; never in a card, whose crop is inert. */}
      <div class="pz-d pz-c dla-code-host" data-scroll-x="" ref={(el) => (host = el)} role="group" aria-label={props.name} tabindex={props.adapter.placement === "inline" ? undefined : 0} onKeyDown={sideways}>
        <Show when={!diffs.get() || !drawn()}>
          <pre class="out fvt">{props.text}</pre>
        </Show>
      </div>
    </div>
  );
}

/** A code file: highlighted when it is small enough, else plain. */
function CodeOrPlain(props: { name: string; text: string; path: string; adapter: DeliverableAdapterProps }): JSX.Element {
  return (
    <Show when={highlightable(props.text)} fallback={<PlainText text={props.text} label={props.name} />}>
      <CodeFile name={props.name} text={props.text} path={props.path} adapter={props.adapter} />
    </Show>
  );
}

function CodeView(props: DeliverableAdapterProps): JSX.Element {
  // Its save word is the edit's own (`useEditSave`), never the viewer's: a viewer's "saved" said mid-save lets the
  // surface open another revision over the edits.
  const next = useNext(props);
  const t = useText(props, TEXT_MOST, next?.bytes ?? null);
  const e = useTextEdit(props, t, next?.resume ?? null);
  const path = () => (props.deliverable.source?.kind === "node" ? props.deliverable.source.path : props.deliverable.name);
  /** View (highlighted) or Edit. */
  const editing = () => e.editOn() && (e.editable() || e.dirty());
  const pick = (m: "view" | "edit") => {
    if (m === "view") e.flushDrawn();
    e.setEditOn(m === "edit");
    if (m === "edit") {
      flush();
      e.api()?.focus();
    }
  };
  return (
    <div class="dla dla-code-a" data-placement={props.placement} data-editing={editing() ? "" : undefined}>
      <Show when={t.text() !== null} fallback={<Unread t={t} adapter={props} opening={tr("deliverables.doc.openingTheFile")} title={tr("deliverables.doc.thisFileCantBeOpenedHere")} />}>
        <Show when={e.editable() || e.dirty()}>
          <EditTools e={e} label={tr("deliverables.edit")} viewWord={tr("deliverables.view")} editing={editing()} onMode={pick} />
        </Show>
        <EditNotices edit={e.edit} />
        <Show when={editing()} fallback={<CodeOrPlain name={props.deliverable.name} text={e.text()!} path={path()} adapter={props} />}>
          <TextEditPane e={e} label={props.deliverable.name} code={true} onEscape={() => pick("view")} />
        </Show>
      </Show>
    </div>
  );
}

// -------------------------------------------------------------- markdown

/** The text the reader saw before and after a choice (the part of `root` before its start, and after its end). */
function seenAround(root: HTMLElement, range: Range_): { before: string; after: string } {
  const pre = document.createRange();
  pre.selectNodeContents(root);
  pre.setEnd(range.startContainer, range.startOffset);
  const post = document.createRange();
  post.selectNodeContents(root);
  post.setStart(range.endContainer, range.endOffset);
  return { before: pre.toString(), after: post.toString() };
}
type Range_ = globalThis.Range;

/** A picture in the document named as a deliverable's note names it (`geometry`'s `label`), by its placeholder. */
function pictureNamed(root: HTMLElement, label: string): HTMLElement | null {
  for (const el of root.querySelectorAll<HTMLElement>(".limg-v[data-note-label]")) if (el.dataset.noteLabel === label) return el;
  return null;
}

/**
 * Each picture in the document given its own name, in the document's order across all its parts (a diagram splits
 * it): its name before (`data-note-base`), a repeat numbered (`Image`, `Image 2`), onto `data-note-label`, which the
 * picture opens with and a note picked in Notes finds it by. A picture still being read is counted where it stands.
 */
function numberPictures(root: HTMLElement): void {
  const els = [...root.querySelectorAll<HTMLElement>("[data-note-base]")];
  const labels = uniqueImageLabels(els.map((el) => el.dataset.noteBase ?? ""));
  els.forEach((el, i) => {
    if (el.dataset.noteLabel !== labels[i]) el.dataset.noteLabel = labels[i];
  });
}

/** What of a large document a card draws: its first part, ending with a line. */
function glimpseOf(text: string | null): string | null {
  if (text === null || text.length <= PART_CHARS) return text;
  return text.slice(0, text.lastIndexOf("\n", PART_CHARS) + 1 || PART_CHARS);
}

/** How many parts of a long document its Preview draws at first (`splitLong`): more than a screen's worth. */
const PARTS_AT_ONCE = 2;

/**
 * A file read whole for its Preview (`loadWhole`): how far it has got, with Cancel; cancelled or broken off, what it is
 * and how large, with its way back in.
 */
function WholeWait(props: { t: TextState; adapter: DeliverableAdapterProps; opening: string; load: string; onLoad?: () => void; onCancel: () => void }): JSX.Element {
  const inline = () => props.adapter.placement === "inline";
  const failed = () => props.t.whole()?.s === "no";
  return (
    <Show
      when={props.t.whole()?.s === "stopped" || failed()}
      fallback={<Streaming name={props.adapter.deliverable.name} progress={props.t.wholeAt()} onCancel={props.onCancel} opening={props.opening} inline={inline()} />}
    >
      <FileTile icon="i-code" kind={kindWord(props.adapter)} size={props.t.size()} said={failed() ? tr("deliverables.doc.thePreviewDidntLoad") : null} inline={inline()} action={{ label: failed() ? tr("deliverables.tryAgain") : props.load, run: () => (props.onLoad ?? props.t.loadWhole)() }} />
    </Show>
  );
}

function MarkdownView(props: DeliverableAdapterProps): JSX.Element {
  // Its save word is the edit's own (`useEditSave`), as the code view's.
  const next = useNext(props);
  // Its pictures take notes on the deliverable itself, where the surface lends them (`DeliverableHost.imageNotes`).
  const host = useDeliverableHost();
  const pictureNotes = () => host?.imageNotes ?? null;
  const t = useText(props, TEXT_MOST, next?.bytes ?? null);
  const e = useTextEdit(props, t, next?.resume ?? null);
  /** Edit, as the reader chose (or as a save's next mount reopens it); Preview otherwise. */
  const editing = () => e.editOn() && (e.editable() || e.dirty());
  const pickEdit = (m: "view" | "edit") => {
    if (m === "view") {
      e.flushDrawn();
      // Back to Preview, but a document past `PREVIEW_MOST` goes back to the view it had (Source, unless asked).
      if (!large()) setAsked("preview");
    }
    e.setEditOn(m === "edit");
    if (m === "edit") {
      flush();
      e.api()?.focus();
    }
  };
  // A memo: the record is read again every 15 s as a new object, and the parts memo must not draw the document again
  // (diagrams and all) for the same name.
  const ext = createMemo(() => deliverableExt(props.deliverable));
  /** Preview or Source, as the reader chose; unchosen, Preview, but Source for a document past `PREVIEW_MOST`. */
  const [asked, setAsked] = createSignal<"preview" | "source" | null>(null, { ownedWrite: true });
  /** Past what is read whole as text: its Source is a window at a time, its Preview its whole text, read once asked. */
  const huge = () => t.size() !== null;
  const large = () => huge() || (e.text()?.length ?? 0) > PREVIEW_MOST;
  const card = () => props.placement === "inline";
  /** The whole document, whichever way it was read; null while it is not. In a card, of a large one its first part. */
  const doc = () => {
    if (card() && large()) return glimpseOf(e.text() ?? t.long()?.view?.text ?? null);
    const w = t.whole();
    return e.text() ?? (w?.s === "ok" ? w.text : null);
  };
  const textNotes = createMemo(() => textNotesOn(props.notes, props.revision?.id));
  /**
   * Notes on its words: Preview, where they are anchored, even past `PREVIEW_MOST`. Memos, both: the notes are read
   * again every poll as new objects, and the document must not be drawn again (diagrams and all) for the same answer.
   */
  const annotated = createMemo(() => textNotes().length > 0);
  /**
   * Unchosen, the view the document opened on, decided once its text is read: the notes handed here are only those the
   * Notes filter shows, so choosing Open or Resolved (or a poll) never flips a document between Preview and Source.
   */
  let opened: "preview" | "source" | null = null;
  const mode = createMemo(() => {
    if (e.text() === null && !huge()) return "source";
    // A card's glimpse is its first window, drawn as its Preview is: never read whole.
    if (card()) return huge() && !t.long()?.view ? "source" : "preview";
    return asked() ?? (opened ??= large() && !annotated() ? "source" : "preview");
  });
  // Its Preview wanted: a document read a window at a time is read whole, once.
  createEffect(
    () => huge() && !card() && mode() === "preview" && t.whole() === null,
    (wanted) => {
      if (wanted) t.loadWhole();
    },
  );
  /** Preview or Source picked: a Preview whose read was cancelled is read again by the press that asks for it. */
  const pickView = (m: "preview" | "source") => {
    setAsked(m);
    if (m === "preview" && untrack(t.whole)?.s === "stopped") t.loadWhole();
  };
  /** Its words outside Edit. A memo, as what is drawn of them is: the same ones asked again never outline a long document, nor draw it from its start, again. */
  const words = createMemo(() => (editing() ? null : doc()));
  const drawnText = createMemo(() => (mode() === "preview" ? words() : null));
  const parts = createMemo(() => {
    const src = drawnText();
    if (src === null) return [];
    // A `.mmd` / `.mermaid` file is a diagram whole.
    if (ext() === "mmd" || ext() === "mermaid") return [{ t: "mermaid" as const, source: src, start: 0 }];
    return previewParts(src, src.length > HIGHLIGHT_MOST);
  });
  /** How many of a long document's parts are drawn: a few at once, then more a frame at a time, never all in one. */
  const [drawnTo, setDrawnTo] = createSignal(PARTS_AT_ONCE, { ownedWrite: true });
  createEffect(parts, (all) => {
    setDrawnTo(PARTS_AT_ONCE);
    if (all.length <= PARTS_AT_ONCE || typeof requestAnimationFrame !== "function") return void setDrawnTo(all.length);
    let to = PARTS_AT_ONCE;
    let frame = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    // A timer after the frame: the page paints, and hears a press, between one part and the next.
    const next = () => {
      frame = requestAnimationFrame(() => {
        timer = setTimeout(() => {
          to += 1;
          setDrawnTo(to);
          if (to < all.length) next();
        }, 0);
      });
    };
    next();
    return () => {
      cancelAnimationFrame(frame);
      clearTimeout(timer);
    };
  });
  const drawnParts = createMemo(() => (parts().length <= drawnTo() ? parts() : parts().slice(0, drawnTo())));
  /** A long document, its parts off the screen skipped by the browser (`data-long`). */
  const long = () => parts().length > PARTS_AT_ONCE && (doc()?.length ?? 0) > HIGHLIGHT_MOST;
  // The outline follows the text, but not while it is typed in Edit (each pause would parse it again): once Edit is left.
  createEffect(
    words,
    (src) => {
      // Never of a long one: each heading is looked for in all of it, so thousands of them held the page for seconds.
      if (src !== null && highlightable(src) && props.onOutlineChange) props.onOutlineChange(markdownOutline(src));
    },
  );
  let root: HTMLElement | undefined;
  const [mdRoot, setMdRoot] = createSignal<HTMLElement | undefined>(undefined, { ownedWrite: true });
  /** Notes on its words, marked where the words are; never in a card's crop, nor over Compare's own mark. */
  const marked = useTextMarks({ root: mdRoot, notes: textNotes, selected: () => props.selectedNoteId, long, coming: () => parts().length > drawnParts().length, on: () => props.placement !== "inline" && props.placement !== "compare" && mode() === "preview" && !editing() });
  const lostNotes = createMemo(() => (props.placement === "inline" ? [] : textNotes().filter((m) => marked.lost().includes(m.note.id))));
  /**
   * A note on a picture in the document, picked in Notes: that picture is brought into view and marked, so the note
   * leads back to what it is on. The document is watched while it is shown: a picture read later, or drawn again,
   * is numbered and marked as it lands, never missed.
   */
  const pickedPicture = createMemo(() => {
    const id = props.selectedNoteId;
    const sel = id ? props.notes.find((n) => n.id === id)?.selector : undefined;
    return sel?.kind === "geometry" && sel.label ? sel.label : null;
  });
  createEffect(
    () => ({ el: mdRoot(), label: pickedPicture() }),
    ({ el, label }) => {
      if (!el) return;
      let shownOnce = false;
      const pass = () => {
        numberPictures(el);
        for (const p of el.querySelectorAll<HTMLElement>(".limg-v[data-picked]")) if (!label || p.dataset.noteLabel !== label) p.removeAttribute("data-picked");
        if (!label) return;
        const p = pictureNamed(el, label);
        if (!p || p.hasAttribute("data-picked")) return;
        p.setAttribute("data-picked", "");
        if (shownOnce) return;
        shownOnce = true;
        const still = lessMotion();
        p.scrollIntoView?.({ block: "center", behavior: still ? "auto" : "smooth" });
      };
      pass();
      if (typeof MutationObserver !== "function") return;
      // Only pictures landing, leaving or renamed (`data-note-base`) wake it: its own marks are never watched.
      const watch = new MutationObserver(pass);
      watch.observe(el, { subtree: true, childList: true, attributes: true, attributeFilter: ["data-note-base"] });
      return () => watch.disconnect();
    },
  );

  const onUp = (at?: MouseEvent) => {
    const sel = typeof getSelection === "function" ? getSelection() : null;
    // A press that chose no words, on a marked passage: its note, as a press on its number is. A link keeps its own.
    // The main button alone: a right or middle click there is the browser's.
    if (at && at.button === 0 && (!sel || sel.isCollapsed) && !(at.target as Element | null)?.closest?.("a,button,input")) {
      const id = marked.noteAt(at.clientX, at.clientY);
      if (id) return void props.onNoteSelect(id);
    }
    if (props.readOnly) return;
    const src = doc();
    if (!src || !sel || sel.isCollapsed || sel.rangeCount === 0 || !root || !sel.anchorNode || !root.contains(sel.anchorNode)) return;
    const raw = sel.toString();
    const exact = raw.trim();
    if (!exact) return;
    // Which copy of the words was chosen, counted in what the page shows, and the words the reader saw around them.
    const { before, after } = seenAround(root, sel.getRangeAt(0));
    const lead = raw.length - raw.trimStart().length;
    const trail = raw.length - raw.trimEnd().length;
    const seenBefore = before + raw.slice(0, lead);
    const place = renderedOccurrence(seenBefore + exact + raw.slice(raw.length - trail) + after, exact, seenBefore.length);
    emitIfValid(textSelector(exact, src, place, { prefix: seenBefore, suffix: raw.slice(raw.length - trail) + after }), props.onSelectAnchor);
  };

  return (
    <div class="dla dla-md" data-placement={props.placement} data-editing={editing() ? "" : undefined}>
      <Show
        when={t.text() !== null || (huge() && mode() === "preview")}
        fallback={
          <Unread t={t} adapter={props} opening={tr("deliverables.doc.openingTheDocument")} title={tr("deliverables.doc.thisDocumentCantBeOpenedHere")} tools={<DocTools label={tr("deliverables.doc.documentView")} preview={false} size={null} onPick={pickView} />} />
        }
      >
        <Show when={e.editable() || e.dirty()}>
          <EditTools e={e} label={tr("deliverables.edit")} viewWord={large() ? tr("deliverables.view") : tr("deliverables.deploy.preview")} editing={editing()} onMode={pickEdit} />
        </Show>
        <EditNotices edit={e.edit} />
        {/* A large document keeps its Preview or Source while it edits too: shown when not in Edit. */}
        <Show when={large() && !editing()}>
          <DocTools label={tr("deliverables.doc.documentView")} preview={mode() === "preview"} size={huge() ? null : byteLength(e.text() ?? "")} onPick={pickView} />
        </Show>
        <Show when={editing()}>
          <TextEditPane e={e} label={props.deliverable.name} code={false} onEscape={() => pickEdit("view")} />
        </Show>
        <Show when={!editing() && mode() === "preview"} fallback={<Show when={!editing()}><PlainText text={e.text() ?? ""} label={props.deliverable.name} facts={!large()} /></Show>}>
          <Show when={doc() !== null} fallback={<WholeWait t={t} adapter={props} opening={tr("deliverables.doc.openingTheDocument")} load={tr("deliverables.doc.loadPreview")} onCancel={() => { t.cancelWhole(); setAsked("source"); }} />}>
          {/* Only the notes whose words are not drawn here: the rest are marked in the text itself. */}
          <Show when={lostNotes().length > 0}>
            <div class="dla-quotes" role="list" aria-label={tr("deliverables.doc.notesOnWordsNotShown")}>
              <For each={lostNotes()}>
                {(m) => (
                  <button
                    type="button"
                    role="listitem"
                    class="dla-quote"
                    data-selected={props.selectedNoteId === m.note.id ? "" : undefined}
                    data-resolved={m.note.status === "resolved" ? "" : undefined}
                    onClick={() => props.onNoteSelect(m.note.id)}
                  >
                    <span class="dla-pin-n">{m.n}</span>
                    <span class="dla-quote-t">{Array.from(m.sel.exact).length > 120 ? `${Array.from(m.sel.exact).slice(0, 120).join("")}…` : m.sel.exact}</span>
                  </button>
                )}
              </For>
            </div>
          </Show>
          <div class="dla-md-sheet" data-marked={marked.marks().length ? "" : undefined}>
          <article class="dla-md-body" lang={bodyLang(doc())} data-long={long() ? "" : undefined} data-paper={props.dimPaper ? "dim" : "true"} ref={(el) => {
              root = el;
              setMdRoot(el);
            }}
            onMouseUp={(e: MouseEvent) => onUp(e)} onKeyUp={(e) => e.shiftKey && onUp()}>
            <For each={drawnParts()}>
              {(p) => (
                <div class="dla-md-part" data-at={String(p.start)} data-joins={p.t !== "mermaid" && p.joins ? "" : undefined}>
                  {p.t === "mermaid" ? <MermaidBlock source={p.source} /> : p.t === "code" ? <pre class="dla-md-code" data-ends={p.ends ? "" : undefined}>{p.text}</pre> : <Words text={p.text} hubImages project={props.deliverable.project ?? undefined} noteTo={pictureNotes()} />}
                </div>
              )}
            </For>
          </article>
          <Show when={marked.marks().length > 0}>
            <div class="dla-md-marks" role="group" aria-label={tr("deliverables.doc.notesOnThisDocument")} data-find-skip="">
              <For each={marked.marks()} keyed={(m) => m.n}>
                {(m) => (
                  <button
                    type="button"
                    class="dla-mk"
                    style={{ top: `${m().top}px`, "--_above": `${pressOf(marked.marks(), m().n).above}px`, "--_below": `${pressOf(marked.marks(), m().n).below}px` }}
                    data-selected={props.selectedNoteId && m().ids.includes(props.selectedNoteId) ? "" : undefined}
                    data-resolved={m().resolved ? "" : undefined}
                    aria-label={tr("deliverables.note.numbered", { n: String(m().n) })}
                    onClick={() => props.onNoteSelect(m().ids[0]!)}
                  >
                    {m().n}
                  </button>
                )}
              </For>
            </div>
          </Show>
          </div>
          </Show>
        </Show>
      </Show>
    </div>
  );
}

// ------------------------------------------------------------------ diff

type PatchFile = { name: string; prevName?: string; hunks?: HunkRange[] };

function DiffFile(props: { file: unknown; name: string; style: "unified" | "split"; adapter: DeliverableAdapterProps }): JSX.Element {
  let host: HTMLDivElement | undefined;
  let view: PierreView | undefined;
  /** The notes the view was last drawn with. */
  let drawnMarks: unknown;
  const noteEls = useNoteMarks(props.adapter);
  /** Its long lines scroll sideways, or wrap where the member chose it (Settings, Appearance). */
  const overflow = createMemo((): "wrap" | "scroll" => (prefsInForce().code_wrap === true ? "wrap" : "scroll"));
  let setOverflow: ((to: "wrap" | "scroll") => void) | undefined;
  followMode(() => view);
  onCleanup(() => {
    view?.cleanUp();
    view = undefined;
  });
  // Each note on the side its line is on: the new lines where a hunk adds it, the old where one removed it.
  const marks = createMemo(() =>
    notesOfKind(props.adapter.notes, "code")
      .filter((m) => m.sel.path === props.name)
      .map((m) => {
        const line = Math.max(1, m.sel.end_line);
        return {
          side: diffSide((props.file as PatchFile).hunks, line),
          lineNumber: line,
          metadata: { note: m.note.id, n: m.n, body: m.note.body, resolved: m.note.status === "resolved" } as LineNoteMark,
        };
      }),
  );
  // The change drawn when it, its layout or read-only change: never for a note.
  createEffect(
    () => [diffs.get(), props.file, props.style, props.adapter.readOnly, paletteKey()] as const,
    ([d, file, style, readOnly]) => {
      if (!d || !host) return;
      view?.cleanUp();
      noteEls.clear();
      const fd = new d.FileDiff<LineNoteMark>({
        ...codeOptions(),
        themeType: themeType(),
        disableFileHeader: false,
        overflow: untrack(overflow),
        diffStyle: style,
        diffIndicators: "bars",
        lineDiffType: "word-alt",
        hunkSeparators: "line-info",
        onPostRender: (node: HTMLElement, _v: unknown, phase: string) => {
          if (phase !== "unmount") noShadowRing(node);
        },
        renderAnnotation: noteEls.render,
        ...(readOnly
          ? {}
          : {
              enableLineSelection: true,
              onLineSelectionEnd: (r: { start: number; end: number } | null) => {
                if (r) emitIfValid(codeSelector(r.start, r.end, props.name), props.adapter.onSelectAnchor);
              },
            }),
      });
      view = fd as unknown as PierreView;
      setOverflow = (to) => {
        if ((fd.options.overflow ?? "scroll") === to) return;
        fd.setOptions({ ...fd.options, overflow: to });
        fd.rerender();
      };
      fd.render({ fileDiff: file as never, containerWrapper: host, lineAnnotations: (drawnMarks = untrack(marks)) });
    },
  );
  // The same view wraps or scrolls in place, as a file's does.
  createEffect(overflow, (to) => setOverflow?.(to), { defer: true });
  createEffect(marks, (m) => {
    if (!view || m === drawnMarks) return;
    drawnMarks = m;
    noteEls.clear();
    view.setLineAnnotations(m as never[]);
    view.rerender();
  });
  return <div class="pz-d dla-diff-file" data-scroll-x="" ref={(el) => (host = el)} role="group" aria-label={props.name} />;
}

function DiffView(props: DeliverableAdapterProps): JSX.Element {
  useViewerSaveState(props);
  const t = useText(props);
  const [style, setStyle] = createSignal<"unified" | "split">("unified", { ownedWrite: true });
  diffs.load();
  const files = createMemo<{ ok: true; files: { file: unknown; name: string }[] } | { ok: false }>(() => {
    const d = diffs.get();
    const text = t.text();
    if (!d || text === null || !highlightable(text)) return { ok: true, files: [] };
    try {
      const out: { file: unknown; name: string }[] = [];
      for (const patch of d.parsePatchFiles(text)) for (const f of patch.files) out.push({ file: f, name: (f as PatchFile).name || (f as PatchFile).prevName || props.deliverable.name });
      return { ok: true, files: out };
    } catch {
      return { ok: false };
    }
  });
  return (
    <div class="dla dla-diff" data-placement={props.placement}>
      <Show when={t.text() !== null} fallback={<Unread t={t} adapter={props} opening={tr("deliverables.doc.openingTheChange")} title={tr("deliverables.doc.thisChangeCantBeOpenedHere")} />}>
        <Show when={highlightable(t.text()!)} fallback={<PlainText text={t.text()!} label={props.deliverable.name} />}>
          <div class="dla-tools" role="toolbar" aria-label={tr("deliverables.doc.changeView")}>
            <span class="dla-seg">
              <Tool label={tr("deliverables.doc.unified")} pressed={style() === "unified"} onClick={() => setStyle("unified")} />
              <Tool label={tr("deliverables.doc.split")} pressed={style() === "split"} onClick={() => setStyle("split")} />
            </span>
            <Show when={files().ok && (files() as { files: unknown[] }).files.length > 0}>
              <span class="dla-readout">{((n: number) => tr(n === 1 ? "deliverables.count.fileOne" : "deliverables.count.fileMany", { n: String(n) }))((files() as { files: unknown[] }).files.length)}</span>
            </Show>
          </div>
          <Show
            when={diffs.get() && files().ok && (files() as { files: unknown[] }).files.length > 0}
            fallback={
              <Show when={diffs.get()} fallback={<pre class="out dla-raw">{t.text()}</pre>}>
                <Notice title={tr("deliverables.doc.thisFileIsntAChangePill")} detail={tr("deliverables.doc.itShowsAsPlainTextBelow")}>
                  <pre class="out dla-raw">{t.text()}</pre>
                </Notice>
              </Show>
            }
          >
            <For each={(files() as { files: { file: unknown; name: string }[] }).files}>{(f) => <DiffFile file={f.file} name={f.name} style={style()} adapter={props} />}</For>
          </Show>
        </Show>
      </Show>
    </div>
  );
}

// ------------------------------------------------------------------ html

/** A web page's zoom, kept by its view: Preview, Source and the surface's own moves never lose it. */
interface PageZoom {
  z: () => number;
  /** Zooms to `z` (bounded), what of the page stands at `clientX` held there; at the page's middle when none is given. */
  to: (z: number, clientX?: number) => void;
  /** 100% again, for another file. */
  reset: () => void;
  /** The page's box now and the pinch heard on it, or none. */
  box: (el: HTMLElement | null, pinch?: Pinch) => void;
  /** The keys are on the page's box, which the page covers: its zoom, which they work, says so (`ZoomTool`). */
  keys: () => boolean;
  setKeys: (on: boolean) => void;
  /** WebKit's own gesture zooms the page now: its Ctrl+wheel for the same pinch zooms nothing (`../pinch`). */
  gesturing: () => boolean;
}

function usePageZoom(): PageZoom {
  const [z, setZ] = createSignal(1, { ownedWrite: true });
  const [keys, setKeys] = createSignal(false, { ownedWrite: true });
  let box: HTMLElement | null = null;
  let pinch: Pinch | null = null;
  return {
    z,
    to: (want, clientX) => {
      const to = htmlZoomOf(want);
      if (to === untrack(z)) return;
      // The view's own room (`viz/HtmlView`), which pans, and the page's frame in it; never full screen's.
      const room = box?.querySelector<HTMLElement>(".viz:not(.vfull)>.vpw");
      const frame = room?.querySelector<HTMLElement>("iframe.vfr");
      const was = frame?.getBoundingClientRect();
      const r = room?.getBoundingClientRect();
      setZ(to);
      if (!room || !frame || !was || !r || !(was.width > 0)) return;
      const x = clientX === undefined ? r.left + r.width / 2 : Math.min(r.right, Math.max(r.left, clientX));
      const at = Math.min(1, Math.max(0, (x - was.left) / was.width));
      // Drawn at its new width first, or the pan would be held to the old one.
      flush();
      const now = frame.getBoundingClientRect();
      room.scrollLeft += now.left + at * now.width - x;
    },
    reset: () => void setZ(1),
    box: (el, p) => {
      box = el;
      pinch = p ?? null;
    },
    keys,
    setKeys: (on) => void setKeys(on),
    gesturing: () => !!pinch?.gesturing(),
  };
}

/** A page's zoom, one capsule as its other tools' tracks are: out, the figure (pressed, back to how the page fits), in. */
function ZoomTool(props: { zoom: PageZoom; class?: string; disabled?: boolean }): JSX.Element {
  const z = () => props.zoom.z();
  return (
    <ToolGroup label={tr("deliverables.zoom.zoom")} class={`dla-zoomer${props.class ? ` ${props.class}` : ""}${props.zoom.keys() ? " has-keys" : ""}`}>
      <IconTool icon="i-zoom-out" label={tr("deliverables.zoom.out")} disabled={props.disabled || z() <= HTML_ZOOM_LEAST} onClick={() => props.zoom.to(htmlZoomStep(z(), -1))} />
      <button type="button" class="dla-zoomer-n" title={tr("deliverables.zoom.reset")} disabled={props.disabled} onClick={() => props.zoom.to(1)}>
        <bdi dir="ltr" aria-live="polite">{`${Math.round(z() * 100)}%`}</bdi>
        <span class="dla-vh">{tr("deliverables.zoom.resetSaid")}</span>
      </button>
      <IconTool icon="i-zoom-in" label={tr("deliverables.zoom.in")} disabled={props.disabled || z() >= HTML_ZOOM_MOST} onClick={() => props.zoom.to(htmlZoomStep(z(), 1))} />
    </ToolGroup>
  );
}

/**
 * A web page drawn in Preview as the app's interactive view: read only here (no note, no event sent), the page alone,
 * filling the surface (its tools are the surface's, `PageTools`); a card's glimpse has neither. `page`: the hub's page
 * it is, named by its version, so each version keeps a state of its own; none for a file, of which nothing is kept on
 * this device (`persist`): it may be anyone's. Drawn
 * afresh when the surface is moved by a plain re-insert (`surfaceMoves.ts`, WebKit), which reloads its frame: its state
 * comes back from this device, and the reload is never taken for the page going elsewhere.
 *
 * It zooms by its frame being drawn larger or smaller (`viz/zoomFit.ts`), its page never told. Fingers and a wheel over
 * the frame are the page's own, which this document never hears: the phone and iPad apps hand on a pinch there
 * (`data-pinch-iframe`: MainViewController.swift, FramePinchBridge.kt).
 */
function LivePage(props: { page: string; html: string; adapter: DeliverableAdapterProps; host: HtmlViewHost; zoom: PageZoom; gone: boolean }): JSX.Element {
  const d = () => props.adapter.deliverable;
  const name = () => props.page || d().id;
  const live = () => `${name()}:${surfaceReparentRev()}`;
  // Its width, theme and Full screen are the surface's own tools (`PageTools`), and the page fills the surface; a
  // card's glimpse has neither.
  const whole = () => props.adapter.placement !== "inline";
  // The same words make the same page: a file read again unchanged never draws its frame afresh.
  const html = createMemo(() => (props.page ? props.html : previewDoc(props.html)));
  let box: HTMLDivElement | undefined;
  onSettled(() => {
    const el = box;
    if (!el) return;
    const pinch = attachPinch(el, { zoom: () => untrack(props.zoom.z), zoomAt: (z, x) => props.zoom.to(z, x), enabled: () => whole() && !props.gone });
    props.zoom.box(el, pinch);
    return () => {
      pinch.detach();
      props.zoom.box(null);
      props.zoom.setKeys(false);
    };
  });
  return (
    <div
      class="dla-html-live"
      data-pinch-iframe={whole() ? "" : undefined}
      tabindex={whole() ? "0" : undefined}
      role={whole() ? "group" : undefined}
      aria-label={whole() ? tr("deliverables.doc.pagePreview") : undefined}
      onFocus={(e) => props.zoom.setKeys(e.currentTarget.matches(":focus-visible"))}
      onBlur={() => props.zoom.setKeys(false)}
      ref={(el) => (box = el)}
    >
      <Show when={live()} keyed>
        {(_key) => (
          <InteractiveHtmlView
            spec={{ id: props.page ? pageViewId(props.page, d().revision_count || 1) : viewIdOf(d().id), title: d().name.replace(/\.html?$/i, ""), html: html(), height: 520 }}
            thread={(props.page && d().thread) || name()}
            to={null}
            persist={!!props.page}
            tools={whole()}
            fit
            fill={whole()}
            hideInlineBar={whole()}
            inlineTitle={false}
            width={props.host.width}
            onWidthChange={props.host.onWidthChange}
            theme={props.host.theme}
            onThemeChange={props.host.onThemeChange}
            onStatus={props.host.onStatus}
            onReady={props.host.onReady}
            onLeaveFull={props.host.onLeaveFull}
            zoom={whole() ? props.zoom.z() : 1}
          />
        )}
      </Show>
      <Show when={whole() && !props.gone}>
        <PageFoot zoom={props.zoom} />
      </Show>
    </div>
  );
}

/**
 * The line under a page, never over it: a page's own buttons at its foot (an app's Pause and Reset) are always clear.
 * It holds the zoom where the tools' own line has no room for it, and is not drawn where it has (adapters.css).
 */
function PageFoot(props: { zoom: PageZoom }): JSX.Element {
  return (
    <div class="dla-page-foot">
      <ZoomTool zoom={props.zoom} class="dla-zoom-foot" />
    </div>
  );
}

/** A web page's two views: named by their words where the bar has the room, by their glyphs where it has not. */
const PAGE_VIEWS: readonly TrackChoice[] = [
  { value: "preview", get label() { return tr("deliverables.deploy.preview"); }, icon: "i-eye" },
  { value: "source", get label() { return tr("deliverables.doc.source"); }, icon: "i-code" },
];

/**
 * A web page's tools, drawn where the surface keeps every file's (`ChromeTools`: its bar from 880px of surface,
 * the row under a narrower bar, a phone's bottom bar), never a bar of the page's own over it: Preview or Source, then
 * how the page is seen (a desktop's width or a phone's, Light or Dark: the view's own tracks, `viz/HtmlView`; its zoom)
 * and Full screen at the end. In Source the page's own tools stay where they are, dimmed, so Preview and Source never move
 * under the pointer. `full`: beside a thread the surface's own Expand, in the bar just above, is the one way to more
 * room; Full screen stands here once Expanded, and on a phone.
 */
function PageTools(props: {
  source: boolean;
  onView: (m: "preview" | "source") => void;
  narrow: boolean;
  dark: boolean;
  /** The page's own tools do nothing now (Source is shown, or the view closed). */
  off: boolean;
  onWidth: (w: "desktop" | "mobile") => void;
  onTheme: (t: "light" | "dark") => void;
  full: boolean;
  onFull: () => void;
  fullRef: (el: HTMLButtonElement) => void;
  toolsRef: (el: HTMLElement) => void;
  zoom: PageZoom;
  onKey: (e: KeyboardEvent) => void;
}): JSX.Element {
  return (
    <ChromeTools label={tr("deliverables.doc.pageView")}>
      <span class="dla-page-tools" ref={props.toolsRef} onKeyDown={(e) => props.onKey(e)}>
        <ViewTrack label={tr("deliverables.viewWord")} words value={props.source ? "source" : "preview"} choices={PAGE_VIEWS} onPick={(v) => props.onView(v === "source" ? "source" : "preview")} />
        <span class="dla-page-seen" role="group" aria-label={tr("deliverables.page.one")}>
          <HtmlViewTracks narrow={props.narrow} dark={props.dark} disabled={props.off} onWidth={props.onWidth} onTheme={props.onTheme} />
        </span>
        <ZoomTool zoom={props.zoom} disabled={props.off} />
        <Show when={props.full}>
          <IconTool icon="i-full" label={tr("deliverables.place.full")} class="dla-page-full" disabled={props.off} ref={props.fullRef} onClick={props.onFull} />
        </Show>
      </span>
    </ChromeTools>
  );
}

function HtmlView(props: DeliverableAdapterProps): JSX.Element {
  useViewerSaveState(props);
  const t = useText(props);
  const [asked, setAsked] = createSignal<"preview" | "source" | null>(null);
  const source = () => asked() === "source";
  /** The page's markup, whole: as its text, or read whole for its Preview. */
  const html = createMemo(() => {
    const w = t.whole();
    return t.text() ?? (w?.s === "ok" ? w.text : null);
  });
  /** Past `PREVIEW_MOST` its Source is plain: never highlighted whole on the main thread. */
  const large = () => (t.text()?.length ?? 0) > PREVIEW_MOST;
  /** The page's tools, drawn in the surface's own bar, never inside this view. */
  let pageBar: HTMLElement | undefined;
  let loading = false;
  const load = () => {
    loading = true;
    t.loadWhole();
  };
  // A page past `TEXT_MOST` is read whole for its Preview unasked, of any size, while its Preview is what is shown;
  // never in a card, and never again once the reader cancelled it (`stopped`) or it broke off.
  const unasked = () => props.placement !== "inline" && t.size() !== null && !source() && t.whole() === null;
  createEffect(unasked, (now) => {
    if (now) t.loadWhole();
  });
  // The page drawn in place of its Load preview: a focus that went with the button is handed on to the Preview tool.
  createEffect(html, (now) => {
    if (now === null || !loading) return;
    loading = false;
    requestAnimationFrame(() => {
      const at = document.activeElement;
      if (at && at !== document.body) return;
      const tool = pageBar?.querySelector<HTMLElement>('[role="radio"][aria-checked="true"], [data-slot="segmented-control-item"]');
      tool?.focus({ preventScroll: true });
    });
  });
  const path = () => (props.deliverable.source?.kind === "node" ? props.deliverable.source.path : props.deliverable.name);
  /** The hub page this is (`page:<id>`, `DeliverableView`), written for the app's view; none for any other file. */
  const pageId = () => (props.deliverable.id.startsWith("page:") ? props.deliverable.id.slice(5) : "");
  // The page's view, its tools the surface's: the width and theme picked there, and how the view is drawn now (none
  // until one is drawn: a large page not loaded yet says the theme it will be seen in and a desktop's width).
  const [width, setWidth] = createSignal<"desktop" | "mobile" | null>(null, { ownedWrite: true });
  const [theme, setTheme] = createSignal<"light" | "dark" | null>(null, { ownedWrite: true });
  const [live, setLive] = createSignal<HtmlViewStatus | null>(null, { ownedWrite: true });
  /** Seen at a phone's width: as the view says once it is drawn; until then as picked, unpicked a phone's on a phone. */
  const narrow = () => live()?.narrow ?? (width() ?? (props.placement === "mobile" ? "mobile" : "desktop")) === "mobile";
  /** The theme it is seen in: as picked; unpicked, a file's is Light, as a browser opens it, a hub page's the app's (none). */
  const seen = () => theme() ?? (pageId() ? null : "light");
  /** The page is drawn by a script that is not in it: Preview says so, never a blank page with no word. */
  const linked = createMemo(() => !pageId() && linksScripts(html() ?? ""));
  let full: HtmlViewApi | null = null;
  let fullTool: HTMLButtonElement | undefined;
  const host: HtmlViewHost = {
    get width() {
      return width();
    },
    get theme() {
      return seen();
    },
    onWidthChange: (w) => setWidth(w),
    onThemeChange: (v) => setTheme(v),
    onStatus: (s) => setLive(s),
    // The view drawn now hands its full screen over, and takes back only its own (a view drawn afresh hands its first).
    onReady: (api, ended) => {
      if (api) full = api;
      else if (full === ended) full = null;
    },
    // Full screen left: the keyboard back on the surface's own Full screen.
    onLeaveFull: () => fullTool?.focus({ preventScroll: true }),
  };
  const zoom = usePageZoom();
  /** The page is drawn, with tools of its own: never in a card's glimpse, in Source, nor once its view closed. */
  const zooms = () => props.placement !== "inline" && !source() && html() !== null && !live()?.gone;
  const onKey = (e: KeyboardEvent) => {
    if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey || !zooms()) return;
    const z = htmlZoomKey(e.key, zoom.z());
    if (z === null) return;
    e.preventDefault();
    zoom.to(z);
  };
  /** A Ctrl+wheel (a trackpad's pinch) on the page's box or its tools zooms the page, never the app. */
  const wheels = (el: HTMLElement) =>
    el.addEventListener(
      "wheel",
      (e) => {
        if ((!e.ctrlKey && !e.metaKey) || !untrack(zooms)) return;
        e.preventDefault();
        if (zoom.gesturing()) return;
        zoom.to(untrack(zoom.z) * pinchWheelFactor(e.deltaY, e.deltaMode), e.clientX);
      },
      { passive: false },
    );
  // Another file in this view: its width, theme and zoom start afresh, and nothing of the last one's view is said.
  let lastId: string | undefined;
  createEffect(
    () => props.deliverable.id,
    (id) => {
      if (lastId !== undefined && lastId !== id) {
        setWidth(null);
        setTheme(null);
        setLive(null);
        full = null;
        zoom.reset();
      }
      lastId = id;
    },
  );
  /** The page's tools are the surface's wherever it has a bar: never in a card's glimpse. */
  const pageTools = () => props.placement !== "inline";
  return (
    <div class="dla dla-html" data-placement={props.placement} ref={wheels} onKeyDown={onKey}>
      <Show when={t.text() !== null || t.size() !== null} fallback={<Unread t={t} adapter={props} opening={tr("deliverables.doc.openingThePage")} title={tr("deliverables.doc.thisPageCantBeOpenedHere")} />}>
        <Show when={pageTools()}>
          <PageTools
            source={source()}
            onView={setAsked}
            narrow={narrow()}
            dark={live()?.dark ?? (seen() ?? props.theme) === "dark"}
            off={source() || html() === null || !!live()?.gone}
            onWidth={setWidth}
            onTheme={setTheme}
            full={props.placement !== "panel"}
            onFull={() => full?.enterFull()}
            fullRef={(el) => (fullTool = el)}
            toolsRef={(el) => {
              pageBar = el;
              wheels(el);
            }}
            zoom={zoom}
            onKey={onKey}
          />
        </Show>
        {/* Over the page, never among its tools: a phone's one line of them has no room for it. In a card too, whose
            crop of such a page would be blank with no word. */}
        <Show when={!source() && linked()}>
          <p class="dla-hint dla-page-linked">{tr("deliverables.doc.scriptsLinkedFromOtherFilesAre")}</p>
        </Show>
        <Show
          when={source()}
          fallback={
            <Show
              when={html() !== null}
              fallback={
                <Show when={props.placement !== "inline"} fallback={<FileTile icon="i-code" kind={kindWord(props)} size={t.size()} inline />}>
                  <WholeWait t={t} adapter={props} opening={tr("deliverables.doc.openingThePage")} load={tr("deliverables.doc.loadPreview")} onLoad={load} onCancel={t.cancelWhole} />
                </Show>
              }
            >
              <LivePage page={pageId()} html={html()!} adapter={props} host={host} zoom={zoom} gone={!!live()?.gone} />
            </Show>
          }
        >
          {/* Past TEXT_MOST a window at a time, whether or not its Preview was loaded: never all of it in the page as text. */}
          <Show when={t.text() !== null} fallback={<Unread t={t} adapter={props} opening={tr("deliverables.doc.openingThePage")} title={tr("deliverables.doc.thisPageCantBeOpenedHere")} />}>
            {/* Past PREVIEW_MOST, plain as a large Markdown document's Source is: never highlighted whole on the main thread. */}
            <Show when={!large()} fallback={<PlainText text={t.text()!} label={props.deliverable.name} />}>
              <CodeOrPlain name={props.deliverable.name} text={t.text()!} path={path()} adapter={props} />
            </Show>
          </Show>
        </Show>
      </Show>
    </div>
  );
}

export const codeAdapter: DeliverableAdapter = {
  id: "builtin.code",
  kind: "code",
  canHandle: handles("code"),
  capabilities: (mime, ext) => capabilitiesFor("code", mime, ext),
  Component: CodeView,
};

export const markdownAdapter: DeliverableAdapter = {
  id: "builtin.markdown",
  kind: "markdown",
  canHandle: handles("markdown"),
  capabilities: (mime, ext) => capabilitiesFor("markdown", mime, ext),
  Component: MarkdownView,
};

export const diffAdapter: DeliverableAdapter = {
  id: "builtin.diff",
  kind: "diff",
  canHandle: handles("diff"),
  capabilities: (mime, ext) => capabilitiesFor("diff", mime, ext),
  Component: DiffView,
};

export const htmlAdapter: DeliverableAdapter = {
  id: "builtin.html",
  kind: "html",
  canHandle: handles("html"),
  capabilities: (mime, ext) => capabilitiesFor("html", mime, ext),
  Component: HtmlView,
};

/** The selector kinds this file's adapters make, for the tests' cross-check. */
export type CodeAndDocsSelector = SelectorOf<"code"> | SelectorOf<"text">;
