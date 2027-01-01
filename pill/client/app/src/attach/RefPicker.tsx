// The Attach window: what a comment on an ask or a deliverable carries, chosen by its name, the keyboard's way to what a
// drag does. Drawn by later screens alone (asks/NoteAttach.tsx; a deliverable's notes, noteAttachRegistry.tsx), so it has
// a file of its own: beside the composer's chips (Chips.tsx) it came with the first screen, ui-sdk's Command with it.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Dialog, DialogBackdrop, DialogContent, DialogTitle } from "@ui-sdk/solid/dialog";
import { Command, CommandEmpty, CommandGroup, CommandGroupLabel, CommandInput, CommandItem, CommandList } from "@ui-sdk/solid/command";
import { FileInput, FileInputTrigger, createFileInputController } from "@ui-sdk/solid/file-input";
import { useModel } from "../model";
import { phone } from "../route";
import { usePage, useRowsLoaded } from "../sync";
import { Ic, str } from "../ui";
import { hubCheckIn } from "../thread/messageable";
import { onPark, useParked } from "../thread/parked";
import { useSharedRows } from "../thread/sharedRows";
import { onAddressChange } from "../kit/frame";
import { addRef } from "./batch";
import { UNTITLED, shownTitle } from "./Chips";
import type { PendingRef } from "./format";
import { stableOrder } from "./refOrder";
import { refScope } from "./refScope";
import { RefIcon } from "./RefMark";
import { viewRefOffered } from "./viewRef";
import { rememberTitle } from "./entities";
import { filesOf, pastedFiles } from "./pastedFiles";
import { captureGhostFilePaste, settledFiles } from "./webkitImagePaste";
import { SheetGrab } from "../kit/Sheet";
import { outcomeWhere, pickableOutcomes } from "../outcome/pickable";
import { ICON_NAMES, ICON_SYMBOLS } from "../sidebar-pages/icons";
import { citableViews, iconOf, titleOf, viewMark, viewWhere, type ViewOwnIcon } from "../views/model";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/threadBoot";

/** How many of the newest open tasks the reference picker reads. */
const REF_TASKS = 50;

/** How long the picker waits for every list to come in before it shows what it has: a hub not caught up never holds it empty. */
const REF_WAIT_MS = 600;

/** One row of the picker: what it attaches, the line it reads as and where it is. */
type RefHit = { value: string; ref: PendingRef; icon: string; own?: ViewOwnIcon | null; where?: string; mark?: string };

/**
 * Attach: a file or a picture, or a thread, a discussion, a project, an outcome, a task or a View, found by its name.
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
  // The Views, on a hub that takes a reference to one.
  const views = useRowsLoaded("sidebar_page", () => (props.open && viewRefOffered() ? { kind: "sidebar_page" } : null));
  // Which compartments are sealed: nothing is offered across one.
  const compartments = useSharedRows("compartment");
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
  // Ready with the Views or without them: a hub that starts to offer them (or stops) while it is open is waited for anew.
  let latched = false;
  let withViews = false;
  const ready = createMemo(() => {
    const offered = viewRefOffered();
    if (offered !== withViews) [withViews, latched] = [offered, false];
    if (!props.open) return (latched = false);
    if (latched) return true;
    // Never before the sealed compartments are known: a row offered across one would go from under the pointer.
    if (!compartments.loaded()) return false;
    return (latched = waited() || (threads.loaded() && outcomes.loaded() && items.loaded() && (!offered || views.loaded())));
  });
  // While it is open, rows keep the place they first had, in every group: a thread whose last message lands, or a task
  // filed meanwhile, does not push the rows under the pointer. The order is taken once every list is in, and afresh
  // each time it opens.
  let frozen = { threads: new Map<string, number>(), projects: new Map<string, number>(), outcomes: new Map<string, number>(), tasks: new Map<string, number>(), views: new Map<string, number>() };
  const id = (r: Row) => str(r.id);
  const hits = createMemo((): RefHit[][] => {
    if (!props.open) frozen = { threads: new Map(), projects: new Map(), outcomes: new Map(), tasks: new Map(), views: new Map() };
    if (!ready()) return [[], [], [], [], []];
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
      .map((t) => ({ value: `thread:${str(t.id)}`, ref: { kind: "thread", id: str(t.id), title: str(t.title) || UNTITLED }, icon: "i-bubble", where: scope.where(t, projectName) }));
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
      .map((i) => ({ value: `item:${str(i.id)}`, ref: { kind: "item", id: str(i.id), title: str(i.title) }, icon: "i-allow", where: projectName.get(str(i.project)) ?? t("threadBoot.attach.home") }));
    // This project's own first (Home's from Home), each place's pinned before its suggested; never a pin nor one hidden.
    const boards: RefHit[] = (viewRefOffered() ? stableOrder(citableViews(views.rows(), props.project || str(props.threadRow?.project) || null, scope.view), (v) => v.id, frozen.views) : [])
      .filter((v) => has(titleOf(v)))
      .slice(0, 12)
      .map((v) => ({ value: `view:${v.id}`, ref: { kind: "view", id: v.id, title: titleOf(v) }, icon: ICON_SYMBOLS[iconOf(v, ICON_NAMES)] ?? "i-layers", own: v.own, where: viewWhere(v, projectName), mark: viewMark(v) }));
    return [list, projects, goals, tasks, boards];
  });
  const close = () => (props.onOpenChange(false), setQuery(""));
  // Its thread out of sight, or another screen under it: closed. Left open it would stand over the next thread, and the
  // library would keep that one inert under it.
  const isOpen = createMemo(() => !!props.open);
  onPark(useParked(), () => untrack(isOpen) && close());
  onAddressChange(() => untrack(isOpen) && close());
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
          <DialogTitle class="sr">{t("threadBoot.attach.picker.title")}</DialogTitle>
          <Command class="pcm" query={query()} onQueryChange={(q: string) => setQuery(q)} filter={() => true} onAction={pick}>
            <div class="pf">
              <Ic i="i-link" class="ic s" />
              <CommandInput aria-label={t("threadBoot.attach.picker.field")} placeholder={t(viewRefOffered() ? "threadBoot.attach.picker.hintViews" : "threadBoot.attach.picker.hint")} autocomplete="off" autocorrect="off" spellcheck="false" />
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
                  <span class="rn one">{t("threadBoot.attach.picker.upload")}</span>
                </FileInputTrigger>
              </FileInput>
            </Show>
            <CommandList class="res" aria-label={t("threadBoot.attach.refs")} aria-busy={ready() ? "false" : "true"}>
              <For each={GROUPS}>
                {(g, i) => (
                  <Show when={hits()[i()]!.length > 0}>
                    <CommandGroup class="rg">
                      <CommandGroupLabel class="rgl">{t(g)}</CommandGroupLabel>
                      <For each={hits()[i()]} keyed={(h) => h.value}>
                        {(h) => (
                          <CommandItem class={h().where === undefined ? "rr" : "rr r2"} value={h().value} label={shownTitle(h().ref)}>
                            <RefIcon symbol={h().icon} own={h().own} />
                            <span class="rn one">{shownTitle(h().ref)}</span>
                            <Show when={h().where !== undefined}>
                              <span class="rw one">{h().where}</span>
                            </Show>
                            <Show when={h().mark}>
                              <span class="rwm">{h().mark}</span>
                            </Show>
                          </CommandItem>
                        )}
                      </For>
                    </CommandGroup>
                  </Show>
                )}
              </For>
              <Show when={ready()}>
                <CommandEmpty class="nil">{t("threadBoot.attach.picker.none")}</CommandEmpty>
              </Show>
            </CommandList>
          </Command>
        </DialogContent>
      </div>
    </Dialog>
  );
}

/** The picker's groups, in the order they stand: the order `hits` gives them in. */
const GROUPS = ["threadBoot.attach.picker.threads", "threadBoot.attach.picker.projects", "threadBoot.attach.picker.outcomes", "threadBoot.attach.picker.tasks", "threadBoot.attach.picker.views"] as const;
