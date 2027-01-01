// An archive (a zip, a tar), open: a list and one open file. The surface's bar speaks for the archive; the open file's
// own head speaks for it (`EntryPane.tsx`). From 640px of its own width the two stand side by side; under it, and on
// each side of Compare, one at a time. An archive of one file is that file. In a thread's card it is the names at its
// top, which cost a zip's directory and nothing more; a tar's card reads nothing.
//
// The list is one tree at any width, drawn a window at a time past 200 rows, with one tab stop. Its filter is the
// surface's Find. Everything it says of the archive is one line: how many files, how many folders, what they open to.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { DeliverableAdapterProps } from "../adapterContract";
import { DROPPED, DroppedCard, FieldClear, FileTile, Glyph, Streaming, useViewerSaveState } from "../adapters/shared";
import { useDeliverableHost } from "../hostContext";
import { heldType } from "../fileTypes";
import { nameParts } from "../surfaceModel";
import { saveFileData, transfer } from "../../files/download";
import type { Transfer } from "../../files/download";
import { toast } from "../../kit/Toast";
import { sizeWords } from "../../files/progress";
import { getPlatform } from "../../platform";
import { composing } from "../../shell/inlineRename";
import { EDGE_PX, goesBack, holdSystemBack, readMove, swipeBackWanted } from "../../shell/swipeBack";
import { touchMoves } from "../../shell/touchMoves";
import { LIMIT_LINE, After, Bars, Card, Figures } from "./cards";
import type { Figure } from "./cards";
import { EntryPane, wholeAct } from "./EntryPane";
import type { SaveEntry } from "./EntryPane";
import { entryGlyph, firstShown } from "./entryKind";
import { SAVE_ENTRY_MOST, SAVE_ENTRY_MOST_TOUCH, blobOf, letGo, troubleOf } from "./formats";
import type { ArchiveEntry, OpenedArchive } from "./formats";
import { folderOf, nameOf, saveNameOf } from "./paths";
import { foldersOver, marksIn, matchesOf, openAtFirst, rowsOf, treeOf, wordsOf } from "./tree";
import type { ArchiveTree, Row } from "./tree";
import { useArchive } from "./useArchive";
import type { ArchiveOpening } from "./useArchive";
import "../../i18n/catalogs/en/deliverables";
import { t as tr } from "../../i18n/t";
import "./archive.css";

/** From this much of its own width, the list and the open file stand side by side. */
export const SPLIT_MIN = 640;
/** Under this many files the filter gives its place to the figures. */
const FEW = 8;
/** Past this many rows, only those in view are drawn, with `MARGIN` more each side. */
const DRAW_ALL_MOST = 200;
const MARGIN = 8;
/** The room over the first row and under the last (`.dlva-rows`' padding). */
const ROOM = 4;
/** How long the keys rest on a file before it opens beside the list. */
const REST_MS = 150;
/** How long letters typed on the list are one word. */
const TYPED_MS = 500;

const count = (n: number): string => n.toLocaleString("en-US");
/** `14 files`, `1 folder`, `3 items`. */
const many = (n: number, what: "file" | "folder" | "item"): string => {
  const at = { n: count(n) };
  if (what === "folder") return tr(n === 1 ? "deliverables.archive.folderOne" : "deliverables.archive.folderMany", at);
  if (what === "item") return tr(n === 1 ? "deliverables.archive.itemOne" : "deliverables.archive.itemMany", at);
  return tr(n === 1 ? "deliverables.archive.fileOne" : "deliverables.archive.fileMany", at);
};

/** An archive's figures: `14 files · 4 folders · 9.8 MB`. Beside a count of files, a size is what they unpack to. */
export function factsOf(tree: ArchiveTree): Figure[] {
  const { files, folders, size } = tree.counts;
  return [many(files, "file"), ...(folders > 0 ? [{ dirs: many(folders, "folder") }] : []), ...(files > 0 ? [sizeWords(size)] : [])];
}

/** The most bytes of one entry this device saves (`formats.ts`). */
const saveMost = (): number => {
  const { kind } = getPlatform();
  return kind === "ios" || kind === "android" || globalThis.matchMedia?.("(pointer: coarse)").matches ? SAVE_ENTRY_MOST_TOUCH : SAVE_ENTRY_MOST;
};

export default function ArchiveView(props: DeliverableAdapterProps): JSX.Element {
  useViewerSaveState(props);
  return (
    <Show when={props.placement === "inline"} fallback={<ArchiveBrowser view={props} />}>
      <ArchiveCrop view={props} />
    </Show>
  );
}

// ------------------------------------------------------------------------------------------------------- a card's

/** The most names a card's crop is given; its height shows whole rows of them alone. */
const CROP_MOST = 60;

function ArchiveCrop(props: { view: DeliverableAdapterProps }): JSX.Element {
  const a = useArchive(props.view, true);
  const tree = createMemo(() => {
    const l = a.load();
    return l.s === "ok" ? treeOf(l.archive.entries, false) : null;
  });
  const top = createMemo(() => (tree()?.top ?? []).slice(0, CROP_MOST));
  const waits = () => a.format() === "zip" && a.load().s === "wait";
  const facts = (): Figure[] => {
    const l = a.load();
    // Cut at the most listed, its size would be that of the first of them alone.
    if (l.s === "ok" && l.archive.more) return [a.label(), many(l.archive.more, "item")];
    return [a.label(), ...factsOf(tree()!).filter((f) => typeof f === "string")];
  };
  return (
    <Show when={!waits()} fallback={<div class="dlva-crop"><After ms={REST_MS}><Bars n={3} label={tr("deliverables.pr.opening")} /></After></div>}>
      <Show when={top().length > 0} fallback={<FileTile kind={a.label()} size={a.size()} icon="i-box" inline />}>
        <div class="dlva-crop">
          <p class="dlva-crop-facts">
            <Figures of={facts()} />
          </p>
          <ul class="dlva-crop-names">
            <For each={top()}>
              {(n) => (
                <li>
                  <Glyph i={n.folder ? "i-folder" : n.entry!.kind === "link" ? "i-link" : entryGlyph(n.path)} class="ic dlva-ic" />
                  <bdi dir="auto">{n.name}</bdi>
                </li>
              )}
            </For>
          </ul>
        </div>
      </Show>
    </Show>
  );
}

// ------------------------------------------------------------------------------------------------------- opened

function ArchiveBrowser(props: { view: DeliverableAdapterProps }): JSX.Element {
  const host = useDeliverableHost();
  const a = useArchive(props.view);
  const opened = createMemo<OpenedArchive | null>(() => {
    const l = a.load();
    return l.s === "ok" ? l.archive : null;
  });
  return (
    <Show when={opened()?.entries.length ? opened() : null} keyed fallback={<Whole a={a} name={props.view.deliverable.name} act={wholeAct(host, tr("deliverables.download"))} />}>
      {(archive) => <Contents view={props.view} archive={archive} a={a} />}
    </Show>
  );
}

/** What is said of the archive as a whole, where there is no list of it. */
function Whole(props: { a: ArchiveOpening; name: string; act: ReturnType<typeof wholeAct> }): JSX.Element {
  const state = () => {
    const l = props.a.load();
    return l.s === "bad" ? l.why : l.s === "ok" ? "empty" : l.s;
  };
  const label = () => props.a.label();
  const size = () => (props.a.size() === null ? null : sizeWords(props.a.size()!));
  const body = () => {
    switch (state()) {
      case "wait":
        return props.a.format() === "zip" ? (
          <After ms={REST_MS}>
            <Bars n={5} label={tr("deliverables.pr.opening")} />
          </After>
        ) : (
          <Streaming name={props.name} progress={props.a.progress()} onCancel={props.a.cancel} opening={tr("deliverables.pr.opening")} />
        );
      case "stopped":
        return <Card icon="i-box" line={label()} tokens={[size()]} acts={[{ label: tr("deliverables.archive.load"), run: props.a.retry }, props.act]} />;
      case "empty":
        return <Card icon="i-box" line={tr("deliverables.archive.emptyArchive")} tokens={[label(), size()]} />;
      case "too-large":
      case "too-large-unpacked":
        return <Card icon="i-box" line={LIMIT_LINE[state() as keyof typeof LIMIT_LINE]} tokens={[label(), size()]} acts={[props.act]} />;
      case "dropped":
        return <DroppedCard why={DROPPED.title} retry={props.a.retry} />;
      default:
        return <Card icon="i-fault" line={tr("deliverables.archive.couldntReadThisArchive")} tokens={[label(), size()]} acts={[props.act]} alert />;
    }
  };
  const drawn = createMemo(body);
  return <div class="dla dlva is-whole">{drawn()}</div>;
}

function Contents(props: { view: DeliverableAdapterProps; archive: OpenedArchive; a: ArchiveOpening }): JSX.Element {
  const host = useDeliverableHost();
  const archive = untrack(() => props.archive);
  let root: HTMLDivElement | undefined;
  let rowsEl: HTMLDivElement | undefined;
  let fieldEl: HTMLInputElement | undefined;
  let paneEl: HTMLElement | undefined;
  let titleEl: HTMLElement | undefined;

  const own = { ownedWrite: true } as const;
  const [width, setWidth] = createSignal(0, own);
  const [noise, setNoise] = createSignal(false, own);
  /** The folders open, once the person opened or closed one; null: as they start. */
  const [folds, setFolds] = createSignal<ReadonlySet<string> | null>(null, own);
  const [query, setQuery] = createSignal("", own);
  /** The filter asked for where the figures stand in its place. */
  const [finding, setFinding] = createSignal(false, own);
  const [chosen, setChosen] = createSignal<string | null>(null, own);
  /** The person opened the file chosen: where there is room for one, it stands in the list's place. */
  const [reading, setReading] = createSignal(false, own);
  const [at, setAt] = createSignal<string | null>(null, own);
  const [saving, setSaving] = createSignal<ReadonlySet<number>>(new Set(), own);
  /** The file that opened by itself proved to be squeezed inside: no drawing opens by itself here again. */
  const [skipped, setSkipped] = createSignal(false, own);
  /** What is in view of the rows. */
  const [pane, setPane] = createSignal({ top: 0, height: 0, row: 32 }, own);

  const tree = createMemo(() => treeOf(archive.entries, noise()));
  const single = createMemo(() => tree().files.length === 1 && tree().files[0]!.entry!.kind === "file");
  const split = () => width() >= SPLIT_MIN && props.view.placement !== "compare" && !single();
  const layout = () => (single() ? "single" : split() ? "split" : "one");
  const chosenNode = createMemo(() => (single() ? tree().files[0]! : (tree().byId.get(chosen() ?? "") ?? null)));
  const entry = createMemo<ArchiveEntry | null>(() => chosenNode()?.entry ?? null);
  /** The open file stands where the list was. */
  const covers = () => layout() === "one" && reading() && !!entry();
  const paneShown = () => layout() !== "one" || covers();

  // Beside the list a file is open from the start: the README, or the first there is to read. Looked for once, not again at
  // each width the list is given: where nothing opens by itself, that would be the whole archive gone through each time.
  const waits = createMemo(() => split() && chosen() === null);
  createEffect(
    () => (waits() ? { t: tree(), drawings: !skipped() } : null),
    (now) => {
      const first = now && firstShown(now.t, now.drawings);
      if (!first) return;
      const { t } = now;
      setChosen(first.id);
      setFolds((was) => new Set([...(was ?? openAtFirst(t)), ...foldersOver(first)]));
    },
  );

  // ---------------------------------------------------------------------------------------------------- the rows
  const words = createMemo(() => wordsOf(query()));
  const filters = () => words().length > 0;
  const open = createMemo(() => folds() ?? openAtFirst(tree()));
  const rows = createMemo(() => (filters() ? matchesOf(tree(), words()) : rowsOf(tree(), open())));
  const places = createMemo(() => new Map(rows().map((r, i) => [r.id, i])));
  /** The one row Tab goes to: where the keys were, else the file open, else the first. */
  const stop = createMemo(() => [at(), chosen()].find((id) => id !== null && places().has(id)) ?? rows()[0]?.id ?? null);
  const drawn = createMemo(() => {
    const all = rows();
    if (all.length <= DRAW_ALL_MOST) return all.map((r) => r.id);
    const { top, height, row } = pane();
    const from = Math.max(0, Math.min(all.length - 1, Math.floor(top / row)) - MARGIN);
    const to = Math.min(all.length, Math.ceil((top + (height || 20 * row)) / row) + MARGIN);
    const ids = all.slice(from, to).map((r) => r.id);
    // The row the keys are on stays, wherever the list is scrolled to: taken away, it would lose them.
    const kept = places().get(stop() ?? "");
    if (kept !== undefined && kept < from) ids.unshift(all[kept]!.id);
    else if (kept !== undefined && kept >= to) ids.push(all[kept]!.id);
    return ids;
  });
  const hasFolders = createMemo(() => !filters() && tree().counts.folders > 0);
  const locked = createMemo(() => {
    const files = tree().files.filter((n) => n.entry!.kind === "file");
    return files.length > 0 && files.every((n) => n.entry!.encrypted);
  });

  const facts = (): Figure[] => {
    const t = tree();
    if (filters()) return [tr("deliverables.archive.shownOf", { n: count(rows().length), files: many(t.files.length, "file") })];
    // Items: the archive's own count takes in its folders. A directory past what is read of one lists fewer than the most.
    if (archive.more) return [tr("deliverables.archive.firstOf", { n: count(archive.entries.length), items: many(archive.more, "item") })];
    return locked() ? [...factsOf(t), tr("deliverables.archive.encrypted")] : factsOf(t);
  };
  const fieldShown = () => tree().files.length >= FEW || finding() || filters();

  const measure = () => {
    if (!rowsEl) return;
    const row = rowsEl.querySelector<HTMLElement>(".dlva-row")?.offsetHeight || untrack(pane).row;
    const next = { top: rowsEl.scrollTop, height: rowsEl.clientHeight, row };
    const was = untrack(pane);
    if (was.top !== next.top || was.height !== next.height || was.row !== next.row) setPane(next);
  };
  // A filtered row has two lines, a finger's is taller: read again as either changes.
  createEffect(
    () => `${filters()}|${rows().length > 0}|${width()}`,
    () => queueMicrotask(measure),
  );

  /** Scrolls the list no further than it takes to show row `i`. */
  const reveal = (i: number) => {
    if (!rowsEl) return;
    measure();
    const row = rowsEl.querySelector<HTMLElement>(".dlva-row")?.offsetHeight || untrack(pane).row;
    // With the list's own room over its first row and under its last.
    const top = i * row;
    const foot = top + row + 2 * ROOM;
    if (top < rowsEl.scrollTop) rowsEl.scrollTop = top;
    else if (foot > rowsEl.scrollTop + rowsEl.clientHeight) rowsEl.scrollTop = foot - rowsEl.clientHeight;
    measure();
  };
  const focusRow = (id: string) => {
    setAt(id);
    flush();
    const i = untrack(places).get(id);
    if (i === undefined) return;
    reveal(i);
    flush();
    rowsEl?.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"]`)?.focus({ preventScroll: true });
  };

  const toggle = (id: string, want?: boolean) => {
    const next = new Set(untrack(open));
    if (want ?? !next.has(id)) next.add(id);
    else next.delete(id);
    setFolds(next);
  };
  const search = (q: string) => {
    const had = untrack(filters);
    setQuery(q);
    flush();
    if (untrack(filters)) {
      setAt(null);
      if (rowsEl) rowsEl.scrollTop = 0;
      return measure();
    }
    if (!had) return;
    // The filter is off: the open file is shown where it is in the tree.
    const node = untrack(chosenNode);
    if (!node) return;
    setFolds(new Set([...untrack(open), ...foldersOver(node)]));
    flush();
    const i = untrack(places).get(node.id);
    if (i !== undefined) reveal(i);
  };
  const clear = () => {
    if (fieldEl) fieldEl.value = "";
    search("");
  };

  // ------------------------------------------------------------------------------------------------ opening a file
  let rest: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(rest));
  /** `by`: a press, Enter (the open file takes the keys), or the keys at rest on it. */
  const show = (id: string, by: "press" | "enter" | "rest") => {
    clearTimeout(rest);
    const node = untrack(tree).byId.get(id);
    if (!node) return;
    setAt(id);
    if (node.folder) return toggle(id);
    if (node.entry!.kind === "link") return;
    setChosen(id);
    setReading(true);
    if (by === "rest") return;
    flush();
    if (by === "enter" || untrack(covers)) titleEl?.focus({ preventScroll: true });
  };
  /** From the open file back to its row; to the filter where the filter hides it. */
  const toList = () => {
    clearTimeout(rest);
    setReading(false);
    flush();
    const id = untrack(chosen);
    if (id && untrack(places).has(id)) focusRow(id);
    else fieldEl?.focus({ preventScroll: true });
  };

  /** Each file on its way to being saved, by its entry: any number at once, never the same one twice. */
  const transfers = new Map<number, Transfer>();
  const save: SaveEntry = (e, held, failed) => {
    const going = transfers.get(e.id);
    // Pressed again: its progress is back, where it was put away.
    if (going) return going.raise();
    const name = saveNameOf(e.path);
    const t = transfer(name);
    transfers.set(e.id, t);
    setSaving(new Set(transfers.keys()));
    // Read on though this view goes, or its address with it.
    const done = props.a.keep();
    void (async () => {
      try {
        const blob = held ?? (await blobOf(archive.extract(e, { most: saveMost(), signal: t.signal, onProgress: t.onProgress })));
        t.done();
        await saveFileData({ data: blob, name, mime: heldType("", { name }) });
      } catch (err) {
        t.done();
        if (t.stopped()) return;
        const why = letGo(err) ? "dropped" : troubleOf(err).why;
        // The file is no longer in view, or the archive is not: no card is left to say it, so a toast does.
        if (!failed(why)) toast({ text: tr("deliverables.open.notDownloaded", { name, why: why === "dropped" ? tr("deliverables.open.checkConnection") : tr("deliverables.archive.itCouldntBeRead") }), tone: "fault" });
      } finally {
        done();
        transfers.delete(e.id);
        setSaving(new Set(transfers.keys()));
      }
    })();
  };

  // ------------------------------------------------------------------------------------------------------- the keys
  const find = () => {
    if (untrack(covers)) setReading(false);
    setFinding(true);
    flush();
    fieldEl?.focus({ preventScroll: true });
    fieldEl?.select();
  };
  // An archive of one file has no list to filter: Find in file is then that file's (`EntryPane`).
  createEffect(single, (alone) =>
    alone
      ? undefined
      : host?.registerFind?.({
          open: find,
          close: () => {
            setFinding(false);
            clear();
          },
          // The bar shows no Find of its own here, and pressed again the keys select the words: never a way to put it away.
          isOpen: () => false,
        }),
  );

  let typed = "";
  let typedAt = 0;
  const step = (to: number) => {
    const list = untrack(rows);
    const row = list[Math.max(0, Math.min(list.length - 1, to))];
    if (!row) return;
    clearTimeout(rest);
    focusRow(row.id);
    if (untrack(split) && !row.node.folder && row.id !== untrack(chosen)) rest = setTimeout(() => show(row.id, "rest"), REST_MS);
  };
  /** A key on the list; whether it was the list's. */
  const onRowKey = (e: KeyboardEvent, id: string): boolean => {
    const list = untrack(rows);
    const i = untrack(places).get(id);
    const row = i === undefined ? undefined : list[i];
    if (i === undefined || !row) return false;
    const rtl = !!root && getComputedStyle(root).direction === "rtl";
    const key = rtl && e.key === "ArrowRight" ? "ArrowLeft" : rtl && e.key === "ArrowLeft" ? "ArrowRight" : e.key;
    const isOpen = untrack(open).has(id);
    switch (key) {
      case "ArrowDown":
        return step(i + 1), true;
      case "ArrowUp":
        return step(i - 1), true;
      case "Home":
        return step(0), true;
      case "End":
        return step(list.length - 1), true;
      case "ArrowRight":
        if (untrack(filters) || !row.node.folder) return true;
        if (!isOpen) toggle(id, true);
        else if (row.node.children.length) step(i + 1);
        return true;
      case "ArrowLeft":
        if (untrack(filters)) return true;
        if (row.node.folder && isOpen) toggle(id, false);
        else if (row.node.parent) focusRow(row.node.parent.id);
        return true;
      case "Enter":
        return show(id, "enter"), true;
      case " ":
        if (!typed || Date.now() - typedAt > TYPED_MS) return show(id, "enter"), true;
    }
    if (e.key === "/") return find(), true;
    if (e.key.length !== 1) return false;
    // Letters go to the next name that starts with them; the same one again, to the next that starts with it.
    const now = Date.now();
    typed = now - typedAt > TYPED_MS ? e.key.toLowerCase() : typed + e.key.toLowerCase();
    typedAt = now;
    const same = typed.length > 1 && [...typed].every((c) => c === typed[0]);
    const word = same ? typed[0]! : typed;
    const from = word.length > 1 ? i : i + 1;
    for (let k = 0; k < list.length; k++) {
      const j = (from + k) % list.length;
      if (list[j]!.node.name.toLowerCase().startsWith(word)) return step(j), true;
    }
    return true;
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.defaultPrevented || composing(e) || e.ctrlKey || e.metaKey || e.altKey) return;
    const target = e.target as HTMLElement;
    const inField = target === fieldEl;
    if (e.key === "Escape") {
      // A field of the open file's own keeps its Escape.
      if (paneEl?.contains(target) && target.matches("input, textarea, select")) return;
      if (untrack(covers)) toList();
      else if (untrack(query)) clear();
      else if (inField && untrack(stop)) focusRow(untrack(stop)!);
      else return;
      return e.preventDefault();
    }
    if (inField) {
      const first = untrack(rows)[0];
      if (!first || (e.key !== "ArrowDown" && e.key !== "Enter")) return;
      if (e.key === "ArrowDown") step(0);
      else show(first.id, "enter");
      return e.preventDefault();
    }
    const row = target.closest?.<HTMLElement>(".dlva-row");
    if (row?.dataset.id && rowsEl?.contains(row) && onRowKey(e, row.dataset.id)) e.preventDefault();
  };

  // ------------------------------------------------------------------------------------------------ a finger's Back
  /** A swipe in from the edge goes back to the list, never out of the archive (`shell/swipeBack.ts` has the measures). */
  const swipes = (el: HTMLElement): (() => void) => {
    const coarse = globalThis.matchMedia?.("(pointer: coarse)").matches ?? false;
    if (!swipeBackWanted(getPlatform().kind, navigator as Navigator & { standalone?: boolean }, coarse)) return () => undefined;
    let from: { id: number; x: number; y: number; t: number; rtl: boolean; is: "wait" | "swipe" } | null = null;
    const start = (e: TouchEvent) => {
      const t = e.touches.length === 1 ? e.changedTouches[0] : undefined;
      from = null;
      if (!t || !untrack(covers)) return;
      const rtl = getComputedStyle(el).direction === "rtl";
      if ((rtl ? innerWidth - t.clientX : t.clientX) > EDGE_PX) return;
      // What keeps a touch for itself (a zoomed picture, a page), and what is scrolled sideways, keeps this one.
      for (const n of e.composedPath()) {
        if (n === el) break;
        if (!(n instanceof Element)) continue;
        if (n.matches("[data-no-swipe-back], input, textarea, select, [role=slider]") || (n.scrollWidth > n.clientWidth + 1 && Math.abs(n.scrollLeft) > 1)) return;
      }
      from = { id: t.identifier, x: t.clientX, y: t.clientY, t: e.timeStamp, rtl, is: "wait" };
    };
    const moved = (e: TouchEvent) => {
      const t = from && Array.from(e.changedTouches).find((c) => c.identifier === from!.id);
      return t && from ? { dx: (from.rtl ? -1 : 1) * (t.clientX - from.x), dy: t.clientY - from.y } : null;
    };
    const move = (e: TouchEvent) => {
      const m = moved(e);
      if (!m || !from) return;
      if (from.is === "wait") {
        const read = readMove(m.dx, m.dy);
        if (read === "scroll") return void (from = null);
        if (read === "wait") return;
        from.is = "swipe";
      }
      if (e.cancelable) e.preventDefault();
    };
    const end = (e: TouchEvent) => {
      const m = moved(e);
      const was = from;
      from = null;
      if (m && was?.is === "swipe" && goesBack(m.dx, m.dx / Math.max(1, e.timeStamp - was.t), innerWidth)) toList();
    };
    const cancel = () => void (from = null);
    el.addEventListener("touchstart", start, { passive: true });
    // On the document: under a layer as large as the window (the toasts' host was one, `kit/Toast.tsx`) Chromium lets the
    // first moves go past a listener on the archive, and the page scrolls under the swipe. A finger begun elsewhere is not
    // its own (`from`).
    const moves = touchMoves(document, move, { late: false });
    el.addEventListener("touchend", end);
    el.addEventListener("touchcancel", cancel);
    return () => {
      el.removeEventListener("touchstart", start);
      moves.stop();
      el.removeEventListener("touchend", end);
      el.removeEventListener("touchcancel", cancel);
    };
  };
  // Android's Back, the same.
  onCleanup(
    holdSystemBack(
      () => paneEl,
      () => {
        if (!untrack(covers)) return false;
        toList();
        return true;
      },
    ),
  );

  const [rootEl, setRootEl] = createSignal<HTMLDivElement | null>(null, own);
  createEffect(rootEl, (el) => {
    if (!el) return;
    setWidth(el.clientWidth);
    measure();
    el.addEventListener("keydown", onKey);
    const ro = typeof ResizeObserver === "function" ? new ResizeObserver(() => (setWidth(el.clientWidth), measure())) : null;
    ro?.observe(el);
    if (rowsEl) ro?.observe(rowsEl);
    return () => {
      el.removeEventListener("keydown", onKey);
      ro?.disconnect();
    };
  });
  // On the archive, not the file's pane: a swipe begun as the file still slides in is the archive's too.
  // Only while a file covers the list: with nothing to go back from, the page has no listener of its own.
  const swiped = createMemo(() => (covers() ? rootEl() : null));
  createEffect(swiped, (el) => (el ? swipes(el) : undefined));

  // ------------------------------------------------------------------------------------------------------- drawn
  const factsLine = () => (
    <div class="dlva-facts">
      <span role="status">
        <Figures of={facts()} />
      </span>
      <Show when={tree().hidden > 0}>
        <button type="button" class="dla-tool dlva-hidden" aria-pressed={noise() || tree().onlyNoise ? "true" : "false"} disabled={tree().onlyNoise} onClick={() => setNoise((v) => !v)}>
          {tr("deliverables.archive.hidden", { n: count(tree().hidden) })}
        </button>
      </Show>
    </div>
  );
  return (
    <div class="dla dlva" data-layout={layout()} data-covered={covers() ? "" : undefined} data-no-swipe-back={covers() ? "" : undefined} ref={(el: HTMLDivElement) => void ((root = el), setRootEl(el))}>
      <Show when={layout() !== "single"}>
        <section class="dlva-list" data-on={split() ? "panel" : "ground"} aria-label={tr("deliverables.archive.contents")} inert={covers()}>
          <div class="dlva-head dlva-lhead">
            <Show when={fieldShown()} fallback={factsLine()}>
              <span class="dla-field dlva-field">
                <Glyph i="i-search" />
                <input type="search" placeholder={tr("deliverables.grid.filter")} aria-label={tr("deliverables.archive.filterFiles")} autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" value={untrack(query)} ref={(el: HTMLInputElement) => (fieldEl = el)} onInput={(e) => search(e.currentTarget.value)} />
                <FieldClear />
              </span>
            </Show>
          </div>
          <div class="dlva-rows" role={filters() ? "listbox" : "tree"} aria-label={tr("deliverables.archive.filesIn", { name: props.view.deliverable.name })} ref={(el: HTMLDivElement) => (rowsEl = el)} onScroll={measure}>
            <Show when={rows().length > 0} fallback={<p class="dlva-none">{tr("deliverables.library.noMatch")}</p>}>
              <div class="dlva-run" role="presentation" data-flat={filters() ? "" : undefined} style={{ "--_n": String(rows().length) }}>
                <For each={drawn()}>
                  {(id) => (
                    <RowView id={id} rows={rows} places={places} words={words} flat={filters} folders={hasFolders} open={open} chosen={chosen} stop={stop} locked={locked} onPress={() => show(id, "press")} />
                  )}
                </For>
              </div>
            </Show>
          </div>
          <Show when={fieldShown()}>{factsLine()}</Show>
        </section>
      </Show>
      <Show when={paneShown()}>
        <section class="dlva-preview" role="region" aria-label={entry()?.path ?? props.a.label()} ref={(el: HTMLElement) => (paneEl = el)}>
          <Show when={entry()} fallback={<div class="dlva-body"><Card icon="i-box" line={props.a.label()} tokens={[archive.more ? many(archive.more, "item") : many(tree().counts.files, "file")]} /></div>}>
            {(e) => <EntryPane view={props.view} archive={archive} entry={e()} contents={covers() ? toList : null} title={(el) => (titleEl = el)} save={save} saving={(x) => saving().has(x.id)} from={props.a} saveMost={saveMost()} alone={single()} asked={() => reading() || single()} skip={() => (setSkipped(true), setChosen(null))} />}
          </Show>
        </section>
      </Show>
    </div>
  );
}

/** One row of the list: a folder or a file of the tree, or (`flat`) a file the filter found, its folder under its name. */
function RowView(props: {
  id: string;
  rows: () => Row[];
  places: () => Map<string, number>;
  words: () => string[];
  flat: () => boolean;
  folders: () => boolean;
  open: () => ReadonlySet<string>;
  chosen: () => string | null;
  stop: () => string | null;
  locked: () => boolean;
  onPress: () => void;
}): JSX.Element {
  const id = untrack(() => props.id);
  // A row on its way out is asked for once more after the list has let go of it: it is as it last was.
  let last: { row: Row; i: number } = { row: untrack(props.rows)[untrack(props.places).get(id) ?? 0]!, i: 0 };
  const cur = createMemo(() => {
    const i = props.places().get(id);
    return i === undefined ? last : (last = { row: props.rows()[i]!, i });
  });
  const node = () => cur().row.node;
  const entry = () => node().entry;
  const link = () => !node().folder && entry()!.kind === "link";
  const marked = (text: string) => <For each={marksIn(text, props.words())}>{(r) => (r.on ? <b>{r.text}</b> : <>{r.text}</>)}</For>;
  const folder = () => folderOf(node().path);
  const ending = createMemo(() => nameParts(node().name));
  return (
    <div
      class="dlva-row"
      role={props.flat() ? "option" : "treeitem"}
      data-id={id}
      data-noise={node().noise ? "" : undefined}
      data-link={link() ? "" : undefined}
      aria-label={props.flat() ? node().path : undefined}
      aria-level={props.flat() ? undefined : cur().row.depth + 1}
      aria-setsize={cur().row.of}
      aria-posinset={cur().row.at}
      aria-selected={props.chosen() === id ? "true" : "false"}
      aria-expanded={props.flat() || !node().folder ? undefined : props.open().has(id) ? "true" : "false"}
      aria-disabled={link() ? "true" : undefined}
      tabindex={props.stop() === id ? 0 : -1}
      title={node().path}
      style={{ "--_i": String(cur().i), "--_d": String(props.flat() ? 0 : cur().row.depth) }}
      onClick={() => props.onPress()}
    >
      <Show when={props.folders()}>
        <span class="dlva-chev">
          <Show when={node().folder}>
            <Glyph i="i-chev" />
          </Show>
        </span>
      </Show>
      <Glyph i={node().folder ? "i-folder" : link() ? "i-link" : entryGlyph(node().path)} class="ic dlva-ic" />
      <span class="dlva-names">
        <bdi class="dlva-name" dir="auto">
          <Show when={!props.flat() && !node().folder && ending().ext} fallback={props.flat() ? marked(nameOf(node().path)) : node().name}>
            <span class="dlva-stem">{ending().stem}</span>
            <span class="dlva-ext">{ending().ext}</span>
          </Show>
        </bdi>
        <Show when={props.flat() && folder()}>
          <span class="dlva-in">
            <bdi dir="ltr">{marked(folder())}</bdi>
          </span>
        </Show>
      </span>
      <Show when={!node().folder}>
        <Show when={entry()!.encrypted && !props.locked()}>
          <Glyph i="i-lock" class="ic dlva-lock" />
        </Show>
        <span class="dlva-size">
          <bdi dir="ltr">{link() ? tr("deliverables.archive.link") : sizeWords(entry()!.size)}</bdi>
        </span>
      </Show>
    </div>
  );
}
