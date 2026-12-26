// A message sent while its files upload (`uploadSend.ts`), drawn where it will land: a bubble at the thread's end
// (`UploadBubbles`), or the strip over the composer for a queued one and a new discussion's first (`UploadStrip`).
// Each says how far its files are with a hairline and a few words, and offers Edit and Cancel (Retry once it failed).
// Nothing here is a live region: what changes is said by the app's announcer (`uploadSend.ts`).

import { For, Show, createEffect, createMemo, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic } from "../ui";
import { EntityChip } from "../attach/EntityChip";
import { SentText } from "../attach/Sent";
import { fileIcon, fileKind } from "../attach/fileIcon";
import { openKeptFile, openLocalFile } from "../files/threadFile";
import { arriveSent, relaySent } from "../kit/motion";
import { go } from "../route";
import { isChip, serialize } from "./composerModel";
import type { Value } from "./composerModel";
import { pastesToSend } from "./pasteSend";
import { pasteLabel, pasteOf } from "./smartPaste";
import type { SmartPaste } from "./smartPaste";
import { HELD_AS_SECRET, cancelOutgoing, editOutgoing, localFiles, outgoingBubbles, outgoingStrip, progressOf, retryOutgoing, spokenValue, transcribing } from "./uploadSend";
import { WaveMark } from "../dictation/DictatedBadge";
import type { OutgoingSend, UploadHandle } from "./uploadSend";

/**
 * The words a waiting message shows: its own, with entities, node files and long pastes in place as it will be drawn once
 * sent; its uploads are drawn apart. `line`: read on one line (the strip), each paste by its name (`Log, 84 lines`).
 */
function wordsOf(value: Value, line = false): string {
  const shown: Value = [];
  const pastes: SmartPaste[] = [];
  for (const seg of value) {
    if (!isChip(seg)) shown.push(seg);
    else if (seg.type === "paste") {
      const p = pasteOf(seg.value);
      if (p && !line) (pastes.push(p), shown.push(seg));
      else shown.push(p ? pasteLabel(p.text) : seg.label);
    } else if (seg.type !== "att") shown.push(seg);
  }
  return pastesToSend(serialize(shown).text.trim(), pastes).text;
}

/** Its uploads and kept files, in the order they stand in its words: each with its upload, by its own id or the hub's. */
function filesOf(item: OutgoingSend): Array<{ key: string; name: string; mime: string; handle: UploadHandle | null }> {
  const by = new Map(item.handles.flatMap((h) => [[h.id, h] as const, ...(h.resolved() ? [[h.resolved()!.id, h] as const] : [])]));
  const out: Array<{ key: string; name: string; mime: string; handle: UploadHandle | null }> = [];
  for (const seg of item.value) {
    if (!isChip(seg) || seg.type !== "att") continue;
    const h = by.get(seg.value) ?? null;
    if (h?.empty) continue;
    out.push({ key: seg.value, name: h ? h.name() : seg.label, mime: h ? h.mime() : String(seg.data?.mime ?? ""), handle: h });
  }
  return out;
}

/** Opens a file of a waiting message: from its bytes here, without touching its upload, else the hub's copy. */
function openFile(f: { key: string; name: string; handle: UploadHandle | null }, thread: string | null, messageable: boolean): void {
  const kept = f.handle?.resolved()?.id ?? (/^att_/.test(f.key) ? f.key : null);
  const file = f.handle?.file() ?? localFiles.get(kept ?? f.key) ?? localFiles.get(f.key);
  if (file) return void openLocalFile(file, { name: f.name, attId: kept, thread, messageable });
  if (kept) void openKeptFile(thread, kept, f.name, messageable);
}

/** One file of a waiting message: its picture small (or its icon), its name, and a spinner while it goes. */
function UpChip(props: { f: { key: string; name: string; mime: string; handle: UploadHandle | null }; thread: string | null; messageable: boolean }): JSX.Element {
  const h = () => props.f.handle;
  const image = () => props.f.mime.startsWith("image/");
  const state = () => h()?.state() ?? "done";
  return (
    <button
      type="button"
      class="ech file up-ch"
      data-file={image() ? "picture" : fileKind(props.f.name, props.f.mime)}
      data-state={state()}
      title={props.f.name}
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
        openFile(props.f, props.thread, props.messageable);
      }}
    >
      <Show when={h()?.thumb()} fallback={<Ic i={image() ? "i-image" : fileIcon(props.f.name, props.f.mime)} class="ic s" />}>
        <img class="icth" src={h()!.thumb()} alt="" decoding="async" draggable="false" />
      </Show>
      <span class="echt">{props.f.name}</span>
      <Show when={state() === "uploading" || state() === "decoding"}>
        <span class="icsp" aria-hidden="true" />
      </Show>
      <Show when={state() === "error"}>
        <Ic i="i-fail" class="ic s up-fail" />
      </Show>
    </button>
  );
}

/** Where a waiting message stands: words for its state, and the hairline under them. */
function useStatus(item: () => OutgoingSend) {
  const progress = createMemo(() => progressOf(item().handles));
  const uploadsGo = () => item().handles.some((h) => h.active());
  const going = () => uploadsGo() || transcribing(item());
  const label = (): JSX.Element => {
    const p = item().phase();
    if (p === "error") return null;
    if (p === "sending") return "Sending";
    // Its words still being written down: said first, with the spoken mark, whatever its files are doing.
    if (transcribing(item()))
      return (
        <>
          <WaveMark class="wvm wvm-live me-up-wvm" />
          {uploadsGo() ? "Transcribing & uploading" : "Transcribing…"}
        </>
      );
    // Every file kept, or none to wait on: it waits for a message sent before it.
    if (!going()) return "Waiting";
    const g = progress();
    if ("pct" in g)
      return (
        <>
          {g.files > 1 ? `Uploading ${g.files} files` : "Uploading"} <span class="num">{g.pct}%</span>
        </>
      );
    if (g.files > 1)
      return (
        <>
          Uploading{" "}
          <span class="num">
            {Math.min(g.done + 1, g.files)} of {g.files}
          </span>
        </>
      );
    return "Uploading";
  };
  /** The hairline: how far, filled; on its way with no measure, sliding; nothing while it waits or failed. */
  const bar = () => {
    const p = item().phase();
    if (p === "error") return null;
    if (p === "sending") return { indet: true, pct: 0 };
    if (!going()) return null;
    if (transcribing(item())) return { indet: true, pct: 0 };
    const g = progress();
    return "pct" in g ? { indet: false, pct: g.pct } : { indet: true, pct: 0 };
  };
  return { label, bar };
}

/** The words of the composer a waiting message was sent from (`#msg`), as near it as can be found. */
function wordsNear(el: Element | undefined): HTMLElement | null {
  return el?.closest(".cmp")?.querySelector<HTMLElement>("#msg") ?? document.querySelector<HTMLElement>(".th #msg") ?? document.getElementById("msg");
}

/** Whether the focus is nowhere (on the page's body): what held it went from under it. */
const focusLost = () => !document.activeElement || document.activeElement === document.body || !document.activeElement.isConnected;

/** The hairline, its fill and its meta row with the actions: the same under a bubble and in the strip. */
/**
 * Edit, back where it was pressed: into the thread it is drawn in (`into`), else the draft it was written in. One that
 * went back to New instead (it carries an ask or a brief, which only New holds) opens New, so it is seen there.
 */
function editFrom(item: OutgoingSend, into?: string): void {
  const went = editOutgoing(item.id, into);
  if (into && went && went !== into) go({ project: item.brief?.project ?? null, screen: { kind: "new" } });
}

function Foot(props: { item: OutgoingSend; tag?: JSX.Element; into?: string }): JSX.Element {
  const st = useStatus(() => props.item);
  const failed = () => props.item.phase() === "error";
  // Being sent: the hub may already have it, so there is nothing to take back or edit (`uploadSend.ts` refuses both).
  const settled = () => props.item.phase() !== "sending";
  /** Retry: offered unless its dictation failed for good (nothing heard, no model set) or was stopped. */
  const retryable = () => {
    if (!failed() || props.item.error() === HELD_AS_SECRET) return false;
    const d = props.item.dictation?.handle;
    // Its dictation still going (a file of it failed meanwhile): the file is retried, the words keep coming.
    return !d || d.state() === "done" || d.active() || d.canRetry();
  };
  /** Edit: never while its words are still being written down, and only with something to give back. */
  const editable = () => {
    const i = props.item;
    if (transcribing(i)) return false;
    return !!wordsOf(spokenValue(i)) || i.value.some(isChip) || i.cites.length + i.notes.length + i.refs.length > 0 || !!i.brief;
  };
  let root: HTMLDivElement | undefined;
  // The focus was in its actions: once they go (the message sent, edited back, cancelled, or being sent), it goes back
  // to the words it was written in, never left on the page's body.
  let held = false;
  let words: HTMLElement | null = null;
  const onFocusIn = () => {
    held = true;
    words = wordsNear(root);
  };
  // Only focus taken somewhere else lets go of it: one lost to nowhere (its button removed) is still ours to give back.
  const onFocusOut = (e: FocusEvent) => {
    const to = e.relatedTarget as Node | null;
    if (to && !root?.contains(to)) held = false;
  };
  // Read as the actions go, before the browser's own focusout on their removal clears it; acted on a task later, once
  // what changed is drawn: only if the focus was left nowhere.
  const giveBack = () => {
    if (!held) return;
    const to = words;
    setTimeout(() => {
      if (!focusLost()) return;
      held = false;
      (to?.isConnected ? to : wordsNear(undefined))?.focus();
    }, 0);
  };
  onCleanup(giveBack);
  createEffect(settled, (on) => void (!on && giveBack()));
  /** Retry: its button goes once pressed, so the focus moves to the message's Edit. */
  const retry = () => {
    const had = !!root?.contains(document.activeElement);
    retryOutgoing(props.item.id);
    if (had) queueMicrotask(() => root?.querySelector<HTMLElement>(".me-up-b")?.focus());
  };
  return (
    <div class="me-up-foot" ref={(el: HTMLDivElement) => (root = el)} onFocusIn={onFocusIn} onFocusOut={onFocusOut}>
      <div class={["me-up-bar", st.bar()?.indet ? "indet" : "", st.bar() ? "" : "off"].filter(Boolean).join(" ")} aria-hidden="true">
        <span class="me-up-fill" style={{ width: st.bar() && !st.bar()!.indet ? `${st.bar()!.pct}%` : undefined }} />
      </div>
      <div class="me-up-row">
        <span class="me-up-st">
          <Show when={failed()} fallback={st.label()}>
            <Ic i="i-fail" class="ic s up-fail" />
            <span class="one">{props.item.error() ?? "Not sent"}</span>
          </Show>
          {props.tag}
        </span>
        <span class="me-up-act">
          <Show when={retryable()}>
            {/* The hit area a finger's 44px where one is needed; the pill drawn inside it at its own size. */}
            <button type="button" class="btn me-up-retry" onClick={retry}>
              <span class="me-up-retry-in">Retry</span>
            </button>
          </Show>
          <Show when={settled()}>
            <Show when={editable()}>
              <button type="button" class="btn me-up-b" onClick={() => editFrom(props.item, props.into)}>
                Edit
              </button>
            </Show>
            <button type="button" class="ib me-up-x" aria-label="Cancel send" title="Cancel send" onClick={() => cancelOutgoing(props.item.id)}>
              <Ic i="i-x" class="ic s" />
            </button>
          </Show>
        </span>
      </div>
    </div>
  );
}

/** The thread's messages waiting on their files, as the bubbles they will be, after those drawn as sent. */
export function UploadBubbles(props: { thread: string; messageable: boolean }): JSX.Element {
  return (
    <For each={outgoingBubbles(props.thread)} keyed={(i) => i.id}>
      {(item) => {
        const words = createMemo(() => wordsOf(spokenValue(item())));
        const files = createMemo(() => filesOf(item()));
        // Only its words still to come (a message all spoken): the foot alone, its hairline and "Transcribing…".
        const bare = () => !words() && !files().length && !item().refs.length && !item().notes.length && !item().cites.length;
        let bubble: HTMLElement | undefined;
        onSettled(() => {
          if (bubble) arriveSent(bubble, item().id, item().at);
        });
        // Its files kept, the message takes its place: arrived already.
        onCleanup(() => relaySent());
        return (
          <article class={{ me: true, "me-snt": true, "me-up": true, "me-up-dic": !!item().dictation, "me-up-only": bare() }} data-up={item().id} data-phase={item().phase()} data-dictation={item().dictation?.handle.state()} ref={(el: HTMLElement) => (bubble = el)}>
            <h3 class="sr">You</h3>
            <Show when={files().length > 0}>
              <ul class="acs sent me-up-files" aria-label="Files">
                <For each={files()} keyed={(f) => f.key}>
                  {(f) => (
                    <li>
                      <UpChip f={f()} thread={props.thread} messageable={props.messageable} />
                    </li>
                  )}
                </For>
              </ul>
            </Show>
            <Show when={item().refs.length > 0 || item().notes.length > 0}>
              <ul class="acs sent me-up-refs" aria-label="References">
                <For each={item().refs}>
                  {(r) => (
                    <li>
                      <EntityChip kind={r.kind} id={r.id} label={r.title} sure />
                    </li>
                  )}
                </For>
                <Show when={item().notes.length > 0}>
                  <li class="chip me-up-notes">
                    <Ic i="i-note" class="ic s" />
                    <span class="num">{item().notes.length}</span>
                  </li>
                </Show>
              </ul>
            </Show>
            <For each={item().cites}>
              {(c) => (
                <figure class="cte">
                  <blockquote>
                    <p>{c.excerpt}</p>
                  </blockquote>
                  <Show when={c.comment}>
                    <figcaption>{c.comment}</figcaption>
                  </Show>
                </figure>
              )}
            </For>
            <Show when={words()}>
              <SentText text={words()} thread={props.thread} messageable={props.messageable} tag={() => null} />
            </Show>
            <Foot item={item()} into={props.thread} />
          </article>
        );
      }}
    </For>
  );
}

/** The files a strip row names; the rest counted. */
const STRIP_FILES = 3;

/** The draft's messages waiting on their files over its composer: a queued one, or a new discussion's first. */
export function UploadStrip(props: { draft: string }): JSX.Element {
  return (
    <Show when={outgoingStrip(props.draft).length > 0}>
      <ul class="cmp-up" aria-label="Sending">
        <For each={outgoingStrip(props.draft)} keyed={(i) => i.id}>
          {(item) => {
            const files = createMemo(() => filesOf(item()));
            const words = createMemo(() => wordsOf(spokenValue(item()), true).replace(/\[\[pill:[^\]\n]*\]\]/g, "").replace(/\s+/g, " ").trim());
            return (
              <li class={{ "cmp-up-i": true, "cmp-up-dic": !!item().dictation, "cmp-up-only": !words() && !files().length }} data-up={item().id} data-phase={item().phase()} data-dictation={item().dictation?.handle.state()}>
                <Show when={words()}>
                  <span class="cmp-up-tx one">{words()}</span>
                </Show>
                <Show when={files().length > 0}>
                  <span class="cmp-up-files">
                    <For each={files().slice(0, STRIP_FILES)} keyed={(f) => f.key}>
                      {(f) => <UpChip f={f()} thread={item().thread} messageable={!!item().thread} />}
                    </For>
                    <Show when={files().length > STRIP_FILES}>
                      <span class="cmp-up-more num">+{files().length - STRIP_FILES}</span>
                    </Show>
                  </span>
                </Show>
                <Foot item={item()} tag={item().how === "queue" ? <span class="cmp-up-tag">Next turn</span> : undefined} />
              </li>
            );
          }}
        </For>
      </ul>
    </Show>
  );
}
