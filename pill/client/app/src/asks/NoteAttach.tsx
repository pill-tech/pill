// What the comment beside an answer carries, wherever it is written: the card's comment, the ask's own screen's field
// (a comment or the answer in words), Answer in words. Attach (the paperclip) opens the Attach
// window (`RefPicker`): files to upload, or a thread, a project, an outcome or a task to point at. Files pasted (a
// WebKit HDR screenshot too) or dropped on the comment go up the same way, and a reference dragged from anywhere in the
// app drops on it. Each is a chip under the comment: an uploaded file with its preview or kind, name and size; one on
// its way with how far it is and Stop; one that failed with why, Try again and Remove; a reference with its kind, its
// title (opens it) and Remove. Sent, they read back under the answer (`SavedComment`): files download, references open.

import { For, Show, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { the, useRow } from "../sync";
import { useModel } from "../model";
import { Ic, str } from "../ui";
import { RefPicker } from "../attach/Chips";
import { carriesOurs, carriesRef, clearOwnDrag, readRef } from "../attach/drag";
import { refIcon } from "../attach/format";
import type { PendingRef } from "../attach/format";
import { openEntity, rememberTitle, titleNow } from "../attach/entities";
import { heldFromNote } from "../attach/refScope";
import { filesOf, pastedFiles } from "../attach/pastedFiles";
import { captureGhostFilePaste, settledFiles } from "../attach/webkitImagePaste";
import { heldOf } from "./held";
import { cancelUpload, dismissUpload, onUploadLanded, retryUpload, uploadsOf } from "./fileUploads";
import { AnsweredFiles, Mark } from "./FileUpload";
import { sizeWords } from "./fileWords";
import { addNoteFiles, addNoteRef, removeNoteFile, removeNoteRef } from "./noteAttach";
import { openKind, savedNoteFiles, savedRefs } from "./noteWords";
import "../design/asks-files.css";
import "../design/asks-note-attach.css";

/** Words a kind of reference reads as when it has no title yet. */
const KIND_WORDS: Record<string, string> = {
  thread: "A thread",
  discussion: "A discussion",
  project: "A project",
  outcome: "An outcome",
  item: "A task",
  task: "A task",
  ask: "An ask",
  page: "A deliverable",
  routine: "A routine",
  wiki: "A wiki doc",
  board_post: "A board post",
  notice: "A notice",
};

const refTitle = (r: { kind: string; id: string; title: string }) => r.title || titleNow(r.id) || KIND_WORDS[r.kind] || "A reference";

/** Said when a note cannot carry one of the assistant's conversations (`heldFromNote`): the asker may not read it. */
const HELD_THREAD = "The thread that asked can't read assistant conversations. Attach something else.";

/**
 * Adds a reference to a part's comment as `addNoteRef` does, but one of the assistant's conversations its asker may not
 * read. `asker`: the thread that asked, by its id and its row as watched; `own`: the owner's assistant thread. The
 * thread referred to is read once, as it is picked or dropped.
 */
function addRefTo(ask: string, part: string, r: PendingRef, asker: { id: string | null; row: Row | null | undefined }, own: string | null): string {
  if (r.kind === "thread" && heldFromNote(the().row("thread", r.id), asker.row, own, r.id)) return HELD_THREAD;
  return addNoteRef(ask, part, r, asker.id);
}

/**
 * Where files and references are dropped or pasted onto a part's comment: its handlers, put on the element that holds
 * the comment, and whether something is dragged over it (its `data-drag`). `said`: what was not taken, in a few words.
 */
export function noteZone(o: { ask: () => string; part: () => string; disabled?: () => boolean; said?: (words: string) => void }) {
  const [over, setOver] = createSignal(false, { ownedWrite: true });
  // The thread that asked, so a reference the hub would refuse is said, never taken (`refRefused`).
  const askRow = useRow("ask", () => o.ask());
  const askerId = () => str(askRow()?.thread) || null;
  const asker = useRow("thread", askerId);
  const m = useModel();
  // Entering a child of the zone is a new dragenter before the old dragleave: counted, the outline never flickers.
  let depth = 0;
  let gone = false;
  onCleanup(() => (gone = true));
  const off = () => !!o.disabled?.();
  // Files, or a reference: read through the page's own drag too, as WebKit may leave its type out (`attach/drag.ts`).
  const takes = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes("Files") || carriesRef(e);
  const say = (w: string) => o.said?.(w);
  const addFiles = (list: File[]) => {
    if (off() || !list.length) return;
    say(addNoteFiles(o.ask(), o.part(), list));
  };
  const addRef = (r: PendingRef) => {
    if (off()) return;
    rememberTitle(r.id, r.title);
    say(addRefTo(o.ask(), o.part(), r, { id: askerId(), row: asker() }, str(m.workspace()?.assistant_thread) || null));
  };
  return {
    over,
    onDragEnter: (e: DragEvent) => {
      if (!takes(e)) return;
      e.preventDefault();
      depth++;
      setOver(true);
    },
    onDragOver: (e: DragEvent) => {
      // One of the app's own drags that is no reference (a row put in order) never drops its words into the comment.
      if (carriesOurs(e) && !carriesRef(e)) {
        e.preventDefault();
        if (e.dataTransfer) e.dataTransfer.dropEffect = "none";
        return;
      }
      if (!takes(e)) return;
      e.preventDefault();
      // "copy", which every engine takes (WebKit turns a "link" away where the source allows "all").
      if (e.dataTransfer) e.dataTransfer.dropEffect = off() ? "none" : "copy";
    },
    onDragLeave: () => {
      depth = Math.max(0, depth - 1);
      if (!depth) setOver(false);
    },
    onDrop: (e: DragEvent) => {
      const ours = carriesOurs(e);
      if (!takes(e) && !ours && !(e.dataTransfer?.files?.length ?? 0)) return;
      e.preventDefault();
      // Taken here, never also by a composer or a page around the ask.
      e.stopPropagation();
      depth = 0;
      setOver(false);
      if (carriesRef(e)) {
        delete document.documentElement.dataset.dragging;
        const r = readRef(e);
        clearOwnDrag();
        if (r) addRef(r);
        return;
      }
      if (ours) return;
      addFiles(filesOf(e.dataTransfer));
    },
    onPaste: (e: ClipboardEvent) => {
      if (off()) return;
      // As the composer takes them (`attach/Chips.tsx`): a screenshot's name read back, a spreadsheet's cells left as words.
      const list = pastedFiles(e.clipboardData);
      if (list.length) {
        // Taken here, never also by a composer on screen (`thread/strayPaste.ts`).
        e.preventDefault();
        e.stopPropagation();
        addFiles(list);
        return;
      }
      // WebKit's HDR screenshot, a paste of no file: read through the trap, never cancelled, and kept from the composer.
      const ghost = captureGhostFilePaste(e, (works) => {
        void settledFiles(works).then((recovered) => {
          if (!gone && recovered.length) addFiles(recovered);
        });
      });
      if (ghost) e.stopPropagation();
    },
  };
}

/**
 * Attach on a part's comment: the paperclip, and the Attach window it opens (files, and references). Inside a `<form>`,
 * pass `onOpen` and put `NotePicker` after the form instead: Enter in the window's search never sends the answer, as the
 * composer keeps its own outside its form (`thread/Composer.tsx`).
 */
export function NoteClip(props: { ask: string; part: string; disabled?: boolean; said?: (words: string) => void; class?: string; onOpen?: () => void }): JSX.Element {
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  return (
    <>
      <button
        type="button"
        class={`ib akna-clip${props.class ? ` ${props.class}` : ""}`}
        aria-label="Attach files or references"
        title="Attach"
        aria-haspopup="dialog"
        disabled={props.disabled}
        onClick={() => (props.onOpen ? props.onOpen() : setOpen(true))}
      >
        <Ic i="i-clip" class="ic s" />
      </button>
      <Show when={!props.onOpen}>
        <NotePicker ask={props.ask} part={props.part} open={open()} onOpenChange={setOpen} said={props.said} />
      </Show>
    </>
  );
}

/** The Attach window of a part's comment: files to upload, or a reference the asking thread may be handed. */
export function NotePicker(props: { ask: string; part: string; open: boolean; onOpenChange: (open: boolean) => void; said?: (words: string) => void }): JSX.Element {
  const ask = useRow("ask", () => props.ask);
  const asker = () => str(ask()?.thread) || null;
  const thread = useRow("thread", () => asker());
  const m = useModel();
  return (
    <RefPicker
      note
      draft={`ask-note:${props.ask}:${props.part}`}
      open={props.open}
      onOpenChange={props.onOpenChange}
      self={asker()}
      project={str(ask()?.project) || null}
      threadRow={thread() ?? null}
      onPick={(r) => {
        rememberTitle(r.id, r.title);
        props.said?.(addRefTo(props.ask, props.part, r, { id: asker(), row: thread() }, str(m.workspace()?.assistant_thread) || null));
      }}
      onFiles={(files) => props.said?.(addNoteFiles(props.ask, props.part, files))}
    />
  );
}

/**
 * The comment's chips: files uploaded, on their way or failed, and references. A Remove or Stop pressed moves the focus
 * to the chip that took its place, else to `back` (the comment's field), never lost to the page. `still`: a reference's
 * title opens nothing, where the chips stand in a window the screen behind must not change under (Dismiss ask).
 */
export function NoteChips(props: { ask: string; part: string; disabled?: boolean; said?: string; back?: () => HTMLElement | undefined; class?: string; label?: string; still?: boolean }): JSX.Element {
  const files = () => heldOf(props.ask, props.part).noteFiles ?? [];
  const refs = () => heldOf(props.ask, props.part).noteRefs ?? [];
  const going = () => uploadsOf(props.ask, props.part, "note");
  let root: HTMLDivElement | undefined;
  let gone = false;
  onCleanup(() => (gone = true));
  /** Runs `then` a frame after `from` held the focus, once redrawn: only when `from` went and took the focus with it. */
  const afterFrame = (from: Element, then: () => void) =>
    requestAnimationFrame(() => {
      if (gone || from.isConnected) return;
      const now = document.activeElement;
      if (now && now !== document.body) return;
      then();
    });
  /** `el` when it can take the focus: on the page and not held back. */
  const usable = (el: HTMLElement | null | undefined) => (el?.isConnected && !(el as HTMLButtonElement).disabled ? el : null);
  /** The Remove of the uploaded file `id`'s chip, matched by its data, never put into a selector. */
  const doneRemove = (id: string | undefined) =>
    id === undefined ? null : usable(Array.from(root?.querySelectorAll<HTMLElement>('.akfu-f[data-state="done"]') ?? []).find((c) => c.dataset.file === id)?.querySelector<HTMLElement>(".akfu-x"));
  const back = () => usable(props.back?.());
  /** Each of this comment's uploads that landed, by its key: the id of the file it became. */
  const landed = new Map<number, string>();
  onCleanup(() => landed.clear());
  const refocus = (from: HTMLElement) => {
    // Only the buttons still on the page: the last chip gone takes the whole strip with it, and the strip let go of
    // still holds its old buttons, which take no focus (the focus was lost to the page, P2-2).
    const acts = () => Array.from(root?.querySelectorAll<HTMLElement>(".akfu-x") ?? []).filter((b) => b.isConnected);
    const at = acts().indexOf(from);
    afterFrame(from, () => {
      const left = acts();
      (left[Math.min(Math.max(at, 0), left.length - 1)] ?? back())?.focus();
    });
  };
  /**
   * Try again pressed: the button goes as the upload starts again, so the focus goes to the same chip's Stop; the file
   * already landed, to its Remove; else to the comment's field.
   */
  const refocusRetry = (from: HTMLElement, key: number) => {
    const chip = from.closest<HTMLElement>(".akfu-f");
    afterFrame(from, () => {
      const stop = chip?.isConnected ? usable(chip.querySelector<HTMLElement>(".akfu-x")) : null;
      (stop ?? doneRemove(landed.get(key)) ?? back())?.focus();
    });
  };
  // A file landed while its going chip held the focus (its Stop, as after Try again): that chip goes, so the focus goes
  // to the uploaded file's Remove, else to the comment's field. Told before the redraw, while the chip has the focus.
  onCleanup(
    onUploadLanded((ask, part, key, id, slot) => {
      if (gone || slot !== "note" || ask !== props.ask || part !== props.part) return;
      landed.set(key, id);
      const was = document.activeElement;
      const chip = root?.querySelector<HTMLElement>(`.akfu-f[data-upload="${key}"]`);
      if (!(was instanceof HTMLElement) || !chip?.contains(was)) return;
      afterFrame(was, () => (doneRemove(id) ?? back())?.focus());
    }),
  );
  return (
    <Show when={files().length || going().length || refs().length || props.said}>
      <div class={`akna${props.class ? ` ${props.class}` : ""}`} ref={(el) => (root = el)}>
        <Show when={props.said}>
          <p class="akfu-note" role="status">
            {props.said}
          </p>
        </Show>
        <Show when={files().length || going().length || refs().length}>
          <ul class="akfu-l" aria-label={props.label ?? "Attached to your comment"}>
            <For each={files()} keyed={(f) => f.id}>
              {(f) => (
                <li class="akfu-f" data-state="done" data-file={f().id}>
                  <Mark thumb={f().thumbUrl} mime={f().media_type} />
                  <span class="akfu-n">
                    <span class="akfu-nm">{f().name}</span>
                    <span class="akfu-s num">{sizeWords(f().size)}</span>
                  </span>
                  <button
                    type="button"
                    class="ib akfu-x"
                    aria-label={`Remove ${f().name}`}
                    disabled={props.disabled}
                    onClick={(e) => {
                      refocus(e.currentTarget);
                      removeNoteFile(props.ask, props.part, f().id);
                    }}
                  >
                    <Ic i="i-x" class="ic s" />
                  </button>
                </li>
              )}
            </For>
            <For each={going()} keyed={(u) => u.key}>
              {(u) => {
                const share = () => (u().size > 0 ? Math.min(1, u().loaded / u().size) : 0);
                return (
                  <li class="akfu-f" data-state={u().state} data-upload={u().key}>
                    <Mark thumb={u().thumbUrl} mime={u().mime} />
                    <span class="akfu-n">
                      <span class="akfu-nm">{u().name}</span>
                      <Show
                        when={u().state === "failed"}
                        fallback={
                          <>
                            <span class="akfu-s num">
                              <bdi>
                                {sizeWords(u().loaded)} of {sizeWords(u().size)}
                              </bdi>
                            </span>
                            <span
                              class="akfu-p"
                              role="progressbar"
                              aria-label={`Uploading ${u().name}`}
                              aria-valuemin="0"
                              aria-valuemax={String(u().size)}
                              aria-valuenow={String(u().loaded)}
                              aria-valuetext={`${sizeWords(u().loaded)} of ${sizeWords(u().size)}`}
                              style={{ "--akfu-p": String(share()) }}
                            >
                              <span />
                            </span>
                          </>
                        }
                      >
                        <span class="akfu-why" role="alert">
                          {u().why}
                        </span>
                      </Show>
                    </span>
                    <Show when={u().state === "failed"}>
                      <button
                        type="button"
                        class="btn akfu-r"
                        aria-label={`Try again: ${u().name}`}
                        onClick={(e) => {
                          refocusRetry(e.currentTarget, u().key);
                          retryUpload(u().key, true);
                        }}
                      >
                        Try again
                      </button>
                    </Show>
                    <button
                      type="button"
                      class="ib akfu-x"
                      aria-label={u().state === "failed" ? `Remove ${u().name}` : `Stop uploading ${u().name}`}
                      onClick={(e) => {
                        refocus(e.currentTarget);
                        if (u().state === "failed") dismissUpload(u().key);
                        else cancelUpload(u().key);
                      }}
                    >
                      <Ic i="i-x" class="ic s" />
                    </button>
                  </li>
                );
              }}
            </For>
            <For each={refs()} keyed={(r) => `${r.kind}:${r.id}`}>
              {(r) => (
                <li class="akfu-f akna-ref" data-ref={r().id}>
                  <Show
                    when={!props.still}
                    fallback={
                      <span class="akna-o akna-still" title={refTitle(r())}>
                        <Ic i={refIcon(r().kind)} class="ic akfu-k" />
                        <span class="akfu-nm">{refTitle(r())}</span>
                      </span>
                    }
                  >
                    <button type="button" class="akna-o" title={refTitle(r())} onClick={() => void openEntity(openKind(r().kind), r().id)}>
                      <Ic i={refIcon(r().kind)} class="ic akfu-k" />
                      <span class="akfu-nm">{refTitle(r())}</span>
                    </button>
                  </Show>
                  <button
                    type="button"
                    class="ib akfu-x"
                    aria-label={`Remove ${refTitle(r())}`}
                    disabled={props.disabled}
                    onClick={(e) => {
                      refocus(e.currentTarget);
                      removeNoteRef(props.ask, props.part, r());
                    }}
                  >
                    <Ic i="i-x" class="ic s" />
                  </button>
                </li>
              )}
            </For>
          </ul>
        </Show>
      </div>
    </Show>
  );
}

/** What an answered part's comment carried (`SavedCarried`). */
export function SavedAttached(props: { part: Row; id: string }): JSX.Element {
  return <SavedCarried of={props.part.answer as Row | undefined} id={props.id} />;
}

/**
 * What a comment kept with an answer (`PartAnswer`), or the note an ask was dismissed with (`Withdrawn`), carried: its
 * files, each downloading from the hub, and its references, each opening. `what`: which of the two it is.
 */
export function SavedCarried(props: { of: Row | null | undefined; id: string; what?: string }): JSX.Element {
  const files = createMemo(() => savedNoteFiles(props.of));
  const refs = createMemo(() => savedRefs(props.of));
  const what = () => props.what ?? "comment";
  return (
    <>
      <Show when={files()}>{(v) => <AnsweredFiles value={v() as unknown as Row} id={`${props.id}-f`} label={`Files with the ${what()}`} />}</Show>
      <Show when={refs().length}>
        <ul class="akfu-l akfu-sent akna-sent" id={`${props.id}-r`} aria-label={`References with the ${what()}`}>
          <For each={refs()} keyed={(r) => `${r.kind}:${r.id}`}>
            {(r) => (
              <li class="akfu-f" data-state="sent">
                <button type="button" class="akfu-o" title={refTitle(r())} onClick={() => void openEntity(openKind(r().kind), r().id)}>
                  <Ic i={refIcon(r().kind)} class="ic akfu-k" />
                  <span class="akfu-n">
                    <span class="akfu-nm">{refTitle(r())}</span>
                  </span>
                </button>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </>
  );
}
