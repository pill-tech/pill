// A thread's deliverables as living cards (DELIVERABLES_UNIFIED_SPEC 11.1, 9.1): the thread's own card shell, one head
// line (kind, name, the revision's words, what changed, the note count, then Open, Beside, Compare or Review) and the
// file itself cropped under it, drawn in the turn that made or last changed the file (deliverablePlacement.ts). Only a
// file's newest card is live; an earlier revision's turn keeps one quiet line. Pressing it opens the file beside the
// thread (from 900px of host), Expanded under that, its Full screen on a phone. A cloud provider's file says its
// product in the head (`Google Sheets`), never over the crop; one never pulled into Pill has nothing to crop, so its
// card is the head alone, one row that opens it.

import { keepBehind } from "../shell/behind";
import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { link } from "../sync";
import { go, phone, place } from "../route";
import { cardSaysSize, fileAddressOf, getDeliverable, listDeliverables, notifyDeliverableChanged, onDeliverableChanged, stagesForDrag } from "../deliverables/hubBridge";
import { isLocalAbsolutePath, localNodeOr, mintedStage, useNativeFileDrag } from "../files/desktopNative";
import { useThisComputer } from "./thisComputer";
import type { DragOut } from "../files/desktopNative";
import { DeliverableView } from "../deliverables/DeliverableView";
import { useNearViewport } from "../deliverables/viewport";
import type { DeliverableDetail, DeliverableRecord, DeliverableRevisionRecord, ThreadDeliverableRevisionLatest } from "../deliverables/types";
import { besideOf, openBeside, sameTarget } from "./besideStore";
import { Ic } from "../ui";
import { WEB_DEPLOY_CARD_WORD, isReleaseDeliverable, isWebDeploySource } from "../deliverables/release/releaseTypes";
import { isPullRequestDeliverable, prCardWord } from "../deliverables/pullRequest/prTypes";
import { prCardHidden } from "../deliverables/pullRequest/prFeature";
import { providerNameOf } from "../deliverables/providerUrl";
import { glyphFor, previewable } from "../deliverables/library";
import { keepRecords } from "./deliverablePlacement";
import { canOpenNewWindow, capturePopoutClicks, deliverablePopoutTarget, openInNewWindow, takePopoutClick } from "../shell/popout";
import type { PlacedDeliverable } from "./deliverablePlacement";
import { captureOrigin } from "../shell/spatialTransition";
import { SignatureToken, useSignature } from "../deliverables/DeliverableSignatureBadge";

/**
 * The card's revision words (16.1): `Rev 12`, `Proposed rev 13` (as the bar says it; the crop shows that proposal too), and once a proposal is answered `Rev 13, accepted`,
 * `Rev 13, rejected`, `Rev 13, gave way to yours` or `Rev 13, gave way to rev 15`.
 */
export function cardStatus(r: Pick<DeliverableRevisionRecord, "seq" | "state" | "resolved_at" | "superseded_by"> | null, opts: { mine?: boolean; byRev?: (id: string) => DeliverableRevisionRecord | undefined } = {}): string {
  if (!r) return "";
  switch (r.state) {
    case "proposed":
      return `Proposed rev ${r.seq}`;
    case "rejected":
      return `Rev ${r.seq}, rejected`;
    case "superseded": {
      if (opts.mine) return `Rev ${r.seq}, gave way to yours`;
      const by = r.superseded_by ? opts.byRev?.(r.superseded_by) : undefined;
      return by ? `Rev ${r.seq}, gave way to rev ${by.seq}` : `Rev ${r.seq}, gave way`;
    }
    case "committed":
      return r.resolved_at ? `Rev ${r.seq}, accepted` : `Rev ${r.seq}`;
  }
}

/** "1 note", "3 notes", "" for none. */
export function noteCount(n: number): string {
  return n > 0 ? `${n} ${n === 1 ? "note" : "notes"}` : "";
}

/**
 * What the card's one button says: Review (primary) for a proposal that meets the member's own change, Compare for a
 * proposal, Beside while the file is beside the thread, else Open.
 */
export function cardAction(i: { proposed: boolean; stale: boolean; beside: boolean }): "Review" | "Compare" | "Beside" | "Open" {
  if (i.proposed) return i.stale ? "Review" : "Compare";
  return i.beside ? "Beside" : "Open";
}

/**
 * A file's newest state as words, from a list's record: its row revision, its head and how many revisions it has. A
 * new revision (committed or proposed) changes it, so a host passing it as `refreshKey` reads the file again at once.
 */
export function deliverableRefreshKey(r: Pick<DeliverableRecord, "rev" | "head_revision" | "revision_count">): string {
  return `${r.rev}|${r.head_revision ?? ""}|${r.revision_count}`;
}

/**
 * The files of a list read again whose state moved since the read before (`deliverableRefreshKey`): told to every
 * surface showing them (`deliverableBus.ts`). A file the list had not seen before is new, not moved.
 */
export function movedDeliverables(was: readonly DeliverableRecord[], got: readonly DeliverableRecord[]): string[] {
  const before = new Map(was.map((d) => [d.id, deliverableRefreshKey(d)] as const));
  return got.filter((d) => before.has(d.id) && before.get(d.id) !== deliverableRefreshKey(d)).map((d) => d.id);
}

/** A revision as a card shows it: a whole one read from the hub, or a thread's own as its list says it. */
export type CardRevision = DeliverableRevisionRecord | ThreadDeliverableRevisionLatest;

/**
 * The revision the card stays on: the thread's own while another thread wrote one after it
 * (`thread_revision.other_thread_later`), never another thread's build or proposal; and a revision of the thread's that
 * was turned down or gave way, never the live file's head. A person's edit never pins it.
 */
export function pinnedRevision(d: Pick<DeliverableRecord, "thread_revision">): ThreadDeliverableRevisionLatest | null {
  const tr = d.thread_revision;
  if (!tr) return null;
  return tr.other_thread_later || tr.latest.state === "rejected" || tr.latest.state === "superseded" ? tr.latest : null;
}

/** The proposal the card offers: the pinned revision when it is one (never another thread's), else the newest waiting. */
export function cardProposal(pinned: ThreadDeliverableRevisionLatest | null, detail: Pick<DeliverableDetail, "proposed"> | null): CardRevision | null {
  if (pinned) return pinned.state === "proposed" ? pinned : null;
  return detail?.proposed?.[0] ?? null;
}

/** The card's words for what changed: the change set's headline, else the revision's summary. */
export function cardSummary(r: CardRevision | null): string {
  if (!r) return "";
  const whole = r as { change_set_summary?: { headline?: string } };
  return whole.change_set_summary?.headline || (r as { headline?: string }).headline || r.summary || "";
}

/**
 * What the card's detail is read again on: the record's revision, and the thread's own pin (which revision, its state,
 * and whether another thread wrote later), so a card whose pin moves or lifts in place reads its detail again.
 */
export function detailKey(d: Pick<DeliverableRecord, "id" | "rev" | "thread_revision">): string {
  const tr = d.thread_revision;
  return `${d.id}|${d.rev}|${tr?.latest.id ?? ""}|${tr?.latest.state ?? ""}|${tr?.other_thread_later ? 1 : 0}`;
}

/**
 * The revision the card's crop shows: the pinned one by id; a release's head (its build, live where it stands); else
 * the proposal the head names (`proposed`, newer than the head), else none named, the head as it moves. Open, in the
 * Side Panel, always opens the live file unless the head names a proposal.
 */
export function inlineRev(d: Pick<DeliverableRecord, "thread_revision" | "head_revision">, release: boolean, proposed?: string | null): string | null | undefined {
  const pin = pinnedRevision(d);
  if (pin) return pin.id;
  return release ? (d.head_revision ?? null) : proposed;
}

/** How often a thread's deliverables are read again, besides every turn that settles. */
const REREAD_MS = 20_000;
/** How many of a thread's files are read: the newest first. */
const READ_MOST = 50;

/**
 * Opens a file from its thread: beside the thread from 900px of host, Expanded under it, its Full screen on a phone.
 * Compare (and Review) open Compare on the proposal that waits (`rev`), against its base. Shared by the card and More.
 */
export function openDeliverable(thread: string, id: string, host?: () => number, compare = false, rev?: string): void {
  const roomy = !phone() && (host?.() ?? 1200) >= 900;
  if (roomy && !compare) return void openBeside(thread, { target: { kind: "deliverable", id }, ...(rev ? { rev } : {}) });
  keepBehind(id);
  go({ project: place().project, screen: { kind: "deliverable", id, ...(compare ? { view: "compare" as const } : {}), ...(rev ? { rev } : {}) } });
}

/** A thread's files as read: `of` is the thread, `more` whether it has older ones than these. */
export interface ThreadFiles {
  list: readonly DeliverableRecord[];
  more: boolean;
  of: string;
}

/**
 * A thread's files, read as it opens, as the link comes back, every REREAD_MS while the page is seen (no timer runs
 * while it is hidden; shown again, they are read at once), and whenever `settle` moves (a turn ends, a call that writes
 * a file returns): kept as the same list while nothing in it changed. With no thread nothing is read, and no timer or
 * listener is kept. `seed`: the list as another page of the same thread last read it, drawn until this one's own read
 * lands. `of`: the thread the list is of, null until it has one.
 */
export function useThreadDeliverables(thread: () => string | null, settle: () => unknown, seed?: ThreadFiles): { list: Accessor<readonly DeliverableRecord[]>; more: Accessor<boolean>; of: Accessor<string | null> } {
  const [list, setList] = createSignal<readonly DeliverableRecord[]>(seed?.list ?? [], { ownedWrite: true });
  const [more, setMore] = createSignal(seed?.more ?? false, { ownedWrite: true });
  const [of, setOf] = createSignal<string | null>(seed?.of ?? null, { ownedWrite: true });
  let asked = 0;
  const read = async () => {
    const id = untrack(thread);
    const n = ++asked;
    // No thread the hub can read (a malformed route id): nothing asked, on open, a settle or the reread alike.
    if (!id) return;
    try {
      const got = await listDeliverables({ thread: id, limit: READ_MOST });
      // Another thread opened since, or a newer read went out: this answer is not this thread's now.
      if (n !== asked || id !== untrack(thread)) return;
      const fresh = got.deliverables ?? [];
      // A file this thread changed (its V2 committed or proposed) is read again on every surface showing it: the
      // Deliverables view, an ask's pin, a notice, Files, the pinned sidebar, never only this thread's cards.
      for (const moved of movedDeliverables(untrack(list), fresh)) notifyDeliverableChanged(moved);
      setList((was) => keepRecords(was, fresh));
      setMore(!!got.more);
      setOf(id);
    } catch {
      // A hub with no deliverables yet, or none to see: no cards.
    }
  };
  // A memo: an effect never compares, and one thread turned into another keeps the timer it has.
  const reads = createMemo(() => thread() !== null);
  let timer: ReturnType<typeof setInterval> | undefined;
  /** Keeps the one reread timer: running while the page is seen, none while it is hidden. Safe to call at any time. */
  const follow = () => {
    if (typeof document !== "undefined" && document.visibilityState === "hidden") {
      clearInterval(timer);
      timer = undefined;
    } else if (timer === undefined) timer = setInterval(() => void read(), REREAD_MS);
  };
  createEffect(
    () => [thread(), link()] as const,
    ([id], was) => {
      if (was && was[0] !== id) (setList([]), setMore(false), setOf(null));
      void read();
      // A web view may say `visibilitychange` late or never (sync client `resumed`): a line that opens also starts the
      // reread, where there is a thread to read.
      if (id) follow();
    },
  );
  createEffect(settle, (_, was) => {
    if (was !== undefined) void read();
  });
  const seen = () => {
    if (timer === undefined && document.visibilityState !== "hidden") void read();
    follow();
  };
  createEffect(reads, (on) => {
    if (!on) return;
    follow();
    if (typeof document !== "undefined") document.addEventListener("visibilitychange", seen);
    return () => {
      clearInterval(timer);
      timer = undefined;
      if (typeof document !== "undefined") document.removeEventListener("visibilitychange", seen);
    };
  });
  return { list, more, of };
}

/** The cards a turn holds, after its blocks: each file's live card, and a quiet line where an earlier revision was made. */
export function TurnDeliverables(props: { thread: string; placed: readonly PlacedDeliverable[] | undefined; host?: () => number }): JSX.Element {
  return (
    <Show when={props.placed?.length}>
      {/* A group, not a landmark: a long thread would otherwise repeat the same "Deliverables" region turn after turn. */}
      <div class="dlc-list" role="group" aria-label="Deliverables">
        <For each={props.placed ?? []} keyed={(p) => p.key}>
          {(p) => (
            <Show when={p().mode === "folded"} fallback={<DeliverableCard thread={props.thread} deliverable={p().deliverable} host={props.host} />}>
              <FoldedDeliverable thread={props.thread} deliverable={p().deliverable} host={props.host} />
            </Show>
          )}
        </For>
      </div>
    </Show>
  );
}

/** Files no turn read in holds (a thread with no agent turn yet): at the end of the thread. */
export function LooseDeliverables(props: { thread: string; list: readonly DeliverableRecord[]; host?: () => number }): JSX.Element {
  return (
    <Show when={props.list.length > 0}>
      <section class="dlc-list dlc-loose" aria-label="Deliverables">
        <For each={props.list} keyed={(d) => d.id}>
          {(d) => <DeliverableCard thread={props.thread} deliverable={d()} host={props.host} />}
        </For>
      </section>
    </Show>
  );
}

/**
 * An earlier revision's card once a later turn changed the file (11.1): one finished-action line, the file's name and
 * that it was changed since, that opens the file as its card does.
 */
export function FoldedDeliverable(props: { thread: string; deliverable: DeliverableRecord; host?: () => number }): JSX.Element {
  return (
    <div
      class="act dlc-folded"
      data-deliverable={props.deliverable.id}
      // ⌘⇧Click (Ctrl+Shift+Click): the file in its own window (Wave N3), taken before the row's own click opens it here.
      ref={(el: HTMLDivElement) => capturePopoutClicks(el, () => deliverablePopoutTarget(props.deliverable.id, props.deliverable.project ?? null, props.deliverable.name))}
    >
      <button
        type="button"
        class="act-b"
        aria-label={`${props.deliverable.name}, earlier revision. Open the file`}
        onClick={(e) => {
          // It grows out of the row it was opened from (Wave N9b).
          captureOrigin(e.currentTarget.closest(".dlc-folded"));
          openDeliverable(props.thread, props.deliverable.id, props.host);
        }}
      >
        <Ic i="i-doc" class="ic s act-i" />
        <span class="act-t one">
          <span class="dlc-folded-n">{props.deliverable.name}</span>
          <span class="dlc-folded-r">Earlier revision</span>
        </span>
        <Ic i="i-chev" class="ic s act-c" />
      </button>
    </div>
  );
}

export function DeliverableCard(props: { thread: string; deliverable: DeliverableRecord; host?: () => number }): JSX.Element {
  const [detail, setDetail] = createSignal<DeliverableDetail | null>(null, { ownedWrite: true });
  /** Bumped when the file is said changed elsewhere (`deliverableBus.ts`): its head is read again. */
  const [changed, setChanged] = createSignal(0, { ownedWrite: true });
  let detailAsked = 0;
  createEffect(
    () => `${detailKey(props.deliverable)}|${changed()}`,
    () => {
      const n = ++detailAsked;
      const id = untrack(() => props.deliverable.id);
      // The newest read wins: an older one landing after it never lays an older head over a newer one.
      void getDeliverable(id).then((d) => void (n === detailAsked && setDetail(d)), () => undefined);
    },
  );
  const cardId = createMemo(() => props.deliverable.id);
  createEffect(cardId, (id) => onDeliverableChanged(id, () => setChanged((n) => n + 1)));
  /** The thread's own revision the card stays on (another thread wrote after it), else none. */
  const pinned = () => pinnedRevision(props.deliverable);
  /** The proposal the card offers: the pinned one when it is one, else the newest that waits (an agent's V2 for review). */
  const proposal = () => cardProposal(pinned(), detail());
  /**
   * The revision the head names, always the one the crop shows (Review 1 m2): the pinned one; else a proposal newer than
   * the head (an agent's V2 waiting), else the head. A stale proposal older than the head keeps its Compare / Review,
   * never the head's words.
   */
  const shownRev = (): CardRevision | null => {
    const pin = pinned();
    if (pin) return pin;
    const p = proposal();
    const h = detail()?.head ?? null;
    return p && (!h || p.seq > h.seq) ? p : (h ?? p);
  };
  /**
   * The proposal the head names (`Proposed rev N`), the thread's own pinned one or one newer than the head: the crop
   * shows it and pressing the crop or Open opens it. Else null: a pinned committed build crops its own revision
   * (`inlineRev`), yet Open opens the live file.
   */
  const cropRev = createMemo(() => {
    const r = shownRev();
    return r && r.state === "proposed" ? r.id : null;
  });
  /**
   * What the crop reads again on (`refreshKey`): the head and the proposal the card read, and the head its list names. A
   * card never reads on a timer, so without it the crop would stay on V1 while the head says Rev 2; and a card held on
   * its own build learns at once that its live link now installs a newer one (P2-A).
   */
  const cropRefresh = createMemo(
    () => `${detail()?.head?.id ?? ""}|${proposal()?.id ?? ""}|${detail()?.deliverable.revision_count ?? ""}|${props.deliverable.head_revision ?? ""}|${props.deliverable.revision_count ?? ""}`,
  );
  const stale = () => {
    const p = proposal();
    const head = detail()?.deliverable.head_revision;
    return !!p && !!head && !(p.parents ?? []).includes(head);
  };
  const isBeside = () => sameTarget(besideOf(props.thread)?.target, { kind: "deliverable", id: props.deliverable.id });
  const action = () => cardAction({ proposed: !!proposal(), stale: stale(), beside: isBeside() });
  const summary = () => cardSummary(shownRev());
  const notes = () => {
    const n = detail()?.notes;
    return n ? noteCount(n.open + n.drafts) : "";
  };
  /** The card itself, for where its file grows from. */
  let card: HTMLElement | undefined;
  /** Opens the file: beside the thread from 900px of host, Expanded under it, Full screen on a phone. */
  const open = (compare = false) => {
    // The file grows out of this card as its next host draws it (Wave N9b): read now, before the move.
    captureOrigin(card);
    // Compare and Review open Compare on the proposal that waits, against its base, so its decision is the foot (9.1, 10).
    // The crop pressed while it shows a proposal opens that proposal, as the head says it.
    const rev = compare ? proposal()?.id : (cropRev() ?? undefined);
    openDeliverable(props.thread, props.deliverable.id, props.host, compare, rev);
  };
  // The file opens once its crop comes near the screen: a long thread of cards never opens every file at once.
  const [crop, setCrop] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const near = useNearViewport(crop);
  // A release (NI-P2, an app build) is live where it stands: its QR code, Install and Copy share link are pressed in the
  // card, which already says the app's name, version and build, so the head says only what the card is. A pull request
  // (NI-W2) is live alike: its Refresh and Open on its forge are pressed in the card, which says its repository, number
  // and title, so its head says only that it is a pull request (or a GitLab merge request).
  // On a hub that does not offer that card it is a file as any other.
  const pr = () => isPullRequestDeliverable(props.deliverable) && !prCardHidden();
  const release = () => isReleaseDeliverable(props.deliverable) || pr();
  /** The bytes of the revision the crop shows, once the hub said them; null until then, or for one it did not name. */
  const cropBytes = (): number | null => {
    const d = detail();
    if (!d) return null;
    const pin = pinned()?.id;
    const r = pin ? [d.head, ...(d.proposed ?? [])].find((x) => x?.id === pin) : cropRev() ? proposal() : d.head;
    return Number((r as DeliverableRevisionRecord | null | undefined)?.byte_size) || null;
  };
  /**
   * Where its signature stands (NI-W6): every card of the thread asks in the same tick, so the shared store reads them
   * in one `deliverables.signature_status` (at most 50 a read), never one by one; a release or a pull request carries none.
   */
  const signature = useSignature(() => (release() ? null : props.deliverable.id));
  /** A cloud provider's product (`Google Docs`), said in the head as quiet metadata; null for any other file. */
  const providerName = () => (release() ? null : providerNameOf(props.deliverable));
  /** Whether anything here draws this kind of file: one nothing opens keeps its head alone, never an empty tile under it. */
  const drawn = () => previewable(props.deliverable.name, props.deliverable.media_type, props.deliverable.source);
  /** Whether there is a file to crop: a provider's document never pulled into Pill has none, nor a kind with no preview. */
  const hasCrop = () => release() || (props.deliverable.source.kind === "provider" ? Boolean(props.deliverable.head_revision || shownRev()) : drawn());
  /** Its crop says the file's size alone (`cardSaysSize`): a strip as tall as those words. One nothing draws has no crop. */
  const bare = createMemo(() => props.deliverable.source.kind !== "provider" && !release() && drawn() && cardSaysSize(props.deliverable, cropBytes()));
  // Its file dragged out into Finder, Mail or the desktop from the head's grip (the desktop app, a mouse; Wave N4): the
  // file where it is on this computer, else its latest revision staged from the hub first. Never a release.
  const drag = useNativeFileDrag();
  const source = () => {
    const s = props.deliverable.source;
    return s?.kind === "node" && s.node ? s : null;
  };
  const sourceNode = () => (drag.available ? (source()?.node ?? "") : "");
  // Asked only in the desktop app: a card in a browser or on a phone never opens the workspace's rows for it.
  const here = drag.available ? localNodeOr(sourceNode, useThisComputer(sourceNode)) : () => false;
  const dragOut = (): DragOut | null => {
    if (!drag.available || release()) return null;
    const d = props.deliverable;
    const s = source();
    if (s && here() && isLocalAbsolutePath(s.path)) return { kind: "local", path: s.path, name: d.name };
    const head = d.head_revision ?? null;
    // A provider's document with no revision has no bytes the hub holds; a line the shell cannot fetch from stages nothing.
    if ((d.source?.kind === "provider" && !head) || !stagesForDrag()) return null;
    return { kind: "stage", key: `dlv:${d.id}:${head ?? "live"}`, name: d.name, from: mintedStage((r) => fileAddressOf(d, head, "attachment", { most: r.most, stopped: r.stopped, noProbe: true })) };
  };
  const staging = () => {
    const d = dragOut();
    return !!d && d.kind === "stage" && drag.staging() === d.key;
  };
  /** The file in a window of its own (Wave N3): ⌘⇧Click on the card's button or its crop, or the icon beside it. */
  const popout = () => deliverablePopoutTarget(props.deliverable.id, props.deliverable.project ?? null, props.deliverable.name);
  return (
    <article
      ref={(el: HTMLElement) => (card = el)}
      class="ue-card dlc"
      aria-label={pr() ? prCardWord(props.deliverable) : undefined}
      data-deliverable={props.deliverable.id}
      data-release={release() && !pr() ? "true" : undefined}
      data-pr={pr() ? "true" : undefined}
      data-compact={hasCrop() ? undefined : "true"}
      data-bare={bare() ? "true" : undefined}
      onClick={(e: MouseEvent) => !hasCrop() && !takePopoutClick(e, popout) && open(false)}
    >
      <header class="dlc-head">
        {/* Not a stop for the keyboard or a reader: the file's own Download and Show in… say the same. */}
        <Show when={drag.available && !release() && !!dragOut()}>
          <span
            class="dlc-drag-handle"
            aria-hidden="true"
            title={staging() ? "Preparing file…" : "Drag file out"}
            data-staging={staging() ? "true" : undefined}
            onPointerDown={(ev) => drag.down(ev, dragOut())}
          >
            <Ic i="i-grip" />
          </span>
        </Show>
        <Show when={!pr()} fallback={<span class="dlc-name">{prCardWord(props.deliverable)}</span>}>
          <Show
            when={!release()}
            fallback={<span class="dlc-name">{releaseCardWord(props.deliverable)}</span>}
          >
            <Show when={!hasCrop()}>
              <Ic i={glyphFor(props.deliverable.name, props.deliverable.media_type, props.deliverable.source)} class="ic s dlc-ic" />
            </Show>
            <span class="dlc-name">{props.deliverable.name}</span>
            <Show when={providerName()}>{(p) => <span class="dlc-prov dlv-prov-badge">{p()}</span>}</Show>
            <Show when={cardStatus(shownRev())}>
              <span class={["dlc-rev", { "is-proposed": shownRev()?.state === "proposed" }]}>{cardStatus(shownRev())}</span>
            </Show>
            <Show when={signature()}>{(st) => <SignatureToken status={st()} />}</Show>
            <Show when={summary()}>
              <span class="dlc-sum">{summary()}</span>
            </Show>
          </Show>
        </Show>
        <Show when={notes()}>
          <span class="dlc-notes">{notes()}</span>
        </Show>
        <Show when={!release() && canOpenNewWindow()}>
          <button type="button" class="ib dlc-pop" aria-label={`Open in new window: ${props.deliverable.name}`} title="Open in new window" onClick={(e: MouseEvent) => {
              // A compact card opens on a press anywhere in it: this one opens the file's own window alone.
              e.stopPropagation();
              void openInNewWindow(popout());
            }}>
            <Ic i="i-open" class="ic s" />
          </button>
        </Show>
        <button
          type="button"
          class={["btn", "dlc-act", { pri: action() === "Review" }]}
          aria-pressed={action() === "Beside" ? "true" : undefined}
          aria-label={pr() ? action() : undefined}
          title={pr() ? action() : undefined}
          onClick={(e: MouseEvent) => {
            // The compact card opens on a press anywhere in it: Open is that press, never a second one.
            e.stopPropagation();
            if (!takePopoutClick(e, popout)) open(action() === "Compare" || action() === "Review");
          }}
        >
          {/* A pull request's is one more quiet icon at the end of the card's first line, beside Refresh and Open on its forge. */}
          <Show when={pr()} fallback={action()}>
            <Ic i={action() === "Beside" ? "i-beside" : "i-full"} class="u-ic" />
          </Show>
        </button>
      </header>
      <Show when={hasCrop()}>
        {/* The crop: the file itself, one target that opens it, skipped by the keyboard (the button says the same). A
            release's is live instead: read and pressed where it is, never a target that opens the file. */}
        <div class={["dlc-crop", { "dlc-live": release() }]} aria-hidden={release() ? undefined : "true"} onClick={(e: MouseEvent) => !release() && !takePopoutClick(e, popout) && open(false)} ref={(el) => setCrop(el)}>
          <div class="dlc-crop-in" inert={!release()}>
            <Show
              when={near()}
              fallback={<CropWait />}
            >
              <DeliverableView
                target={{ kind: "deliverable", id: props.deliverable.id }}
                placement="inline"
                rev={inlineRev(props.deliverable, release(), cropRev())}
                refreshKey={cropRefresh()}
              />
            </Show>
          </div>
        </div>
      </Show>
    </article>
  );
}

/** What a release's card head says in place of the name its card already shows: what the card is. */
export const RELEASE_CARD_WORD = "App build";

/**
 * What a release's card head says, by what it is: `Web deploy` for a deploy of one of the five web hosts (NI-W1, its
 * source the host's own), else `App build` (AppDrop's).
 */
export function releaseCardWord(d: { source?: { kind?: string; provider?: string } | null }): string {
  return isWebDeploySource(d.source) ? WEB_DEPLOY_CARD_WORD : RELEASE_CARD_WORD;
}

/**
 * A crop's stand-in until its file opens, here and on a Notice's card in the Inbox: the bars the file shows while it
 * opens, so the card never moves.
 */
export function CropWait(): JSX.Element {
  return (
    <div class="dlv-state" role="status" aria-label="Opening">
      <span class="dlv-skel" />
      <span class="dlv-skel" />
      <span class="dlv-skel" />
    </div>
  );
}
