// The upload control of a `file` part of an ask (Asks v2, slice 5b), wherever it is answered: the ask's own screen or
// its card in a thread. One target to tap for the picker, to drop files on, or to paste into while it has
// the focus; what the part takes said under it (advisory, as the record keeps it). Each file on its way shows how far
// it is and can be stopped; one that failed says why, with Try again and Remove; each uploaded file is a chip with its
// preview or kind, its name and size, and Remove. What goes up and what is uploaded live outside the control
// (`fileUploads.ts`, `held.ts`), so stepping away from the ask and back loses nothing. And an answer's files, once
// sent: chips that download the file from the hub (`attachment.file`).

import { For, Show, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Ic, str } from "../ui";
import { filesOf, pastedFiles } from "../attach/pastedFiles";
import { captureGhostFilePaste, settledFiles } from "../attach/webkitImagePaste";
import { isPictureType } from "../deliverables/adapters/routing";
import { saveFileData } from "../files/download";
import { readKept } from "../files/threadFile";
import { useKeptPicture } from "./askMedia";
import { heldOf } from "./held";
import { cancelUpload, dismissUpload, knownFile, onUploadLanded, removeFile, retryUpload, startUploads, uploadsOf } from "./fileUploads";
import { acceptAttr, sizeWords, storedFiles, uploadHint } from "./fileWords";
import "../design/asks-files.css";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

const specOf = (p: Row) => (p.spec ?? {}) as Row;

/** A file's mark: its own preview where it is a picture this page made one of, else its kind. */
export function Mark(props: { thumb?: string; mime: string; onError?: () => void }): JSX.Element {
  return (
    <Show when={props.thumb} fallback={<Ic i={isPictureType(props.mime) ? "i-img" : "i-doc"} class="ic akfu-k" />}>
      {(src) => <img class="akfu-th" src={src()} alt="" draggable="false" onError={() => props.onError?.()} />}
    </Show>
  );
}

/**
 * A sent file's mark: a picture shows itself again, read back from the hub as the ask's other media are
 * (`useKeptPicture`: in its turn, shared and kept a while, and only a raster picture its bytes say it is, never an
 * SVG); anything else, one still being read, one that could not be read or drawn, its kind's mark.
 */
function SavedMark(props: { id: string; mime: string; size: number | null }): JSX.Element {
  const kept = useKeptPicture(
    () => props.id,
    () => props.mime,
    () => props.size,
  );
  const [broken, setBroken] = createSignal(false, { ownedWrite: true });
  return <Mark thumb={broken() ? undefined : (kept() ?? undefined)} mime={props.mime} onError={() => setBroken(true)} />;
}

export function FileUpload(props: {
  ask: string;
  part: Row;
  id: string;
  /** Held back while the answer is on its way. */
  disabled?: boolean;
  /** Said under the control when Send found it missing. */
  fault?: string;
}): JSX.Element {
  const pid = () => str(props.part.id);
  const several = () => specOf(props.part).several === true;
  const files = () => heldOf(props.ask, pid()).files ?? [];
  const going = () => uploadsOf(props.ask, pid());
  const [note, setNote] = createSignal("", { ownedWrite: true });
  const [over, setOver] = createSignal(false, { ownedWrite: true });
  let input: HTMLInputElement | undefined;
  let root: HTMLDivElement | undefined;
  let gone = false;
  onCleanup(() => (gone = true));
  // Asked before a paste: said yes to while it takes files, so WebKit (Safari, the desktop app) offers Paste and
  // Cmd+V on the control, which is no field.
  onSettled(() => {
    const el = root;
    if (!el) return;
    const before = (e: Event) => {
      if (!props.disabled) e.preventDefault();
    };
    el.addEventListener("beforepaste", before);
    return () => el.removeEventListener("beforepaste", before);
  });
  /**
   * Runs `then` a frame after `from` was pressed or held the focus, once Solid has redrawn: only while the control is
   * up, `from` has gone, and the focus fell to the page with it. Left alone when the member has moved it on.
   */
  const afterFrame = (from: Element, then: (el: HTMLDivElement) => void) =>
    requestAnimationFrame(() => {
      if (gone || !root || from.isConnected) return;
      const now = document.activeElement;
      if (now && now !== document.body) return;
      then(root);
    });
  /** `el` when it can take the focus: on the page and not held back. */
  const usable = (el: HTMLElement | null | undefined) => (el?.isConnected && !(el as HTMLButtonElement).disabled ? el : null);
  /** The Remove of the uploaded file `id`'s chip, matched by its data, never put into a selector. */
  const doneRemove = (el: HTMLElement, id: string | undefined) =>
    id === undefined ? null : usable(Array.from(el.querySelectorAll<HTMLElement>('.akfu-f[data-state="done"]')).find((c) => c.dataset.file === id)?.querySelector<HTMLElement>(".akfu-x"));
  const target = (el: HTMLElement) => usable(el.querySelector<HTMLElement>(".akfu-drop"));
  /** Each upload of this part that landed, by its key: the id of the file it became. */
  const landed = new Map<number, string>();
  /**
   * A file's Remove or Stop pressed: once its chip is gone, the focus goes to the chip that took its place (or the one
   * before it), else to the upload target, never lost to the page.
   */
  const refocus = (from: HTMLElement) => {
    const acts = () => Array.from(root?.querySelectorAll<HTMLElement>(".akfu-l .akfu-x") ?? []);
    const at = acts().indexOf(from);
    afterFrame(from, (el) => {
      const left = acts();
      (left[Math.min(Math.max(at, 0), left.length - 1)] ?? el.querySelector<HTMLElement>(".akfu-drop"))?.focus();
    });
  };
  /**
   * A failed file's Try again pressed: the button goes as the upload starts again, so the focus goes to the same chip's
   * Stop; the file already landed, to its Remove; else to the upload target.
   */
  const refocusRetry = (from: HTMLElement, key: number) => {
    const chip = from.closest<HTMLElement>(".akfu-f");
    afterFrame(from, (el) => {
      const stop = chip?.isConnected ? chip.querySelector<HTMLElement>(".akfu-x") : null;
      (stop ?? doneRemove(el, landed.get(key)) ?? target(el))?.focus();
    });
  };
  // A file landed while its going chip held the focus (its Stop, as after Try again): that chip goes, so the focus goes
  // to the uploaded file's Remove, else to the upload target. Told before the redraw, so the focus is still on the chip.
  onCleanup(
    onUploadLanded((ask, part, key, id, slot) => {
      if (gone || slot !== "answer" || ask !== props.ask || part !== pid() || !root) return;
      landed.set(key, id);
      const was = document.activeElement;
      const chip = root.querySelector<HTMLElement>(`.akfu-f[data-upload="${key}"]`);
      if (!(was instanceof HTMLElement) || !chip?.contains(was)) return;
      afterFrame(was, (el) => (doneRemove(el, id) ?? target(el))?.focus());
    }),
  );
  onCleanup(() => landed.clear());
  // Entering a child of the target is a new dragenter before the old dragleave: counted, the target never flickers.
  let depth = 0;
  const add = (list: File[]) => {
    if (props.disabled || !list.length) return;
    setNote(startUploads(props.ask, pid(), list, several()));
  };
  const carriesFiles = (e: DragEvent) => Array.from(e.dataTransfer?.types ?? []).includes("Files");
  const title = () => (several() ? (files().length ? t("asks.up.more") : t("asks.up.files")) : files().length || going().length ? t("asks.up.another") : t("asks.up.file"));
  const faultId = () => `${props.id}-fault`;
  return (
    <div
      ref={(el) => (root = el)}
      class="akfu"
      data-drag={over() ? "" : undefined}
      onDragEnter={(e) => {
        if (!carriesFiles(e)) return;
        e.preventDefault();
        depth++;
        setOver(true);
      }}
      onDragOver={(e) => {
        if (!carriesFiles(e)) return;
        e.preventDefault();
        if (e.dataTransfer) e.dataTransfer.dropEffect = props.disabled ? "none" : "copy";
      }}
      onDragLeave={() => {
        depth = Math.max(0, depth - 1);
        if (!depth) setOver(false);
      }}
      onDrop={(e) => {
        if (!carriesFiles(e) && !(e.dataTransfer?.files?.length ?? 0)) return;
        e.preventDefault();
        depth = 0;
        setOver(false);
        add(filesOf(e.dataTransfer));
      }}
      onPaste={(e) => {
        if (props.disabled) return;
        // As the composer takes them (`attach/RefPicker.tsx`): a screenshot's name read back, a spreadsheet's cells left as words.
        const list = pastedFiles(e.clipboardData);
        if (list.length) {
          // Taken here, never also by a composer on screen (`thread/strayPaste.ts`).
          e.preventDefault();
          e.stopPropagation();
          add(list);
          return;
        }
        // WebKit's HDR screenshot, a paste of no file: read through the trap, never cancelled, and kept from the composer.
        const ghost = captureGhostFilePaste(e, (works) => {
          void settledFiles(works).then((recovered) => {
            if (!gone && !props.disabled && recovered.length) add(recovered);
          });
        });
        if (ghost) e.stopPropagation();
      }}
    >
      <button
        type="button"
        class="akfu-drop"
        id={`${props.id}-drop`}
        disabled={props.disabled}
        // What it takes (`.akfu-h`) is in its name already: only a fault describes it.
        aria-describedby={props.fault ? faultId() : undefined}
        aria-invalid={props.fault ? "true" : undefined}
        onClick={() => input?.click()}
      >
        <Ic i="i-upl" class="ic akfu-i" />
        <span class="akfu-t">{title()}</span>
        <span class="akfu-h">
          {uploadHint(specOf(props.part).accept, several())}
        </span>
      </button>
      <input
        ref={(el) => (input = el)}
        type="file"
        hidden
        tabindex="-1"
        aria-label={several() ? t("asks.up.choose") : t("asks.up.chooseOne")}
        accept={acceptAttr(specOf(props.part).accept)}
        multiple={several()}
        onChange={(e) => {
          const el = e.currentTarget;
          add(Array.from(el.files ?? []));
          // The same file can be picked again after it was removed.
          el.value = "";
        }}
      />
      <Show when={props.fault}>
        <p class="akq-er" id={faultId()} role="alert">
          {props.fault}
        </p>
      </Show>
      <Show when={note()}>
        <p class="akfu-note" role="status">
          {note()}
        </p>
      </Show>
      <Show when={going().length || files().length}>
        <ul class="akfu-l" aria-label={several() ? t("asks.up.yours") : t("asks.up.your")}>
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
                  data-tip={t("asks.removeTip")}
                  aria-label={t("asks.removeWhat", { name: f().name })}
                  disabled={props.disabled}
                  onClick={(e) => {
                    refocus(e.currentTarget);
                    removeFile(props.ask, pid(), f().id);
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
                              {t("asks.up.loaded", { done: sizeWords(u().loaded), size: sizeWords(u().size) })}
                            </bdi>
                          </span>
                          <span
                            class="akfu-p"
                            role="progressbar"
                            aria-label={t("asks.up.uploading", { name: u().name })}
                            aria-valuemin="0"
                            aria-valuemax={String(u().size)}
                            aria-valuenow={String(u().loaded)}
                            aria-valuetext={t("asks.up.loaded", { done: sizeWords(u().loaded), size: sizeWords(u().size) })}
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
                      // Its name starts with the words on it (WCAG 2.5.3), so "click Try again" finds it.
                      aria-label={t("asks.up.tryAgain", { name: u().name })}
                      onClick={(e) => {
                        refocusRetry(e.currentTarget, u().key);
                        retryUpload(u().key, several());
                      }}
                    >
                      {t("asks.w.tryAgain")}
                    </button>
                  </Show>
                  <button
                    type="button"
                    class="ib akfu-x"
                    data-tip={u().state === "failed" ? t("asks.removeTip") : t("asks.up.stopTip")}
                    aria-label={u().state === "failed" ? t("asks.removeWhat", { name: u().name }) : t("asks.up.stop", { name: u().name })}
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
        </ul>
      </Show>
    </div>
  );
}

/**
 * An answer's files, sent: a chip each, its kind, name and size, that downloads it from the hub. Before the hub has
 * said what it kept (an answer drawn ahead of it), each is named as it was uploaded here, else numbered.
 */
export function AnsweredFiles(props: { value: Row; id: string; label?: string }): JSX.Element {
  const files = createMemo(() =>
    storedFiles(props.value).map((f) => {
      const k = knownFile(f.id);
      return { id: f.id, name: f.name || k?.name || "", size: f.size ?? k?.size ?? null, mime: f.mime || k?.media_type || "" };
    }),
  );
  const [busy, setBusy] = createSignal<string | null>(null, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  let gone = false;
  onCleanup(() => {
    gone = true;
  });
  const download = async (f: { id: string; name: string }, label: string) => {
    if (busy()) return;
    setBusy(f.id);
    setWhy("");
    try {
      // No `thread`: an ask raised in an assistant's contact conversation (which can't send the owner a file) or with no
      // thread at all needs none, and `attachment.file` is the member's own, its `shown_in` letting them read it without one.
      // `readKept`: its pieces sized and paced for the line it is on (`relay`, `wide`, `binary`).
      const got = await readKept(null, f.id, { stopped: () => gone });
      if (gone) return;
      // A link, the share sheet, or the app's own save (`files/download.ts`): a failure there says so itself.
      await saveFileData({ data: got.blob, name: f.name || got.name || label, mime: got.mime });
    } catch {
      if (!gone) setWhy(t("asks.up.couldntDownload", { name: f.name || label }));
    } finally {
      if (!gone) setBusy(null);
    }
  };
  return (
    <Show when={files().length}>
      <ul class="akfu-l akfu-sent" id={props.id} aria-label={props.label ?? t("asks.up.sent")}>
        <For each={files()}>
          {(f, i) => {
            const label = () => f.name || t("asks.up.fileN", { n: i() + 1 });
            return (
              <li class="akfu-f" data-state="sent">
                <button type="button" class="akfu-o" aria-label={t("asks.up.download", { name: label() })} aria-busy={busy() === f.id ? "true" : undefined} onClick={() => void download(f, label())}>
                  <SavedMark id={f.id} mime={f.mime} size={f.size} />
                  <span class="akfu-n">
                    <span class="akfu-nm">{label()}</span>
                    <Show when={f.size !== null}>
                      <span class="akfu-s num">{sizeWords(f.size)}</span>
                    </Show>
                  </span>
                  <Ic i="i-dl" class="ic s akfu-d" />
                </button>
              </li>
            );
          }}
        </For>
      </ul>
      <Show when={why()}>
        <p class="akq-er" role="alert">
          {why()}
        </p>
      </Show>
    </Show>
  );
}
