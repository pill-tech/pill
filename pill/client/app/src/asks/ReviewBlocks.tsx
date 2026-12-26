// What an ask shows to be reviewed (Asks v2, slice 3): on the ask, on a part, on an option of a choice. Each kind drawn
// with the app's own pieces: a picture, a clip, a recording or a PDF (read from where it is, never the web); a gallery
// opened full size one after another; a small page with its width and theme to try; a diff, unified or split; things
// compared side by side or in tabs; a quote; a chart; a table; facts; a link; a page with its notes. Every note made on
// them goes with the answer to the part they are on (`askNotes.ts`), whatever thread asked.

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, onSettled, type Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@ui-sdk/solid/tabs";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { Ic, str } from "../ui";
import { Words } from "../md/Words";
import { Code, Diff } from "../md/Code";
import { firstChanged, lineAt, linesOn, parsePatch, sidesOf } from "../md/patch";
import type { Side } from "../md/patch";
import { Chart } from "../viz/Chart";
import { Table } from "../viz/Table";
import { HtmlView } from "../viz/HtmlView";
import { CommentBox } from "../attach/CommentBox";
import { clock } from "../attach/format";
import type { Sink } from "../review/Review";
import { noteSinkOf, readKept, readText } from "../files/threadFile";
import { blobOfDataUrl, openDeliverableOverlay, type OverlayNav } from "../deliverables/overlayStore";
import type { DeliverableTarget } from "../deliverables/DeliverableView";
import { PageReview } from "./PageReview";
import { bundleLead } from "./proposalFacts";
import { createNativeVideo } from "../media/nativeVideo";
import { addAskNote } from "./askNotes";
import { ATT_SRC, NOT_SHOWN, mediaFallback, mediaKindOf, mediaLabel, mediaSubject, mediaTarget, mimeOf, saidOrTold, useAskMedia } from "./askMedia";
import type { MediaKind } from "./askMedia";
import { Code as KitCode } from "../kit/Code";
import { Facts } from "../kit/Row";
import type { Fact } from "../kit/Row";
import { useRows } from "../sync";
import { useModel } from "../model";
import { midSentence, programsWhere, runsOnWords } from "./rowAnswer";
import type { Places } from "./rowAnswer";
import { programName, programTitle } from "./sweepApprove";
import { LinkCard, safeWeb } from "./LinkCard";
import type { Program } from "./sweepApprove";
import { sameContent } from "./sameContent";

export { programTitle };

/** Where the blocks are and where their notes go. */
type At = {
  ask: string;
  /** The part notes on them go with: none once the ask is answered, when they are only read. */
  part: string | null;
  /** The thread that asked: its folder is where their files are read, and its view state is kept under it. */
  thread: string | null;
  /** Unique on the screen: what they are drawn in is named from it. */
  id: string;
  /** The ask is open: its pages take notes. */
  live: boolean;
  /** Read again when this changes (the ask's revision): a page it shows may have a new version. */
  watch?: () => unknown;
};

const sinkOf = (at: At): Sink | null => (at.live && at.part ? { kind: "ask", ask: at.ask, part: at.part } : null);

const asRows = (v: unknown): Row[] => (Array.isArray(v) ? (v.filter((b) => b && typeof b === "object") as Row[]) : []);

/** The blocks an ask, a part or an option shows, in order. */
export function ReviewBlocks(props: { blocks: unknown; ask: string; part: string | null; thread: string | null; id: string; live: boolean; watch?: () => unknown }): JSX.Element {
  const blocks = createMemo(() => asRows(props.blocks), { equals: sameContent });
  return (
    <Show when={blocks().length > 0}>
      <div class="rbks">
        <For each={blocks()}>
          {(b, i) => <Block block={b} at={{ ask: props.ask, part: props.part, thread: props.thread, id: `${props.id}-${i()}`, live: props.live, watch: props.watch }} />}
        </For>
      </div>
    </Show>
  );
}

/** What blocks show, in a few words, for a card that does not draw them: "Picture, diff, page". */
export function blocksSummary(blocks: unknown): string {
  const names: Record<string, string> = { media: "Media", gallery: "Gallery", html_view: "View", diff: "Diff", compare: "Comparison", quote: "Quote", chart: "Chart", table: "Table", meta: "Facts", link: "Link", page: "Deliverable", code: "Code" };
  const seen: string[] = [];
  for (const b of asRows(blocks)) {
    let name = names[str(b.kind)];
    if (str(b.kind) === "media") {
      const k = mediaKindOf(b);
      name = k === "video" ? "Clip" : k === "audio" ? "Recording" : k === "pdf" ? "PDF" : "Picture";
    }
    if (name && !seen.includes(name)) seen.push(name);
  }
  return seen.join(", ");
}

function Titled(props: { title?: unknown; caption?: unknown; class?: string; children: JSX.Element; label?: string }): JSX.Element {
  return (
    <figure class={`rbk ${props.class ?? ""}`} role="group" aria-label={str(props.title) || props.label}>
      <Show when={str(props.title)}>
        <figcaption class="rbk-t">{str(props.title)}</figcaption>
      </Show>
      {props.children}
      <Show when={str(props.caption)}>
        <p class="rbk-c q">{str(props.caption)}</p>
      </Show>
    </figure>
  );
}

function Block(props: { block: Row; at: At }): JSX.Element {
  const b = () => props.block;
  const k = () => str(b().kind);
  return (
    <Switch fallback={null}>
      <Match when={k() === "media"}>
        <Titled title={b().title} caption={b().caption} class="rbk-media" label="Media">
          <Media media={b()} at={props.at} />
        </Titled>
      </Match>
      <Match when={k() === "gallery"}>
        <Titled title={b().title} caption={b().caption} class="rbk-gallery" label="Gallery">
          <Gallery items={asRows(b().items)} at={props.at} />
        </Titled>
      </Match>
      <Match when={k() === "html_view"}>
        <HtmlBlock block={b()} at={props.at} />
      </Match>
      <Match when={k() === "diff"}>
        <DiffBlock block={b()} at={props.at} />
      </Match>
      <Match when={k() === "compare"}>
        <Compare block={b()} at={props.at} />
      </Match>
      <Match when={k() === "quote"}>
        <Quote block={b()} id={props.at.id} />
      </Match>
      <Match when={k() === "chart"}>
        <Titled title={b().title} caption={b().caption} class="rbk-chart" label="Chart">
          <Chart spec={b().spec} raw="This chart can't be drawn." />
        </Titled>
      </Match>
      <Match when={k() === "table"}>
        <Titled title={b().title} caption={b().caption} class="rbk-table" label="Table">
          <Table spec={b().spec} raw="This table can't be drawn." />
        </Titled>
      </Match>
      {/* Which change a bundled part is, and why: its lead, never a list of "What" and "Why" under a title of its own. */}
      <Match when={bundleLead(b())}>
        {(l) => (
          <div class="rbk rbk-lead">
            <p class="rbk-t">{l().what}</p>
            <Show when={l().why}>
              <p class="rbk-c">{l().why}</p>
            </Show>
          </div>
        )}
      </Match>
      <Match when={k() === "meta"}>
        <Titled title={b().title} class="rbk-meta" label="Facts">
          <dl class="kv rbk-kv">
            <For each={asRows(b().items)}>
              {(m) => (
                <div>
                  <dt>{str(m.label)}</dt>
                  <dd>
                    <span>{str(m.value)}</span>
                    <Show when={str(m.note)}>
                      <span class="q rbk-n">{str(m.note)}</span>
                    </Show>
                  </dd>
                </div>
              )}
            </For>
          </dl>
        </Titled>
      </Match>
      <Match when={k() === "link"}>
        <LinkCard block={b()} />
      </Match>
      {/* A program a routine runs (its watcher, check or script, as the hub writes them for a script approval): read
          word for word, numbered, never wrapped, with Copy and "Show all N lines", never as a prose quote (N4). */}
      <Match when={k() === "code" && str(b().text) && programTitle(str(b().title))}>
        {(name) => (
          <div class="rbk rbk-prog">
            <KitCode code={str(b().text)} title={str(b().title)} sub={codeCaption(str(b().text), str(b().title))} numbered copyLabel={`Copy the ${name()}`} label={`${cap1(name())}, read-only`} />
          </div>
        )}
      </Match>
      <Match when={k() === "code" && str(b().text)}>
        <Titled title={b().title} caption={b().caption} class="rbk-code" label="Code">
          <Code name={str(b().path) || "code.txt"} text={str(b().text)} label={str(b().title) || "Code"} overflow="scroll" />
        </Titled>
      </Match>
      <Match when={k() === "page" && str(b().page)}>
        <div class="rbk rbk-page">
          <Show when={str(b().note)}>
            <p class="q rbk-c">{str(b().note)}</p>
          </Show>
          <PageReview page={str(b().page)} id={`${props.at.id}-pg`} live={props.at.live} full watch={props.at.watch} ask={props.at.ask} noteTo={sinkOf(props.at)} />
        </div>
      </Match>
    </Switch>
  );
}

function Quote(props: { block: Row; id: string }): JSX.Element {
  const url = () => safeWeb(props.block.url);
  const who = () => [str(props.block.author), str(props.block.source), str(props.block.at)].filter(Boolean);
  return (
    <figure class="rbk rbk-quote" role="group" aria-label={str(props.block.title) || "Quote"}>
      <Show when={str(props.block.title)}>
        <figcaption class="rbk-t">{str(props.block.title)}</figcaption>
      </Show>
      <blockquote class="qt">
        <Words text={str(props.block.text)} id={`${props.id}-q`} class="akm" />
      </blockquote>
      <Show when={who().length || url()}>
        <p class="rbk-by q">
          <For each={who()}>{(w) => <span>{w}</span>}</For>
          <Show when={url()}>
            {(u) => (
              <a class="lk" href={u()} target="_blank" rel="noreferrer">
                Open
              </a>
            )}
          </Show>
        </p>
      </Show>
      <Show when={str(props.block.caption)}>
        <p class="rbk-c q">{str(props.block.caption)}</p>
      </Show>
    </figure>
  );
}

/** A picture, a clip, a recording or a PDF: opened full size, where notes are drawn on it and go with the answer. */
function Media(props: { media: Row; at: At; thumb?: boolean; onUrl?: (u: Accessor<string | null>, kind: Accessor<MediaKind | null>, mime: Accessor<string | null>) => void; onOpen?: () => void }): JSX.Element {
  // What the block says it is; a kept file it says nothing of (`pill-att://` alone) is told once read (`resolvedKind`).
  const staticKind = () => mediaKindOf(props.media);
  // Called by its title, caption or file's name; its notes anchored to what it is (`mediaSubject`): a kept file by its
  // own address, so two untitled ones never share their pins.
  const name = () => mediaLabel(props.media, kind());
  const subject = () => mediaSubject(props.media, mediaFallback(kind()));
  // Near the screen (or no way to tell): read first. Further away: read after those, within the same few reads at once.
  let isNear = typeof IntersectionObserver === "undefined";
  const [near, setNear] = createSignal(isNear, { ownedWrite: true });
  let seen: IntersectionObserver | undefined;
  const watch = (el: HTMLElement) => {
    if (isNear) return;
    seen?.disconnect();
    seen = new IntersectionObserver(
      (entries) => {
        if (!entries.some((e) => e.isIntersecting)) return;
        isNear = true;
        setNear(true);
        seen?.disconnect();
      },
      { rootMargin: "300px" },
    );
    seen.observe(el);
  };
  onCleanup(() => seen?.disconnect());
  // A PDF is never read here: it opens at once in the overlay, read there a part at a time (a 2,000-page report
  // is never downloaded whole before it can be opened). Read as the block says (`staticKind`), never as told once read:
  // what it is told to be never reads it again.
  const {
    url,
    kind: resolvedKind,
    mime: resolvedMime,
    why,
    retry,
  } = useAskMedia(
    () => props.at.thread,
    () => (staticKind() === "pdf" ? null : str(props.media.src)),
    staticKind,
    () => undefined,
    () => str(props.media.mime).trim() || null,
    () => (near() ? "high" : "low"),
  );
  const kind = () => staticKind() ?? resolvedKind();
  const mime = () => saidOrTold(props.media, resolvedMime());
  props.onUrl?.(url, kind, mime);
  // Shown: no longer read, so nothing near the screen is watched for.
  createEffect(
    () => url(),
    (u) => {
      if (u) seen?.disconnect();
    },
  );
  // The one line that says how the read goes, Loading or why not: kept while it changes, so it is said aloud, and
  // focus stays on it once Try again (inside it) is pressed and goes.
  let statusEl: HTMLParagraphElement | undefined;
  const open = () => {
    if (props.onOpen) return props.onOpen();
    openMedia(props.media, url(), props.at, undefined, kind(), mime());
  };
  // A recording is noted at the moment it is at, here: Review draws on pictures, frames and pages.
  let audio: HTMLAudioElement | undefined;
  const [at, setAt] = createSignal<number | null>(null);
  const pdf = () => (
    <button type="button" class="rbk-pdf" onClick={open} disabled={!targetOf(props.media, null, props.at.thread, kind(), mime())}>
      <Ic i="i-doc" class="ic" />
      <span class="one">{name()}</span>
      <span class="q">PDF</span>
    </button>
  );
  return (
    <Show when={kind() !== "pdf"} fallback={pdf()}>
    <Show
      when={url()}
      fallback={
        <p
          class="q rbk-w"
          role="status"
          tabindex="-1"
          ref={(el) => {
            statusEl = el;
            watch(el);
          }}
        >
          {why() || "Loading"}
          <Show when={why() && why() !== NOT_SHOWN}>
            {" "}
            <button
              type="button"
              class="lk"
              onClick={() => {
                statusEl?.focus();
                retry();
              }}
            >
              Try again
            </button>
          </Show>
        </p>
      }
    >
      {(u) => (
        <Switch>
          <Match when={kind() === "image"}>
            <button type="button" class={{ "rbk-img": true, thumb: !!props.thumb }} onClick={open} aria-label={`Open ${name()}`}>
              <img src={u()} alt={str(props.media.alt) || name()} draggable="false" />
            </button>
          </Match>
          <Match when={kind() === "video"}>
            <Show
              when={!props.thumb}
              fallback={
                <button type="button" class="rbk-img thumb vid" onClick={open} aria-label={`Open ${name()}`}>
                  {createNativeVideo({ src: u, muted: true, preload: "metadata" })}
                  <Ic i="i-play" class="ic" />
                </button>
              }
            >
              {createNativeVideo({ class: "rbk-v", src: u, controls: true, playsInline: true, preload: "metadata" })}
              <p class="rbk-a">
                <button type="button" class="lk" onClick={open}>
                  <Ic i="i-full" class="ic s" />
                  {sinkOf(props.at) ? "Add notes" : "Expand"}
                </button>
              </p>
            </Show>
          </Match>
          <Match when={kind() === "audio"}>
            <audio class="rbk-au" ref={(el) => (audio = el)} src={u()} controls preload="metadata" aria-label={name()} />
            <Show when={sinkOf(props.at)}>
              {(to) => (
                <>
                  <Show when={at() === null}>
                    <p class="rbk-a">
                      <button type="button" class="lk" onClick={() => (audio?.pause(), setAt(Math.round((audio?.currentTime ?? 0) * 1000)))}>
                        <Ic i="i-note" class="ic s" />
                        Note here
                      </button>
                    </p>
                  </Show>
                  <Show when={at() !== null}>
                    <CommentBox
                      thread={props.at.thread ?? undefined}
                      scoped
                      noun="Note"
                      where={`${name()} at ${clock(at() ?? 0)}`}
                      onCancel={() => setAt(null)}
                      onAdd={(text, voice) => {
                        const t = to();
                        if (t.kind === "ask") addAskNote(t.ask, t.part, { on: "media", name: subject(), at_ms: at() ?? 0 }, text, voice, name());
                        setAt(null);
                      }}
                    />
                  </Show>
                </>
              )}
            </Show>
          </Match>
          <Match when={kind() === null}>
            <p class="q rbk-w">This file can't be shown here.</p>
          </Match>
        </Switch>
      )}
    </Show>
    </Show>
  );
}

/** What the overlay opens for a piece of media (`mediaTarget`), a `data:` address made a file as the overlay makes it. */
function targetOf(m: Row, url: string | null, thread: string | null, told: MediaKind | null = null, toldMime: string | null = null): DeliverableTarget | null {
  return mediaTarget(m, url, thread, blobOfDataUrl, told, toldMime);
}

/** Opens a piece of media in the overlay over the ask, its notes going with the answer to the part it is on. */
function openMedia(m: Row, url: string | null, at: At, nav?: OverlayNav, told: MediaKind | null = null, toldMime: string | null = null): void {
  const target = targetOf(m, url, at.thread, told, toldMime);
  if (!target) return;
  const k = mediaKindOf(m) ?? told;
  const fallback = mediaFallback(k);
  const name = mediaLabel(m, k);
  const src = str(m.src).trim();
  // Called by its name on screen, never its hash; a file whose name has no ending that says, by the type it was given.
  const mime = target.kind === "node" && !/\.[a-z0-9]{1,8}$/i.test(src) ? mimeOf(src, k, saidOrTold(m, toldMime)) : null;
  // Its notes anchored to what it is (a kept file by its own address), called by its name.
  const sink = noteSinkOf(sinkOf(at), mediaSubject(m, fallback), name);
  openDeliverableOverlay({
    target,
    noteSink: sink,
    context: "ask",
    backLabel: "Back to the ask",
    title: name,
    ...(mime && mime !== "application/octet-stream" ? { mime } : {}),
    ...(nav ? { nav } : {}),
  });
}

/** Pictures and clips together: each opened full size, one after another. */
function Gallery(props: { items: Row[]; at: At }): JSX.Element {
  // Each item's address and what it was told to be once read, so stepping through opens each as it is.
  const read: Array<{ url: Accessor<string | null>; kind: Accessor<MediaKind | null>; mime: Accessor<string | null> }> = [];
  const open = (i: number) => {
    const r = read[i];
    openMedia(props.items[i]!, r?.url() ?? null, props.at, { at: i, of: props.items.length, go: open }, r?.kind() ?? null, r?.mime() ?? null);
  };
  return (
    <ul class="rbk-grid" aria-label="Gallery">
      <For each={props.items}>
        {(m, i) => (
          <li>
            <Media media={m} at={{ ...props.at, id: `${props.at.id}-${i()}` }} thumb onUrl={(url, kind, mime) => (read[i()] = { url, kind, mime })} onOpen={() => open(i())} />
            <Show when={str(m.title) || str(m.caption)}>
              <span class="q one rbk-gc">{str(m.title) || str(m.caption)}</span>
            </Show>
          </li>
        )}
      </For>
    </ul>
  );
}

/** The most a small page the hub keeps is read for: as much as one read from a thread's folder. */
const PAGE_MOST = 1 << 20;

/** A small page the hub keeps, as text: null when it is larger than a page is read for, or not UTF-8. */
async function readKeptPage(thread: string | null, id: string): Promise<{ text: string | null }> {
  const got = await readKept(thread, id, { more: (head) => head.size === null || head.size <= PAGE_MOST });
  if (!got.complete || got.blob.size > PAGE_MOST) return { text: null };
  try {
    return { text: new TextDecoder("utf-8", { fatal: true }).decode(await got.blob.arrayBuffer()) };
  } catch {
    return { text: null };
  }
}

/** A small page, inline or a file in the asking thread's folder: its elements noted with the answer. */
function HtmlBlock(props: { block: Row; at: At }): JSX.Element {
  const [loaded, setLoaded] = createSignal<string | null>(null);
  const [why, setWhy] = createSignal("");
  const path = () => str(props.block.path).trim();
  onSettled(() => {
    const p = path();
    if (!p || str(props.block.html).trim()) return;
    // Kept by the hub with the ask (its thread's file, read as it was raised): read as the file it is, text alone.
    const kept = ATT_SRC.exec(p);
    if (!kept && !props.at.thread) return void setWhy("Not available.");
    const read = kept ? readKeptPage(props.at.thread, kept[1]!) : readText(props.at.thread, p);
    read.then((r) => (r.text === null ? setWhy("This view can't be shown here.") : setLoaded(r.text))).catch(() => setWhy("Not available."));
  });
  const html = () => str(props.block.html) || loaded() || "";
  const id = () => {
    const own = str(props.block.id).replace(/[^A-Za-z0-9_.-]/g, "").slice(0, 80);
    return own || props.at.id.replace(/[^A-Za-z0-9_.-]/g, "").slice(0, 80);
  };
  const height = () => (typeof props.block.height === "number" ? props.block.height : 360);
  return (
    <div class="rbk rbk-html">
      <Show when={html()} fallback={<p class="q rbk-w" role="status">{why() || "Loading"}</p>}>
        <HtmlView spec={{ id: id(), ...(str(props.block.title) ? { title: str(props.block.title) } : {}), html: html(), height: height() }} thread={props.at.thread ?? props.at.ask} to={sinkOf(props.at)} tools fit={!!path()} />
      </Show>
      <Show when={str(props.block.caption)}>
        <p class="rbk-c q">{str(props.block.caption)}</p>
      </Show>
    </div>
  );
}

/** A change, unified or split, and a note on any of its lines (by the file's own number) that goes with the answer. */
function DiffBlock(props: { block: Row; at: At }): JSX.Element {
  const patch = () => str(props.block.patch).trim();
  const hunks = createMemo(() => (patch() ? parsePatch(str(props.block.patch)) : null));
  const sides = createMemo(() => {
    const h = hunks();
    return h ? sidesOf(h) : { before: str(props.block.before), after: str(props.block.after) };
  });
  const path = () => str(props.block.path) || str(props.block.title) || "change";
  const [style, setStyle] = createSignal<"unified" | "split">("unified");
  const [noting, setNoting] = createSignal(false);
  const [line, setLine] = createSignal(1);
  const [side, setSide] = createSignal<Side>("new");
  // A line's words on a side, by the file's number: a patch's from its hunks, a before and after's whole.
  const textAt = (on: Side, n: number): string | null => {
    const h = hunks();
    if (h) return lineAt(h, on, n);
    const all = (on === "new" ? sides().after : sides().before).split("\n");
    return n >= 1 && n <= all.length ? all[n - 1]! : null;
  };
  const shown = (on: Side): number[] => {
    const h = hunks();
    if (h) return linesOn(h, on);
    return Array.from({ length: (on === "new" ? sides().after : sides().before).split("\n").length }, (_, i) => i + 1);
  };
  // Where a note is put at first: the first line changed on that side.
  const firstOn = (on: Side): number => {
    const h = hunks();
    if (h) return firstChanged(h, on) ?? 1;
    const a = sides().before.split("\n");
    const b = sides().after.split("\n");
    const at = (on === "new" ? b : a).findIndex((l, i) => l !== (on === "new" ? a : b)[i]);
    return at < 0 ? 1 : at + 1;
  };
  const here = () => textAt(side(), line());
  const quoteOf = () => (here() ?? "").trim();
  const range = () => {
    const all = shown(side());
    return { least: all[0] ?? 1, most: all[all.length - 1] ?? 1 };
  };
  const startNote = () => {
    setLine(firstOn(side()));
    setNoting(true);
  };
  return (
    <figure class="rbk rbk-diff" role="group" aria-label={str(props.block.title) || path()}>
      <div class="rbk-h">
        <figcaption class="rbk-t one">{str(props.block.title) || path()}</figcaption>
        <SegmentedControl class="aseg" aria-label="Diff layout" value={style()} onValueChange={(v: string | null) => v && setStyle(v as "unified" | "split")}>
          <SegmentedControlItem value="unified">Unified</SegmentedControlItem>
          <SegmentedControlItem value="split">Split</SegmentedControlItem>
        </SegmentedControl>
      </div>
      <Diff name={path()} before={sides().before} after={sides().after} patch={patch() ? str(props.block.patch) : undefined} diffStyle={style()} label={str(props.block.title) || path()} />
      <Show when={str(props.block.caption)}>
        <p class="rbk-c q">{str(props.block.caption)}</p>
      </Show>
      <Show when={sinkOf(props.at)}>
        {(to) => (
          <Show
            when={noting()}
            fallback={
              <p class="rbk-a">
                <button type="button" class="lk" onClick={startNote}>
                  <Ic i="i-note" class="ic s" />
                  Note on a line
                </button>
              </p>
            }
          >
            <div class="rbk-line">
              <label class="fld">
                <span>Line</span>
                <input
                  type="number"
                  inputmode="numeric"
                  min={String(range().least)}
                  max={String(range().most)}
                  value={String(line())}
                  aria-invalid={here() === null ? "true" : undefined}
                  onInput={(e) => setLine(Math.max(1, Math.floor(Number(e.currentTarget.value) || 1)))}
                />
              </label>
              <SegmentedControl class="aseg" aria-label="Side" value={side()} onValueChange={(v: string | null) => v && (setSide(v as Side), here() === null && setLine(firstOn(v as Side)))}>
                <SegmentedControlItem value="new">After</SegmentedControlItem>
                <SegmentedControlItem value="old">Before</SegmentedControlItem>
              </SegmentedControl>
              <Show when={here() === null}>
                <p class="q rbk-w" role="status">
                  Line {line()} isn't in this change
                </p>
              </Show>
            </div>
            <CommentBox
              thread={props.at.thread ?? undefined}
              scoped
              noun="Note"
              where={`${path()}:${line()}${quoteOf() ? `, “${Array.from(quoteOf()).slice(0, 40).join("")}”` : ""}`}
              onCancel={() => setNoting(false)}
              onAdd={(text, voice) => {
                const t = to();
                if (t.kind !== "ask" || here() === null) return false;
                const q = quoteOf();
                addAskNote(t.ask, t.part, { on: "diff", path: path(), line: line(), side: side(), ...(q ? { quote: q } : {}) }, text, voice);
                setNoting(false);
              }}
            />
          </Show>
        )}
      </Show>
    </figure>
  );
}

/** Whether the window is narrow: things compared then show one at a time. */
function useNarrow(): Accessor<boolean> {
  const q = typeof window !== "undefined" ? window.matchMedia("(max-width: 700px)") : null;
  const [narrow, setNarrow] = createSignal(!!q?.matches);
  onSettled(() => {
    if (!q) return;
    const on = () => setNarrow(q.matches);
    q.addEventListener("change", on);
    return () => q.removeEventListener("change", on);
  });
  return narrow;
}

/** The least a column holding a view (`html_view`) may be, side by side: narrower, its page is a thumbnail. */
const VIEW_COL_MIN = 400;
/** The gap between things side by side (`.rbk-cmp`, asks-blocks.css). */
const CMP_GAP = 12;

/**
 * Whether `n` things side by side in a room `width` wide leave each holding a view too little to read
 * (`VIEW_COL_MIN`). An unmeasured room (0) is never cramped.
 */
function viewsCramped(width: number, n: number): boolean {
  if (!width || n < 2) return false;
  return (width - CMP_GAP * (n - 1)) / n < VIEW_COL_MIN;
}

/**
 * Two to four things, side by side or one at a time: a narrow window shows them one at a time unless asked, and so
 * does a room too narrow for the views among them to be read side by side (a reading pane beside the list, an iPad's).
 */
function Compare(props: { block: Row; at: At }): JSX.Element {
  const items = createMemo(() => asRows(props.block.items));
  const narrow = useNarrow();
  const [chosen, setChosen] = createSignal<"side_by_side" | "tabs" | null>(null);
  const views = createMemo(() => items().some((c) => str((c.block as Row | undefined)?.kind) === "html_view"));
  // The room it is drawn in, measured only while it holds a view: what else it compares reads at any width. Its items
  // wait for the first measure, so a comparison of views is drawn in the layout it keeps, never side by side for a
  // frame (every page made and torn down) and then put in Tabs.
  const [room, setRoom] = createSignal(0);
  const [measured, setMeasured] = createSignal(false);
  let fig: HTMLElement | undefined;
  onSettled(() => {
    if (!fig || !views()) return;
    if (typeof ResizeObserver === "undefined") return void setMeasured(true);
    if (fig.isConnected) {
      const cs = getComputedStyle(fig);
      setRoom(Math.round(fig.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight)));
      setMeasured(true);
    }
    const watch = new ResizeObserver(([e]) => {
      if (!e) return;
      setRoom(Math.round(e.contentRect.width));
      setMeasured(true);
    });
    watch.observe(fig);
    return () => watch.disconnect();
  });
  const cramped = () => views() && viewsCramped(room(), items().length);
  const layout = () => chosen() ?? (narrow() || cramped() ? "tabs" : str(props.block.layout) === "tabs" ? "tabs" : "side_by_side");
  // Drawn once its layout is known: at once without a view, on a narrow window, or once the person chose one.
  const ready = () => !views() || measured() || narrow() || chosen() !== null;
  const [tab, setTab] = createSignal("0");
  const item = (c: Row, i: number) => (
    <>
      <Show when={str(c.note)}>
        <p class="q rbk-n">{str(c.note)}</p>
      </Show>
      <Block block={(c.block ?? {}) as Row} at={{ ...props.at, id: `${props.at.id}-${i}` }} />
    </>
  );
  return (
    <figure class="rbk rbk-compare" ref={(el: HTMLElement) => (fig = el)} role="group" aria-label={str(props.block.title) || "Comparison"}>
      <div class="rbk-h">
        <Show when={str(props.block.title)}>
          <figcaption class="rbk-t one">{str(props.block.title)}</figcaption>
        </Show>
        <SegmentedControl class="aseg" aria-label="Layout" value={layout()} onValueChange={(v: string | null) => v && setChosen(v as "side_by_side" | "tabs")}>
          <SegmentedControlItem value="side_by_side">Side by side</SegmentedControlItem>
          <SegmentedControlItem value="tabs">Tabs</SegmentedControlItem>
        </SegmentedControl>
      </div>
      <Show when={ready()}>
        <Show
          when={layout() === "tabs"}
          fallback={
            <div class="rbk-cmp" style={{ "--cmp-n": String(items().length) }}>
              <For each={items()}>
                {(c, i) => (
                  <section class="rbk-ci" aria-label={str(c.label)}>
                    <h5 class="rbk-cl">{str(c.label)}</h5>
                    {item(c, i())}
                  </section>
                )}
              </For>
            </div>
          }
        >
          <Tabs value={tab()} onValueChange={(v: string | null) => v && setTab(v)}>
            <TabsList class="atabs rbk-tabs" aria-label={str(props.block.title) || "Comparison"}>
              <For each={items()}>{(c, i) => <TabsTab value={String(i())}>{str(c.label)}</TabsTab>}</For>
            </TabsList>
            <For each={items()}>
              {(c, i) => (
                <TabsPanel value={String(i())} class="rbk-ci">
                  <Show when={tab() === String(i())}>{item(c, i())}</Show>
                </TabsPanel>
              )}
            </For>
          </Tabs>
        </Show>
      </Show>
      <Show when={str(props.block.caption)}>
        <p class="rbk-c q">{str(props.block.caption)}</p>
      </Show>
    </figure>
  );
}

// ---- Programs, word for word (Wave 3, N4: the kit's code block, K1) ----

const cap1 = (w: string) => w.charAt(0).toUpperCase() + w.slice(1);
const plural = (n: number, one: string) => `${n.toLocaleString("en-US")} ${n === 1 ? one : `${one}s`}`;

/** The small line of a program's block from the hub: "bash, 84 lines", or "Program, no shell, 3 arguments, one per line". */
function codeCaption(text: string, title: string): string {
  const lines = text.replace(/\n$/, "").split("\n").length;
  if (/\(no shell/.test(title)) {
    // The hub writes a program as its path, then its arguments as one JSON list (`routine.rs`, `program_code`).
    let args = 0;
    try {
      const list: unknown = JSON.parse(text.split("\n")[1] ?? "[]");
      args = Array.isArray(list) ? list.length : 0;
    } catch {
      args = Math.max(0, lines - 1);
    }
    return `Program, no shell, ${plural(args, "argument")}`;
  }
  const tag = /\(([^,)]+)/.exec(title)?.[1]?.trim() ?? "";
  const shell = tag.split("/").pop() ?? "";
  return [shell, plural(lines, "line")].filter(Boolean).join(", ");
}

/** A program's block caption on the card: "bash, 84 lines", or "Program, no shell, 3 arguments, one per line". */
export function programCaption(p: Program): string {
  if (p.argv) return `Program, no shell, ${plural(p.argv.args.length, "argument")}, one per line`;
  const shell = p.interpreter.split("/").pop() || p.interpreter;
  return [shell, plural(p.lines, "line")].filter(Boolean).join(", ");
}

/** A time in ms, in words: "5 seconds", "1 minute", "90 seconds". */
export function seconds(ms: number): string {
  const s = Math.round(ms / 1000);
  if (s >= 60 && s % 60 === 0) return plural(s / 60, "minute");
  return plural(s, "second");
}

/**
 * One program, word for word (the kit's `Code`: numbered, never wrapped, Copy, "Show all N lines"). Reading it is never
 * required to answer: it is there for whoever wants to read it.
 */
function ProgramBlock(props: { program: Program }): JSX.Element {
  const p = () => props.program;
  return (
    <div class="akv-prog" data-slot={p().slot}>
      <KitCode code={p().text} sub={programCaption(p())} numbered copyLabel={`Copy the ${programName(p())}`} label={`${cap1(programName(p()))}, ${plural(p().lines, "line")}, read-only`} />
    </div>
  );
}

/** The names a program's place is said by, from the device's copy: machines, places, and a project's name. Read once
 * for a whole screen: a list hands each row `placesOf(project)` rather than opening its own list of machines. */
export function usePlaceNames(): (project: string | null) => Places {
  const m = useModel();
  const nodes = useRows("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const byNode = createMemo(() => new Map(nodes().map((n) => [str(n.id), str(n.name)])));
  const byPlace = createMemo(() => new Map(m.places().map((pl) => [str(pl.id), str(pl.name)])));
  return (pid) => {
    const name = pid ? str(m.projects().find((x) => str(x.id) === pid)?.name) || "its project" : null;
    return { node: (id) => byNode().get(id) || undefined, place: (id) => byPlace().get(id) || undefined, project: name };
  };
}

/** The same names for one routine's project. */
export function usePlaces(project: () => string | null): () => Places {
  const of = usePlaceNames();
  return () => of(project());
}

const WAKES_A_DAY = 24;

/** A routine's trigger as a sentence (notes/spec/routines.md, Wire table 1), for "Starts". */
function startsWords(routine: Row, watcher: Program | undefined, at: Places): string {
  const when = (routine.when ?? {}) as Row;
  const k = str(when.kind);
  if (k === "watch" && watcher) return `Watching with a program on ${midSentence(runsOnWords(watcher.runsOn, at))}`;
  if (k === "every") {
    const min = Math.round(Number(when.interval ?? 0) / 60000);
    if (min >= 60 && min % 60 === 0) return min === 60 ? "Every hour" : `Every ${min / 60} hours`;
    return min <= 1 ? "Every minute" : `Every ${min} minutes`;
  }
  if (k === "manual") return "Only when you run it";
  if (k === "on") return `When ${str(when.event)} happens`;
  if (k === "at") {
    const at2 = (when.at ?? {}) as Row;
    const times = Array.isArray(at2.times) ? (at2.times as unknown[]).map(str).filter(Boolean) : [];
    return times.length ? `Every day at ${times.join(" and ")}` : "On a schedule";
  }
  return "";
}

const CHECK_SAYS = {
  output: "Goes ahead when the check prints something. Skips when it prints nothing.",
  exit_code: "Goes ahead when the check exits with 0. Skips when it exits with 1.",
};

/**
 * The script approval card (N4; notes/spec/needs.md, "The script approval card"): one section for each program, in the
 * order they run (Watcher, Check, Script), each read word for word with where it runs and what it can read, then "If
 * the script fails" and "In short". Everything is read from the proposed routine on the ask's own part. Reading the
 * programs is never required: "Approve and turn on" is on from the start.
 */
export function ScriptCard(props: { routine: Row; programs: Program[]; places: Places; id: string }): JSX.Element {
  const does = () => (props.routine.does ?? {}) as Row;
  const script = () => props.programs.find((p) => p.slot === "script");
  const check = () => props.programs.find((p) => p.slot === "check");
  const watcher = () => props.programs.find((p) => p.slot === "watcher");
  const onError = () => (str(does().kind) === "script" ? ((does().on_error ?? null) as Row | null) : null);
  const limits = () => (((props.routine.settings ?? {}) as Row).limits ?? {}) as Row;
  const perDay = () => Number(limits().per_day ?? WAKES_A_DAY);
  const doesWords = () => {
    const c = check();
    const s = script();
    const where = (p: Program) => midSentence(runsOnWords(p.runsOn, props.places));
    if (c && s) return where(c) === where(s) ? `Runs a check, then a script, on ${where(s)}` : `Runs a check on ${where(c)}, then a script on ${where(s)}`;
    if (s) return `Runs a script on ${where(s)}`;
    if (c) return `Runs a check on ${where(c)}, then wakes an agent`;
    return "Wakes an agent";
  };
  const facts = (p: Program): Fact[] => {
    const out: Fact[] = [{ k: "Runs on", v: <span class="akv-sc-on"><Ic i="i-laptop" class="ic s" />{runsOnWords(p.runsOn, props.places).words}</span> }];
    out.push({
      k: "Can read",
      v: p.envKeys.length ? (
        <span>
          <For each={p.envKeys}>{(key, i) => <>{i() > 0 ? ", " : ""}<code>{key}</code></>}</For>
          <span class="q">. Names only, never values</span>
        </span>
      ) : (
        "No secrets"
      ),
    });
    if (p.slot === "watcher") out.push({ k: "Waits", v: `${seconds(p.debounceMs ?? 5000)} after the first line. ${p.coalesce ? "What arrives meanwhile joins the same run." : "What arrives meanwhile is dropped."}` });
    else out.push({ k: "Stops after", v: seconds(p.timeoutMs ?? (p.slot === "check" ? 30_000 : 60_000)) });
    if (p.argv) out.push({ k: "Folder", v: p.argv.cwd || "The routine’s own folder" });
    return out;
  };
  const SAYS: Record<Program["slot"], [string, () => string]> = {
    watcher: ["Watcher", () => "Each line it prints starts a run."],
    check: ["Check", () => `Runs before each run. ${CHECK_SAYS[check()?.mode ?? "output"]}`],
    script: ["Script", () => "What the routine does."],
  };
  return (
    <div class="akv-sc" aria-label={`The programs: ${programsWhere(props.programs, props.places)}`} role="group">
      <For each={props.programs}>
        {(p) => (
          <section class="akv-sc-s" aria-labelledby={`${props.id}-${p.slot}`} data-slot={p.slot}>
            <div class="akv-sc-h">
              <h3 id={`${props.id}-${p.slot}`}>{SAYS[p.slot][0]}</h3>
              <p class="q">{SAYS[p.slot][1]()}</p>
            </div>
            <ProgramBlock program={p} />
            <Facts facts={facts(p)} label={`${SAYS[p.slot][0]}: where it runs`} />
          </section>
        )}
      </For>
      <Show when={script()}>
        <section class="akv-sc-s" aria-labelledby={`${props.id}-fail`}>
          <div class="akv-sc-h">
            <h3 id={`${props.id}-fail`}>If the script fails</h3>
          </div>
          <Show when={onError() && str(onError()!.prompt)} fallback={<p class="akv-sc-p">It wakes nobody.</p>}>
            <p class="akv-sc-p">{onError()!.thread ? "It wakes its thread with these words:" : "It wakes a new thread with these words:"}</p>
            <blockquote class="qt akv-sc-q">
              <Words text={str(onError()!.prompt)} id={`${props.id}-fail-w`} class="akm" />
            </blockquote>
          </Show>
        </section>
      </Show>
      <section class="akv-sc-s" aria-labelledby={`${props.id}-short`}>
        <div class="akv-sc-h">
          <h3 id={`${props.id}-short`}>In short</h3>
        </div>
        <Facts
          facts={[
            { k: "Starts", v: startsWords(props.routine, watcher(), props.places) || "When it is set off" },
            { k: "Check first", v: check() ? CHECK_SAYS[check()!.mode] : "None" },
            { k: "Does", v: doesWords() },
            { k: "Limit", v: `Up to ${perDay().toLocaleString("en-US")} ${perDay() === 1 ? "run" : "runs"} a day` },
          ]}
          label="In short"
        />
      </section>
    </div>
  );
}
