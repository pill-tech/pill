// The review of a Word file's tracked changes and margin comments, beside its page: a rail where there is room, a drawer
// over the page's side where there is less, a sheet from the foot on a phone (`css/redline.css` places it by the
// surface's own width). It draws what `redlineModel.ts` reads and hands every press back to `DocumentEditor`, which
// stages it: nothing here writes to the file.
//
// These are the comments in the Word file itself, which go with it wherever it is sent. Pill's own Notes on a deliverable
// are the surface's, and never listed here.

import { For, Show, createEffect, createMemo, createSignal, untrack, type Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { sheetDrag } from "../../kit/sheetDrag";
import { Ic } from "../../ui";
import { IconTool, watchScrollEnds } from "../ChromeTools";
import { countWord } from "./docModel";
import type { DocComment } from "./officeTypes";
import { GROUP_WORDS, REDLINE_WORDS as W, authorName, authorsOf, settledAlone, shortDate, type ChangeCard, type CommentThread, type MarkupView } from "./redlineModel";
import "../../i18n/catalogs/en/deliverables";
import { t } from "../../i18n/t";

export type ReviewTab = "changes" | "comments";

export interface RedlineRailProps {
  tab: ReviewTab;
  onTab: (tab: ReviewTab) => void;
  onClose: () => void;
  /** The file may be edited here now; `busy`: an edit is being applied, so the next one waits. */
  canEdit: boolean;
  busy: boolean;
  /** Over the page (a drawer, a sheet), never beside it: Escape puts it away. */
  over: boolean;
  /** A sheet from the foot: short, so its head carries the steps and its first row what settles all of them. */
  sheet: boolean;

  cards: readonly ChangeCard[];
  summary: readonly string[];
  colours: ReadonlyMap<string, number>;
  markup: MarkupView;
  onMarkup: (view: MarkupView) => void;
  author: string | null;
  onAuthor: (name: string | null) => void;
  activeChange: string | null;
  onChange: (card: ChangeCard) => void;
  onStep: (dir: 1 | -1) => void;
  onSettle: (card: ChangeCard, accept: boolean) => void;
  onSettleAll: (accept: boolean) => void;

  threads: readonly CommentThread[];
  showResolved: boolean;
  onShowResolved: (on: boolean) => void;
  activeComment: string | null;
  onComment: (thread: CommentThread) => void;
  /** The words a new comment is being written on; null while none is. */
  composing: string | null;
  canCompose: boolean;
  onCompose: () => void;
  onCancelCompose: () => void;
  /** What was typed and not sent yet, by thread ("" for a new comment): it outlives the field it was typed in. */
  draft: (key: string) => string;
  onDraft: (key: string, text: string) => void;
  /** The field last asked for, a new one each time; `takesKeys`: whether that is `key`'s and the keys are still owed it. */
  asked: { key: string } | null;
  takesKeys: (key: string) => boolean;
  /** The thread being answered; null puts the answer away, its words with it. */
  replying: string | null;
  onReplying: (id: string | null) => void;
  /** Each resolves true once it is in the file: the field keeps its words otherwise. */
  onAdd: (text: string) => Promise<boolean>;
  onReply: (thread: CommentThread, text: string) => Promise<boolean>;
  onResolve: (thread: CommentThread, resolved: boolean) => void;
  onDelete: (comment: DocComment, cascade: boolean) => void;
}

const composingKey = (e: KeyboardEvent) => e.isComposing || e.keyCode === 229;

/**
 * Where a comment or a reply is written: one flat field, the words it is on over it, its two actions inside. ⌘/Ctrl and
 * Enter sends, Enter is a line, Escape puts it away. It opens with the words begun in it, and takes the keys only where
 * it was just asked for: drawn again with its list or its tab, it leaves them, and the scroll, where they are.
 */
function Composer(props: { label: string; send: string; quote?: string; busy: boolean; words: string; onWords: (text: string) => void; asked: { key: string } | null; takesKeys: () => boolean; onSend: (text: string) => Promise<boolean>; onCancel: () => void }): JSX.Element {
  let now = untrack(() => props.words);
  const [text, setText] = createSignal(now, { ownedWrite: true });
  const [sending, setSending] = createSignal(false, { ownedWrite: true });
  let going = false;
  const send = async () => {
    const said = now.trim();
    if (!said || going || props.busy) return;
    going = true;
    setSending(true);
    try {
      await props.onSend(said);
    } finally {
      going = false;
      setSending(false);
    }
  };
  let box: HTMLDivElement | undefined;
  /**
   * The field as tall as its words, and in sight with its actions: the whole thread it answers where the list has the
   * room, never a card cut through its own head; the box alone where it has not.
   */
  const [field, setField] = createSignal<HTMLTextAreaElement | null>(null, { ownedWrite: true });
  const fit = (ta: HTMLTextAreaElement, bring = true) => {
    ta.style.height = "auto";
    ta.style.height = `${ta.scrollHeight}px`;
    if (!bring) return;
    const card = box?.closest<HTMLElement>("[data-card]");
    const room = (box?.closest(".dlv-rl-scroll")?.clientHeight ?? 0) - 32;
    (card && card.offsetHeight <= room ? card : box)?.scrollIntoView({ block: "nearest" });
  };
  createEffect(
    () => ({ ta: field(), asked: props.asked }),
    ({ ta }) => {
      if (!ta) return;
      const asked = props.takesKeys();
      queueMicrotask(() => {
        if (!ta.isConnected) return;
        if (asked) ta.focus({ preventScroll: true });
        fit(ta, asked);
      });
    },
  );
  return (
    <div ref={(el) => (box = el)} class="dlv-rl-composer" role="group" aria-label={props.label}>
      <Show when={props.quote}>
        <p class="dlv-rl-quote" dir="auto">
          {props.quote}
        </p>
      </Show>
      <textarea
        ref={(ta) => setField(ta)}
        class="dlv-rl-field"
        rows={2}
        dir="auto"
        maxlength={20_000}
        placeholder={props.label}
        aria-label={props.label}
        value={text()}
        onInput={(e) => {
          now = e.currentTarget.value;
          setText(now);
          props.onWords(now);
          fit(e.currentTarget);
        }}
        onKeyDown={(e) => {
          if (composingKey(e)) return;
          if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
            e.preventDefault();
            if (!e.repeat) void send();
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            props.onCancel();
          }
        }}
      />
      <div class="dlv-rl-acts">
        <button type="button" class="dlv-tool dlv-rl-act is-quiet" onClick={() => props.onCancel()}>
          {W.cancel}
        </button>
        <button type="button" class="dlv-tool is-primary dlv-rl-act" disabled={!text().trim() || sending() || props.busy} onClick={() => void send()}>
          {props.send}
        </button>
      </div>
    </div>
  );
}

/** Who and when, at a card's head: the author's colour, their name, the day. */
const By = (props: { author: string; colour: number; date: string | null | undefined; children?: JSX.Element }): JSX.Element => (
  <span class="dlv-rl-by">
    <span class="dlv-rl-swatch" data-author={String(props.colour)} aria-hidden="true" />
    <bdi class="dlv-rl-name">{props.author}</bdi>
    <Show when={shortDate(props.date)}>{(day) => <span class="dlv-rl-day">{day()}</span>}</Show>
    {props.children}
  </span>
);

const Count = (props: { n: number }): JSX.Element => <span class="dlv-rl-n">{countWord(props.n)}</span>;

export default function RedlineRail(props: RedlineRailProps): JSX.Element {
  const [rail, setRail] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const [tall, setTall] = createSignal(false, { ownedWrite: true });
  /** The thread whose Delete was pressed once: its replies go with it, so it asks, in its own place. */
  const [removing, setRemoving] = createSignal<string | null>(null, { ownedWrite: true });
  let list: HTMLDivElement | undefined;

  const shownCards = createMemo(() => (props.author === null ? props.cards : props.cards.filter((c) => c.author === props.author)));
  const shownThreads = createMemo(() => (props.showResolved ? props.threads : props.threads.filter((t) => !t.root.resolved)));
  const colourOf = (name: string) => props.colours.get(name) ?? 0;
  const off = () => props.busy || !props.canEdit;

  // The authors stand in one line that scrolls sideways, its ends faded while there is more past them, as the strip's are.
  const [chips, setChips] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  createEffect(chips, (el) => (el ? watchScrollEnds(el) : undefined));

  // A sheet from the foot follows a finger, as the kit's do, and is put away pulled down.
  createEffect(rail, (el) => {
    if (!el) return;
    const isSheet = () => el.querySelector(".dlv-rl-grab")?.getClientRects().length === 1;
    return sheetDrag(el, { onDismiss: () => props.onClose(), canDismiss: isSheet, standing: isSheet, scrim: () => null });
  });

  // The change or comment chosen on the page is brought into sight here; only the rail's own list ever scrolls.
  createEffect(
    () => ({ key: props.tab === "changes" ? props.activeChange : props.activeComment, el: rail() }),
    ({ key }) => {
      if (!key) return;
      // A card not drawn yet is only as tall as it is guessed to be (`content-visibility`): looked at again once those
      // passed on the way are, until it stands still.
      let raf = 0;
      let tries = 0;
      const bring = () => {
        const card = [...(list?.querySelectorAll<HTMLElement>("[data-card]") ?? [])].find((c) => c.dataset.card === key);
        if (!card || !list) return;
        const [c, box, was] = [card.getBoundingClientRect(), list.getBoundingClientRect(), list.scrollTop];
        // Clear of the list's faded edges.
        if (c.top < box.top + 12) list.scrollTop += c.top - box.top - 12;
        else if (c.bottom > box.bottom - 16) list.scrollTop += Math.min(c.top - box.top - 12, c.bottom - box.bottom + 16);
        if (list.scrollTop !== was && tries++ < 8) raf = requestAnimationFrame(bring);
      };
      raf = requestAnimationFrame(bring);
      return () => cancelAnimationFrame(raf);
    },
  );

  const steps = () => (
    <span class="dlv-rl-steps">
      <IconTool icon="i-upc" label={W.previous} keys="Alt+[" disabled={!shownCards().length} onClick={() => props.onStep(-1)} />
      <IconTool icon="i-down" label={W.next} keys="Alt+]" disabled={!shownCards().length} onClick={() => props.onStep(1)} />
    </span>
  );
  /** All of them, or all of the one author's asked for. */
  const bulk = () => (
    <Show when={props.canEdit && props.cards.length > 0}>
      <div class="dlv-rl-bulk">
        <button type="button" class="dlv-tool dlv-rl-act" disabled={off()} onClick={() => props.onSettleAll(true)}>
          {W.acceptAll}
        </button>
        <button type="button" class="dlv-tool dlv-rl-act" disabled={off()} onClick={() => props.onSettleAll(false)}>
          {W.rejectAll}
        </button>
      </div>
    </Show>
  );
  /** One author, or everyone again; brought whole into sight, clear of the line's faded end. */
  const pickAuthor = (e: MouseEvent, name: string | null) => {
    props.onAuthor(name);
    (e.currentTarget as HTMLElement).scrollIntoView({ block: "nearest", inline: "nearest" });
  };

  const changes = () => (
    <>
      <div class="dlv-rl-row">
        <SegmentedControl class="seg dlv-seg dlv-rl-seg" aria-label={W.markup} value={props.markup} onValueChange={(v: string | null) => v && props.onMarkup(v as MarkupView)}>
          <SegmentedControlItem value="all">{W.all}</SegmentedControlItem>
          <SegmentedControlItem value="simple">{W.simple}</SegmentedControlItem>
          <SegmentedControlItem value="clean">{W.clean}</SegmentedControlItem>
        </SegmentedControl>
        <Show when={props.sheet} fallback={steps()}>
          {bulk()}
        </Show>
      </div>
      <Show when={props.cards.length > 0} fallback={<p class="dlv-rl-none">{W.noChanges}</p>}>
        <Show when={authorsOf(props.cards).length > 1}>
          <div ref={(el) => setChips(el)} class="dlv-rl-chips" role="group" aria-label={t("deliverables.redline.author")} data-scroll-x>
            <button type="button" class="dlv-tool dlv-rl-chip" aria-pressed={props.author === null ? "true" : "false"} onClick={(e) => pickAuthor(e, null)}>
              {W.all}
              <Count n={props.cards.length} />
            </button>
            <For each={authorsOf(props.cards)}>
              {(a) => (
                <button type="button" class="dlv-tool dlv-rl-chip" aria-pressed={props.author === a.name ? "true" : "false"} onClick={(e) => pickAuthor(e, props.author === a.name ? null : a.name)}>
                  <span class="dlv-rl-swatch" data-author={String(colourOf(a.name))} aria-hidden="true" />
                  <bdi class="dlv-rl-chip-name">{a.name}</bdi>
                  <Count n={a.count} />
                </button>
              )}
            </For>
          </div>
        </Show>
        <Show when={!props.sheet}>{bulk()}</Show>
        <p class="dlv-rl-sum">
          <For each={props.summary}>{(token) => <span>{token}</span>}</For>
        </p>
        <ul class="dlv-rl-cards" aria-label={W.changes}>
          <For each={shownCards()} keyed={(c) => c.key}>
            {(c) => (
              <li class="dlv-rl-card" data-card={c().key} data-author={String(colourOf(c().author))} data-on={props.activeChange === c().key ? "" : undefined}>
                <button type="button" class="dlv-rl-go" aria-current={props.activeChange === c().key ? "true" : undefined} onClick={() => props.onChange(c())}>
                  <By author={c().author} colour={colourOf(c().author)} date={c().date}>
                    <span class="dlv-rl-kind">{c().part ?? GROUP_WORDS[c().group]}</span>
                  </By>
                  <Show when={c().text} fallback={<span class="dlv-rl-what">{c().label}</span>}>
                    <span class="dlv-rl-text" data-kind={c().kind} dir="auto">
                      {c().text}
                    </span>
                  </Show>
                </button>
                <Show when={props.canEdit && settledAlone(c())}>
                  <div class="dlv-rl-acts">
                    {/* The one chosen says which press is next: the review's one filled button. */}
                    <button type="button" class={["dlv-tool", "dlv-rl-act", { "is-primary": props.activeChange === c().key }]} data-act="accept" aria-label={bothSaid(W.accept, c())} disabled={off()} onClick={() => props.onSettle(c(), true)}>
                      {both(W.accept, c())}
                    </button>
                    <button type="button" class="dlv-tool dlv-rl-act" data-act="reject" aria-label={bothSaid(W.reject, c())} disabled={off()} onClick={() => props.onSettle(c(), false)}>
                      {both(W.reject, c())}
                    </button>
                  </div>
                </Show>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </>
  );

  /** What a press settles: a card the file cannot tell from others says how many go with it. */
  const both = (word: string, c: ChangeCard) => (c.linked > 1 ? `${word} ${countWord(c.linked)}` : word);
  const bothSaid = (word: string, c: ChangeCard) => (c.linked > 1 ? t("deliverables.redline.linked", { word, n: countWord(c.linked) }) : undefined);

  /** One comment's own words. */
  const said = (c: DocComment) => (
    <span class="dlv-rl-said" dir="auto">
      {c.text}
    </span>
  );

  const thread = (t: Accessor<CommentThread>) => {
    const id = untrack(t).root.id;
    return (
      <li class="dlv-rl-card" data-card={id} data-author={String(colourOf(authorName(t().root.author)))} data-on={props.activeComment === id ? "" : undefined} data-resolved={t().root.resolved ? "" : undefined}>
        <button type="button" class="dlv-rl-go" aria-current={props.activeComment === id ? "true" : undefined} onClick={() => props.onComment(t())}>
          <By author={authorName(t().root.author)} colour={colourOf(authorName(t().root.author))} date={t().root.date}>
            <Show when={t().root.resolved}>
              <span class="dlv-rl-kind">{W.resolved}</span>
            </Show>
          </By>
          <Show when={t().root.anchor?.quoted_text.trim()}>
            <span class="dlv-rl-quote" dir="auto">
              <mark>{t().root.anchor!.quoted_text}</mark>
            </span>
          </Show>
          {said(t().root)}
        </button>
        <Show when={t().replies.length > 0}>
          <ul class="dlv-rl-replies">
            <For each={t().replies} keyed={(r) => r.id}>
              {(r) => (
                <li>
                  <span class="dlv-rl-reply-head">
                    <By author={authorName(r().author)} colour={colourOf(authorName(r().author))} date={r().date} />
                    <Show when={props.canEdit}>
                      <IconTool icon="i-trash" label={W.removeReply} class="dlv-rl-del-btn" disabled={off()} onClick={() => props.onDelete(r(), false)} />
                    </Show>
                  </span>
                  {said(r())}
                </li>
              )}
            </For>
          </ul>
        </Show>
        <Show when={props.canEdit}>
          <Show
            when={props.replying === id}
            fallback={
              <div class="dlv-rl-acts">
                <Show
                  when={removing() === id}
                  fallback={
                    <>
                      <button type="button" class="dlv-tool dlv-rl-act" disabled={off()} onClick={() => props.onReplying(id)}>
                        {W.reply}
                      </button>
                      <button type="button" class="dlv-tool dlv-rl-act" disabled={off()} onClick={() => props.onResolve(t(), !t().root.resolved)}>
                        {t().root.resolved ? W.reopen : W.resolve}
                      </button>
                      <IconTool icon="i-trash" label={W.remove} class="dlv-rl-del-btn" disabled={off()} onClick={() => (t().replies.length ? setRemoving(id) : props.onDelete(t().root, false))} />
                    </>
                  }
                >
                  <button type="button" class="dlv-tool dlv-rl-act is-quiet" onClick={() => setRemoving(null)}>
                    {W.cancel}
                  </button>
                  <button
                    ref={(el) => queueMicrotask(() => el.isConnected && el.focus({ preventScroll: true }))}
                    type="button"
                    class="dlv-tool dlv-rl-act is-danger"
                    disabled={off()}
                    onClick={() => {
                      setRemoving(null);
                      props.onDelete(t().root, true);
                    }}
                  >
                    {W.removeThread}
                  </button>
                </Show>
              </div>
            }
          >
            <Composer
              label={W.reply}
              send={W.reply}
              busy={off()}
              words={props.draft(id)}
              onWords={(text) => props.onDraft(id, text)}
              asked={props.asked}
              takesKeys={() => props.takesKeys(id)}
              onCancel={() => props.onReplying(null)}
              onSend={(text) => props.onReply(t(), text)}
            />
          </Show>
        </Show>
      </li>
    );
  };

  const comments = () => (
    <>
      <div class="dlv-rl-row">
        <SegmentedControl class="seg dlv-seg dlv-rl-seg" aria-label={W.wordComments} value={props.showResolved ? "all" : "open"} onValueChange={(v: string | null) => v && props.onShowResolved(v === "all")}>
          <SegmentedControlItem value="open">{W.open}</SegmentedControlItem>
          <SegmentedControlItem value="all">{W.all}</SegmentedControlItem>
        </SegmentedControl>
        <Show when={props.canEdit}>
          <button type="button" class="dlv-tool dlv-rl-act" disabled={off() || !props.canCompose || props.composing !== null} onClick={() => props.onCompose()}>
            <Ic i="i-bubble" />
            {W.comment}
          </button>
        </Show>
      </div>
      <Show when={props.canEdit && props.composing !== null}>
        <Composer label={W.comment} send={W.comment} quote={props.composing!} busy={off()} words={props.draft("")} onWords={(text) => props.onDraft("", text)} asked={props.asked} takesKeys={() => props.takesKeys("")} onSend={(text) => props.onAdd(text)} onCancel={() => props.onCancelCompose()} />
      </Show>
      <Show when={shownThreads().length > 0} fallback={<Show when={props.composing === null}><p class="dlv-rl-none">{props.threads.length ? W.noOpenComments : W.noComments}</p></Show>}>
        <ul class="dlv-rl-cards" aria-label={W.wordComments}>
          <For each={shownThreads()} keyed={(t) => t.root.id}>
            {thread}
          </For>
        </ul>
      </Show>
    </>
  );

  const openCount = () => props.threads.filter((t) => !t.root.resolved).length;
  return (
    <aside
      ref={(el) => setRail(el)}
      class="dlv-redline"
      tabindex={-1}
      aria-label={W.review}
      data-tall={tall() ? "" : undefined}
      onMouseDown={(e) => {
        // A press here leaves an open box on the page the keys until what was pressed has run: left at the press, its
        // words would be on their way to the file, and the button pressed off, before the click.
        if ((e.target as Element).closest("button")) e.preventDefault();
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.defaultPrevented || composingKey(e) || !props.over) return;
        e.preventDefault();
        e.stopPropagation();
        props.onClose();
      }}
    >
      <button type="button" class="dlv-rl-grab" aria-label={tall() ? t("deliverables.redline.shrinkReview") : t("deliverables.redline.expandReview")} onClick={() => setTall(!tall())} />
      <div class="dlv-rl-head">
        {/* Its words and their count are one text, as Notes' are: the boards' `.seg span` restyles any span in a segment. */}
        <SegmentedControl class="seg dlv-seg dlv-rl-seg dlv-rl-tabs" aria-label={W.review} value={props.tab} onValueChange={(v: string | null) => v && props.onTab(v as ReviewTab)}>
          <SegmentedControlItem value="changes" aria-label={t("deliverables.list.pair", { a: W.changes, b: countWord(props.cards.length) })}>
            {W.changes} {countWord(props.cards.length)}
          </SegmentedControlItem>
          <SegmentedControlItem value="comments" aria-label={t("deliverables.list.pair", { a: W.wordComments, b: countWord(openCount()) })}>
            {W.comments} {countWord(openCount())}
          </SegmentedControlItem>
        </SegmentedControl>
        <span class="dlv-rl-head-end">
          <Show when={props.sheet && props.tab === "changes" && props.cards.length > 0}>{steps()}</Show>
          <IconTool icon="i-x" label={W.close} class="dlv-rl-close" onClick={() => props.onClose()} />
        </span>
      </div>
      <div ref={(el) => (list = el)} class="dlv-rl-scroll">
        <Show when={props.tab === "changes"} fallback={comments()}>
          {changes()}
        </Show>
      </div>
    </aside>
  );
}
