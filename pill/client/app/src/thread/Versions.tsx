// Editing a message the member sent, and moving between the versions an
// edit makes (`thread.edit`): an Edit button on his message, the message
// rewritten in place, and a `1 of 2` switcher where versions part. Beside
// Edit, Copy and Fork from here (`MessageActions.tsx`).

import { Show, createEffect, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Switcher } from "@pill/sync";
import { send } from "../sync";
import { Ic, Stamp } from "../ui";
import { editRefusal } from "../shell/refusals";
import { CopyButton, ForkButton } from "./MessageActions";
import type { ForkAt } from "./MessageActions";
import { DictatedBadge } from "../dictation/DictatedBadge";
import { editToSend } from "./pasteSend";
import { stripSentPasteMarkers } from "./sentPaste";
import { resigned, spokenParts } from "./spoken";

/**
 * A dictated message's mark: in its bubble, under the spoken words on their start edge, always shown (never while the
 * words are being edited). Its time and actions (`.me-tl`) stay under the bubble, as a typed message's do.
 */
export function MeDictated(props: { when: boolean }): JSX.Element {
  return (
    <Show when={props.when}>
      <div class="me-b-dict">
        <DictatedBadge />
      </div>
    </Show>
  );
}

/** The version's switcher on a message: the previous and next versions there. */
export function VersionSwitch(props: { at: Switcher; onPick: (n: number) => void }): JSX.Element {
  const count = () => props.at.options.length;
  const pick = (i: number) => {
    const n = props.at.options[i];
    if (n !== undefined) props.onPick(n);
  };
  return (
    <span class="vsw" role="group" aria-label="Versions">
      <button type="button" class="ib" aria-label="Previous version" disabled={props.at.at <= 0} onClick={() => pick(props.at.at - 1)}>
        <Ic i="i-back" class="ic s" />
      </button>
      <span class="num" aria-live="polite">
        {props.at.at + 1} of {count()}
      </span>
      <button type="button" class="ib vsw-next" aria-label="Next version" disabled={props.at.at >= count() - 1} onClick={() => pick(props.at.at + 1)}>
        <Ic i="i-back" class="ic s" />
      </button>
    </span>
  );
}

/**
 * A member's message with its Edit button: rewritten in place, it is sent as
 * `thread.edit` and the thread runs again from it as a new version.
 */
export function EditableMessage(props: {
  thread: string;
  seq: number;
  /** The words as drawn, and as the edit's field opens with them. */
  text: string;
  /** What followed them unseen (a brief's context, `stripBriefContext`): sent on, as it was, after the edited words. */
  hiddenTail?: string;
  /** When it was sent: a quiet time on its row, shown on hover or focus (always, where nothing hovers). */
  at?: number;
  version: number;
  editable: boolean;
  /** The words Copy takes, when the message has any. */
  copy?: string | undefined;
  /** Where Fork from here cuts the thread, when it may be forked here. */
  fork?: ForkAt | undefined;
  /** Its words were spoken: the dictated mark in its bubble, and its signature kept through an edit. */
  dictated?: boolean;
  /**
   * Whether its words may carry the dictation signature (`mayCarryDictated`; unset: true). False: a signature in them is
   * its sender's words, put in the edit's field as written and never signed again.
   */
  allowDictated?: boolean;
  /** Whether a long paste in its words is drawn as a chip (`mayCarryInline`; unset: true): edited as words, marked again as it goes. */
  allowPastes?: boolean;
  switcher?: Switcher | undefined;
  onPick: (n: number) => void;
  /** Whether its row shows the versions' switcher now: none while its words are edited. */
  onVersions?: (shown: boolean) => void;
  onEdited: () => void;
  children: JSX.Element;
}): JSX.Element {
  const [editing, setEditing] = createSignal(false);
  const [draft, setDraft] = createSignal("");
  const [failed, setFailed] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  let box: HTMLTextAreaElement | undefined;
  createEffect(
    () => !!props.switcher && !editing(),
    (on) => void props.onVersions?.(on),
  );
  // Its words as the member wrote them: a dictated message's signature is never put in the field to edit.
  const words = () => {
    // A long paste as its words, never the marks around them.
    const plain = (s: string) => (props.allowPastes !== false ? stripSentPasteMarkers(s) : s);
    if (props.allowDictated === false) return { text: plain(props.text), dictated: false };
    const p = spokenParts(props.text);
    return { text: plain(`${p.words}${p.tail}`), dictated: p.dictated };
  };
  const open = () => {
    setDraft(words().text);
    setFailed(null);
    setEditing(true);
    queueMicrotask(() => {
      box?.focus();
      box?.setSelectionRange(box.value.length, box.value.length);
    });
  };
  const save = async () => {
    const text = draft().trim();
    if (!text || busy()) return;
    if (text === words().text.trim()) return void setEditing(false);
    setBusy(true);
    // Spoken words edited are still mostly spoken: the new version goes signed as the old one was, and keeps any hidden
    // brief context (`hiddenTail`) untouched after it.
    // A long paste the edit left as it was keeps its chip.
    const signed = resigned(props.allowPastes !== false ? editToSend(text, props.text) : text, words().dictated);
    const a = await send("thread.edit", { thread: props.thread, message: props.seq, text: props.hiddenTail ? `${signed}${props.hiddenTail}` : signed, version: props.version }).answer;
    setBusy(false);
    if (!a.ok) return void setFailed(editRefusal(a.reason));
    setEditing(false);
    props.onEdited();
  };
  return (
    <>
      {/* The bubble: the words (and a dictated message's mark under them), or the edit's field in their place. Its
          time and actions go under it. */}
      <div class="me-b" data-dict={props.dictated && !editing() ? "" : undefined}>
        <Show
          when={editing()}
          fallback={
            <>
              {props.children}
              <MeDictated when={!!props.dictated} />
            </>
          }
        >
          <form
            class="me-ed"
            onSubmit={(e) => {
              e.preventDefault();
              void save();
            }}
          >
            <textarea
              ref={(el) => (box = el)}
              class="me-ed-t"
              aria-label="Message"
              rows={Math.min(12, Math.max(2, draft().split("\n").length))}
              value={draft()}
              onInput={(e) => setDraft(e.currentTarget.value)}
              onKeyDown={(e) => {
                if (e.key === "Escape") {
                  e.preventDefault();
                  setEditing(false);
                } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
                  e.preventDefault();
                  void save();
                }
              }}
            />
            <Show when={failed()}>{(why) => <p class="me-ed-why" role="alert">{why()}</p>}</Show>
            <span class="me-ed-a">
              <button type="button" class="btn" onClick={() => setEditing(false)}>
                Cancel
              </button>
              <button type="submit" class="btn pri" disabled={busy() || !draft().trim()}>
                Send
              </button>
            </span>
          </form>
        </Show>
      </div>
      <Show when={!editing()}>
        <span class="me-tl" data-vsw={props.switcher ? "" : undefined} data-three={props.copy && props.editable && props.fork ? "" : undefined}>
          <Stamp at={props.at} class="me-ts" />
          <Show when={props.switcher}>{(s) => <VersionSwitch at={s()} onPick={props.onPick} />}</Show>
          <Show when={props.copy}>{(words) => <CopyButton text={words} label="Copy message" class="me-copy" />}</Show>
          <Show when={props.editable}>
            <button type="button" class="ib me-edit" aria-label="Edit message" title="Edit" onClick={open}>
              <Ic i="i-edit" class="ic s" />
            </button>
          </Show>
          <Show when={props.fork}>{(at) => <ForkButton at={at} class="me-fork" />}</Show>
        </span>
      </Show>
    </>
  );
}
