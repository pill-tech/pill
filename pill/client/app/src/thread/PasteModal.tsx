// A long paste opened from its chip in the composer's words (waves/active #45451, owner round 1): its kind and facts,
// its words in a roomy code-face editor, and what can be done with it: Save, Expand inline (its words in place of the
// chip), Remove (the chip out of the words), Cancel. A soft modal on a desktop or a tablet, a sheet from the bottom on
// a phone (`kit/Sheet`), as the snippets' modal is. A sent one, opened from its chip in the message, is the same sheet to
// read and copy alone (`readOnly`), shown by the app's frame (`SentPasteHost`): a message drawn anew under it, or scrolled
// out of the list as a reply streams in, never shuts it.

import { Show, createEffect, createSignal, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Sheet } from "../kit/Sheet";
import { Btn } from "../kit/Button";
import { CopyButton } from "../kit/Code";
import { Ic } from "../ui";
import { useTouchOnlyPointer } from "./composerKeys";
import { PASTE_KIND_ICON, detectPasteKind, pasteMetrics } from "./sentPaste";
import type { PasteWords } from "./sentPaste";
import { closeSentPaste, sentPasteOpen } from "./sentPasteView";
import "../design/composer-superpowers.css";

/**
 * The paste a chip stands for, open. `onSave`: its words as edited (emptied, the caller takes the chip out). `onExpand`:
 * the words in place of the chip. `onRemove`: the chip out of the words. `onClose`: let go (Cancel, Escape, the scrim, a
 * pull down), with the words as edited when they differ from the paste's (the caller offers them back), else null.
 * `text`: words to open on instead of the paste's own (edits given back). `touch`: a finger only, so opening it never
 * raises the keyboard over the words (the focus goes to Close). `readOnly`: its words to read, select and copy, in no
 * field at all (a tap never raises the keyboard), and nothing to do with them but Copy and Close.
 */
export function PasteModal(props: {
  paste: PasteWords | null;
  text?: string | null;
  touch?: boolean;
  readOnly?: boolean;
  onSave?: (text: string) => void;
  onExpand?: (text: string) => void;
  onRemove?: () => void;
  onClose: (unsaved: string | null) => void;
}): JSX.Element {
  const [edited, setEditedSig] = createSignal("", { ownedWrite: true });
  // Kept in a plain variable too: a key that saves can come in the same task as the last one typed.
  let editedNow = "";
  const setEdited = (text: string) => {
    editedNow = text;
    setEditedSig(text);
  };
  let area: HTMLTextAreaElement | undefined;
  /** The words put in the editor, the caret at their start (the first key never jumps to their last line). */
  const fill = (el: HTMLTextAreaElement, text: string) => {
    el.value = text;
    el.setSelectionRange(0, 0);
    el.scrollTop = 0;
  };
  const opening = () => untrack(() => props.text ?? props.paste?.text ?? "");
  // Opened on a paste: its words as kept, or the edits given back. To read alone, on any other paste, one of the same id
  // too; in the editor by its id, so a change made to it elsewhere never writes over what is being typed.
  createEffect(
    () => (props.readOnly ? props.paste : (props.paste?.id ?? null)),
    (on) => {
      if (!on) return;
      const text = opening();
      setEdited(text);
      if (area) fill(area, text);
    },
  );
  const kind = () => detectPasteKind(edited() || props.paste?.text || "");
  const close = () => props.onClose(props.paste && editedNow !== props.paste.text ? editedNow : null);
  return (
    <Sheet
      open={!!props.paste}
      label={`Paste: ${kind()}`}
      title={
        <span class="pm-h">
          <Ic i={PASTE_KIND_ICON[kind()]} class="ic s pm-ic" />
          <span class="pm-n">
            <span class="pm-k">{kind()}</span>
            <span class="pm-m num">{pasteMetrics(edited())}</span>
          </span>
          <CopyButton class="pm-cp" text={() => editedNow} label="Copy text" />
        </span>
      }
      onClose={close}
      class="pm-sheet"
      wide
      initialFocus={props.touch ? undefined : ".pm-t"}
    >
      <Show when={props.paste && props.readOnly}>
        <div class="pm-comp pm-ro u-on-float">
          <pre class="pm-t" tabindex="0" role="region" aria-label="Pasted text">
            {props.paste!.text}
          </pre>
        </div>
      </Show>
      <Show when={props.paste && !props.readOnly}>
        <div class="pm-comp u-on-float">
          <textarea
            ref={(el) => {
              area = el;
              fill(el, untrack(() => editedNow || opening()));
            }}
            class="pm-t"
            aria-label="Pasted text"
            autocorrect="off"
            autocapitalize="off"
            spellcheck="false"
            onInput={(e) => setEdited((e.currentTarget as HTMLTextAreaElement).value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
                e.preventDefault();
                props.onSave?.(editedNow);
              }
            }}
          />
          <div class="pm-a">
            <Btn kind="quiet" class="pm-rm" icon="i-trash" onClick={() => props.onRemove?.()}>
              Remove
            </Btn>
            <span class="pm-sp" />
            <Btn class="pm-inl" onClick={() => props.onExpand?.(editedNow)}>
              Expand inline
            </Btn>
            <Btn kind="quiet" class="pm-no" onClick={close}>
              Cancel
            </Btn>
            <Btn kind="pri" class="pm-save" onClick={() => props.onSave?.(editedNow)}>
              Save
            </Btn>
          </div>
        </div>
      </Show>
    </Sheet>
  );
}

/** The sent paste open now (`openSentPaste`), to read: mounted once by the app's frame. */
export function SentPasteHost(): JSX.Element {
  const touch = useTouchOnlyPointer();
  return <PasteModal readOnly paste={sentPasteOpen()} touch={touch()} onClose={closeSentPaste} />;
}
