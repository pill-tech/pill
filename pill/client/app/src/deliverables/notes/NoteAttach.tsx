// What a deliverable's note field carries besides its words, drawn (Add a note, a reply, a draft's edit): Attach (the
// paperclip, beside the mic) opens the Attach window (`RefPicker`, the app's own, handed in: `noteAttach.ts`) for files
// to upload or a thread, a project, an outcome or a task to point at. Files pasted (a WebKit HDR screenshot too) or
// dropped on the field go up the same way, and a reference dragged from anywhere in the app drops on it. Each is a chip
// above the field's buttons: an uploaded file with its preview or kind, name and size; one on its way with how far it
// is and Stop; one that failed with why, Try again and Remove; a reference with its kind, its title (opens it) and
// Remove. Written, they read back under the note or the reply (`NoteSaved`): files download, references open.
//
// Free of the hub's line and the router (Notes draws on the server too): everything that needs them is the host's.

import { For, Show, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../../ui";
import { refIcon } from "../../attach/format";
import { filesOf, pastedFiles } from "../../attach/pastedFiles";
import { captureGhostFilePaste, settledFiles } from "../../attach/webkitImagePaste";
import { sizeWords } from "../../asks/fileWords";
import { openKind } from "../../asks/noteWords";
import type { NoteResolvedRef, NoteStoredFile } from "../types";
import {
  addNoteFiles,
  addNoteRef,
  attachedOf,
  cancelNoteUpload,
  noteAttachHost,
  removeNoteFile,
  removeNoteRef,
  retryNoteUpload,
  uploadsOf,
  type NoteRef,
} from "./noteAttach";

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

/** A reference's title: its own, the app's, else its kind's words. */
export const refTitle = (r: { kind: string; id: string; title?: string }) => r.title || noteAttachHost()?.title(r.id) || KIND_WORDS[r.kind] || "A reference";


/**
 * Where files and references are dropped or pasted onto a field: its handlers, put on the element that holds the
 * field, and whether something is dragged over it (its `data-drag`). Bound always (a handler is read once); each does
 * nothing while the field takes no attachments (`on` false). `said`: what was not taken, in a few words.
 */
export function useNoteZone(o: { slot: () => string; on: () => boolean; thread?: () => string | null | undefined; said: (words: string) => void }) {
  const [over, setOver] = createSignal(false, { ownedWrite: true });
  // Entering a child of the zone is a new dragenter before the old dragleave: counted, the outline never flickers.
  let depth = 0;
  let gone = false;
  onCleanup(() => (gone = true));
  const drag = () => noteAttachHost()?.drag;
  const isRef = (e: DragEvent) => !!drag()?.carriesRef(e);
  // Files, or a reference: read through the page's own drag too, as WebKit may leave its type out.
  const takes = (e: DragEvent) => o.on() && (Array.from(e.dataTransfer?.types ?? []).includes("Files") || isRef(e));
  const addFiles = (list: File[]) => {
    if (!o.on() || !list.length) return;
    o.said(addNoteFiles(o.slot(), list));
  };
  const addRef = (r: NoteRef) => {
    if (!o.on()) return;
    noteAttachHost()?.remember(r.id, r.title);
    o.said(addNoteRef(o.slot(), r, o.thread?.() ?? null));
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
      if (!o.on()) return;
      // One of the app's own drags that is no reference (a row put in order) never drops its words into the field.
      if (drag()?.carriesOurs(e) && !isRef(e)) {
        e.preventDefault();
        if (e.dataTransfer) e.dataTransfer.dropEffect = "none";
        return;
      }
      if (!takes(e)) return;
      e.preventDefault();
      // "copy", which every engine takes (WebKit turns a "link" away where the source allows "all").
      if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
    },
    onDragLeave: () => {
      if (!depth) return;
      depth = Math.max(0, depth - 1);
      if (!depth) setOver(false);
    },
    onDrop: (e: DragEvent) => {
      if (!o.on()) return;
      const ours = !!drag()?.carriesOurs(e);
      if (!takes(e) && !ours && !(e.dataTransfer?.files?.length ?? 0)) return;
      e.preventDefault();
      // Taken here, never also by a field or a page around this one.
      e.stopPropagation();
      depth = 0;
      setOver(false);
      if (isRef(e)) {
        delete document.documentElement.dataset.dragging;
        const r = drag()!.readRef(e);
        drag()!.clearOwnDrag();
        if (r) addRef(r);
        return;
      }
      if (ours) return;
      addFiles(filesOf(e.dataTransfer));
    },
    onPaste: (e: ClipboardEvent) => {
      if (!o.on()) return;
      // As the composer takes them: a screenshot's name read back, a spreadsheet's cells left as words.
      const list = pastedFiles(e.clipboardData);
      if (list.length) {
        // Taken here, never also by a composer on screen.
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

/** Attach on a field: the paperclip. It opens the Attach window (`NotePicker`, drawn outside the field's form). */
export function NoteClip(props: { disabled?: boolean; onOpen: () => void }): JSX.Element {
  return (
    <button type="button" class="dlv-att-clip" aria-label="Attach files or references" title="Attach" aria-haspopup="dialog" disabled={props.disabled} onClick={() => props.onOpen()}>
      <Ic i="i-clip" class="ic" />
    </button>
  );
}

/** The Attach window of a field: files to upload, or a reference the file's thread may be handed. */
export function NotePicker(props: { slot: string; open: boolean; onOpenChange: (open: boolean) => void; thread?: string | null; project?: string | null; said: (words: string) => void }): JSX.Element {
  const h = noteAttachHost();
  if (!h) return null;
  const P = h.Picker;
  return (
    <P
      draft={`dlv-note:${props.slot}`}
      open={props.open}
      onOpenChange={props.onOpenChange}
      thread={props.thread ?? null}
      project={props.project ?? null}
      onPick={(r) => {
        h.remember(r.id, r.title);
        props.said(addNoteRef(props.slot, r, props.thread ?? null));
      }}
      onFiles={(files) => props.said(addNoteFiles(props.slot, files))}
    />
  );
}

/** A file's mark: its own preview where this page made one, else a kept picture read back, else its kind. */
function FileMark(props: { id?: string; thumb?: string; mime: string; size?: number | null }): JSX.Element {
  const h = noteAttachHost();
  const kept = !props.thumb && props.id && h ? h.picture(() => props.id ?? "", () => props.mime, () => props.size ?? null) : () => null;
  const [broken, setBroken] = createSignal(false, { ownedWrite: true });
  const src = () => (broken() ? null : (props.thumb ?? kept()));
  return (
    <Show when={src()} fallback={<Ic i={props.mime.startsWith("image/") ? "i-img" : "i-doc"} class="ic dlv-att-k" />}>
      {(s) => <img class="dlv-att-th" src={s()} alt="" draggable="false" onError={() => setBroken(true)} />}
    </Show>
  );
}

/**
 * A field's chips: files uploaded, on their way or failed, and references, above its buttons. A Remove or Stop pressed
 * gives the focus back to the field (`back`), never lost to the page. `said`: what was not taken, in a few words.
 */
export function NoteChips(props: { slot: string; disabled?: boolean; said?: string; back?: () => HTMLElement | undefined }): JSX.Element {
  const held = () => attachedOf(props.slot);
  const going = () => uploadsOf(props.slot);
  const any = () => held().files.length > 0 || going().length > 0 || held().refs.length > 0;
  /** After a chip's own button took it away: the focus back in the field, once redrawn. */
  const back = () => requestAnimationFrame(() => {
    const now = document.activeElement;
    if (now && now !== document.body) return;
    props.back?.()?.focus({ preventScroll: true });
  });
  return (
    <Show when={any() || props.said}>
      <div class="dlv-att">
        <Show when={props.said}>
          <p class="dlv-att-said" role="status">
            {props.said}
          </p>
        </Show>
        <Show when={any()}>
          <ul class="dlv-att-l" aria-label="Attached">
            <For each={held().files} keyed={(f) => f.id}>
              {(f) => (
                <li class="dlv-att-f" data-state="done" data-file={f().id}>
                  <span class="dlv-att-o" title={f().name}>
                    <FileMark id={f().id} thumb={f().thumbUrl} mime={f().media_type} size={f().size} />
                    <span class="dlv-att-n">
                      <span class="dlv-att-nm">{f().name || "File"}</span>
                      <span class="dlv-att-s">{sizeWords(f().size)}</span>
                    </span>
                  </span>
                  <button
                    type="button"
                    class="dlv-att-x"
                    aria-label={`Remove ${f().name || "file"}`}
                    disabled={props.disabled}
                    onClick={() => {
                      removeNoteFile(props.slot, f().id);
                      back();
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
                  <li class="dlv-att-f" data-state={u().state} data-upload={u().key}>
                    <span class="dlv-att-o" title={u().name}>
                      <FileMark thumb={u().thumbUrl} mime={u().mime} />
                      <span class="dlv-att-n">
                        <span class="dlv-att-nm">{u().name}</span>
                        <Show
                          when={u().state === "failed"}
                          fallback={
                            <>
                              <span class="dlv-att-s">
                                {sizeWords(u().loaded)} of {sizeWords(u().size)}
                              </span>
                              <span
                                class="dlv-att-p"
                                role="progressbar"
                                aria-label={`Uploading ${u().name}`}
                                aria-valuemin="0"
                                aria-valuemax={String(u().size)}
                                aria-valuenow={String(u().loaded)}
                                aria-valuetext={`${sizeWords(u().loaded)} of ${sizeWords(u().size)}`}
                                style={{ "--dlv-att-p": String(share()) }}
                              >
                                <span />
                              </span>
                            </>
                          }
                        >
                          <span class="dlv-att-why" role="alert">
                            {u().why}
                          </span>
                        </Show>
                      </span>
                    </span>
                    <Show when={u().state === "failed"}>
                      <button type="button" class="dlv-att-r" aria-label={`Try again: ${u().name}`} onClick={() => retryNoteUpload(u().key)}>
                        Try again
                      </button>
                    </Show>
                    <button
                      type="button"
                      class="dlv-att-x"
                      aria-label={u().state === "failed" ? `Remove ${u().name}` : `Stop uploading ${u().name}`}
                      onClick={() => {
                        cancelNoteUpload(u().key);
                        back();
                      }}
                    >
                      <Ic i="i-x" class="ic s" />
                    </button>
                  </li>
                );
              }}
            </For>
            <For each={held().refs} keyed={(r) => `${r.kind}:${r.id}`}>
              {(r) => (
                <li class="dlv-att-f dlv-att-ref" data-state="ref" data-ref={r().id}>
                  <button type="button" class="dlv-att-o" title={refTitle(r())} onClick={() => noteAttachHost()?.open(openKind(r().kind), r().id)}>
                    <Ic i={refIcon(r().kind)} class="ic dlv-att-k" />
                    <span class="dlv-att-nm">{refTitle(r())}</span>
                  </button>
                  <button
                    type="button"
                    class="dlv-att-x"
                    aria-label={`Remove ${refTitle(r())}`}
                    disabled={props.disabled}
                    onClick={() => {
                      removeNoteRef(props.slot, r());
                      back();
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

/** One kept file of a note or a reply, read back: what it is, where the hub said, else by its id alone. */
function keptFiles(files: readonly string[] | undefined, stored: readonly NoteStoredFile[] | undefined): NoteStoredFile[] {
  const byId = new Map((stored ?? []).map((s) => [s.id, s]));
  const ids = files?.length ? files : (stored ?? []).map((s) => s.id);
  const out: NoteStoredFile[] = [];
  for (const id of ids) if (id && !out.some((f) => f.id === id)) out.push(byId.get(id) ?? { id, name: "", mime: "", size: 0 });
  return out;
}

/**
 * What a note or a reply carried, read back under its words: its files, each downloading from the hub (its picture's
 * own preview where it is one), and its references, each opening. Nothing at all when it carried none.
 */
export function NoteSaved(props: { files?: readonly string[]; stored?: readonly NoteStoredFile[]; refs?: readonly (NoteResolvedRef | NoteRef)[] }): JSX.Element {
  const files = () => keptFiles(props.files, props.stored);
  const refs = () => {
    const out: Array<{ kind: string; id: string; title: string }> = [];
    for (const r of props.refs ?? []) if (r?.id && !out.some((x) => x.kind === r.kind && x.id === r.id)) out.push({ kind: r.kind, id: r.id, title: r.title ?? "" });
    return out;
  };
  const [busy, setBusy] = createSignal<string | null>(null, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  let gone = false;
  onCleanup(() => (gone = true));
  const download = async (f: NoteStoredFile, label: string) => {
    const h = noteAttachHost();
    if (!h || busy()) return;
    setBusy(f.id);
    setWhy("");
    try {
      await h.download(f.id, f.name || label);
    } catch {
      if (!gone) setWhy(`Couldn't download ${f.name || label}. Try again.`);
    } finally {
      if (!gone) setBusy(null);
    }
  };
  return (
    <Show when={files().length || refs().length}>
      <div class="dlv-att dlv-att-saved">
        <ul class="dlv-att-l" aria-label="Attached">
          <For each={files()} keyed={(f) => f.id}>
            {(f, i) => {
              const label = () => f().name || `File ${i() + 1}`;
              return (
                <li class="dlv-att-f" data-state="sent" data-file={f().id}>
                  <button type="button" class="dlv-att-o" title={label()} aria-label={`Download ${label()}`} aria-busy={busy() === f().id ? "true" : undefined} onClick={() => void download(f(), label())}>
                    <FileMark id={f().id} mime={f().mime} size={f().size} />
                    <span class="dlv-att-n">
                      <span class="dlv-att-nm">{label()}</span>
                      <Show when={f().size > 0}>
                        <span class="dlv-att-s">{sizeWords(f().size)}</span>
                      </Show>
                    </span>
                  </button>
                </li>
              );
            }}
          </For>
          <For each={refs()} keyed={(r) => `${r.kind}:${r.id}`}>
            {(r) => (
              <li class="dlv-att-f dlv-att-ref" data-state="ref" data-ref={r().id}>
                <button type="button" class="dlv-att-o" title={refTitle(r())} onClick={() => noteAttachHost()?.open(openKind(r().kind), r().id)}>
                  <Ic i={refIcon(r().kind)} class="ic dlv-att-k" />
                  <span class="dlv-att-nm">{refTitle(r())}</span>
                </button>
              </li>
            )}
          </For>
        </ul>
        <Show when={why()}>
          <p class="dlv-att-why" role="alert">
            {why()}
          </p>
        </Show>
      </div>
    </Show>
  );
}
