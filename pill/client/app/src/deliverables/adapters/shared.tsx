// What the adapters share on screen: a file's bytes read once per address (bounded, cancelled when the address changes
// or the adapter leaves), the calm notice a file that can't be drawn shows instead, a tool row's parts (a tool as its
// icon or its word, a group of tools, the rule between two groups), and the notes of one selector kind.

import { readHeldBounded } from "../localBytes";
import { useDeliverableHost, type DeliverableHost } from "../hostContext";
import { isTicketAddress } from "./remint";
import { decodeText } from "./textEdit";
import { aborted, isStop, lengthOf, sizeWords, throttled } from "../../files/progress";
import type { OnProgress, StreamProgress } from "../../files/progress";
import { StreamProgressBar } from "../../kit/StreamProgressBar";
import { Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { DeliverableNoteInfo, SelectorKind, SelectorOf } from "./types";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

export { sizeWords };

/**
 * A file's bytes as an adapter has them. `of`: only the file's start was read, of a file that large (a big table).
 * `big`: larger than the caller reads whole here (a text read a window at a time, a card's glimpse). `stopped`: the
 * reader pressed Cancel; read again when asked.
 */
export type Bytes =
  | { s: "wait" }
  | { s: "ok"; bytes: Uint8Array; of?: number }
  | { s: "big"; size: number }
  | { s: "stopped"; size: number | null }
  | { s: "no"; why: string; status?: number; dropped?: boolean };

/** What a file whose read broke off says (`Bytes` `dropped`): worth Try again. */
export const DROPPED = { get title() { return t("deliverables.load.thisFileDidntLoad"); }, get detail() { return t("deliverables.load.theConnectionMayHaveDropped"); } } as const;

/**
 * The bytes at `url`, at most `most` of them (past it the read stops and says how large it was), stopped by `signal` and
 * said as they come in (`onProgress`). A refused answer says its HTTP status, so a caller can tell an address that ran
 * out from a file that is gone.
 */
export async function fetchBounded(url: string, most: number, signal: AbortSignal, onProgress?: OnProgress): Promise<Bytes> {
  // Bytes held on this device (a line through a relay alone), or a stream or a range read over pill.link: read from
  // here, never fetched (`localBytes.ts` `readHeldBounded`): a stream's address is a token-bearing proxy, no CORS.
  const held = await readHeldBounded(url, most, signal, onProgress);
  if (held) return held;
  const res = await fetch(url, { signal, referrerPolicy: "no-referrer" });
  if (!res.ok) return { s: "no", why: res.status === 404 ? t("deliverables.load.thisFileIsntThereAnymore") : t("deliverables.load.thisFileCouldntBeRead"), status: res.status };
  return readBounded(res, most, signal, onProgress);
}

/** A response's body, read up to `most` bytes; past it, the read stops and says how large it was. */
async function readBounded(res: Response, most: number, signal: AbortSignal, onProgress?: OnProgress): Promise<Bytes> {
  const said = lengthOf(res);
  if (said !== null && said > most) {
    // Nothing of it is read: the body is let go, not left to download behind the notice.
    await res.body?.cancel().catch(() => undefined);
    return { s: "big", size: said };
  }
  const reader = res.body?.getReader();
  if (!reader) {
    const buf = new Uint8Array(await res.arrayBuffer());
    return buf.byteLength > most ? { s: "big", size: buf.byteLength } : { s: "ok", bytes: buf };
  }
  // Its size said: read straight into place, so a large file is never held twice. Grown where it was not, or was wrong.
  let out = new Uint8Array(said ?? 64 << 10);
  let total = 0;
  for (;;) {
    if (signal.aborted) throw aborted();
    const { done, value } = await reader.read();
    if (done) break;
    if (total + value.byteLength > most) {
      await reader.cancel().catch(() => undefined);
      return { s: "big", size: total + value.byteLength };
    }
    if (total + value.byteLength > out.byteLength) {
      const grown = new Uint8Array(Math.max(out.byteLength * 2, total + value.byteLength));
      grown.set(out.subarray(0, total));
      out = grown;
    }
    out.set(value, total);
    total += value.byteLength;
    onProgress?.({ loaded: total, total: said !== null && said >= total ? said : null });
  }
  return { s: "ok", bytes: total === out.byteLength ? out : out.slice(0, total) };
}

/** How a file's bytes are read from its address: `fetchBounded` with a most, or an adapter's own way. */
export type ReadBytes = (url: string, signal: AbortSignal, onProgress: OnProgress) => Promise<Bytes>;

/** A file's bytes as they are read (`useStream`): what is in, how far it has got while it is read, and its Cancel. */
export interface Stream {
  bytes: () => Bytes;
  /** How far the read under way has got; null before its first bytes, and once it ended. */
  progress: () => StreamProgress | null;
  /** Lets go of the read under way: `bytes` is then `stopped`. */
  cancel: () => void;
}

/**
 * The bytes at `url()` as `read` reads them, read again when the address changes, or when `again()` does (the same
 * address read afresh: Try again, Load after a Cancel, or a re-mint that gave the same address back); the read in
 * flight is cancelled. How far it has got is a signal of its own, so nothing drawn from the bytes wakes as they come in.
 */
export function useStream(url: () => string, read: ReadBytes, again?: () => number): Stream {
  const [state, setState] = createSignal<Bytes>({ s: "wait" }, { ownedWrite: true });
  const [progress, setProgress] = createSignal<StreamProgress | null>(null, { ownedWrite: true });
  let ctl: AbortController | undefined;
  onCleanup(() => ctl?.abort());
  // Memos: the read starts again only when the address itself (or the ask to read it again) changes, never when what
  // it is read from does. The pair is made anew only when one of the two memos changes.
  const address = createMemo(url);
  const turn = createMemo(() => again?.() ?? 0);
  createEffect(() => [address(), turn()] as const, ([u]) => {
    ctl?.abort();
    const mine = new AbortController();
    ctl = mine;
    setState({ s: "wait" });
    setProgress(null);
    if (!u) return void setState({ s: "no", why: t("deliverables.load.thisFileHasNoAddressTo") });
    const said = throttled((p) => !mine.signal.aborted && void setProgress(p));
    const land = (b: Bytes) => {
      said.stop();
      if (mine.signal.aborted) return;
      setState(b);
      setProgress(null);
    };
    read(u, mine.signal, said).then(land, (e: unknown) =>
      land(
        isStop(e)
          ? { s: "no", why: t("deliverables.load.stopped") }
          : // Read, but there is no room here for it: reading it again would find none either.
            e instanceof RangeError
            ? { s: "no", why: t("deliverables.load.notEnoughMemoryOnThisDevice") }
            : { s: "no", why: t("deliverables.load.thisFileCouldntBeRead"), dropped: true },
      ),
    );
  });
  const cancel = () => {
    if (untrack(state).s !== "wait") return;
    ctl?.abort();
    const at = untrack(progress);
    setState({ s: "stopped", size: at?.total ?? null });
    setProgress(null);
  };
  return { bytes: state, progress, cancel };
}

/** `useStream` of a file read whole, at most `most` bytes: its bytes alone. */
export function useBytes(url: () => string, most: number, again?: () => number): () => Bytes {
  return useStream(url, (u, signal, onProgress) => fetchBounded(u, most, signal, onProgress), again).bytes;
}

/**
 * Try again for a read that broke off part way (`dropped`: the line dropped, the machine went away), and the same by
 * itself once when a new line opens. `again(fresh)` reads the file anew: from the same address where it is held here (a
 * range read keeps the blocks it has), else from a fresh one the host mints (`fresh`), as a ticket may have run out
 * meanwhile. `follows` (the default): the reader reads again by itself when its address changes, so it is told only when
 * the host gave none or the same one.
 */
export function useReread(dropped: () => boolean, url: () => string, again: (fresh: string | null) => void, opts: { follows?: boolean; host?: Pick<DeliverableHost, "remintFileUrl" | "line"> | null } = {}): () => void {
  const host = opts.host !== undefined ? opts.host : useDeliverableHost();
  let gone = false;
  let minting = false;
  onCleanup(() => void (gone = true));
  const retry = () => {
    if (minting) return;
    const was = untrack(url);
    if (!host?.remintFileUrl || !isTicketAddress(was)) return again(null);
    minting = true;
    const done = (fresh: string | null) => {
      minting = false;
      if (!gone && (opts.follows === false || !fresh || fresh === was)) again(fresh);
    };
    void host.remintFileUrl().then(done, () => done(null));
  };
  createEffect(
    () => host?.line?.() ?? 0,
    () => {
      if (untrack(dropped)) retry();
    },
    { defer: true },
  );
  return retry;
}

/**
 * `useStream` with Try again for a read that broke off (`useReread`): `dropped` says it did. `retry` also reads one the
 * reader cancelled. `most`: the most read whole, or an adapter's own way of reading.
 */
export function useBytesAgain(url: () => string, most: number | ReadBytes): Stream & { dropped: () => boolean; retry: () => void } {
  const [turn, setTurn] = createSignal(0, { ownedWrite: true });
  const read: ReadBytes = typeof most === "number" ? (u, signal, onProgress) => fetchBounded(u, most, signal, onProgress) : most;
  const stream = useStream(url, read, turn);
  const dropped = () => {
    const b = stream.bytes();
    return b.s === "no" && !!b.dropped;
  };
  return { ...stream, dropped, retry: useReread(dropped, url, () => setTurn((n) => n + 1)) };
}

/** A file's text: UTF-8, or UTF-16 by its byte-order mark (the mark dropped). */
export const textOf = (bytes: Uint8Array): string => decodeText(bytes);

/** Where a file that can't be drawn says why, plainly, with an action when there is one. */
export function Notice(props: { title: string; detail?: string; action?: { label: string; run: () => void }; children?: JSX.Element }): JSX.Element {
  return (
    <div class="dla-notice" role="status">
      <p class="dla-notice-t">{props.title}</p>
      <Show when={props.detail}>
        <p class="dla-notice-d">{props.detail}</p>
      </Show>
      {props.children}
      <Show when={props.action}>
        {(a) => (
          <button type="button" class="btn dla-tool dla-notice-b" onClick={() => a().run()}>
            {a().label}
          </button>
        )}
      </Show>
    </div>
  );
}

/**
 * Download in a notice, for a file this app does not open here: the page card's own button, dimmed the same while the
 * file is read over the line. Nothing where the host offers no Download.
 */
export function NoticeDownload(): JSX.Element {
  const host = useDeliverableHost();
  return (
    <Show when={host?.download}>
      <div class="dlv-fallback-actions">
        <DownloadButton primary />
      </div>
    </Show>
  );
}

/** The host's own Download, on a card: the filled one where nothing else is pressed first. Nothing where the host offers none. */
function DownloadButton(props: { primary?: boolean }): JSX.Element {
  const host = useDeliverableHost();
  return (
    <Show when={host?.download}>
      <button type="button" class={props.primary ? "dlv-btn is-primary" : "dlv-btn"} data-download="" aria-disabled={host?.downloading?.() ? "true" : undefined} onClick={() => void host?.download?.()}>
        <Glyph i="i-dl" />
        {t("deliverables.download")}
      </button>
    </Show>
  );
}

/**
 * A file whose read broke off, as Pill Office's own card says it (`FallbackCard`, which this layer never imports: it
 * saves straight from an address, and a file here is saved by the host alone): why, then Try again, then Download.
 */
export function DroppedCard(props: { why: string; retry: () => void }): JSX.Element {
  return (
    <div class="dlv-fallback">
      <Glyph i="i-fault" class="ic dlv-fallback-i" />
      <div class="dlv-fallback-said" role="alert">
        <p class="dlv-fallback-why">{props.why}</p>
        <p class="dlv-fallback-next">{DROPPED.detail}</p>
      </div>
      <div class="dlv-fallback-actions">
        <button type="button" class="dlv-btn is-primary" onClick={() => props.retry()}>
          {t("deliverables.tryAgain")}
        </button>
        <DownloadButton />
      </div>
    </div>
  );
}

/**
 * A file still being read into a view: its own quiet words (`opening`, or a picture's own wait) until the read has run a
 * moment, then how far it has got, with Cancel. In a card (`inline`), whose crop is inert, the wait alone.
 */
export function Streaming(props: { name: string; progress: StreamProgress | null; onCancel?: () => void; opening?: string; wait?: JSX.Element; inline?: boolean }): JSX.Element {
  const wait = () => props.wait ?? <p class="dla-wait">{props.opening}</p>;
  // Until the first bytes are in there is nothing to draw a bar of: the wait stands.
  return (
    <Show when={!props.inline && props.progress !== null} fallback={wait()}>
      <StreamProgressBar class="dla-stream" progress={props.progress} label={props.name} onCancel={props.onCancel} fallback={wait()} />
    </Show>
  );
}

/**
 * What a file is, in a token each (its kind, its size), with what can be pressed: in a view's place while its bytes are
 * not read (the reader cancelled them, or they did not come), and in a card, whose crop is inert, the tokens alone.
 * `said`: what went wrong, in the kind's place.
 */
export function FileTile(props: { kind: string; size: number | null; icon?: string; said?: string | null; action?: { label: string; run: () => void }; download?: { run: () => void; busy: () => boolean }; inline?: boolean }): JSX.Element {
  const host = useDeliverableHost();
  /**
   * The caller's Download, where no surface lends one; else the surface's own, but beside another press only where the
   * surface's bar has none of its own: never the same button twice.
   */
  const save = () => props.download ?? (host?.download && !(props.action && host.downloadInBar?.()) ? { run: () => void host.download?.(), busy: () => !!host.downloading?.() } : null);
  const size = () => (props.size !== null && props.size > 0 ? sizeWords(props.size) : "");
  return (
    <div class={props.inline ? "dlv-fallback dla-tile" : "dlv-fallback dla-tile is-opened"}>
      <Glyph i={props.icon ?? "i-doc"} class="ic dlv-fallback-i" />
      <p class="dlv-fallback-why" role={props.said ? "alert" : undefined}>
        {props.said ?? props.kind}
      </p>
      <Show when={props.said || size()}>
        <p class="dlv-fallback-meta">
          <Show when={props.said}>
            <span>{props.kind}</span>
          </Show>
          <Show when={size()}>
            <span>{size()}</span>
          </Show>
        </p>
      </Show>
      <Show when={!props.inline && (props.action || save())}>
        <div class={props.action ? "dlv-fallback-actions is-pair" : "dlv-fallback-actions"}>
          <Show when={props.action}>
            {(a) => (
              <button type="button" class="dlv-btn is-primary" data-load="" onClick={() => a().run()}>
                {a().label}
              </button>
            )}
          </Show>
          <Show when={save()}>
            <button type="button" class={props.action ? "dlv-btn" : "dlv-btn is-primary"} data-download="" aria-disabled={save()?.busy() ? "true" : undefined} onClick={() => save()?.run()}>
              <Glyph i="i-dl" />
              {t("deliverables.download")}
            </button>
          </Show>
        </div>
      </Show>
    </div>
  );
}

/** Whether a label is only a symbol (`+`, `‹`, `−`): such a button is named by its `title`; a word names itself. */
const symbolOnly = (label: string): boolean => !/[\p{L}\p{N}]/u.test(label);

/** The marks that point somewhere (`turns.ts`, said here again: this layer imports nothing outside it). */
const TURNS = new Set(["i-chev", "i-back", "i-forward"]);
const TURNS_ALL = new Set([
  "i-go", "i-arrow-l", "i-open", "i-open-app", "i-out", "i-from", "i-fork", "i-pass", "i-reply", "i-undo", "i-redo", "i-sidebar",
  "i-beside", "i-menu", "i-words", "i-wrap", "i-bullets", "i-outline", "i-indent-less", "i-indent-more", "i-bubble",
]);

/** One of the sprite's icons (`design/sprite.svg`), drawn as the app draws them: this layer imports nothing outside it. */
export function Glyph(props: { i: string; class?: string }): JSX.Element {
  return (
    <svg class={props.class ?? "ic"} data-turns={TURNS.has(props.i) ? "" : TURNS_ALL.has(props.i) ? "all" : undefined} aria-hidden="true">
      <use href={`#${props.i}`} />
    </svg>
  );
}

/**
 * A search field's clear, right after its `<input>` in the same box: there while the field holds words (its placeholder
 * is gone, deliverables.css). A pointer's alone, as the browser's own is, which this stands in for: the keys clear a
 * field as they always do, so it takes no focus and is not read out.
 */
export function FieldClear(): JSX.Element {
  return (
    <button
      type="button"
      class="dlv-clear"
      data-tip={t("deliverables.sheet.clear")}
      tabindex={-1}
      aria-hidden="true"
      onMouseDown={(e: MouseEvent) => e.preventDefault()}
      onClick={(e: MouseEvent) => {
        e.preventDefault();
        const field = (e.currentTarget as HTMLElement).parentElement?.querySelector("input");
        if (!field) return;
        field.value = "";
        field.dispatchEvent(new Event("input", { bubbles: true }));
        field.focus({ preventScroll: true });
      }}
    >
      <Glyph i="i-x" />
    </button>
  );
}

/**
 * A tool row button, pressed or not. With an `icon` it is drawn as that glyph, and `label` is its accessible name and
 * its tip: the row reads as icons and still says every tool. Without one its visible word is its accessible name (so
 * a voice user can say what they see); `title` is then only its tooltip, and names it only when the label is a symbol.
 */
/** `does`: what it is for the sheet to find it by, in no language (`data-does`): its label is the app's words. */
export function Tool(props: { label: string; onClick: () => void; pressed?: boolean; disabled?: boolean; title?: string; icon?: string; does?: string; children?: JSX.Element }): JSX.Element {
  return (
    <button
      type="button"
      class={props.icon ? "dla-tool is-icon" : "dla-tool"}
      data-does={props.does}
      aria-pressed={props.pressed === undefined ? undefined : props.pressed ? "true" : "false"}
      disabled={props.disabled}
      title={props.title ?? (props.icon ? props.label : undefined)}
      aria-label={props.icon ? props.label : props.title && symbolOnly(props.label) ? props.title : undefined}
      onClick={() => props.onClick()}
    >
      <Show when={props.icon} fallback={props.children ?? props.label}>
        {(i) => <Glyph i={i()} />}
      </Show>
    </button>
  );
}

/**
 * Tools that belong together (a recording's transport, a model's view), named for a screen reader. `stepper`: a value
 * between its two steps (a page of its count, a zoom), drawn as one capsule with the steps concentric inside it.
 */
export function ToolGroup(props: { label: string; stepper?: boolean; children: JSX.Element }): JSX.Element {
  return (
    <div class={props.stepper ? "dla-group dla-stepper" : "dla-group"} role="group" aria-label={props.label}>
      {props.children}
    </div>
  );
}

/** The rule between two groups of tools. */
export function ToolSep(): JSX.Element {
  return <span class="dla-sep" aria-hidden="true" />;
}

/**
 * Whether a key event's target is a control that has its own keys (a button, a field, a list, a link): an adapter's
 * canvas shortcuts (Space, arrows) leave those alone.
 */
export function isControl(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el || typeof el.closest !== "function") return false;
  return !!el.closest("button, input, select, textarea, a[href], [contenteditable=''], [contenteditable='true'], [role='slider'], [role='button']");
}

/** The notes anchored by one selector kind, each with its selector narrowed and its canvas number. */
export function notesOfKind<K extends SelectorKind>(notes: readonly DeliverableNoteInfo[], kind: K): { note: DeliverableNoteInfo; sel: SelectorOf<K>; n: number }[] {
  const out: { note: DeliverableNoteInfo; sel: SelectorOf<K>; n: number }[] = [];
  notes.forEach((note, i) => {
    if (note.selector.kind === kind) out.push({ note, sel: note.selector as SelectorOf<K>, n: note.number ?? i + 1 });
  });
  return out;
}

/** Whether the surface's theme asks for dark drawing (dark chrome; documents themselves stay true paper). */
export const darkOf = (theme: "dark" | "light"): boolean => theme === "dark";

/**
 * A viewer's save state: these adapters never write the file's bytes (notes are the surface's to keep), so the word is
 * `readonly` for a read-only surface and `saved` otherwise, said once and again as it changes.
 */
export function useViewerSaveState(props: { readOnly: boolean; onSaveStateChange: (s: "saved" | "readonly") => void }): void {
  createEffect(
    () => props.readOnly,
    // `void`: an effect's return is its cleanup (Solid 2.0), and a setter passed as this callback returns a value.
    (ro) => void props.onSaveStateChange(ro ? "readonly" : "saved"),
  );
}

/** Pointer coordinates in an element as `[0, 1]` fractions of its box. */
export function fractionIn(el: Element, clientX: number, clientY: number): { x: number; y: number } {
  const r = el.getBoundingClientRect();
  return { x: r.width > 0 ? (clientX - r.left) / r.width : 0, y: r.height > 0 ? (clientY - r.top) / r.height : 0 };
}
