// A page an ask brings, read where the ask is (its card, its own screen), with its notes (Asks v2, slice 2b). Notes
// are numbered on the page and listed under it; each from an earlier version says whether it was fixed and how, or
// that it was dismissed. Version 1, Version 2 switch between versions. Add notes, then a paragraph clicked or words
// selected, takes a note's words, kept on the page at once (`note.add`); Expanded view opens the page full size, to note
// the same way there. A page's words reflow with its width, so nothing is drawn on it in shares of its box: a mark
// would drift off what it meant at another width. Each note on the page counts toward the ask's Send notes.
//
// A page written as a web page (`kind: "html"`) is drawn in its own sandboxed frame (`viz/HtmlView`), its script run
// there and its styles its own, never read as Markdown. Its tools stand in the page's own header, beside its name, as
// every other page's do (never a second bar over it, nor one under it): its width and its theme, Note (an element
// picked in the page, or the whole deliverable) and Full screen, which stands in for Expand. Plain text
// (`kind: "text"`) is drawn as it is, and takes a note on the whole deliverable.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Ic, str } from "../ui";
import { HtmlView, HtmlViewTracks, type HtmlViewApi, type HtmlViewHost, type HtmlViewStatus } from "../viz/HtmlView";
import { CommentBox } from "../attach/CommentBox";
import { PickPage, elementAnchor, openReview, pickedWhere } from "../review/Review";
import type { Sink } from "../review/Review";
import type { PictureNotesTo } from "../files/threadFile";
import type { Anchor } from "../attach/format";
import { isPendingNote, pageWhy, refreshPage, usePageText } from "./pageCache";
import { addPageNote, dismissPageNote, placeWords, short, shownOf, standing } from "./pageNotes";
import type { Shown } from "./pageNotes";
import { toast } from "../kit/Toast";
import { openAsk } from "./openAsk";
import { pageKindOf, pageViewId } from "./pageKind";
import { useParked } from "../thread/parked";
import { hasRefusedPageNote, refusedPageRev } from "../viz/refusedPageNotes";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/asks";

/** A note the hub refused once its box had gone: where it was, its words, why, and the ask it was written for. */
type RefusedNote = { anchor: Anchor | null; where: string; text: string; voice: boolean; why: string; ask?: string };

/**
 * The notes the hub refused once their box had gone (the screen moved on, another note begun), by page, the first
 * refused first: their words are kept, and the page's box opens again with each in turn, and why, where the page is
 * drawn where notes can be added and no other note's box is open. As the page comes free there the first kept opens,
 * whichever ask it was written for; while it stays free, one kept since opens only in a view of the ask it was written
 * for (a view of another ask leaves it kept). A second refused never takes the first one's place.
 */
const refusedNotes = new Map<string, RefusedNote[]>();
/**
 * Bumped as a refused note is kept, so a page drawn now looks again: free, it opens one kept for its own ask at once
 * (one kept for another ask is left kept); busy, the first kept opens once its box is free again.
 */
const [refusedRev, setRefusedRev] = createSignal(0, { ownedWrite: true });

/** Keeps `note`, refused on `page` once its box had gone, after any kept before it. */
function keepRefused(page: string, note: RefusedNote): void {
  const list = refusedNotes.get(page);
  if (list) list.push(note);
  else refusedNotes.set(page, [note]);
  setRefusedRev((n) => n + 1);
}

/**
 * The first note kept for `page`, taken off its list: none while there is none. With `ask`, the first kept for that ask
 * only (`{ ask: undefined }`: one kept with none), the others left in their places.
 */
function takeRefused(page: string, only?: { ask: string | undefined }): RefusedNote | undefined {
  const list = refusedNotes.get(page);
  if (!list) return undefined;
  const at = only ? list.findIndex((n) => n.ask === only.ask) : 0;
  if (at < 0) return undefined;
  const [r] = list.splice(at, 1);
  if (!list.length) refusedNotes.delete(page);
  return r;
}

/** A page an ask brings, read in full with its notes in the ask's place, its Back returning to the ask. */
export function PageView(props: { page: string; id: string; onBack: () => void; live: boolean; watch: () => unknown; ask?: string; noteTo?: Sink | string | null }): JSX.Element {
  return (
    <section class="rs pgv">
      <p class="pgb">
        <button type="button" class="lk" onClick={() => props.onBack()}>
          {t("asks.pin.back")}
        </button>
      </p>
      <PageReview page={props.page} id={`${props.id}-ev`} live={props.live} full watch={props.watch} ask={props.ask} noteTo={props.noteTo ?? null} />
    </section>
  );
}

export function PageReview(props: {
  page: string;
  /** Unique on the screen: the page's words, its notes and its version switch are named from it. */
  id: string;
  /** Notes may be added and dismissed (the ask is open). */
  live: boolean;
  /** Drawn in full (the ask's own screen); on a card, the page scrolls in a frame of its own. */
  full?: boolean;
  /** Read again when this changes: the ask was updated, so the page may have a new version. */
  watch?: () => unknown;
  /** The ask the page is read for: a note refused after the screen moved on offers View, back to it. */
  ask?: string;
  /**
   * Where notes on a picture opened from the page go while notes can be added: an open ask's part (its answer's
   * `Send notes (N)` counts them). Else the page's own notes, on that picture. Never while the page is only read.
   */
  noteTo?: Sink | string | null;
}): JSX.Element {
  // The version on screen: none for the newest, which a new version replaces.
  const [chosen, setChosen] = createSignal<number | undefined>(undefined);
  const { read, why } = usePageText(() => props.page, chosen);
  const versions = createMemo(() => ((read()?.page.versions as Array<{ number?: number }> | undefined) ?? []).map((v) => Number(v.number ?? 0)).filter((n) => n > 0));
  const viewed = () => read()?.version ?? 0;
  const latest = () => versions()[versions().length - 1] ?? viewed();
  const title = () => str(read()?.page.title) || t("asks.page.a");
  /** The project the page belongs to, whose wiki's pictures it draws. */
  const project = () => str(read()?.page.project) || undefined;
  /** What the page is written in: only Markdown is read as Markdown. */
  const kind = () => pageKindOf(read()?.page);
  const all = createMemo(() => shownOf(read()?.notes ?? []));
  const here = createMemo(() => all().filter((n) => n.version === viewed()));
  const [noting, setNoting] = createSignal(false);
  const [pending, setPending] = createSignal<{ anchor: Anchor | null; where: string } | null>(null);
  const [whyNot, setWhyNot] = createSignal("");
  /** A note the hub refused, its box opened again: the words it had. */
  const [again, setAgain] = createSignal<{ text: string; voice: boolean } | null>(null);
  // An update to the ask may bring a new version: read the page again.
  let seen: unknown = undefined;
  let first = true;
  createEffect(
    () => props.watch?.(),
    (v) => {
      if (!first && v !== seen) refreshPage(props.page);
      first = false;
      seen = v;
    },
  );
  /** Kept drawn out of sight: an ask made ready for its turn, or just left. */
  const parked = useParked();
  /** A new note begun: its box starts empty. */
  const begin = (p: { anchor: Anchor | null; where: string }) => {
    setAgain(null);
    setPending(p);
  };
  // A web page's view draws no bar of its own here: what it shows is picked in this header (its width, its theme), and
  // the header presses its Pick and its Full screen. How the view is drawn now is told back, so the header says it.
  const [viewWidth, setViewWidth] = createSignal<"desktop" | "mobile" | null>(null, { ownedWrite: true });
  const [viewTheme, setViewTheme] = createSignal<"light" | "dark" | null>(null, { ownedWrite: true });
  const [viewNow, setViewNow] = createSignal<HtmlViewStatus | null>(null, { ownedWrite: true });
  // The view's tools, held as a signal: its `busy` is read live where a note box may open (#48259 N2).
  const [viewApi, setViewApi] = createSignal<HtmlViewApi | null>(null, { ownedWrite: true });
  let fullButton: HTMLButtonElement | undefined;
  const viewHost: HtmlViewHost = {
    get width() {
      return viewWidth();
    },
    get theme() {
      return viewTheme();
    },
    onWidthChange: (w) => setViewWidth(w),
    onThemeChange: (t) => setViewTheme(t),
    onStatus: (s) => setViewNow(s),
    // The view drawn now hands its tools over, and takes back only its own (a version drawn afresh hands its first).
    onReady: (api, ended) => {
      if (api) setViewApi(() => api);
      else if (untrack(viewApi) === ended) setViewApi(null);
    },
    // Full screen left: the keyboard back on this header's own Full screen.
    onLeaveFull: () => fullButton?.focus({ preventScroll: true }),
    // The other thing a note may be on, offered while an element is being picked.
    onWholeNote: () => begin({ anchor: null, where: t("asks.page.whole") }),
  };
  /** The web page's view is drawn and open (never one closed for leaving its page): its tools stand in the header. */
  const viewTools = () => kind() === "html" && !!read() && !!viewNow() && !viewNow()!.gone;
  const picking = () => viewTools() && viewNow()!.picking;
  /**
   * A web page drawn here: its view is mounted with the page (it hands its tools over, `onReady`, once it is settled,
   * whatever it shows). Read from what this page draws, never the view's status told a step later (`viewTools`), so
   * the flush the page is first drawn already counts the view.
   */
  const viewDrawn = () => kind() === "html" && !!read();
  /**
   * The web page's view is busy with a note of its own: an element being picked, or its note's box open; or not yet
   * settled (its tools not handed over), when it may open one kept for it as it comes in. This page's box opens
   * nothing meanwhile, so the two boxes are never open at once (#48259 N2); the view, for its part, opens nothing
   * while this page's box is open (`busy`). Its busy is read live from the view, never its status told a step later.
   */
  const viewBusy = () => viewDrawn() && (!viewApi() || viewApi()!.busy());
  /**
   * The view takes a note kept for one of the page's elements: not one closed for good (it left its page, or never
   * started) nor one whose page it cannot draw, which never will (#49944). Read live from the view, never its status
   * told a step later (stale on a view drawn afresh); not yet settled (no tools handed over), it is counted as one that
   * will, as `viewBusy` counts it busy.
   */
  const viewTakes = () => {
    const api = viewApi();
    return !api || (api.ok() && !api.gone());
  };
  /**
   * The view has a note on one of the page's elements kept to open again: as both come free at once, the view's opens
   * first and this page's waits its turn (#48259 N2), never two boxes at once. A view that takes none holds nothing
   * back (#49944): this page's own kept note opens.
   */
  const viewHolds = () => {
    refusedPageRev();
    return viewDrawn() && viewTakes() && hasRefusedPageNote(props.page);
  };
  // Notes go on the newest version; an earlier one is read, never noted.
  const canNote = () => props.live && viewed() > 0 && viewed() === latest();
  /** Where a picture's notes go, opened from the page: an open ask's part, else this version of the page; read only, nowhere. */
  const pictureNotes = (): PictureNotesTo => {
    if (!canNote()) return null;
    const to = props.noteTo;
    if (to && typeof to === "object" && to.kind === "ask") return to;
    return { kind: "page", page: props.page, version: viewed() };
  };
  const toggle = () => {
    setNoting(!noting());
    setPending(null);
    setWhyNot("");
  };
  const pick = (el: Element, root: Element, quote?: string) =>
    begin({ anchor: elementAnchor(el, root, { name: title(), page: props.page, version: viewed() }, quote, false), where: pickedWhere(el, quote) });
  /**
   * The note is drawn on the page and in its list at once, and the box closes (`pageNotes.ts`); refused, the note is
   * taken off and the box opens again where it was, with its words, and says why. A box opened again meanwhile (another
   * note begun) is left as it is: why is said under it.
   */
  const add = (text: string, voice: boolean): boolean => {
    const p = pending();
    if (!p) return false;
    setWhyNot("");
    setAgain(null);
    const sent = addPageNote(props.page, viewed(), p.anchor, text, voice);
    setPending(null);
    void sent.then((refused) => {
      if (!refused) return;
      // Opened again at once only where a note can be added now: an earlier version on screen, or one just chosen and
      // not yet drawn (`chosen`), keeps it for later; so does an ask kept out of sight (`parked`), where no one would see it.
      if (alive && !parked() && !pending() && !viewBusy() && canNote() && chosen() === undefined) {
        setWhyNot(refused);
        setAgain({ text, voice });
        setNoting(true);
        setPending(p);
        return;
      }
      // Gone from the screen, or another note begun: the words are kept for the page's box, and a toast says so.
      keepRefused(props.page, { anchor: p.anchor, where: p.where, text, voice, why: refused, ask: props.ask });
      if (alive) setWhyNot(refused);
      const ask = props.ask;
      toast({
        text: t("asks.page.notAdded"),
        subtitle: `“${short(text, 60)}” ${refused}`,
        tone: "fault",
        actions: ask ? [{ label: t("asks.w.view"), run: () => openAsk(ask, { under: null }) }] : undefined,
      });
    });
    return true;
  };
  let alive = true;
  onCleanup(() => (alive = false));
  // A note of this page refused once its box had gone: opened again here with its words and why, where a note can be
  // added now (the newest version, the ask open) and no other note's box is open, nor the web page's view's own (an
  // element being picked, its box open, or a note of its own kept to open first: #48259 N2). An earlier version on
  // screen leaves it kept, never opened on words it was not written for, and so does one just chosen (`chosen`), set at
  // once where the page's words (`read`, so `canNote`) change only once it is read; the next one kept opens once this
  // one's box is done. As the page comes free here (drawn, its box done, the newest version back) the first kept for it
  // opens, whichever ask it was written for; while it stays free, one kept since (`refusedRev`) opens only if it was
  // written for this ask, so a view of the same page for another ask never takes it, nor the focus. It stays free only
  // on the same page and ask (`viz/HtmlView.tsx` keeps its own the same way): an ask switched in place comes free anew. Out
  // of sight (`parked`: an ask drawn ahead of its turn, or just left) it takes none, as if not drawn: shown, it comes free.
  let was: { page: string; ask: string | undefined; rev: number } | null = null;
  createEffect(
    // Solid 2 effects never compare: the apply runs each time this does (read again, a box closed, a note kept), so it
    // tells what changed by what it last saw (`was`), never by this value being equal or not.
    () => {
      const rev = refusedRev();
      return !parked() && canNote() && chosen() === undefined && !pending() && !viewBusy() && !viewHolds() ? { page: props.page, ask: props.ask, rev } : null;
    },
    (free) => {
      const before = was;
      was = free;
      if (!free) return;
      const stayed = before !== null && before.page === free.page && before.ask === free.ask;
      if (stayed && before.rev === free.rev) return;
      const r = untrack(() => takeRefused(free.page, stayed ? { ask: free.ask } : undefined));
      if (!r) return;
      setAgain({ text: r.text, voice: r.voice });
      setWhyNot(r.why);
      setNoting(true);
      setPending({ anchor: r.anchor, where: r.where });
    },
  );
  const dismiss = async (n: Shown) => {
    setWhyNot("");
    const refused = await dismissPageNote(props.page, n.id);
    if (refused) setWhyNot(refused);
  };
  const full = () => {
    const r = read();
    if (!r) return;
    setNoting(false);
    setPending(null);
    openReview(
      { kind: "page", name: title(), page: props.page, version: r.version, content: r.content, project: project(), pageKind: str(r.page.kind) || undefined },
      canNote() ? { kind: "page", page: props.page, version: r.version } : null,
    );
  };
  const vid = () => `${props.id}-v`;
  return (
    <section class={{ pgr: true, full: !!props.full }} aria-labelledby={`${props.id}-t`}>
      <div class="pgr-h">
        <h4 class="pgr-t one" id={`${props.id}-t`}>
          <Ic i="i-doc" class="ic s" />
          <span>{title()}</span>
        </h4>
        <Show when={viewed() > 0}>
          <span class="pgr-b num" title={t("asks.page.version", { n: String(viewed()) })}>
            v{viewed()}
          </span>
        </Show>
        <span class={{ "pgr-a": true, "is-view": viewTools() }}>
          <Show when={viewTools()}>
            {/* A web page: how it is seen (a desktop's width or a phone's, Light or Dark), the same tracks its full screen has. */}
            <span class="pgr-v" role="group" aria-label={t("asks.w.view")}>
              <HtmlViewTracks narrow={viewNow()!.narrow} dark={viewNow()!.dark} onWidth={setViewWidth} onTheme={setViewTheme} />
            </span>
          </Show>
          <Show when={canNote() && kind() === "text" && !pending()}>
            {/* Plain text has nothing to pick: its one note is on the whole deliverable. */}
            <button type="button" class="btn ton" onClick={() => begin({ anchor: null, where: t("asks.page.whole") })}>
              <Ic i="i-note" class="ic s" />
              {t("asks.page.noteWhole")}
            </button>
          </Show>
          <Show when={canNote() && viewTools()}>
            {/* A web page's Note: pressed, the next element pressed in the page is picked; the page says so over its top,
                where the whole deliverable is offered instead and the pick is left. It keeps its word, so nothing
                beside it moves. */}
            <button type="button" class={{ btn: true, ton: true, "pgr-note": true, "is-on": picking() }} aria-pressed={picking() ? "true" : "false"} disabled={!!pending()} onClick={() => viewApi()?.pick(!picking())}>
              <Ic i="i-pick" class="ic s" />
              {t("asks.page.note")}
            </button>
          </Show>
          <Show when={canNote() && kind() === "markdown"}>
            {/* A secondary control in both states: the primary is the ask's own answer (Approve), never this. */}
            <button type="button" class={{ btn: true, ton: true, "is-on": noting() }} aria-pressed={noting() ? "true" : "false"} onClick={toggle}>
              <Ic i="i-note" class="ic s" />
              {noting() ? t("asks.page.finish") : t("asks.page.addNotes")}
            </button>
          </Show>
          <Show when={read() && kind() !== "html"}>
            <button type="button" class="btn ghost" onClick={full}>
              <Ic i="i-full" class="ic s" />
              {t("asks.expand")}
            </button>
          </Show>
          <Show when={viewTools()}>
            {/* Where Expand stands on every other page: a web page's own Full screen. */}
            <button type="button" class="btn ghost pgr-full" aria-label={t("asks.page.full")} title={t("asks.page.full")} ref={(el: HTMLButtonElement) => (fullButton = el)} onClick={() => viewApi()?.enterFull()}>
              <Ic i="i-full" class="ic s" />
              <span class="pgr-full-w">{t("asks.page.full")}</span>
            </button>
          </Show>
        </span>
      </div>
      <Show when={versions().length > 1}>
        <div class="pgr-vs" role="group" aria-label={t("asks.page.versionName")} id={vid()}>
          <For each={versions()}>
            {(n) => (
              <button
                type="button"
                class={{ on: n === viewed() }}
                aria-pressed={n === viewed() ? "true" : "false"}
                onClick={() => {
                  setPending(null);
                  setNoting(false);
                  setChosen(n === latest() ? undefined : n);
                }}
              >
                {t("asks.page.versionName")}{" "}{n}
              </button>
            )}
          </For>
        </div>
      </Show>
      <Show when={read()} fallback={<p class="q" role="status">{pageWhy(why()) || t("asks.page.reading")}</p>}>
        {(r) => (
          <Switch
            fallback={
              <div class={{ "pgr-c": true, on: noting() }} tabindex={props.full ? undefined : "0"} role={props.full ? undefined : "region"} aria-label={props.full ? undefined : title()}>
                <PickPage content={r().content} id={`${props.id}-w`} on={noting() && !pending()} onPick={pick} marks={here()} project={project()} noteTo={pictureNotes()} />
              </div>
            }
          >
            <Match when={kind() === "html"}>
              {/* Its own frame, the page alone: its tools are this header's (`viewHost`), a note on one of its elements kept on the page at once. */}
              <div class="pgr-c is-html">
                <HtmlView
                  spec={{ id: pageViewId(props.page, r().version), title: title(), html: r().content, height: props.full ? 520 : 360 }}
                  thread={str(r().page.thread) || props.ask || props.page}
                  to={canNote() ? { kind: "page", page: props.page, version: r().version, ...(props.ask ? { ask: props.ask } : {}) } : null}
                  tools
                  fit
                  inlineTitle={false}
                  hideInlineBar
                  width={viewHost.width}
                  onWidthChange={viewHost.onWidthChange}
                  theme={viewHost.theme}
                  onThemeChange={viewHost.onThemeChange}
                  onStatus={viewHost.onStatus}
                  onReady={viewHost.onReady}
                  onLeaveFull={viewHost.onLeaveFull}
                  onWholeNote={canNote() ? viewHost.onWholeNote : undefined}
                  busy={!!pending()}
                />
              </div>
            </Match>
            <Match when={kind() === "text"}>
              <div class="pgr-c is-text" tabindex={props.full ? undefined : "0"} role={props.full ? undefined : "region"} aria-label={props.full ? undefined : title()}>
                <pre class="pgr-txt">{r().content}</pre>
              </div>
            </Match>
          </Switch>
        )}
      </Show>
      <Show when={noting() && !pending() && kind() === "markdown"}>
        <div class="pgr-sk">
          <button type="button" class="btn ghost" onClick={() => begin({ anchor: null, where: t("asks.page.whole") })}>
            {t("asks.page.noteWhole")}
          </button>
        </div>
      </Show>
      <Show when={pending()} keyed>
        {(p) => (
          <CommentBox
            class="pgr-cb"
            noun="Note"
            where={p.where}
            initialText={again()?.text}
            initialSpoken={again()?.voice}
            onAdd={add}
            onCancel={() => {
              setAgain(null);
              setPending(null);
            }}
          />
        )}
      </Show>
      <Show when={whyNot()}>
        <p class="ask-err" role="alert">
          <Ic i="i-fault" class="ic s" />
          <span>{whyNot()}</span>
        </p>
      </Show>
      <Show when={all().length > 0}>
        <ol class="pgn" aria-label={t("asks.page.notes")}>
          <For each={all()}>
            {(n) => (
              <li class={{ done: n.state !== "open" }}>
                <span class="rvln num" aria-hidden="true">
                  {n.n}
                </span>
                <div class="pgn-b">
                  <p class="pgn-w">
                    <span class="sr">{t("asks.page.note")}{" "}{n.n}, </span>
                    <span>{placeWords(n)}</span>
                    <span class="q num">v{n.version}</span>
                  </p>
                  <Show when={n.text}>
                    <p class="pgn-x">{n.text}</p>
                  </Show>
                  <Show when={standing(n)}>
                    <p class="pgn-h">
                      <span class={{ "pgn-s": true, fix: n.state === "addressed" }}>{standing(n)}</span>
                      <Show when={n.how}>
                        <span class="q">{n.how}</span>
                      </Show>
                    </p>
                  </Show>
                </div>
                <Show when={n.state === "open" && props.live && !isPendingNote(n.id)}>
                  <button type="button" class="ib" aria-label={t("asks.page.dismissNote", { n: n.n })} title={t("asks.w.dismiss")} onClick={() => void dismiss(n)}>
                    <Ic i="i-x" class="ic s" />
                  </button>
                </Show>
              </li>
            )}
          </For>
        </ol>
      </Show>
    </section>
  );
}
