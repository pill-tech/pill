// What the editable adapters (CSV/TSV, Markdown, code, plain text) draw around an edit, in the surface's own tool
// vocabulary (`../ChromeTools`): Undo and Redo in the bar as Pill Office and the PDF editor have them (every edit
// saves itself, so there is no Save), and a save that could not land said once with its way out.

import { Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { IconTool, ToolGroup } from "../ChromeTools";
import { EDIT_WORDS } from "./editSave";
import type { EditSave } from "./editSave";

/** Undo and Redo: live while a save lands in the background (an undo past it saves again by itself). */
export function SaveTools(props: { canUndo: boolean; canRedo: boolean; onUndo: () => void; onRedo: () => void }): JSX.Element {
  return (
    <ToolGroup label="History">
      <IconTool icon="i-undo" label="Undo" keys="Meta+Z Control+Z" disabled={!props.canUndo} onClick={() => props.onUndo()} />
      <IconTool icon="i-redo" label="Redo" keys="Meta+Shift+Z Control+Y" disabled={!props.canRedo} onClick={() => props.onRedo()} />
    </ToolGroup>
  );
}

/** A save that could not land: a conflict (keep a copy, or drop the edits) or a failure (Retry, kept in reach). */
export function EditNotices(props: { edit: EditSave }): JSX.Element {
  return (
    <>
      <Show when={props.edit.conflict()}>
        <p class="dlv-notice dla-edit-notice dlv-save-notice" role="alert">
          <span>{EDIT_WORDS.conflict}</span>
          <span class="dlv-notice-actions">
            <button type="button" class="dlv-retry" onClick={() => props.edit.downloadMine()}>
              {EDIT_WORDS.keepCopy}
            </button>
            <button type="button" class="dlv-retry" onClick={() => void props.edit.discard()}>
              {EDIT_WORDS.discard}
            </button>
          </span>
        </p>
      </Show>
      <Show when={!props.edit.conflict() && props.edit.notice()}>
        {/* `dlv-save-notice`: a line that says Conflict or Save failed and stays until it is settled, so a narrow bar
            need not say it too (deliverables.css). Never one that can be dismissed. */}
        <p class={["dlv-notice dla-edit-notice", { "dlv-save-notice": props.edit.failed() }]} role="alert">
          <span>{props.edit.notice()}</span>
          <span class="dlv-notice-actions">
            {/* A failed save keeps its Retry in reach (the bar's Save failed has no action of its own): never dismissed
                into a dead end. Any other notice is dismissed. */}
            <Show
              when={props.edit.failed()}
              fallback={
                <button type="button" class="dlv-link" onClick={() => props.edit.dismissNotice()}>
                  {EDIT_WORDS.dismiss}
                </button>
              }
            >
              <button type="button" class="dlv-retry" onClick={() => void props.edit.retry()}>
                {EDIT_WORDS.retry}
              </button>
            </Show>
          </span>
        </p>
      </Show>
    </>
  );
}
