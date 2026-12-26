// A turn's changes, as board 9a draws them: "Changed N files" with the counts,
// the branch, then a row a file (its change, its path, its counts) that opens
// to its patch in @pierre/diffs, a failing check or a review comment under its
// line. The files come from the hub's `changes` read when the card is drawn;
// a hub that cannot answer leaves the turn's summary line. Add comments turns
// on line selection: a line or a range picked gets a comment, kept on the
// thread's draft and drawn under its lines until the message goes.

import { For, Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { ChangedFile, DiffNote } from "@pill/sync";
import { send, the } from "../sync";
import { Ic } from "../ui";
import { codeOptions, diffs, themeType } from "../md/pierre";
import { overflowFor, reachScroller } from "../md/Code";
import { addNote, dropNote, notesFor } from "../attach/batch";
import type { PendingNote } from "../attach/format";
import { quoteOf } from "../attach/quote";
import { CommentBox } from "../attach/CommentBox";
import { paletteKey } from "../appearance/active";
import { prefsInForce } from "../appearance/store";

/** What a patch draws under a line: a check or review note, or a comment waiting in the draft. */
interface Mark {
  note?: DiffNote;
  mine?: PendingNote;
  draft?: string;
}
type Range = { start: number; end: number; side: "new" | "old" };

type Got = Awaited<ReturnType<ReturnType<typeof the>["changes"]>>;

/** The library's change kinds, by git's status. */
const CHANGE: Record<string, string> = { added: "new", deleted: "deleted", renamed: "rename-changed", copied: "new" };
const ICON: Record<string, string> = { new: "added", deleted: "deleted", "rename-pure": "moved", "rename-changed": "moved" };
const changeOf = (f: ChangedFile) => (f.status === "renamed" && !f.patch ? "rename-pure" : (CHANGE[f.status] ?? "change"));

/** The library's own sprite, once, for the change icons drawn outside it. */
let sprite = false;
function useSprite() {
  createEffect(
    () => diffs.get(),
    (d) => {
      if (!d || sprite) return;
      sprite = true;
      document.body.insertAdjacentHTML("beforeend", d.SVGSpriteSheet);
    },
  );
}

/** A note's words in an isolate, in their own order on a right-to-left page (the note itself reads the page's way). */
function own(words: string): HTMLElement {
  const el = document.createElement("bdi");
  el.textContent = words;
  return el;
}

/** A comment waiting in the draft, under its line: drawn into the page (a note is slotted into the patch, so the
 * page's own `.chg .pzn` rules in canvas.css style it). */
function mine(n: PendingNote, draft: string): HTMLElement {
  const el = document.createElement("div");
  el.className = "pzn mine";
  const who = document.createElement("b");
  who.textContent = "You";
  const words = document.createElement("span");
  words.append(own(n.text));
  const x = document.createElement("button");
  x.type = "button";
  x.textContent = "Remove";
  x.addEventListener("click", () => dropNote(draft, n.id));
  el.append(who, words, x);
  return el;
}

function note(n: DiffNote): HTMLElement {
  const el = document.createElement("div");
  el.className = "pzn";
  const who = document.createElement("b");
  who.textContent = n.by ?? (n.kind === "check" ? "Check" : "Review");
  el.append(who, " ", own(n.text));
  if (n.link) {
    const a = document.createElement("a");
    a.href = n.link;
    a.target = "_blank";
    a.rel = "noreferrer";
    a.textContent = " Open";
    el.append(a);
  }
  return el;
}

/** One file's patch, stacked, with its notes under their lines; lines pick when commenting. */
function Patch(props: { file: ChangedFile; notes: DiffNote[]; draft: string; commenting: boolean; onPick: (r: Range) => void }): JSX.Element {
  let host: HTMLDivElement | undefined;
  let view: { cleanUp(): void; setLineAnnotations(a: unknown[]): void; rerender(): void; setSelectedLines(r: null): void } | undefined;
  diffs.load();
  onSettled(() => () => view?.cleanUp());
  // The draft's comments alone: its words, typed in the composer, wake neither these nor the patch.
  const waiting = createMemo(() => notesFor(props.draft));
  // As a file is read (`Code`): a code file's lines stay whole and scroll under the gutter, a note under one stays in
  // view; writing wraps, and so does code where the member has long lines wrap (Settings, Appearance).
  const overflow = createMemo(() => (prefsInForce().code_wrap === true ? "wrap" : overflowFor(props.file.path)));
  const marks = createMemo(() => [
    ...props.notes.map((n) => ({ side: "additions" as const, lineNumber: n.line, metadata: { note: n } as Mark })),
    ...waiting()
      .filter((n) => n.anchor.on === "diff" && n.anchor.path === props.file.path)
      .map((n) => {
        const a = n.anchor as Extract<PendingNote["anchor"], { on: "diff" }>;
        return { side: a.side === "old" ? ("deletions" as const) : ("additions" as const), lineNumber: a.end_line ?? a.line, metadata: { mine: n, draft: props.draft } as Mark };
      }),
  ]);
  createEffect(
    () => [diffs.get(), props.commenting, paletteKey(), overflow()] as const,
    ([d, commenting, , wraps]) => {
      if (!d || !host) return;
      view?.cleanUp();
      host.querySelectorAll(":scope > :not(pre)").forEach((el) => el.remove());
      const pick = (r: { start: number; end: number; side?: string; endSide?: string } | null) => {
        if (!r) return;
        props.onPick({ start: Math.min(r.start, r.end), end: Math.max(r.start, r.end), side: (r.endSide ?? r.side) === "deletions" ? "old" : "new" });
      };
      const fd = new d.FileDiff<Mark>({
        ...codeOptions(),
        themeType: themeType(),
        disableFileHeader: true,
        overflow: wraps,
        diffStyle: "unified",
        onPostRender: reachScroller(() => props.file.path, () => wraps === "scroll"),
        diffIndicators: "bars",
        lineDiffType: "word-alt",
        hunkSeparators: "line-info",
        renderAnnotation: (a) => {
          const m = a.metadata as Mark;
          return m.mine ? mine(m.mine, m.draft ?? "") : note(m.note!);
        },
        ...(commenting ? { enableLineSelection: true, onLineSelectionEnd: pick, enableGutterUtility: true, onGutterUtilityClick: pick } : {}),
      });
      view = fd as unknown as typeof view;
      fd.render({
        fileDiff: d.getSingularPatch(props.file.patch),
        containerWrapper: host,
        lineAnnotations: marks(),
      });
    },
  );
  // A comment added or taken off is drawn in place, without drawing the patch again.
  createEffect(marks, (m) => {
    if (!view) return;
    view.setLineAnnotations(m);
    view.rerender();
  });
  return (
    <div ref={(el) => (host = el)} data-scroll-x={overflow() === "scroll" ? "" : undefined}>
      <Show when={!diffs.get()}>
        <pre class="out">{props.file.patch}</pre>
      </Show>
    </div>
  );
}

function FileRow(props: { file: ChangedFile; notes: DiffNote[]; open: boolean; draft: string; commenting: boolean }): JSX.Element {
  const [open, setOpen] = createSignal(props.open);
  const [picked, setPicked] = createSignal<Range | null>(null);
  const where = (r: Range) => `${r.start === r.end ? `Line ${r.start}` : `Lines ${r.start} to ${r.end}`}${r.side === "old" ? ", before" : ""}`;
  const add = (r: Range, text: string, voice: boolean) => {
    const quote = quoteOf(props.file.patch ?? "", r.start, r.end, r.side);
    addNote(props.draft, { on: "diff", path: props.file.path, line: r.start, ...(r.end !== r.start ? { end_line: r.end } : {}), ...(r.side === "old" ? { side: "old" as const } : {}), ...(quote ? { quote } : {}) }, text, voice);
    setPicked(null);
  };
  const kind = () => changeOf(props.file);
  const can = () => !!props.file.patch && !props.file.binary;
  return (
    <div class="pz-d flat" role="group" aria-label={props.file.path} data-pierre="diffs">
      <div data-diffs-header="default" data-change-type={kind()}>
        <div data-header-content="">
          <Show when={can()}>
            <button type="button" class="ib cfx" aria-expanded={open() ? "true" : "false"} aria-label={props.file.path} onClick={() => setOpen(!open())}>
              <Ic i="i-chev" class="ic s" />
            </button>
          </Show>
          <svg width="16" height="16" viewBox="0 0 16 16" data-change-icon={kind()} aria-hidden="true">
            <use href={`#diffs-icon-symbol-${ICON[kind()] ?? "modified"}`} />
          </svg>
          <Show when={props.file.old_path}>
            <div data-prev-name="">
              <bdi>{props.file.old_path}</bdi>
            </div>
          </Show>
          <div data-title="">
            <bdi>{props.file.path}</bdi>
          </div>
        </div>
        <div data-metadata="">
          <Show when={props.file.binary} fallback={
            <>
              <span data-deletions-count="">
                <bdi>-{props.file.deletions}</bdi>
              </span>
              <span data-additions-count="">
                <bdi>+{props.file.additions}</bdi>
              </span>
            </>
          }>
            <span>Binary</span>
          </Show>
        </div>
      </div>
      <Show when={(open() || props.commenting) && can()}>
        <Patch file={props.file} notes={props.notes} draft={props.draft} commenting={props.commenting} onPick={setPicked} />
      </Show>
      <Show when={props.commenting && picked()} keyed>
        {(r) => <CommentBox thread={props.draft} where={where(r)} onAdd={(t, v) => add(r, t, v)} onCancel={() => setPicked(null)} />}
      </Show>
    </div>
  );
}

/** `messageable`: false on a thread that takes no messages, where nothing is commented or added to a message. */
export function Changes(props: { summary: string; point: string; thread: string; messageable?: boolean }): JSX.Element {
  const [got, setGot] = createSignal<Got | null>(null);
  useSprite();
  diffs.load();
  createEffect(
    () => props.thread,
    (thread) => {
      // Once more after a moment: the thread's machine may still be dialling in.
      const read = (again: boolean) =>
        the()
          .changes(thread)
          .then((g) => setGot(() => g))
          .catch(() => again && setTimeout(() => read(false), 3_000));
      read(true);
    },
  );
  const [asked, setCommenting] = createSignal(false);
  const can = () => props.messageable !== false;
  const commenting = () => can() && asked();
  const files = () => got()?.files ?? [];
  const checks = () => got()?.notes ?? [];
  const sendChecks = () => {
    const have = new Set(notesFor(props.thread).map((n) => (n.anchor.on === "check" ? `${n.anchor.path}:${n.anchor.line}:${n.anchor.text}` : "")));
    for (const n of checks()) {
      if (have.has(`${n.path}:${n.line}:${n.text}`)) continue;
      addNote(props.thread, { on: "check", path: n.path, line: n.line, kind: n.kind ?? "check", text: n.text, ...(n.by ? { by: n.by } : {}), ...(n.link ? { link: n.link } : {}) }, "");
    }
  };
  const title = () => (got() ? `Changed ${files().length} ${files().length === 1 ? "file" : "files"}` : props.summary);
  return (
    <div class="chg">
      <div class="chh">
        <b>{title()}</b>
        <Show when={can() && files().some((f) => f.patch && !f.binary)}>
          <button type="button" class="lk chc" aria-pressed={commenting() ? "true" : "false"} onClick={() => setCommenting(!commenting())}>
            <Ic i="i-note" class="ic s" />
            {commenting() ? "Done" : "Add comments"}
          </button>
        </Show>
        <Show when={got()}>
          {(g) => (
            <span class="pm">
              <span aria-hidden="true">
                <bdi>+{g().additions}</bdi>
              </span>
              <span aria-hidden="true">
                <bdi>−{g().deletions}</bdi>
              </span>
              <span class="sr">
                {g().additions} added, {g().deletions} removed
              </span>
            </span>
          )}
        </Show>
      </div>
      <Show when={got()?.branch}>
        <p class="pzci num">
          <code>{got()!.branch}</code>
        </p>
      </Show>
      <Show when={files().length}>
        <div class="chl pzfl">
          <For each={files()} keyed={(f) => f.path}>
            {(f) => <FileRow file={f()} notes={checks().filter((n) => n.path === f().path)} open={files().length === 1} draft={props.thread} commenting={commenting()} />}
          </For>
        </div>
      </Show>
      <Show when={got()?.truncated}>
        <p class="q">More files changed than shown</p>
      </Show>
      <div class="cha">
        <Show when={can() && checks().length > 0}>
          <button type="button" class="lk" onClick={sendChecks}>
            {checks().length === 1 ? "Add the check to my message" : `Add the ${checks().length} checks to my message`}
          </button>
        </Show>
        <button type="button" class="lk" onClick={() => send("thread.restore", { thread: props.thread, point: props.point })}>
          Restore to before this turn
        </button>
      </div>
    </div>
  );
}
