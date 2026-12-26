// Above a composer: the references and comments its draft carries, each a
// chip taken off in place, a comment's words changed in place; and Attach
// reference, the keyboard's way to what a drag does.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Dialog, DialogBackdrop, DialogContent, DialogTitle } from "@ui-sdk/solid/dialog";
import { Command, CommandEmpty, CommandGroup, CommandGroupLabel, CommandInput, CommandItem, CommandList } from "@ui-sdk/solid/command";
import { FileInput, FileInputTrigger, createFileInputController } from "@ui-sdk/solid/file-input";
import { useModel } from "../model";
import { go, phone } from "../route";
import { usePage, useRowsLoaded } from "../sync";
import { Ic, str } from "../ui";
import { hubCheckIn } from "../thread/messageable";
import { NoteEditCard, flushNoteEdits } from "../thread/NoteEditCard";
import { addRef, changeNote, dropNote, dropRef, notesFor, refsFor } from "./batch";
import { notePlace, refIcon } from "./format";
import type { PendingNote, PendingRef } from "./format";
import { stableOrder } from "./refOrder";
import { refScope } from "./refScope";
import { openEntity, rememberTitle } from "./entities";
import { filesOf, pastedFiles } from "./pastedFiles";
import { captureGhostFilePaste, settledFiles } from "./webkitImagePaste";
import { SheetGrab } from "../kit/Sheet";
import { raisesKeyboard } from "../shell/focusBack";
import { outcomeWhere, pickableOutcomes } from "../outcome/pickable";

/** A new discussion in a project (a new thread from Home) that starts with a reference. */
export function startWith(project: string | null, ref: PendingRef): void {
  addRef(`new:${project ?? "home"}`, ref);
  go({ project, screen: { kind: "new" } });
}

/**
 * A comment on a file's place: a chip beside the references; pressed, it opens full width in place (`NoteEditCard`),
 * the file and place kept above its words. Its words are never saved empty (Remove takes it off).
 */
function NoteChip(props: { draft: string; note: PendingNote }): JSX.Element {
  const [editing, setEditing] = createSignal(false);
  let chip: HTMLLIElement | undefined;
  const where = () => notePlace(props.note.anchor, props.note.title);
  // Once the chip is drawn again: its own button takes the focus back.
  const back = () => setTimeout(() => chip?.querySelector<HTMLElement>(".acb")?.focus({ preventScroll: true }));
  // Whether it was spoken as it opened: what Cancel puts back after a keep.
  let wasVoice = false;
  /** Taken off: the focus goes to the chip after it, else the one before, else the composer's words (no keyboard raised). */
  const remove = () => {
    const li = chip;
    const host = li?.closest(".cmp");
    const next = (li?.nextElementSibling ?? li?.previousElementSibling)?.querySelector<HTMLElement>(".acb");
    dropNote(props.draft, props.note.id);
    setTimeout(() => {
      const to = next?.isConnected ? next : host?.querySelector<HTMLElement>("#msg");
      if (to && !raisesKeyboard(to)) to.focus({ preventScroll: true });
    });
  };
  return (
    <li class={{ ach: true, chn: true, "is-editing": editing() }} ref={(el) => (chip = el)}>
      <Show
        when={editing()}
        fallback={
          <>
            <button
              type="button"
              class="acb"
              aria-label={`Edit the comment on ${where()}`}
              onClick={() => {
                // What another open comment holds is kept before this one opens; never from under a recording.
                if (!flushNoteEdits(props.draft)) return;
                wasVoice = !!props.note.voice;
                setEditing(true);
              }}
            >
              <Ic i={props.note.voice ? "i-mic" : "i-note"} class="ic s" />
              {/* The file's own name and its line: a path cut at its end lost the line, which is what tells two apart. */}
              <span class="acw" title={where()}>
                {where().replace(/^.*\//, "")}
              </span>
              <span class="acm">{props.note.text}</span>
            </button>
            <button type="button" class="ib" aria-label={`Remove the comment on ${where()}`} onClick={remove}>
              <Ic i="i-x" class="ic s" />
            </button>
          </>
        }
      >
        <NoteEditCard
          draft={props.draft}
          value={props.note.text}
          context={
            <span class="nec-at">
              <Ic i={props.note.voice ? "i-mic" : "i-note"} class="ic s" />
              <span class="nec-w">{where()}</span>
            </span>
          }
          label={`Comment on ${where()}`}
          removeLabel={`Remove the comment on ${where()}`}
          onSave={(text, spoken, how) => {
            changeNote(props.draft, props.note.id, text, spoken ? true : undefined);
            setEditing(false);
            // A flush (another opened, a send) leaves the focus where the member put it.
            if (how === "user") back();
          }}
          onCancel={(how) => (setEditing(false), how === "user" && back())}
          onRemove={() => (setEditing(false), remove())}
          onPersist={(key, text, spoken) => changeNote(key, props.note.id, text, spoken === null ? wasVoice : spoken ? true : undefined)}
        />
      </Show>
    </li>
  );
}

function RefChip(props: { draft: string; item: PendingRef }): JSX.Element {
  const m = useModel();
  const title = () => props.item.title || (props.item.kind === "project" ? str(m.projects().find((p) => p.id === props.item.id)?.name) : "") || KIND_WORDS[props.item.kind];
  return (
    <li class="ach chr">
      <button type="button" class="acb" title={title()} onClick={() => void openEntity(props.item.kind, props.item.id)}>
        <Ic i={refIcon(props.item.kind)} class="ic s" />
        <span class="acw">{title()}</span>
      </button>
      <button type="button" class="ib" aria-label={`Remove the reference to ${title()}`} onClick={() => dropRef(props.draft, props.item)}>
        <Ic i="i-x" class="ic s" />
      </button>
    </li>
  );
}

const KIND_WORDS: Record<PendingRef["kind"], string> = {
  project: "A project",
  thread: "A thread",
  outcome: "An outcome",
  item: "A task",
  ask: "An ask",
  page: "A deliverable",
  wiki: "A wiki doc",
  routine: "A routine",
  board_post: "A board post",
  notice: "A notice",
};

/** Whether a draft carries chips (`AttachedChips` draws them). */
export const carriesChips = (draft: string): boolean => refsFor(draft).length + notesFor(draft).length > 0;

/** The chips a draft carries, or nothing. */
export function AttachedChips(props: { draft: string }): JSX.Element {
  const refs = () => refsFor(props.draft);
  const notes = () => notesFor(props.draft);
  return (
    <Show when={carriesChips(props.draft)}>
      <ul class="acs" aria-label="Attached">
        <For each={refs()} keyed={(r) => `${r.kind}:${r.id}`}>
          {(r) => <RefChip draft={props.draft} item={r()} />}
        </For>
        <For each={notes()} keyed={(n) => n.id}>
          {(n) => <NoteChip draft={props.draft} note={n()} />}
        </For>
      </ul>
    </Show>
  );
}

/** How many of the newest open tasks the reference picker reads. */
const REF_TASKS = 50;

/** How long the picker waits for every list to come in before it shows what it has: a hub not caught up never holds it empty. */
const REF_WAIT_MS = 600;

/** One row of the picker: what it attaches, the line it reads as and where it is. */
type RefHit = { value: string; ref: PendingRef; icon: string; where?: string };

/**
 * Attach: a file or a picture, or a thread, a discussion, a project, an outcome or a task, found by its name.
 * `onPick`: where a reference goes (the composer puts it in place at the caret); left out, onto the draft's list.
 * `onFiles`: where chosen, dropped or pasted files go; left out, the picker offers none.
 *
 * Steady while it is open: every list is read before any row is drawn (nothing pops in above what the pointer is on),
 * rows keep the place they first had, each row is the same element from one keystroke to the next (the highlight and
 * the scroll stay where they are), and the window keeps one size (mobile-composer-fixes.css).
 */
export function RefPicker(props: {
  draft: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  self?: string | null;
  /** Where the thread written to is: a project's (or a new one started in a project), or Home when none. */
  project?: string | null;
  /** The thread written to, when there is one: what the picker offers is what the hub lets it carry. */
  threadRow?: Row | null;
  /** On an ask's note (a comment with an answer, a dismissal's): offered what a note may carry (`refScope`'s `note`). */
  note?: boolean;
  onPick?: (ref: PendingRef) => void;
  onFiles?: (files: File[]) => void;
}): JSX.Element {
  const m = useModel();
  const threads = useRowsLoaded("thread", () => (props.open ? { kind: "thread", order: [{ field: "last_at", desc: true }] } : null));
  // Open outcomes and those put off for later (the open first); never a settled one.
  const outcomes = useRowsLoaded("outcome", () => (props.open ? { kind: "outcome", order: [{ field: "rank" }, { field: "created_rev" }] } : null));
  // Open tasks only, the newest first, and not every task the workspace ever had.
  const items = useRowsLoaded("item", () => (props.open ? { kind: "item", where: { state: "open" }, order: [{ field: "created_rev", desc: true }], limit: REF_TASKS } : null));
  // On a working set (Wave S3b) every project's open tasks are read a page at a time as the picker opens, so another
  // project's task can be referenced too.
  usePage("items", () => (props.open ? {} : null));
  // Which compartments are sealed: nothing is offered across one.
  const compartments = useRowsLoaded("compartment", () => (props.open ? { kind: "compartment" } : null));
  const [query, setQuery] = createSignal("");
  // Every list in, or waited long enough: the rows are drawn at once, never one group after another.
  const [waited, setWaited] = createSignal(false);
  createEffect(
    () => props.open,
    (open) => {
      setWaited(false);
      if (!open) return;
      const t = setTimeout(() => setWaited(true), REF_WAIT_MS);
      return () => clearTimeout(t);
    },
  );
  // Ready once, ready until it closes: a list that grows a row (loaded again only when its rows are in) or a line that
  // drops for a moment never empties the window under the pointer.
  let latched = false;
  const ready = createMemo(() => {
    if (!props.open) return (latched = false);
    if (latched) return true;
    // Never before the sealed compartments are known: a row offered across one would go from under the pointer.
    if (!compartments.loaded()) return false;
    return (latched = waited() || (threads.loaded() && outcomes.loaded() && items.loaded()));
  });
  // While it is open, rows keep the place they first had, in every group: a thread whose last message lands, or a task
  // filed meanwhile, does not push the rows under the pointer. The order is taken once every list is in, and afresh
  // each time it opens.
  let frozen = { threads: new Map<string, number>(), projects: new Map<string, number>(), outcomes: new Map<string, number>(), tasks: new Map<string, number>() };
  const id = (r: Row) => str(r.id);
  const hits = createMemo((): RefHit[][] => {
    if (!props.open) frozen = { threads: new Map(), projects: new Map(), outcomes: new Map(), tasks: new Map() };
    if (!ready()) return [[], [], [], []];
    const q = query().trim().toLowerCase();
    const has = (s: string) => !q || s.toLowerCase().includes(q);
    const projectName = new Map(m.projects().map((p) => [str(p.id), str(p.name)]));
    // Only what the hub lets the thread written to carry: no assistant conversation in a project, nothing across a
    // sealed compartment.
    const scope = refScope(
      { project: props.project ?? null, threadRow: props.threadRow ?? null, note: props.note },
      { projects: m.projects(), compartments: compartments.rows(), threads: threads.rows(), ownAssistant: str(m.workspace()?.assistant_thread) || null },
    );
    const list: RefHit[] = stableOrder(threads.rows(), id, frozen.threads)
      .filter((t) => str(t.id) !== props.self && str(t.state) !== "archived" && !hubCheckIn((t.origin as Row | undefined)?.hidden) && scope.thread(t) && has(str(t.title)))
      .slice(0, 20)
      .map((t) => ({ value: `thread:${str(t.id)}`, ref: { kind: "thread", id: str(t.id), title: str(t.title) || "New thread" }, icon: "i-bubble", where: scope.where(t, projectName) }));
    const projects: RefHit[] = stableOrder(m.projects(), id, frozen.projects)
      .filter((p) => scope.project(p) && has(str(p.name)))
      .slice(0, 8)
      .map((p) => ({ value: `project:${str(p.id)}`, ref: { kind: "project", id: str(p.id), title: str(p.name) }, icon: "i-folder" }));
    const goals: RefHit[] = stableOrder(pickableOutcomes(outcomes.rows()), id, frozen.outcomes)
      .filter((o) => scope.outcome(o) && has(str(o.title)))
      .slice(0, 8)
      .map((o) => ({ value: `outcome:${str(o.id)}`, ref: { kind: "outcome", id: str(o.id), title: str(o.title) }, icon: "i-flag", where: outcomeWhere(projectName.get(str(o.project)) ?? "", o.state) }));
    const tasks: RefHit[] = stableOrder(items.rows(), id, frozen.tasks)
      .filter((i) => !["closed", "dropped"].includes(str(i.state)) && scope.item(i) && has(str(i.title)))
      .slice(0, 12)
      .map((i) => ({ value: `item:${str(i.id)}`, ref: { kind: "item", id: str(i.id), title: str(i.title) }, icon: "i-allow", where: projectName.get(str(i.project)) ?? "Home" }));
    return [list, projects, goals, tasks];
  });
  const close = () => (props.onOpenChange(false), setQuery(""));
  const pick = (value: string) => {
    const found = hits()
      .flat()
      .find((h) => h.value === value)?.ref;
    if (found) {
      rememberTitle(found.id, found.title);
      if (props.onPick) props.onPick(found);
      else addRef(props.draft, found);
    }
    close();
  };
  // Files chosen, dropped on the window or pasted into it: each uploaded into the words, and the window closes.
  const files = createFileInputController();
  const takeFiles = (got: File[], e: Event) => {
    if (!props.onFiles || !got.length) return;
    e.preventDefault();
    e.stopPropagation();
    files.addFiles(got);
  };
  // WebKit's HDR screenshot, a paste of no file: read through the trap (`webkitImagePaste.ts`), never cancelled.
  let disposed = false;
  onCleanup(() => (disposed = true));
  const onPaste = (e: ClipboardEvent) => {
    const got = pastedFiles(e.clipboardData);
    if (got.length || !props.onFiles) return takeFiles(got, e);
    if (captureGhostFilePaste(e, (works) => {
      void settledFiles(works).then((recovered) => {
        if (disposed || !props.onFiles || !recovered.length) return;
        // Closed while they were read: still the composer's, straight to it.
        if (props.open) files.addFiles(recovered);
        else props.onFiles(recovered);
      });
    }))
      e.stopPropagation();
  };
  return (
    <Dialog open={props.open} onOpenChange={(o: boolean) => (props.onOpenChange(o), o || setQuery(""))}>
      {/* Opened from a composer, not the shell: placed on the window itself (mobile-composer-fixes.css), a centred
          window, on a phone a sheet at the foot. */}
      <div class="s10h srw rfw">
        <DialogBackdrop class="veil" />
        <DialogContent
          class={phone() ? "srp rfs" : "pal rfp"}
          onDragOver={(e: DragEvent) => {
            if (!props.onFiles || !e.dataTransfer || !Array.from(e.dataTransfer.types).includes("Files")) return;
            e.preventDefault();
            e.dataTransfer.dropEffect = "copy";
          }}
          onDrop={(e: DragEvent) => takeFiles(filesOf(e.dataTransfer), e)}
          // As in the composer's words: a spreadsheet's cells (words with a picture of them) paste as words.
          onPaste={onPaste}
        >
          <Show when={phone()}>
            <SheetGrab onDismiss={close} scrim={(sheet) => sheet.closest(".rfw")?.querySelector<HTMLElement>(".veil") ?? null} />
          </Show>
          <DialogTitle class="sr">Attach</DialogTitle>
          <Command class="pcm" query={query()} onQueryChange={(q: string) => setQuery(q)} filter={() => true} onAction={pick}>
            <div class="pf">
              <Ic i="i-link" class="ic s" />
              <CommandInput aria-label="Attach reference" placeholder="Thread, project, outcome or task" autocomplete="off" autocorrect="off" spellcheck="false" />
            </div>
            <Show when={props.onFiles}>
              <FileInput
                class="rfa"
                controller={files}
                multiple
                onValueChange={(chosen: File[], d: { cancel: () => void }) => {
                  d.cancel();
                  if (!chosen.length) return;
                  // Any size, any number: each goes to the composer, as the window closes.
                  props.onFiles?.(chosen);
                  queueMicrotask(close);
                }}
              >
                <FileInputTrigger class="rfu">
                  <Ic i="i-clip" class="ic s" />
                  <span class="rn one">Upload files</span>
                </FileInputTrigger>
              </FileInput>
            </Show>
            <CommandList class="res" aria-label="References" aria-busy={ready() ? "false" : "true"}>
              <For each={GROUPS}>
                {(g, i) => (
                  <Show when={hits()[i()]!.length > 0}>
                    <CommandGroup class="rg">
                      <CommandGroupLabel class="rgl">{g}</CommandGroupLabel>
                      <For each={hits()[i()]} keyed={(h) => h.value}>
                        {(h) => (
                          <CommandItem class={h().where === undefined ? "rr" : "rr r2"} value={h().value} label={h().ref.title}>
                            <Ic i={h().icon} class="ic s" />
                            <span class="rn one">{h().ref.title}</span>
                            <Show when={h().where !== undefined}>
                              <span class="rw one">{h().where}</span>
                            </Show>
                          </CommandItem>
                        )}
                      </For>
                    </CommandGroup>
                  </Show>
                )}
              </For>
              <Show when={ready()}>
                <CommandEmpty class="nil">Nothing found</CommandEmpty>
              </Show>
            </CommandList>
          </Command>
        </DialogContent>
      </div>
    </Dialog>
  );
}

/** The picker's groups, in the order they stand: the order `hits` gives them in. */
const GROUPS = ["Threads", "Projects", "Outcomes", "Tasks"] as const;
