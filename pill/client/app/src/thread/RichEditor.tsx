// The composer's field: words with chips among them, each where it was put
// (an entity dragged in, picked or pasted as its id; a picture or a file
// uploaded; a file on a node), built on `@ui-sdk/solid/token-input`, which
// owns the editing: the caret steps over a chip, Backspace takes one whole,
// Cmd+Z steps back. Its value goes out as the wire's tokens in place
// (`composerModel.ts`). Code in the words is marked where it is typed
// (inline and fenced). What Enter does is the composer's (`onKeyDown`,
// `composerKeys.ts`); here a phone's Enter is a new line. A passage quoted
// from a thread or a deliverable is a chip too, on its own line where the
// caret stood (`insertQuote`): a press on it shows the whole passage and its
// comment, to change or take off.

import { isImeComposing } from "../kit/ime";
import { lateSheets } from "../kit/lateSheets";
import { Show, createEffect, createMemo, createSignal, getOwner, onCleanup, onSettled, runWithOwner, untrack } from "solid-js";
import { Portal } from "@solidjs/web";
import type { JSX } from "@solidjs/web";
import { TokenInput, TokenInputEditor, TokenInputToken, TokenInputTokenRemove, createTokenInputController } from "@ui-sdk/solid/token-input";
import type { TextRange, Token, TokenCodec, TokenInputValue } from "@ui-sdk/solid/token-input";
import { formatFileSize } from "@ui-sdk/solid/file-input";
import { Popover, PopoverContent } from "@ui-sdk/solid/popover";
import { NoteEditCard, flushNoteEdits, persistNoteEdits } from "./NoteEditCard";
import type { CloseHow } from "./NoteEditCard";
import { dictatingIn } from "../dictation/voiceHost";
import { Ic } from "../ui";
import { detectPasteKind, lineCount, pasteInfo, pasteMetrics, pasteOf, pastePreview } from "./smartPaste";
import { kindSaid, linesSaid, pasteSaid } from "./sentPaste";
import type { PasteKind } from "./smartPaste";
import type { PendingRef } from "../attach/format";
import { carriesOurs, carriesRef, clearOwnDrag, readRef } from "../attach/drag";
import { codeSpans, kindOfId } from "../attach/entityIds";
import { KIND_ICON } from "../asks/kindIcon";
import type { SecretKind } from "@pill/sync";
import { entityOf, openEntity, refOwn, refSymbol, rememberTitle, resolveIds, titleNow } from "../attach/entities";
import { RefIcon } from "../attach/RefMark";
import { CHIP_CHAR, KIND_WORDS, afterComposing, attChip, quoteChip, quoteOffset, shortQuote, refChip, changedSpan, flat, inOpenFence, isChip, makeCodec, pastedIds, pasteReplacement, serialize, spacedAt } from "./composerModel";
import type { Chip, ComposingEditor, Serialized, Value } from "./composerModel";
import { caretAt } from "./composerHistory";
import type { Caret } from "./composerHistory";
import { looksLikeImage } from "../attach/userText";
import { isPictureType } from "../deliverables/adapters/routing";
import { useKeptPicture } from "../md/LocalImage";
import { filesOf, pastedFiles } from "../attach/pastedFiles";
import { captureGhostFilePaste } from "../attach/webkitImagePaste";
import { UploadStopped } from "../attach/transfer";
import { UploadHandle, handleOf, localFiles, thumbs } from "./uploadSend";
import { fileIcon, fileKind } from "../attach/fileIcon";
import { openKeptFile, openLocalFile, openThreadFile, stopOpening } from "../files/threadFile";
import { chipOpenKeys, goneOpenKeys } from "./chipOpens";
import { carriedFiles } from "./turnInput";
import type { CarriedFile } from "./turnInput";
import { focusQuietly } from "../shell/focusBack";
import { holdReload } from "../shell/unsaved";
import { asJump, go, phone, place, settingsAt } from "../route";
import { appendedWords, consumeSharedFiles, onShareHandoff, takeSharedWordsHere } from "../platform/shareHandoff";
import type { HandoffPlace } from "../platform/shareHandoff";
import { onPark, useParked, whileShown } from "./parked";
import "../design/inline-composer.css";
import { t as say } from "../i18n/t";
import "../i18n/catalogs/en/composer";
import type { Key } from "../i18n/types";

/** What the composer does with its field. */
export interface EditorApi {
  /** The words as they go, each chip's token in place. */
  readonly value: string;
  /** Puts words in without it counting as typing (a draft given back, a queued message to edit). */
  load(text: string): void;
  serialized(): Serialized;
  /** Focuses the field: at its end, or (`keep`) where its caret stands, as after words put in at it, or at `at`. */
  focus(keep?: boolean, at?: TextRange | null): void;
  /** Where the caret stands, or last stood while the field had it; null when it never did. */
  caret(): TextRange | null;
  /** Words at the caret, spaced from what is around them (dictation). */
  insertText(words: string): void;
  /**
   * Words at the caret as a block (a `/` command's scaffold, a snippet): on lines of their own when they span several,
   * spaced as typed words when not. A `{{cursor}}` in them is taken out and the caret left there; else after them.
   * `cursor: false`: words put in as they are, a `{{cursor}}` in them kept as written (a paste put back).
   */
  insertBlock(words: string, opts?: { cursor?: boolean }): void;
  /** A chip at the caret, or at the end when the field has no caret. */
  insertChip(chip: Chip, at?: TextRange | null): void;
  /**
   * A quoted passage at the caret (else the end), on a line of its own, the caret on the line after it so the reply to
   * it is typed right under it. False when the field takes no chips now (a queued message edited).
   */
  insertQuote(excerpt: string, comment?: string): boolean;
  /** A long paste's chip at the caret (or over the selection), spaced as a chip dropped is. */
  insertPaste(chip: Chip): void;
  /**
   * A paste's chip (the one of `tokenId` when given, else the first of `pasteId`) replaced where it stands by `text`, as
   * a block of its own; an undo that puts the chip back while the words are as it left them (false: changed since).
   */
  replacePasteChip(pasteId: string, text: string, tokenId?: string): () => boolean;
  /** A paste's chip taken out where it stands; an undo that puts it back while the words are as it left them. */
  removePasteChip(pasteId: string, tokenId?: string): () => boolean;
  /** Uploads a file of any size and puts its chip at the caret, loading until the hub keeps it. */
  upload(file: File): void;
  /**
   * A file still being made (a pasted picture decoding): its chip at the caret now, loading until the file is made and
   * the hub keeps it; gone, with nothing said, when none comes of it.
   */
  uploadPending(file: Promise<File | null>): void;
  /** Empties the field once its words are sent: an undo never brings them back. */
  clearSent(): void;
  /**
   * The field's words and chips as they are, and the uploads its chips stand for (still on their way, or kept), handed to
   * a message sent with them (`uploadSend.ts`): emptying the field (`clearSent`) or closing it no longer stops them or
   * lets their pictures and bytes go.
   */
  /**
   * The words and chips as they stand, their uploads handed to the message sent with them, and where an insertion from
   * outside would go (`caret`, the caret's place in the flat words: words still being written down land there,
   * `spliceDictated`; null: the end).
   */
  detachForSend(): { value: Value; handles: UploadHandle[]; caret: number | null };
  /**
   * Words and chips given back (Edit on a message waiting on its files): after what the field holds, a blank line
   * between. `handles`: the uploads its chips stand for, still on their way (loading chips) or kept (the hub's chips):
   * the field holds them again, never started over, and lets each go with its chip.
   */
  restore(value: Value, handles: UploadHandle[]): void;
  /**
   * Words put in before what the field holds, a blank line between: what it holds stays as it is (its caret, or the
   * end of what is selected, its chips, those still uploading). Not counted as typing.
   */
  prepend(words: string): void;
  /**
   * The space typed before the caret taken out when nothing but space or the end follows it: a `/query` taken out of
   * `Note this /pin` leaves `Note this`, never a stray space.
   */
  dropSpaceBeforeCaret(): void;
  /** Whether the caret stands inside a fenced block still open. */
  inOpenFence(): boolean;
  /** A new line at the caret. */
  newline(): void;
  /** Where the caret stands: at the start, on the first or last line as drawn (a wrapped line is more than one). */
  caretPosition(): Caret;
  element(): HTMLElement | undefined;
}

// Pictures uploaded on this page and the files chips stand for, still on this device: `uploadSend.ts` (`thumbs`,
// `localFiles`), shared with the messages sent while their files upload.

// A long paste's token is a chip wherever this page holds the paste (`smartPaste.ts`).
const codec = makeCodec((_kind, id) => titleNow(id), pasteInfo) as unknown as TokenCodec;

/** The marks the field's code gets, from every field on screen (`::highlight(pill-code)`). */
const marked = new Map<object, Range[]>();
function paintMarks(): void {
  const reg = (globalThis as { CSS?: { highlights?: Map<string, unknown> } }).CSS?.highlights;
  const Make = (globalThis as { Highlight?: new (...r: Range[]) => unknown }).Highlight;
  if (!reg || !Make) return;
  const all = [...marked.values()].flat();
  if (all.length) reg.set("pill-code", new Make(...all));
  else reg.delete("pill-code");
}

/** Whether a part of the words is a chip that stands for something beside them (a long paste's stands for words). */
const carries = (seg: Value[number]): boolean => isChip(seg) && seg.type !== "paste";

/** Whether a node is a chip's host: one place in the words, its insides not words. */
const isHost = (n: Node): n is HTMLElement => n instanceof HTMLElement && (n.getAttribute("contenteditable") === "false" || n.hasAttribute("data-token-type") || n.tagName === "TOKEN-INPUT-HOST");

/** The field's words as the reader sees them (a chip one place), and where each text node starts in them. */
function wordsOf(root: HTMLElement): { text: string; nodes: Array<{ node: Text; at: number }> } {
  let text = "";
  const nodes: Array<{ node: Text; at: number }> = [];
  const walk = (el: Node) => {
    for (let n = el.firstChild; n; n = n.nextSibling) {
      if (n.nodeType === Node.TEXT_NODE) {
        nodes.push({ node: n as Text, at: text.length });
        text += (n as Text).data;
      } else if (isHost(n)) text += CHIP_CHAR;
      else if (n instanceof HTMLBRElement) text += "\n";
      else walk(n);
    }
  };
  walk(root);
  return { text, nodes };
}

/** The chip right before a collapsed caret in the field, past the editor's own invisible padding, or null. */
function hostBeforeCaret(root: HTMLElement): HTMLElement | null {
  const s = getSelection();
  if (!s?.rangeCount || !s.isCollapsed) return null;
  const r = s.getRangeAt(0);
  if (!root.contains(r.startContainer)) return null;
  let node: Node | null = r.startContainer;
  let offset = r.startOffset;
  // Step back over empty text and zero-width padding to the node before the caret.
  for (let guard = 0; node && guard < 50; guard++) {
    if (node.nodeType === Node.TEXT_NODE) {
      const before = (node as Text).data.slice(0, offset).replace(/[\u200B\uFEFF]/g, "");
      if (before.length) return null;
    } else if (offset > 0) {
      const child: Node = node.childNodes[offset - 1]!;
      if (isHost(child)) return child as HTMLElement;
      if (child.nodeType === Node.TEXT_NODE) {
        node = child;
        offset = (child as Text).data.length;
        continue;
      }
      if (child instanceof HTMLBRElement) {
        // The editor's own end-of-line sentinel is no line break of the member's: step over it.
        if (!child.hasAttribute("data-ui-sentinel")) return null;
        offset -= 1;
        continue;
      }
      node = child;
      offset = child.childNodes.length;
      continue;
    }
    // At the start of this node: the one before it, in its parent.
    if (node === root) return null;
    const parent: Node | null = node.parentNode;
    if (!parent) return null;
    offset = Array.prototype.indexOf.call(parent.childNodes, node);
    node = parent;
    if (offset > 0 && isHost(parent.childNodes[offset - 1]!)) return parent.childNodes[offset - 1] as HTMLElement;
  }
  return null;
}

/** Ranges over the field's code, inline and fenced. */
function codeRanges(root: HTMLElement): Range[] {
  const words = wordsOf(root);
  if (!words.text.includes("`") && !words.text.includes("~~~")) return [];
  return rangesAt(words, codeSpans(words.text));
}

/** Ranges over places in the field's words, as the reader counts them (`wordsOf`). */
function rangesAt({ nodes }: { nodes: Array<{ node: Text; at: number }> }, places: readonly { start: number; end: number }[]): Range[] {
  const out: Range[] = [];
  const point = (offset: number): [Text, number] | null => {
    let lo = 0;
    let hi = nodes.length - 1;
    let best = -1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if (nodes[mid]!.at <= offset) (best = mid), (lo = mid + 1);
      else hi = mid - 1;
    }
    if (best < 0) return null;
    const { node, at } = nodes[best]!;
    return [node, Math.min(offset - at, node.data.length)];
  };
  for (const s of places) {
    const a = point(s.start);
    const b = point(s.end);
    if (!a || !b) continue;
    const r = document.createRange();
    try {
      r.setStart(a[0], a[1]);
      r.setEnd(b[0], b[1]);
      out.push(r);
    } catch {
      // A node gone between the walk and now: marked on the next change.
    }
  }
  return out;
}

/**
 * Puts the field's selection at `r`, by the editor's own count (`@ui-sdk/core`'s view: a chip one place, its zero-width
 * anchors none, its own end-of-line break none). The editor reads it back from the page's selection.
 */
function selectOffsets(root: HTMLElement, r: TextRange): void {
  const ZW = "\u200B";
  const sentinel = (n: Node | null) => n instanceof HTMLElement && n.hasAttribute("data-ui-sentinel");
  const lengthOf = (n: Node): number => {
    if (n.nodeType === Node.TEXT_NODE) return (n as Text).data.replaceAll(ZW, "").length;
    if (isHost(n)) return 1;
    if (sentinel(n)) return 0;
    if (n instanceof HTMLBRElement) return 1;
    let t = 0;
    n.childNodes.forEach((c) => (t += lengthOf(c)));
    return t;
  };
  const pointAt = (offset: number): [Node, number] => {
    let remaining = offset;
    for (const child of root.childNodes) {
      if (child.nodeType === Node.TEXT_NODE) {
        const data = (child as Text).data;
        const length = data.replaceAll(ZW, "").length;
        if (remaining <= length) {
          let index = data.startsWith(ZW) && data.length > 1 ? 1 : 0;
          for (let counted = 0; counted < remaining; index++) if (data[index] !== ZW) counted++;
          return [child, index];
        }
        remaining -= length;
      } else remaining -= lengthOf(child);
    }
    return [root, root.childNodes.length - (sentinel(root.lastChild) ? 1 : 0)];
  };
  const [a, ao] = pointAt(r.start);
  const [b, bo] = r.end === r.start ? [a, ao] : pointAt(r.end);
  getSelection()?.setBaseAndExtent(a, ao, b, bo);
}

/**
 * The top of the field's first drawn line and the bottom of its last, from its contents' boxes (words, chips and the
 * editor's own line breaks alike), or null when nothing is drawn (not on the page, or empty).
 */
function drawnBounds(root: HTMLElement): { top: number; bottom: number } | null {
  const r = document.createRange();
  r.selectNodeContents(root);
  let top = Infinity;
  let bottom = -Infinity;
  for (const b of r.getClientRects()) {
    if (!b.height) continue;
    top = Math.min(top, b.top);
    bottom = Math.max(bottom, b.bottom);
  }
  return top < bottom ? { top, bottom } : null;
}

/** An entity chip's title: what is known of it now, read again as answers come. */
function RefTitle(props: { id: string; label: string }): JSX.Element {
  createEffect(
    () => props.id,
    (id) => {
      if (entityOf(id) === undefined) void resolveIds([id]);
    },
  );
  return <>{entityOf(props.id)?.title || props.label}</>;
}

/** What a reference is, as it is drawn and read: `KIND_WORDS` keeps the English its chip is called by until its title is known. */
const KIND_SAYS = {
  project: "composer.box.kind.project",
  outcome: "composer.box.kind.outcome",
  item: "composer.box.kind.task",
  thread: "composer.box.kind.thread",
  ask: "composer.box.kind.ask",
  page: "composer.box.kind.page",
  wiki: "composer.box.kind.wiki",
  routine: "composer.box.kind.routine",
  board_post: "composer.box.kind.post",
  notice: "composer.box.kind.notice",
} as const satisfies Record<string, Key>;
const refSaid = (kind: string): string => say(Object.hasOwn(KIND_SAYS, kind) ? KIND_SAYS[kind as keyof typeof KIND_SAYS] : "composer.box.kind.ref");

/** A long paste's kind, by its mark. */
const PASTE_ICON: Record<PasteKind, string> = { Log: "i-term", JSON: "i-code", Code: "i-code", Markdown: "i-doc", Text: "i-doc" };

/** Whether a press landed on a chip's ×: that takes it off, never opens it. */
const onRemove = (e: Event) => e.target instanceof Element && !!e.target.closest(".icx");

/**
 * A vault entry's kind by its name, read from the vault (`useVaultKind`): null until it is, as it always was. The vault's
 * reader comes only when a chip asks, so an empty draft brings none of it.
 */
function useKeptKind(name: () => string | null): () => SecretKind | null {
  const owner = getOwner();
  const [read, setRead] = createSignal<(() => SecretKind | null) | null>(null, { ownedWrite: true });
  let asked = false;
  let gone = false;
  onCleanup(() => (gone = true));
  createEffect(name, (n) => {
    if (!n || asked) return;
    asked = true;
    void Promise.all([import("../settings/vaultParts"), lateSheets()]).then(
      ([m]) => {
        if (!gone) setRead(() => runWithOwner(owner, () => m.useVaultKind(name)));
      },
      () => (asked = false),
    );
  });
  return () => read()?.() ?? null;
}

/**
 * A chip in the field. A press on it opens what it stands for (`onOpen`); its ×, apart, takes it off. The press never
 * takes the caret from the field, so the draft stands as it was once what opened is closed.
 */
function ChipView(props: { token: Token; /** How the file goes, where that is known (`byPath`): the end of its title, and "by path" on it. */ goes?: string; onOpen: (chip: Chip, host: HTMLElement) => void }): JSX.Element {
  const t = () => props.token as Chip;
  if (props.token.type === "quote") return <QuoteView token={props.token} onOpen={props.onOpen} />;
  const kind = () => String(t().data?.kind ?? kindOfId(t().value) ?? "");
  const image = () => t().type === "att" && (isPictureType(String(t().data?.mime ?? "")) || looksLikeImage(t().label));
  const local = () => (t().type === "att" ? thumbs.get(t().value) || handleOf(t().value)?.thumb() || (t().data?.thumb as string | undefined) || "" : "");
  // A picture's chip read back (a draft opened again, its page's own copy gone): the hub's kept copy, small; its icon
  // until then, and if it cannot be shown.
  const kept = useKeptPicture(() => (image() && t().status !== "pending" && !local() ? t().value : null));
  // A picture that would not draw: its icon instead, for that address only (another, read later, is tried).
  const [brokenUrl, setBrokenUrl] = createSignal("", { ownedWrite: true });
  const rawThumb = () => local() || kept() || "";
  const thumb = () => {
    const u = rawThumb();
    return u && u !== brokenUrl() ? u : "";
  };
  // A large file on its way: how much of it is sent.
  const pct = () => (t().status === "pending" ? (handleOf(t().value)?.pct() ?? undefined) : undefined);
  // An upload starting is said once, by ui-sdk as the chip goes in ("Inserted attachment, uploading <name>", its own
  // regions on the page's body, from the chip's description `getTokenDescription`): never again here, and never from a
  // live region in the field, which would keep the field live (and editable) behind a modal.
  const mime = () => String(t().data?.mime ?? "");
  // A long paste's chip: drawn from the paste as it is now (its kind, its lines), changed in its editor or not.
  // Read once per change of its words (its kind, lines, size and first line), never per thing drawn from them.
  const paste = createMemo(() => {
    const p = t().type === "paste" ? pasteOf(t().value) : null;
    if (!p) return null;
    const found = detectPasteKind(p.text);
    return { label: pasteSaid(p.text), kind: kindSaid(found), count: ` ${linesSaid(lineCount(p.text))}`, icon: PASTE_ICON[found], title: `${pasteMetrics(p.text)}\n${pastePreview(p.text, 80)}` };
  });
  // A vault entry's chip: its kind's mark, from the chip as it was put in, else (a draft given back) from the vault.
  const vaultKind = useKeptKind(() => (t().type === "vault" ? t().value : null));
  const vaultIcon = () => KIND_ICON[(t().data?.kind as SecretKind | undefined) ?? vaultKind() ?? "generic"] ?? "i-lock";
  /** A reference called by its kind alone (no title known as it was put in) says it in the app's language. */
  const called = () => (t().type === "ref" && t().label === (KIND_WORDS[kind()] ?? "Reference") ? refSaid(kind()) : t().label);
  const name = () => paste()?.label ?? t().label;
  const icon = () => (t().type === "vault" ? vaultIcon() : t().type === "paste" ? (paste()?.icon ?? PASTE_ICON.Text) : t().type === "ref" ? refSymbol(kind(), t().value) : image() ? "i-image" : t().type === "att" ? fileIcon(t().label, mime()) : fileIcon(String(t().data?.path ?? t().label)));
  const title = () => {
    if (t().type === "paste") return paste()?.title;
    // The name an agent asks for it by, where it is called something else.
    if (t().type === "vault") return t().value === t().label ? undefined : t().value;
    if (t().type === "file") return String(t().data?.path ?? t().label);
    if (t().type !== "att") return undefined;
    const size = t().data?.size;
    const more = [typeof size === "number" ? formatFileSize(size) : "", props.goes ?? ""].filter(Boolean);
    return more.length ? [t().label, ...more].reduce((a, b) => say("composer.box.and", { a, b })) : undefined;
  };
  const what = () => (t().type === "ref" ? (KIND_WORDS[kind()] ?? "reference").toLowerCase() : fileKind(t().type === "att" ? t().label : String(t().data?.path ?? t().label), t().type === "att" ? mime() : ""));
  return (
    <TokenInputToken
      class="ich"
      data-type={t().type}
      data-kind={t().type === "ref" ? kind() : undefined}
      data-file={t().type === "ref" || t().type === "paste" || t().type === "vault" ? undefined : what()}
      data-opens=""
      data-pasted={t().data?.pasted ? "" : undefined}
      data-goes={props.goes ? "path" : undefined}
      title={title()}
      onPointerDown={(e: PointerEvent) => {
        // The field keeps its caret and focus: the editor never moves the caret onto the chip for this press.
        if (!onRemove(e)) e.preventDefault();
      }}
      onMouseDown={(e: MouseEvent) => {
        if (!onRemove(e)) e.preventDefault();
      }}
      onClick={(e: MouseEvent) => {
        if (onRemove(e) || e.button !== 0) return;
        e.preventDefault();
        e.stopPropagation();
        props.onOpen(t(), e.currentTarget as HTMLElement);
      }}
    >
      <Show when={thumb()} fallback={<RefIcon symbol={icon()} own={t().type === "ref" ? refOwn(kind(), t().value) : null} />}>
        <img class="icth" src={thumb()} alt="" decoding="async" draggable="false" onError={(e) => setBrokenUrl(e.currentTarget.getAttribute("src") ?? rawThumb())} />
      </Show>
      <span class="icht">
        <Show
          when={t().type === "ref"}
          fallback={
            // A paste's kind as the noun, its lines quieter; read whole as `Log 84 lines`.
            <Show when={paste()} fallback={t().label}>
              {(p) => (
                <>
                  {p().kind}
                  <span class="icht-m">{p().count}</span>
                </>
              )}
            </Show>
          }
        >
          <RefTitle id={t().value} label={called()} />
        </Show>
      </span>
      {/* A finger has no title to rest on: it says so on the chip, once it is there to go. */}
      <Show when={props.goes && t().status !== "pending"}>
        <span class="icby">{say("composer.box.byPath")}</span>
      </Show>
      <Show when={pct() !== undefined}>
        <span class="icpc" aria-hidden="true">
          {pct()}%
        </span>
      </Show>
      <Show when={t().status === "pending"}>
        <span class="icsp" aria-hidden="true" />
      </Show>
      <TokenInputTokenRemove class="icx" aria-label={t().type === "ref" ? say("composer.box.removeRef", { name: entityOf(t().value)?.title || called() }) : say("composer.box.removeOf", { name: name() })}>
        <Ic i="i-x" class="ic s" />
      </TokenInputTokenRemove>
    </TokenInputToken>
  );
}

/**
 * A quoted passage in the field: one line of it after a quote mark, a bubble when it carries a comment, and its ×. A
 * press on it (or Enter on it selected) shows the whole passage and its comment (`QuoteEdit`).
 */
function QuoteView(props: { token: Token; onOpen: (chip: Chip, host: HTMLElement) => void }): JSX.Element {
  const t = () => props.token as Chip;
  const comment = () => String(t().data?.comment ?? "");
  return (
    <TokenInputToken
      class="ich icq"
      data-type="quote"
      data-opens=""
      title={comment() ? `${say("composer.box.quoted", { q: shortQuote(t().label) })} \u00B7 ${shortQuote(comment())}` : say("composer.box.quoted", { q: shortQuote(t().label) })}
      onPointerDown={(e: PointerEvent) => {
        if (!onRemove(e)) e.preventDefault();
      }}
      onMouseDown={(e: MouseEvent) => {
        if (!onRemove(e)) e.preventDefault();
      }}
      onClick={(e: MouseEvent) => {
        if (onRemove(e) || e.button !== 0) return;
        e.preventDefault();
        e.stopPropagation();
        props.onOpen(t(), e.currentTarget as HTMLElement);
      }}
    >
      <span class="icqm" aria-hidden="true">
        {"\u201C"}
      </span>
      <span class="icht">{t().label}</span>
      <Show when={comment()}>
        <Ic i="i-bubble" class="ic s icqc" />
      </Show>
      <TokenInputTokenRemove class="icx" aria-label={say("composer.box.removeQuote", { name: shortQuote(t().label) })}>
        <Ic i="i-x" class="ic s" />
      </TokenInputTokenRemove>
    </TokenInputToken>
  );
}

/** A quote's popover: where it was opened from, and how (a press, or Enter on it selected). */
interface QuoteOpen {
  chip: Chip;
  anchor: HTMLElement;
  /** Whether the field had the focus as it opened: only then (and with a keyboard) is it given back. */
  hadFocus: boolean;
  openedBy: "pointer" | "keyboard";
}

/**
 * A quote opened from the field: the whole passage above its comment, changed in the same editor as a file's note
 * (`NoteEditCard`: several lines, typed or spoken, Save · Cancel · Remove). Escape lets the change go; a press outside
 * keeps a changed comment (as a send or a switch does) and closes; neither while its mic records.
 */
function QuoteEdit(props: {
  open: QuoteOpen;
  draft: string;
  autoFocus: boolean;
  onSave: (comment: string, how: CloseHow) => void;
  onCancel: (how: CloseHow) => void;
  onRemove: () => void;
  onPersist: (comment: string) => void;
}): JSX.Element {
  const chip = props.open.chip;
  const screen = () => (document.querySelector(".bd > .scr") as HTMLElement | null) ?? undefined;
  return (
    <Popover
      open={true}
      onOpenChange={(open: boolean, details?: { reason?: string }) => {
        if (open) return;
        // A recording under way holds it open: its words are still to land.
        if (dictatingIn(document.querySelector(".icq-pop"))) return;
        if (details?.reason === "escape-key") return props.onCancel("user");
        // Elsewhere: what it holds is kept, if changed, as another note opening or a send would keep it.
        if (!flushNoteEdits(props.draft)) return;
        // Nothing open to flush (already closed by its own press): closed with the words as they are.
        props.onCancel("flush");
      }}
    >
      <PopoverContent class="upop icq-pop" container={screen()} anchor={props.open.anchor} side="top" align="start" sideOffset={6} collisionPadding={phone() ? 16 : 8} aria-label={say("composer.box.quote")}>
        <NoteEditCard
          draft={props.draft}
          value={String(chip.data?.comment ?? "")}
          context={<q class="ctq nec-q">{chip.label}</q>}
          label={say("composer.box.quoteNote")}
          removeLabel={say("composer.box.removeQuote", { name: shortQuote(chip.label) })}
          enterSaves
          allowEmpty
          autoFocus={props.autoFocus}
          onSave={(text, _spoken, how) => props.onSave(text.trim(), how)}
          onCancel={(how) => props.onCancel(how)}
          onRemove={() => props.onRemove()}
          onPersist={(_key, text) => props.onPersist(text)}
        />
      </PopoverContent>
    </Popover>
  );
}

/**
 * `onChange`: the words as they go, on every change the member makes (typing, a paste, a drop, a chip taken off, an
 * undo); never for `load`. `onSubmit`: Enter outside an open fence, with no @ list open. `listing`: whether the @
 * list is open (its keys are the list's).
 */
export function RichEditor(props: {
  id?: string;
  label: string;
  /** The thread the words go to; none for a new discussion. What a chip opens is shown for it. */
  thread?: string | null;
  /** Whether comments on what a chip opens go on the thread's draft (a thread that takes messages). */
  messageable?: boolean;
  placeholder: string;
  kept: boolean;
  initial: string;
  onChange: (text: string) => void;
  onSubmit: () => void;
  onEscape?: () => void;
  onError: (why: string) => void;
  api: (api: EditorApi) => void;
  /** The composer's keys, first (Enter, Escape): what it handles (`preventDefault`) goes no further. */
  onKeyDown?: (e: KeyboardEvent) => void;
  /** The only pointer is a finger: Enter is a new line, Cmd/Ctrl+Enter sends. */
  touchOnly?: boolean;
  enterkeyhint?: string;
  /** The draft the field writes: a quote's comment open in its popover is kept with it (`flushNoteEdits`). */
  draft?: string;
  /** Whether chips may be added (not while a queued message is edited: its edit carries words only). */
  chips?: boolean;
  /** Whether an upload is still on its way, each time that changes. */
  onPending?: (pending: boolean) => void;
  /** The files its chips carry (still uploading too), each time they change: typed, given back or cleared. */
  onFiles?: (files: CarriedFile[]) => void;
  /** The files the turn is handed by their path, by id, as their chips and titles say it (`turnInput.ts`). */
  byPath?: ReadonlyMap<string, string>;
  /** Whether a reference dragged onto the words is taken (as a chip where it falls); left out, every one is. */
  onRefDrop?: (ref: PendingRef) => boolean;
  /** A long paste's chip opened (pressed, or Enter on it alone): its paste's id, and the chip's own. */
  onOpenPaste?: (pasteId: string, tokenId?: string) => void;
  /** A paste's chip taken off by a finger (its ×, Backspace), with an undo that puts it back while the words stand. */
  onPasteRemoved?: (undo: () => boolean) => void;
  /**
   * Words pasted with no file (`text/plain`), before the field takes them: true takes the paste whole (the field puts
   * nothing in), false leaves it to the field as any paste (Smart Paste, `smartPaste.ts`).
   */
  onTextPaste?: (text: string) => boolean;
  /**
   * Where the tags (`@Review`) stand in the field's words: each is drawn there as a capsule, under its own letters, so a
   * tag reads as one where it was written and nowhere else. They stay words: typed, cut and sent as before.
   */
  tagsIn?: (words: string) => readonly { start: number; end: number }[];
  children?: JSX.Element;
}): JSX.Element {
  const ctl = createTokenInputController();
  let el: HTMLElement | undefined;
  // Gone: a picture still being read from a paste is not uploaded into it.
  let disposed = false;
  onCleanup(() => (disposed = true));
  // An upload under way holds any reload by itself (`holdReload`): its chip is not kept in the draft, and nothing
  // resumes it. One hold per loading chip, let go once its work settles, or when the field goes.
  const holds = new Set<() => void>();
  const holdWhile = (work: Promise<unknown>) => {
    const release = holdReload(() => "sending");
    let held = true;
    const free = () => {
      if (!held) return;
      held = false;
      holds.delete(free);
      release();
    };
    holds.add(free);
    work.then(free, free);
  };
  onCleanup(() => [...holds].forEach((free) => free()));
  // The value after the last change, so a paste's part can be told from what was there.
  let last: Value = codec.parse(props.initial) as Value;
  // Set while the field is filled from outside, so it is not taken as typing.
  let loading = false;
  // The words `load` last put in, until the editor reports that change.
  let loaded: string | null = null;
  // Counts the loads, so one's end never lets go of the words of the next.
  let loadGen = 0;
  // What the editor holds; before it is on the page or once it is gone (a draft kept as the composer closes), the last
  // value it reported.
  const value = (): Value => {
    let v: unknown;
    try {
      v = ctl.getValue();
    } catch {
      v = undefined;
    }
    return Array.isArray(v) ? (v as Value) : last;
  };
  const text = () => serialize(value()).text;
  const chipsAllowed = () => props.chips !== false;

  // The quote a press opened (`QuoteEdit`): the chip it stands on, and how it was opened.
  const [quoteOpen, setQuoteOpen] = createSignal<QuoteOpen | null>(null, { ownedWrite: true });
  /** The chip with this editor id as it is now (its comment may have been kept since the popover opened). */
  const chipNow = (id: string) => value().find((seg) => isChip(seg) && seg.id === id) as Chip | undefined;
  /** A quote's comment, as it goes: one line (`citationBlock` makes a line break a space). */
  const setComment = (id: string, comment: string) => {
    const now = chipNow(id);
    const next = comment.replace(/\s*\n\s*/g, " ").trim();
    if (!now || String(now.data?.comment ?? "") === next) return;
    void ctl.updateToken(id, { data: { ...now.data, comment: next } } as never);
  };
  /**
   * The quote opened, given its comment again (in place: the token input keeps no undo step for it), taken off, or left
   * as it was. The caret goes back to the
   * field only on the member's own close, and only where it was there before (or the quote was opened by keyboard):
   * never on a touch screen whose field did not have it, so no keyboard rises for a close.
   */
  const quoteDone = (change: { comment: string } | "remove" | null, how: CloseHow = "user") => {
    const open = quoteOpen();
    setQuoteOpen(null);
    const id = open?.chip.id;
    if (!open || !id || disposed) return;
    if (change === "remove") void ctl.removeToken(id);
    else if (change) setComment(id, change.comment);
    if (how === "user" && el?.isConnected && ((open.hadFocus && !props.touchOnly) || open.openedBy === "keyboard")) focusQuietly(el, () => api.focus(!!lastSel));
  };
  // Where the caret last stood while the field had it: a pick, an upload or dictation made from a button (which takes
  // the focus) lands there, not at the end. Forgotten when the words are put in from outside.
  let lastSel: TextRange | null = null;
  const keepSel = () => {
    const sel = ctl.editor.selection();
    if (sel) lastSel = sel;
  };
  // Read a beat later: the editor takes the same event to update its own selection after this listener.
  let selTimer = 0;
  const onSelection = () => {
    // The editor has heard where its caret is: chips taken out from here on count from there (`settles`).
    caretFix = null;
    clearTimeout(selTimer);
    selTimer = window.setTimeout(keepSel, 0);
  };
  // A quote open on these words stands on the screen, not in the pane: kept with its draft and closed as the pane goes out
  // of sight, as it is with the field.
  onPark(useParked(), () => {
    if (!untrack(quoteOpen)) return;
    if (props.draft) persistNoteEdits(props.draft);
    setQuoteOpen(null);
  });
  whileShown(useParked(), () => {
    document.addEventListener("selectionchange", onSelection);
    return () => (clearTimeout(selTimer), document.removeEventListener("selectionchange", onSelection));
  });
  // And as the field loses the focus (a button, the picker's window): seen in the capture, before the editor lets go
  // of its caret.
  const onBlurCapture = () => keepSel();
  /** The caret of a selection: its end. The editor is given a caret by putting nothing in there (`ctl.insert("")`), and
   *  what it is given is taken out for it: a run of words selected would be lost. */
  const caretOf = (sel: TextRange): TextRange => ({ start: sel.end, end: sel.end });
  /** Where an insertion from outside goes: the caret, or where it last stood, else the end. */
  const insertionPoint = (): TextRange | null => {
    const sel = ctl.editor.selection() ?? lastSel;
    const len = flat(value()).length;
    return sel && sel.end <= len ? sel : null;
  };
  /** A chip put in at `at` (else the end), spaced from the words on either side. A long paste's goes in while a queued
   *  message is edited too: it goes as words. */
  const putChip = (chip: Chip, at: TextRange | null) => {
    if (!chipsAllowed() && chip.type !== "paste") return;
    if (chip.type === "ref") rememberTitle(chip.value, chip.label);
    const words = flat(value());
    const start = at?.start ?? words.length;
    const end = at?.end ?? words.length;
    const pre = start > 0 && !/\s/.test(words[start - 1]!) ? " " : "";
    const post = end < words.length && /\s/.test(words[end]!) ? "" : " ";
    const content = [pre, chip as unknown as Token, post].filter((x) => x !== "") as unknown as TokenInputValue;
    if (at) {
      ctl.insert(content as never, { at });
      lastSel = { start: at.start + pre.length + 1 + post.length, end: at.start + pre.length + 1 + post.length };
    } else ctl.insert(content as never, { at: "end" });
  };
  /**
   * The place in the words nearest a point (a drop): the caret's place whose drawn line holds the point, nearest it
   * across. None past a long draft, or when nothing is drawn: the end then.
   */
  const offsetNear = (x: number, y: number): number | null => {
    const len = flat(value()).length;
    if (len === 0 || len > 4000) return null;
    let best: number | null = null;
    let bestLine = Infinity;
    let bestAcross = Infinity;
    for (let o = 0; o <= len; o++) {
      const r = ctl.editor.rectAt(o);
      if (!r) continue;
      const h = Math.max(r.height, 1);
      const line = y < r.y ? r.y - y : y > r.y + h ? y - (r.y + h) : 0;
      const across = Math.abs(x - r.x);
      if (line < bestLine - 0.5 || (Math.abs(line - bestLine) <= 0.5 && across < bestAcross)) {
        best = o;
        bestLine = line;
        bestAcross = across;
      }
    }
    return best;
  };
  /** Content put in at the caret (or the end): the caret then stands after it. */
  const putIn = (content: string | Token | TokenInputValue, length: number) => {
    const at = insertionPoint();
    if (at) {
      ctl.insert(content as never, { at });
      lastSel = { start: at.start + length, end: at.start + length };
    } else ctl.insert(content as never, { at: "end" });
  };

  // The uploads this field holds (`uploadSend.ts`), by their loading chip's id: their pictures and bytes are let go once
  // their chip is gone (taken off, cut, sent), and all of them as it closes. One handed to a message sent with it
  // (`detachForSend`) is that message's from then on.
  const ownHandles = new Map<string, UploadHandle>();
  /** A chip gone: the upload it stood for (by its own id or the hub's) let go, once neither id is in the words. */
  const letGo = (attId: string, kept: ReadonlySet<string>) => {
    for (const h of ownHandles.values()) {
      const r = h.resolved()?.id;
      if (h.id !== attId && r !== attId) continue;
      if (kept.has(h.id) || (r && kept.has(r))) return;
      ownHandles.delete(h.id);
      if (h.owner === "editor") h.cancel();
      return;
    }
  };
  onCleanup(() => {
    // The field closing (its thread left, the composer gone): what its chips were opening stops with it, files a thread
    // names and a restored draft's kept chips as well as uploads (`chipOpens.ts`); first, while its uploads are held.
    for (const key of chipOpenKeys(last.filter(isChip) as Chip[], props.thread ?? null, (id) => localFiles.get(id))) stopOpening(key);
    for (const h of ownHandles.values()) if (h.owner === "editor") h.cancel();
    ownHandles.clear();
  });
  /**
   * Opens what a chip stands for: an upload from its bytes here when it has them (at once, even while it is on its
   * way), else the hub's copy; a file on a node where it is; an entity where it lives.
   */
  const openChip = (chip: Chip, host?: HTMLElement) => {
    if (chip.type === "paste") return void props.onOpenPaste?.(chip.value, chip.id);
    // Its page in the vault, a jump as a reference's is: the draft stays as it was.
    if (chip.type === "vault") return void asJump(() => go(settingsAt("vault", chip.value)));
    if (chip.type === "quote") {
      const at = host ?? (chip.id ? el?.querySelector<HTMLElement>(`[data-token-id="${CSS.escape(chip.id)}"]`) : null);
      // One open already (another quote's, a file's note): what it holds is kept first; never from under a recording.
      if (!at || (props.draft && !flushNoteEdits(props.draft))) return;
      const hadFocus = !!el && el.contains(document.activeElement);
      setQuoteOpen({ chip, anchor: at, hadFocus, openedBy: host ? "pointer" : "keyboard" });
      return;
    }
    const thread = props.thread ?? null;
    const messageable = props.messageable !== false && !!thread;
    if (chip.type === "ref") return void openEntity(String(chip.data?.kind ?? kindOfId(chip.value) ?? ""), chip.value);
    if (chip.type === "file") {
      const path = String(chip.data?.path ?? "");
      const node = String(chip.data?.node ?? "");
      if (path) void openThreadFile(thread, path, messageable, node ? { node } : {});
      return;
    }
    if (chip.type !== "att") return;
    const attId = /^att_[0-7][0-9A-HJKMNP-TV-Z]{25}$/.test(chip.value) ? chip.value : null;
    const file = localFiles.get(chip.value);
    if (file) return void openLocalFile(file, { name: chip.label, attId, thread, messageable });
    if (attId) void openKeptFile(thread, attId, chip.label, messageable);
  };
  /**
   * The one chip the selection holds and nothing else (Shift+Arrow over it, a drag, or select-all): Enter or Space
   * opens it, as a press does. A caret, words beside it, or two chips: none, and the keys are the field's.
   */
  const selectedChip = (): Chip | null => {
    const sel = ctl.editor.selection();
    if (!sel) return null;
    const start = Math.min(sel.start, sel.end);
    if (Math.max(sel.start, sel.end) - start !== 1) return null;
    let at = 0;
    for (const seg of value()) {
      if (at === start) return isChip(seg) ? (seg as Chip) : null;
      at += isChip(seg) ? 1 : seg.length;
      if (at > start) return null;
    }
    return null;
  };
  const attIds = (v: Value) => new Set(v.flatMap((seg) => (isChip(seg) && seg.type === "att" ? [seg.value] : [])));

  // What was last sent from this field: undo stops short of bringing it back.
  let sentText: string | null = null;
  // Whether those words were put back since (the message refused, or taken back to edit): they are the member's again, and
  // an undo may reach them, such as after all of them were deleted.
  let sentBack = false;
  const putBack = (words: string) => {
    if (words && words === sentText) sentBack = true;
  };
  // At the send's floor: nothing typed since the field was emptied by a send (or all of it undone). An undo from here
  // would step back into the sent words, and is refused.
  let atFloor = false;
  // Whether an upload is on its way, as last said.
  let wasPending = false;
  const sayPending = () => {
    const now = serialize(value()).pending;
    if (now !== wasPending) {
      wasPending = now;
      props.onPending?.(now);
    }
  };

  // The files its chips carry, as last said.
  let filesSaid = "[]";
  const sayFiles = (now: Value = value()) => {
    const files = carriedFiles(now);
    const key = JSON.stringify(files);
    if (key === filesSaid) return;
    filesSaid = key;
    props.onFiles?.(files);
  };

  // The tags' capsules: one box a drawn line of each, in the words' own coordinates, on a layer under them.
  let caps: HTMLElement | undefined;
  const paintTags = () => {
    if (!el || !caps) return;
    const words = props.tagsIn ? wordsOf(el) : null;
    const at = words ? (props.tagsIn!(words.text) ?? []) : [];
    if (!at.length) {
      if (caps.firstChild) caps.replaceChildren();
      return;
    }
    const box = (caps.parentElement ?? el).getBoundingClientRect();
    const put: HTMLElement[] = [];
    for (const r of rangesAt(words!, at))
      for (const b of r.getClientRects()) {
        if (b.width < 1) continue;
        const cap = document.createElement("i");
        cap.className = "rte-tag";
        cap.style.cssText = `left:${b.left - box.left}px;top:${b.top - box.top + el.scrollTop}px;width:${b.width}px;height:${b.height}px`;
        put.push(cap);
      }
    caps.replaceChildren(...put);
    caps.style.transform = `translateY(${-el.scrollTop}px)`;
  };
  const mark = () => {
    if (!el) return;
    marked.set(api, codeRanges(el));
    paintMarks();
    paintTags();
  };
  let marking = 0;
  const markSoon = () => {
    cancelAnimationFrame(marking);
    marking = requestAnimationFrame(mark);
  };
  onCleanup(() => {
    cancelAnimationFrame(marking);
    marked.delete(api);
    paintMarks();
  });
  // The tags follow what makes one (the roles read in, a tag picked), the field's width and its scroll.
  createEffect(
    () => props.tagsIn,
    () => markSoon(),
  );
  const onFieldScroll = () => {
    if (caps && el) caps.style.transform = `translateY(${-el.scrollTop}px)`;
  };
  const sized = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => markSoon());
  onCleanup(() => sized?.disconnect());

  /** A paste's ids that resolve, made chips in place: one undo step, so Cmd+Z gives the raw ids back. */
  const chipPaste = (before: Value, after: Value) => {
    const span = changedSpan(before, after);
    if (span.end <= span.start) return;
    const ids = pastedIds(after, span);
    if (!ids.length || !chipsAllowed()) return;
    const pasted = (cur: Value) => flat(cur).slice(0, span.end) === flat(after).slice(0, span.end);
    void resolveIds(ids.map((f) => f.id)).then((resolved) => {
      const cur = value();
      // Edited before the answer came, anywhere, or the caret moved off the paste's end: its words are left as they
      // are, so the caret never jumps back to it under the member's typing.
      // The composer gone meanwhile: nothing to put in.
      if (!el?.isConnected) return;
      if (!resolved.size || !pasted(cur) || flat(cur) !== flat(after)) return;
      const focused = ctl.editor.selection();
      const sel = focused ?? lastSel;
      if (sel && (sel.start !== span.end || sel.end !== span.end)) return;
      const r = pasteReplacement(cur, span, resolved);
      if (!r) return;
      for (const [id, e] of resolved) rememberTitle(id, e.title);
      ctl.insert(r.content as unknown as TokenInputValue, { at: r.range });
      // Made while the field was away: where its caret stood moves left by what the chips took in.
      if (!focused && lastSel) {
        const end = r.range.start + flat(r.content).length;
        lastSel = { start: end, end };
      }
    });
  };

  // The editor a loading chip's answer waits on while it composes a word (`afterComposing`); none once the field is
  // gone (the controller no longer has one).
  const composer = (): ComposingEditor | undefined => {
    const ed = disposed ? undefined : (ctl.editor as Partial<ComposingEditor> | undefined);
    return typeof ed?.composing === "function" ? (ed as ComposingEditor) : undefined;
  };
  /** Where the chip standing for `chipId` is in the words, by the editor's count; -1 when it is gone. */
  const chipOffset = (chipId: string): number => {
    let at = 0;
    for (const seg of value()) {
      if (isChip(seg) && seg.value === chipId) return at;
      at += isChip(seg) ? 1 : seg.length;
    }
    return -1;
  };
  // Chips taken out one after another (pictures that came to nothing) before the editor has heard where its caret
  // went: counted from where the caret stood before the first, each moving it back once.
  let caretFix: { was: TextRange; start: number; end: number; queued: boolean } | null = null;
  /**
   * A loading chip's answer (`afterComposing`). One that comes to nothing takes the chip out (`@ui-sdk/core`'s pending
   * token), which leaves the caret where it stood by count: a place past the member's when the chip stood before it,
   * so the next key would land a character on. The caret, or where it last stood, goes back between the same
   * characters.
   */
  const settles = (chipId: string, work: Promise<Record<string, unknown>>) => {
    const answer = afterComposing(work, composer);
    // Heard before the editor's own handler (put on later, by `insert`): the chip still stands here.
    answer.catch(() => {
      if (disposed) return;
      const at = chipOffset(chipId);
      if (at < 0) return;
      const sel = ctl.editor.selection();
      if (!sel) {
        if (lastSel) lastSel = { start: lastSel.start > at ? lastSel.start - 1 : lastSel.start, end: lastSel.end > at ? lastSel.end - 1 : lastSel.end };
        return;
      }
      if (!caretFix || caretFix.was.start !== sel.start || caretFix.was.end !== sel.end) caretFix = { was: sel, start: sel.start, end: sel.end, queued: false };
      const fix = caretFix;
      if (fix.end <= at) return;
      if (fix.start > at) fix.start--;
      fix.end--;
      if (fix.queued) return;
      fix.queued = true;
      // After the editor has taken the chip out and put its caret back by count; unless the member moved it meanwhile.
      queueMicrotask(() => {
        fix.queued = false;
        const now = disposed ? null : ctl.editor.selection();
        if (!el?.isConnected || !now || now.start !== fix.was.start || now.end !== fix.was.end) return;
        selectOffsets(el, { start: fix.start, end: fix.end });
      });
    });
    return answer;
  };

  /** Whether a chip with this value stands in the words. */
  const standing = (id: string) => value().some((seg) => isChip(seg) && seg.value === id);
  /**
   * The field holds an upload: it stops once its chip is taken off, the field closes or takes no more chips, while the
   * field holds it; a failure is said here, and the chip goes (the token input drops a chip whose work fails).
   */
  const own = (h: UploadHandle, inserted: () => boolean) => {
    h.owner = "editor";
    ownHandles.set(h.id, h);
    h.editorStopped = () => disposed || (!!el && !el.isConnected) || !chipsAllowed() || (inserted() && !standing(h.id));
    h.done().then(
      () => {},
      (e: unknown) => {
        // Handed to a message sent with it: the message says what became of it.
        if (h.owner !== "editor" || !ownHandles.has(h.id)) return;
        ownHandles.delete(h.id);
        h.release();
        // Stopped on purpose (its chip taken off, the composer gone), or a picture that came to nothing: nothing to say.
        if (e instanceof UploadStopped) return;
        props.onError(e instanceof Error && e.message ? e.message : say("composer.upload.notOne", { name: h.name() }));
      },
    );
    // Settled either way: whether one is still on its way is said again once the chip has its answer.
    const settled = () => (sayPending(), sayFiles());
    void h.done().then(
      () => queueMicrotask(settled),
      () => queueMicrotask(settled),
    );
  };

  /** Uploads a file of any size: its chip at the caret, loading until the hub keeps it (`UploadHandle`). */
  const upload = (file: File) => {
    if (!chipsAllowed()) return;
    const mime = file.type || "application/octet-stream";
    const h = new UploadHandle(file);
    // Its chip is in the words from here on; taken off (or the field gone), nothing more of it is sent.
    let inserted = false;
    own(h, () => inserted);
    holdWhile(h.done());
    const at = insertionPoint();
    ctl.insert({ ...attChip(h.id, file.name, mime), data: { mime, thumb: h.thumb(), size: file.size } } as unknown as Token, { at: at ?? "end", resolve: settles(h.id, h.chipWork()) });
    inserted = true;
    if (at) lastSel = { start: at.start + 1, end: at.start + 1 };
    sayPending();
  };

  /**
   * A file on its way (a pasted picture decoding, `webkitImagePaste.ts`): its chip at the caret at once, loading, so a
   * send waits for it, words typed meanwhile go after it and pastes keep their order. Once the file is made it goes up
   * as `upload` sends any; none made, the field gone, chips no longer allowed or its chip taken off: the chip goes,
   * with nothing said.
   */
  const uploadPending = (made: Promise<File | null>) => {
    if (!chipsAllowed()) return;
    const h = new UploadHandle(made, { name: "pasted-image.png", mime: "image/png" });
    let inserted = false;
    own(h, () => inserted);
    // Held from the loading chip on, through the upload once the file is made.
    holdWhile(h.done());
    const at = insertionPoint();
    ctl.insert({ ...attChip(h.id, "pasted-image.png", "image/png"), data: { mime: "image/png" } } as unknown as Token, { at: at ?? "end", resolve: settles(h.id, h.chipWork()) });
    inserted = true;
    if (at) lastSel = { start: at.start + 1, end: at.start + 1 };
    sayPending();
  };

  /**
   * Words put in over `at` (else at the end) as a block: on lines of their own when they span several, spaced as typed
   * words when not. With `template`, a `{{cursor}}` in them is taken out and the caret left there; else after them.
   */
  const blockAt = (words: string, at: TextRange | null, template: boolean) => {
    const cur = flat(value());
    const marker = template ? words.indexOf("{{cursor}}") : -1;
    const body = template ? words.split("{{cursor}}").join("") : words;
    if (!body) return;
    const multi = body.includes("\n");
    const end = at?.end ?? cur.length;
    let start = at?.start ?? cur.length;
    // A block of lines starts a line of its own: the spaces typed before it on its line go.
    if (multi && cur.slice(0, start).trim()) start -= /[^\S\n]*$/.exec(cur.slice(0, start))![0].length;
    const before = cur.slice(0, start);
    const after = cur.slice(end);
    // A block of lines on lines of its own; a line of words spaced as typed words are.
    const pre = before && !(multi ? /\n[^\S\n]*$/ : /\s$/).test(before) ? (multi ? "\n" : " ") : "";
    const post = after && !(multi ? /^[^\S\n]*\n/ : /^\s/).test(after) ? (multi ? "\n" : " ") : "";
    ctl.insert(`${pre}${body}${post}` as never, { at: { start, end } });
    const caret = start + pre.length + (marker >= 0 ? marker : body.length);
    lastSel = { start: caret, end: caret };
    api.focus(true);
  };
  // Set while a paste's chip is replaced or taken out through the API (the composer says so itself).
  let apiEditing = false;
  /** Where a paste's chip stands, by the editor's count: the chip of `tokenId` first, else the first of `pasteId`. */
  const pasteChipAt = (pasteId: string, tokenId?: string): number | null => {
    const v = value();
    let at = 0;
    let first: number | null = null;
    for (const seg of v) {
      if (isChip(seg) && seg.type === "paste") {
        if (tokenId && seg.id === tokenId) return at;
        if (first === null && seg.value === pasteId) first = at;
      }
      at += isChip(seg) ? 1 : seg.length;
    }
    return first;
  };
  /**
   * A chip's × pressed, with the focus elsewhere: the × leaves it there (`TokenInputTokenRemove`), so the ⌘Z that brings
   * the chip back would go to something else. The words take it, the caret where it last stood; left alone on a finger's
   * screen, where that would raise the software keyboard (the composer offers an Undo there, `onPasteRemoved`).
   */
  const removedByPress = (before: Value, chip: Token) => {
    if (props.touchOnly || ctl.editor.selection()) return;
    let at = 0;
    for (const seg of before) {
      if (isChip(seg) && seg.id === chip.id) break;
      at += isChip(seg) ? 1 : seg.length;
    }
    if (lastSel) lastSel = { start: lastSel.start > at ? lastSel.start - 1 : lastSel.start, end: lastSel.end > at ? lastSel.end - 1 : lastSel.end };
    // Once the editor has taken the chip out: before any key can come.
    queueMicrotask(() => !disposed && el?.isConnected && !el.contains(document.activeElement) && focusQuietly(el, () => api.focus(true)));
  };
  /** The words and chips as they are, for an undo (each chip fresh: the editor gives it an id of its own). */
  const snapshot = (): Value => value().map((seg) => (isChip(seg) ? ((({ id: _id, ...rest }) => rest)(seg) as Chip) : seg));
  /** An undo back to `before`, while the words are still as the change left them (`after`: said by a change still on
   * its way in, whose words the editor holds only once its callback returns); said as a change the member made. */
  const undoTo = (before: Value, after = text()) => {
    return () => {
      if (text() !== after) return false;
      lastSel = null;
      ctl.setValue(before as unknown as TokenInputValue);
      return true;
    };
  };
  const api: EditorApi = {
    get value() {
      return text();
    },
    load(t: string) {
      lastSel = null;
      // Another draft's words (another thread, a queued message to edit): a quote open on these is closed (what it held
      // was kept with its draft by `persistNoteEdits` first).
      if (untrack(quoteOpen)) setQuoteOpen(null);
      if (t === text() && t === serialize(last).text) return;
      // The change this makes is not typing, whenever in this task the editor reports it. With none to report (it holds
      // these words already), nothing waits: the member's own next change is never taken for it.
      loaded = t;
      const mine = ++loadGen;
      let changed = false;
      loading = true;
      try {
        changed = ctl.setValue(codec.parse(t) as unknown as TokenInputValue);
      } finally {
        loading = false;
        if (!changed) loaded = null;
      }
      queueMicrotask(() => loadGen === mine && (loaded = null));
      // Words put in are the member's to undo from (a message brought back, a draft given back): an undo steps back
      // through them, and still never past the last send.
      if (t) atFloor = false;
      // The sent words are back only while they are what was put in last: a past message looked at (Up) or a queued one
      // opened to edit, then let go, is still sent, and no undo brings it back.
      sentBack = !!t && t === sentText;
      markSoon();
    },
    serialized: () => serialize(value()),
    caret: () => insertionPoint(),
    focus: (keep?: boolean, given?: TextRange | null) => {
      if (given && given.end <= flat(value()).length) lastSel = given;
      // Back where the caret last stood (after words just put in): the editor moves its caret only while it has the
      // focus, so it is focused first and then given the place, without a change to its words.
      if (keep && el && lastSel) {
        const at = (lastSel = caretOf(lastSel));
        el.focus({ preventScroll: true });
        ctl.insert("", { at });
        return;
      }
      ctl.focus({ at: "end" });
    },
    insertText(words: string) {
      // Spaced from what is around it, as typed words are: never glued to the word before or after.
      const at = insertionPoint();
      const spaced = spacedAt(flat(value()), at ?? null, words);
      putIn(spaced, spaced.length);
    },
    insertChip(chip: Chip, at?: TextRange | null) {
      putChip(chip, at && at.end <= flat(value()).length ? at : insertionPoint());
    },
    insertQuote(excerpt: string, comment = "") {
      if (!chipsAllowed()) return false;
      const chip = quoteChip(excerpt, comment);
      if (!chip.label) return true;
      const words = flat(value());
      // At the caret's end, never inside a fenced block (`quoteOffset`).
      const to = quoteOffset(words, insertionPoint());
      const at = to === null ? null : { start: to, end: to };
      const start = at?.start ?? words.length;
      // On a line of its own: a line break before it unless it starts a line, and one after, the caret below it.
      const pre = start > 0 && words[start - 1] !== "\n" ? "\n" : "";
      const content = [pre, chip as unknown as Token, "\n"].filter((x) => x !== "") as unknown as TokenInputValue;
      ctl.insert(content as never, { at: at ?? "end" });
      const caret = start + pre.length + 2;
      lastSel = { start: caret, end: caret };
      return true;
    },
    insertBlock(words: string, opts?: { cursor?: boolean }) {
      blockAt(words, insertionPoint(), opts?.cursor !== false);
    },
    insertPaste(chip: Chip) {
      putChip(chip, insertionPoint());
    },
    replacePasteChip(pasteId: string, text: string, tokenId?: string) {
      const at = pasteChipAt(pasteId, tokenId);
      if (at === null) return () => false;
      const before = snapshot();
      apiEditing = true;
      try {
        blockAt(text, { start: at, end: at + 1 }, false);
      } finally {
        apiEditing = false;
      }
      return undoTo(before);
    },
    removePasteChip(pasteId: string, tokenId?: string) {
      const at = pasteChipAt(pasteId, tokenId);
      if (at === null) return () => false;
      const before = snapshot();
      const cur = flat(value());
      // A space either side of the chip: one of them goes with it.
      const end = cur[at - 1] === " " && cur[at + 1] === " " ? at + 2 : at + 1;
      apiEditing = true;
      try {
        ctl.insert("" as never, { at: { start: at, end } });
      } finally {
        apiEditing = false;
      }
      lastSel = { start: at, end: at };
      return undoTo(before);
    },
    upload,
    uploadPending,
    detachForSend() {
      const v = value();
      const handles: UploadHandle[] = [];
      // Each upload a chip stands for, still on its way (its loading chip's id) or kept (the hub's id): the message's
      // from here on, so its picture and bytes stay with it (drawn in its bubble, opened from it) rather than being let
      // go as the field empties.
      const byKept = new Map([...ownHandles.values()].flatMap((h) => (h.resolved() ? [[h.resolved()!.id, h] as const] : [])));
      for (const seg of v) {
        if (!isChip(seg) || seg.type !== "att") continue;
        const h = seg.status === "pending" ? ownHandles.get(seg.value) : byKept.get(seg.value);
        if (!h || handles.includes(h)) continue;
        ownHandles.delete(h.id);
        h.owner = "outgoing";
        // The field's word no longer stops it: a field gone, or emptied, is nothing to it now.
        h.editorStopped = () => false;
        handles.push(h);
      }
      const at = insertionPoint();
      return { value: v.map((seg) => (isChip(seg) ? { ...seg } : seg)), handles, caret: at ? at.end : null };
    },
    restore(given: Value, handles: UploadHandle[]) {
      lastSel = null;
      const cur = value();
      const had = flat(cur).trim() !== "";
      // Fresh chips (the editor gives each its own id): never one the undo history knows under another place.
      const back = given.map((seg) => (isChip(seg) ? (({ id: _id, ...rest }) => rest)(seg) : seg)) as Value;
      const next = had ? ([...cur, "\n\n", ...back] as Value) : back;
      loading = true;
      try {
        ctl.setValue(next as unknown as TokenInputValue);
      } finally {
        loading = false;
      }
      atFloor = false;
      putBack(serialize(back).text);
      // Each upload is the field's again: one kept held by its chip (let go with it, as any of the field's), one still on
      // its way with its loading chip settled by it. One kept after Edit but before this field took it back is still its
      // loading chip in the words: settled as any other (its work answers at once), never stopped as one with no chip.
      const now = value();
      for (const h of handles) {
        const r = h.resolved();
        if (h.state() === "done" && r && now.some((seg) => isChip(seg) && seg.value === r.id)) {
          own(h, () => true);
          continue;
        }
        const tok = now.find((seg) => isChip(seg) && seg.value === h.id && seg.status === "pending") as Chip | undefined;
        if (!tok?.id) {
          h.cancel();
          continue;
        }
        own(h, () => true);
        holdWhile(h.done());
        const tokenId = tok.id;
        h.chipWork().then(
          (patch) => void ctl.updateToken(tokenId, { ...patch, status: undefined } as never),
          () => void ctl.removeToken(tokenId),
        );
      }
      sayPending();
      markSoon();
    },
    prepend(words: string) {
      const cur = value();
      const at = insertionPoint();
      const focused = !!el && el.contains(document.activeElement);
      const before = [...(codec.parse(words) as unknown as Value), ...(serialize(cur).text.trim() || cur.some(isChip) ? ["\n\n"] : [])] as Value;
      const by = flat(before).length;
      loading = true;
      try {
        ctl.setValue([...before, ...cur] as unknown as TokenInputValue);
        lastSel = at && caretOf({ start: at.start + by, end: at.end + by });
        // The editor moves its caret only while it has the focus.
        if (focused && lastSel) ctl.insert("", { at: lastSel });
      } finally {
        loading = false;
      }
      atFloor = false;
      putBack(words);
      markSoon();
    },
    clearSent() {
      sentText = text();
      sentBack = false;
      api.load("");
      atFloor = true;
    },
    dropSpaceBeforeCaret() {
      const at = insertionPoint();
      if (!at || at.start !== at.end || at.start === 0) return;
      const words = flat(value());
      const after = words.slice(at.end);
      if (words[at.start - 1] !== " " || (after !== "" && !/^\s/.test(after))) return;
      ctl.insert("" as never, { at: { start: at.start - 1, end: at.start } });
      lastSel = { start: at.start - 1, end: at.start - 1 };
    },
    inOpenFence: () => inOpenFence(ctl.editor.textBefore(1 << 20)?.text ?? text()),
    newline: () => putIn("\n", 1),
    caretPosition: () =>
      caretAt(flat(value()), ctl.editor.selection(), {
        caret: (offset) => ctl.editor.rectAt(offset),
        bounds: () => (el?.isConnected ? drawnBounds(el) : null),
      }),
    element: () => el,
  };
  props.api(api);

  /**
   * Right after a chip a paste made, Backspace gives its id back as the words it was (one step, so Cmd+Z puts the chip
   * back).
   */
  const revertPasted = (e: Event): boolean => {
    if (!el) return false;
    const host = hostBeforeCaret(el);
    const id = host?.getAttribute("data-token-id");
    if (!host || !id || !host.querySelector("[data-pasted]")) return false;
    // Where that chip stands by the editor's own count: the lengths of what comes before it in its value.
    const v = value();
    let at = 0;
    let found = false;
    for (const seg of v) {
      if (isChip(seg) && seg.id === id) {
        found = true;
        break;
      }
      at += isChip(seg) ? 1 : seg.length;
    }
    const chip = found ? (v.find((seg) => isChip(seg) && seg.id === id) as Chip) : null;
    if (!chip || chip.type !== "ref") return false;
    e.preventDefault();
    e.stopImmediatePropagation();
    ctl.insert(chip.value, { at: { start: at, end: at + 1 } });
    return true;
  };
  const onKeyDown = (e: KeyboardEvent) => {
    // Taken already (the @ list takes Enter and the arrows before the field sees them): not the field's, nor the
    // composer's, to act on.
    if (e.defaultPrevented) return;
    // A chip selected alone opens on Enter or Space, before the composer would send or the field type over it.
    if ((e.key === "Enter" || e.key === " ") && !e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey && !isImeComposing(e)) {
      const chip = selectedChip();
      if (chip) {
        e.preventDefault();
        e.stopImmediatePropagation();
        // Not again while the key is held.
        if (!e.repeat) openChip(chip);
        return;
      }
    }
    // The composer's keys first: what it takes (Enter that sends, Escape) goes no further.
    props.onKeyDown?.(e);
    if (e.defaultPrevented) return void e.stopImmediatePropagation();
    if (e.key === "Escape" && props.onEscape) return props.onEscape();
    if (atFloor && (e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "z") return void refuseUndo(e);
    if (e.key === "Backspace" && !e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey && !isImeComposing(e)) revertPasted(e);
  };
  const refuseUndo = (e: Event) => {
    e.preventDefault();
    e.stopImmediatePropagation();
  };
  // A keyboard that sends no Backspace key (many phones) still deletes through the input it says it makes.
  const onBeforeInput = (e: InputEvent) => {
    // The Edit menu's or a phone's undo, as the keyboard's.
    if (e.inputType === "historyUndo" && atFloor) return refuseUndo(e);
    if (e.inputType === "deleteContentBackward") revertPasted(e);
  };

  // Files pasted (a screenshot) or dropped: uploaded, each a chip in place. Anything else is the editor's own.
  const onPasteFiles = (e: ClipboardEvent) => {
    // Files only when they are what was meant (`pastedFiles`): a spreadsheet's cells paste as words.
    const files = pastedFiles(e.clipboardData);
    // Long words pasted (Smart Paste): kept by the composer as a chip, never put in the field. Not a copy out of a field
    // (`data-ui-tokens` in its HTML): its chips paste back as chips, as any copy of the field's does.
    if (!files.length && props.onTextPaste && !(e.clipboardData?.getData("text/html") ?? "").includes("data-ui-tokens")) {
      const words = e.clipboardData?.getData("text/plain") ?? "";
      if (words && props.onTextPaste(words)) {
        e.preventDefault();
        e.stopPropagation();
        return;
      }
    }
    // WebKit's HDR screenshot, a paste of no file: read through the trap, never cancelled (WebKit then hands over no
    // picture), and kept from the editor's own paste, which cancels it.
    if (!files.length && chipsAllowed() && captureGhostFilePaste(e, (works) => {
      if (disposed || !chipsAllowed()) return;
      for (const w of works) uploadPending(w);
    }))
      return void e.stopPropagation();
    if (!files.length || !chipsAllowed()) return;
    e.preventDefault();
    e.stopPropagation();
    for (const f of files) upload(f);
  };
  // Files shared in from another app for a new thread here (`platform/shareHandoff.ts`): uploaded as a drop is, each a
  // chip, never sent. Only a new thread's field (no thread yet) on the new-thread screen of the place they were shared
  // to takes them, as it is drawn or at once if it already is; out of the drawing (a microtask).
  const takeShared = () => {
    if (disposed || props.thread || !chipsAllowed()) return;
    const at = place();
    if (at.screen.kind !== "new") return;
    const files = consumeSharedFiles(at.project ?? null);
    if (files) for (const f of files) upload(f);
  };
  // A share's words for a new thread here, while this field is drawn on that place: added at the end after a blank line
  // (`appendedWords`), as a change the member made, so the composer keeps the words with them in its draft (a draft
  // written under a drawn field would be written over at its next change).
  const sharedWordsAt = (): HandoffPlace | null => {
    if (disposed || props.thread) return null;
    const at = place();
    return at.screen.kind === "new" ? { kind: "new", project: at.project ?? null } : null;
  };
  const takeSharedWords = (words: string) => {
    const add = appendedWords(flat(value()), words);
    if (add) ctl.insert(add, { at: "end" });
  };
  onSettled(() => {
    queueMicrotask(takeShared);
    const offFiles = onShareHandoff(() => queueMicrotask(takeShared));
    const offWords = takeSharedWordsHere(sharedWordsAt, takeSharedWords);
    return () => {
      offFiles();
      offWords();
    };
  });
  const onDropFiles = (e: DragEvent) => {
    const files = filesOf(e.dataTransfer);
    if (!files.length || !chipsAllowed()) return;
    e.preventDefault();
    e.stopPropagation();
    for (const f of files) upload(f);
  };
  // One of the app's own drags (a thread, an outcome, a project from the sidebar): taken here, before the token
  // input's own drop would put in its words (or nothing, where WebKit strips its `data-ui-tokens`). Its `dragover` is
  // let go on to the composer, which rings while one is over it.
  const refTaken = (ref: PendingRef | null) => !!ref && chipsAllowed() && (props.onRefDrop?.(ref) ?? true);
  const onDragOverRef = (e: DragEvent) => {
    if (!carriesOurs(e)) return;
    e.preventDefault();
    const ref = readRef(e);
    const ok = carriesRef(e) && chipsAllowed() && (!ref || refTaken(ref));
    if (e.dataTransfer) e.dataTransfer.dropEffect = ok ? "copy" : "none";
  };
  const onDropRef = (e: DragEvent) => {
    if (!carriesOurs(e)) return;
    // Never the token input's: no words of the drag, no second chip.
    e.preventDefault();
    e.stopPropagation();
    const ref = readRef(e);
    delete document.documentElement.dataset.dragging;
    clearOwnDrag();
    if (!ref || !refTaken(ref)) return;
    const at = offsetNear(e.clientX, e.clientY);
    putChip(refChip(ref.kind, ref.id, ref.title), at === null ? null : { start: at, end: at });
    // The caret after it, as a drop of words leaves it.
    api.focus(at !== null);
  };
  const onDragOverFiles = (e: DragEvent) => {
    if (!e.dataTransfer || !Array.from(e.dataTransfer.types).includes("Files")) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  };

  // A composition taken back to nothing in an empty field (Backspace through a Japanese reading, or the IME's Escape)
  // leaves the browser's own placeholder line break (Chromium's bare `<br>`), which the editor would read as a new line
  // of the member's: taken out before the editor reads the field. The editor marks its own line ends
  // (`data-ui-sentinel`), and the member's new lines are words ("\n" in its pre-wrap text), never a bare `<br>`.
  const dropPlaceholder = (e: Event) => {
    if (!el || (e as InputEvent).isComposing) return;
    for (const n of [...el.childNodes]) if (n instanceof HTMLBRElement && !n.hasAttribute("data-ui-sentinel")) n.remove();
  };

  // The wrapper's capture-phase listeners, put on by its ref and taken off with the editor. The cleanup is the
  // editor's own, not the ref's: Solid refuses `onCleanup` inside a ref callback (CLEANUP_IN_FORBIDDEN_SCOPE).
  let wrap: HTMLDivElement | undefined;
  onCleanup(() => {
    const d = wrap;
    if (!d) return;
    d.removeEventListener("keydown", onKeyDown, true);
    d.removeEventListener("blur", onBlurCapture, true);
    d.removeEventListener("beforeinput", onBeforeInput, true);
    d.removeEventListener("paste", onPasteFiles, true);
    d.removeEventListener("drop", onDropRef, true);
    d.removeEventListener("drop", onDropFiles, true);
    d.removeEventListener("dragover", onDragOverRef, true);
    d.removeEventListener("dragover", onDragOverFiles);
    d.removeEventListener("compositionend", dropPlaceholder, true);
    d.removeEventListener("input", dropPlaceholder, true);
  });

  return (
    <div
      class="rte-w"
      ref={(d: HTMLDivElement) => {
        wrap = d;
        d.addEventListener("keydown", onKeyDown, true);
        d.addEventListener("blur", onBlurCapture, true);
        d.addEventListener("beforeinput", onBeforeInput, true);
        d.addEventListener("paste", onPasteFiles, true);
        d.addEventListener("drop", onDropRef, true);
        d.addEventListener("drop", onDropFiles, true);
        d.addEventListener("dragover", onDragOverRef, true);
        d.addEventListener("dragover", onDragOverFiles);
        d.addEventListener("compositionend", dropPlaceholder, true);
        d.addEventListener("input", dropPlaceholder, true);
      }}
    >
      <span class="rte-tags" aria-hidden="true">
        <span ref={(e: HTMLElement) => (caps = e)} />
      </span>
      <TokenInput
        controller={ctl}
        codec={codec}
        defaultValue={last as unknown as TokenInputValue}
        history={{ limit: 100, groupDelay: 800 }}
        // Copied out of the field, other apps get what is read (its titles and names); a paste back in keeps the chips.
        copy="label"
        submitShortcut={props.touchOnly ? "mod+enter" : "enter"}
        // A chip still uploading says so in its description (its spinner and its percent are drawn only, not read).
        getTokenDescription={(t: Token) => (t.type === "quote" ? say("composer.box.chip.quote") : t.type === "paste" ? say("composer.box.chip.paste") : t.type === "vault" ? say("composer.box.chip.vault") : t.type === "ref" ? refSaid(String(t.data?.kind ?? kindOfId(t.value) ?? "")).toLowerCase() : t.type === "att" ? say(t.status === "pending" ? "composer.box.chip.going" : "composer.box.chip.att") : say("composer.box.chip.file"))}
        renderToken={(t: Token) => <ChipView token={t} goes={props.byPath?.get(t.value)} onOpen={openChip} />}
        onSubmit={() => {
          // Inside a fenced block still open, Enter is a line of it.
          if (api.inOpenFence()) return void api.newline();
          props.onSubmit();
        }}
        onValueChange={(next: TokenInputValue, details: { reason: string; inputType?: string; removed?: Token[]; cancel?: () => void }) => {
          // A chip a paste made, taken off by Backspace on its own: it goes back to the id it was, not to nothing.
          const gone = details.removed ?? [];
          if (details.inputType === "deleteContentBackward" && gone.length === 1 && gone[0]!.type === "ref" && gone[0]!.data?.pasted && details.cancel) {
            const chip = gone[0]!;
            let at = 0;
            for (const seg of last) {
              if (isChip(seg) && seg.id === chip.id) break;
              at += isChip(seg) ? 1 : seg.length;
            }
            details.cancel();
            queueMicrotask(() => ctl.insert(chip.value, { at: { start: at, end: at + 1 } }));
            return;
          }
          const nextValue = next as unknown as Value;
          // An undo past the field's last send would give the sent words back as a draft: it stops there. Only from
          // an empty field: the same words reached from others are the member's own (typed after, or typed again). Nor once
          // the sent words were put back (`sentBack`): the field may be empty because the member deleted them, and the undo
          // gives them back. The floor still stops the next one, at the field the send emptied.
          if (details.reason === "undo" && sentText !== null && !sentBack && flat(last) === "" && serialize(nextValue).text === sentText && details.cancel) {
            details.cancel();
            // The undo stack stepped back before the change was refused: stepped forward again, to the empty field.
            queueMicrotask(() => ctl.redo());
            atFloor = true;
            return;
          }
          // While a queued message is edited, nothing pasted or dropped becomes a chip but a long paste's: its edit carries words only.
          if (!chipsAllowed() && (details.reason === "paste" || details.reason === "drop") && nextValue.filter(carries).length > last.filter(carries).length && details.cancel) return void details.cancel();
          const before = last;
          last = nextValue;
          markSoon();
          // A chip taken off (cut, sent) while it opens: its open stops, so Review never pops up for a file no longer in
          // the field (`chipOpens.ts`); one whose file is still held under another id (its upload done) goes on.
          for (const key of goneOpenKeys(before.filter(isChip) as Chip[], nextValue.filter(isChip) as Chip[], props.thread ?? null, (id) => localFiles.get(id))) stopOpening(key);
          // A picture's chip gone (taken off, cut, sent): its address goes with it.
          const kept = attIds(nextValue);
          for (const id of attIds(before)) if (!kept.has(id)) letGo(id, kept);
          sayPending();
          sayFiles(nextValue);
          const words = serialize(last).text;
          if (loading || (loaded !== null && words === loaded)) {
            loaded = null;
            return;
          }
          loaded = null;
          props.onChange(words);
          if (details.reason === "remove-press" && gone[0]) removedByPress(before, gone[0]);
          // A paste's chip taken off by a finger (its ×, or Backspace): no Cmd+Z there, so the composer offers an undo.
          if (props.touchOnly && !apiEditing && details.reason !== "undo" && details.reason !== "redo" && gone.some((g) => g.type === "paste"))
            props.onPasteRemoved?.(undoTo(before.map((seg) => (isChip(seg) ? ((({ id: _id, ...rest }) => rest)(seg) as Chip) : seg)), words));
          // Typed since the send: undo is the member's again; undone back to empty, the floor holds once more. Redone
          // words typed after it lift the floor too: they are the member's to undo again. Empty is the field's own
          // (`flat`): a chip still uploading is something, though `serialize` writes nothing for it yet.
          const empty = flat(last) === "";
          atFloor = sentText !== null && empty && details.reason === "undo" ? true : details.reason === "undo" ? atFloor : details.reason === "redo" ? atFloor && empty : false;
          if (details.reason === "paste") queueMicrotask(() => chipPaste(before, value()));
        }}
      >
        <TokenInputEditor
          id={props.id}
          class="rte"
          aria-label={props.label}
          placeholder={props.placeholder}
          data-kept={props.kept ? "" : undefined}
          enterkeyhint={props.enterkeyhint as never}
          spellcheck="true"
          ref={(e: HTMLElement) => {
            el = e;
            // Read and written as a field's value too, its words in the wire's form (the tests, `drafts.ts`).
            Object.defineProperty(e, "value", {
              configurable: true,
              get: () => text(),
              set: (v: unknown) => {
                ctl.setValue(codec.parse(String(v ?? "")) as unknown as TokenInputValue);
              },
            });
            Object.defineProperty(e, "placeholder", { configurable: true, get: () => e.getAttribute("aria-placeholder") ?? "" });
            // For the tests only: the field's own handle, as the composer's buttons use it (dictation, picks).
            // And the ids this field holds files under, on this device: none is left once its chip is gone.
            if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
              (e as HTMLElement & { __api?: EditorApi }).__api = api;
              (e as HTMLElement & { __heldFiles?: () => string[] }).__heldFiles = () => [...ownHandles.values()].flatMap((h) => h.heldIds());
            }
            (e as HTMLElement & { select?: () => void }).select = () => {
              const r = document.createRange();
              r.selectNodeContents(e);
              const s = getSelection();
              s?.removeAllRanges();
              s?.addRange(r);
            };
            e.addEventListener("scroll", onFieldScroll, { passive: true });
            sized?.observe(e);
            queueMicrotask(mark);
            queueMicrotask(() => sayFiles());
          }}
        />
        {props.children}
      </TokenInput>
      <Show when={quoteOpen()}>
        {/* On the screen, apart from the field, as the composer's @ list (its `container` too, where the popover is put
            on the page's body without the top layer): its keys (Enter keeps the comment) are never the field's capture
            listeners', nor the composer's Send; the screen's own tokens and type still dress it. */}
        {(q) => {
          // Read once as it opens: its editor's own cleanup (a keep as the popover goes, `load` closing it) runs after
          // the condition is gone, when the narrowed accessor no longer reads.
          const open = q();
          const id = open.chip.id;
          return (
            <Portal mount={(document.querySelector(".bd > .scr") as HTMLElement | null) ?? document.body}>
              <QuoteEdit
                open={open}
                draft={props.draft ?? `field:${props.id}`}
                autoFocus={open.openedBy === "keyboard" || !props.touchOnly}
                onSave={(comment, how) => quoteDone({ comment }, how)}
                onCancel={(how) => quoteDone(null, how)}
                onRemove={() => quoteDone("remove")}
                onPersist={(comment) => id && setComment(id, comment)}
              />
            </Portal>
          );
        }}
      </Show>
    </div>
  );
}
