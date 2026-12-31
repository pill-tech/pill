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
import { viewRefOffered } from "../../attach/viewRef";
import { captureGhostFilePaste, settledFiles } from "../../attach/webkitImagePaste";
import { sizeWords } from "../../asks/fileWords";
import { openKind } from "../../asks/noteWords";
import { focusAdrift } from "../../shell/focusBack";
import { isPictureType } from "../adapters/routing";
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
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

/** Words a kind of reference reads as when it has no title yet. */
const KIND_WORDS: Record<string, string> = {
  get thread() { return t("deliverables.attach.aThread"); },
  get discussion() { return t("deliverables.attach.aDiscussion"); },
  get project() { return t("deliverables.attach.aProject"); },
  get outcome() { return t("deliverables.attach.anOutcome"); },
  get item() { return t("deliverables.attach.aTask"); },
  get task() { return t("deliverables.attach.aTask"); },
  get ask() { return t("deliverables.attach.anAsk"); },
  get page() { return t("deliverables.attach.aDeliverable"); },
  get routine() { return t("deliverables.who.routine"); },
  get wiki() { return t("deliverables.attach.aWikiDoc"); },
  get board_post() { return t("deliverables.attach.aPost"); },
  get notice() { return t("deliverables.attach.aNotice"); },
  get view() { return t("deliverables.attach.aView"); },
};

/** A reference's title: its own, the app's, else its kind's words. */
export const refTitle = (r: { kind: string; id: string; title?: string }) => r.title || noteAttachHost()?.title(r.id) || KIND_WORDS[r.kind] || t("deliverables.attach.aReference");

/** Its icon: the app's own drawing of it where the app hands one, else its kind's. */
function RefMark(props: { kind: string; id: string }): JSX.Element {
  const Mark = noteAttachHost()?.Mark;
  return Mark ? <Mark kind={props.kind} id={props.id} class="ic dlv-att-k" /> : <Ic i={refIcon(props.kind)} class="ic dlv-att-k" />;
}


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
    <button type="button" class="dlv-att-clip" aria-label={t("deliverables.attach.attachFilesOrReferences")} title={t("deliverables.attach.attach")} aria-haspopup="dialog" disabled={props.disabled} onClick={() => props.onOpen()}>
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
    <Show when={src()} fallback={<Ic i={isPictureType(props.mime) ? "i-img" : "i-doc"} class="ic dlv-att-k" />}>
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
    const to = props.back?.();
    if (focusAdrift(to)) to?.focus({ preventScroll: true });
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
          <ul class="dlv-att-l" aria-label={t("deliverables.attach.attached")}>
            <For each={held().files} keyed={(f) => f.id}>
              {(f) => (
                <li class="dlv-att-f" data-state="done" data-file={f().id}>
                  <span class="dlv-att-o" title={f().name}>
                    <FileMark id={f().id} thumb={f().thumbUrl} mime={f().media_type} size={f().size} />
                    <span class="dlv-att-n">
                      <span class="dlv-att-nm">{f().name || t("deliverables.file")}</span>
                      <span class="dlv-att-s">{sizeWords(f().size)}</span>
                    </span>
                  </span>
                  <button
                    type="button"
                    class="dlv-att-x"
                    data-tip={t("deliverables.remove")}
                    aria-label={t("deliverables.attach.removeNamed", { name: f().name || t("deliverables.attach.fileWord") })}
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
                                {t("deliverables.attach.sizeOf", { done: sizeWords(u().loaded), all: sizeWords(u().size) })}
                              </span>
                              <span
                                class="dlv-att-p"
                                role="progressbar"
                                aria-label={t("deliverables.attach.uploadingName", { name: u().name })}
                                aria-valuemin="0"
                                aria-valuemax={String(u().size)}
                                aria-valuenow={String(u().loaded)}
                                aria-valuetext={t("deliverables.attach.sizeOf", { done: sizeWords(u().loaded), all: sizeWords(u().size) })}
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
                      <button type="button" class="dlv-att-r" aria-label={t("deliverables.attach.tryAgainName", { name: u().name })} onClick={() => retryNoteUpload(u().key)}>
                        {t("deliverables.tryAgain")}
                      </button>
                    </Show>
                    <button
                      type="button"
                      class="dlv-att-x"
                      data-tip={u().state === "failed" ? t("deliverables.remove") : t("deliverables.attach.stopUpload")}
                      aria-label={u().state === "failed" ? t("deliverables.attach.removeNamed", { name: u().name }) : t("deliverables.attach.stopUploadingName", { name: u().name })}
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
                    <RefMark kind={r().kind} id={r().id} />
                    <span class="dlv-att-nm">{refTitle(r())}</span>
                  </button>
                  <button
                    type="button"
                    class="dlv-att-x"
                    data-tip={t("deliverables.remove")}
                    aria-label={t("deliverables.attach.removeNamed", { name: refTitle(r()) })}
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
      if (!gone) setWhy(t("deliverables.attach.notDownloaded", { name: f.name || label }));
    } finally {
      if (!gone) setBusy(null);
    }
  };
  return (
    <Show when={files().length || refs().length}>
      <div class="dlv-att dlv-att-saved">
        <ul class="dlv-att-l" aria-label={t("deliverables.attach.attached")}>
          <For each={files()} keyed={(f) => f.id}>
            {(f, i) => {
              const label = () => f().name || t("deliverables.attach.fileN", { n: String(i() + 1) });
              return (
                <li class="dlv-att-f" data-state="sent" data-file={f().id}>
                  <button type="button" class="dlv-att-o" title={label()} aria-label={t("deliverables.attach.downloadName", { name: label() })} aria-busy={busy() === f().id ? "true" : undefined} onClick={() => void download(f(), label())}>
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
              // A View on a hub that offers no reference to one: its name, as words.
              <Show when={r().kind !== "view" || viewRefOffered()} fallback={<li class="dlv-att-said">{refTitle(r())}</li>}>
                <li class="dlv-att-f dlv-att-ref" data-state="ref" data-ref={r().id}>
                  <button type="button" class="dlv-att-o" title={refTitle(r())} onClick={() => noteAttachHost()?.open(openKind(r().kind), r().id)}>
                    <RefMark kind={r().kind} id={r().id} />
                    <span class="dlv-att-nm">{refTitle(r())}</span>
                  </button>
                </li>
              </Show>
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
