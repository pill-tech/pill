// A wiki page's words, drawn: Markdown as `Words` draws it, with the wiki's own pictures in place (`LocalImage`, read
// with the page's wiki), links between pages opened in the app (`wikiLinks.ts`; one to a page not there yet drawn
// as broken, a tap making it), headings carrying anchors a link's `#heading` scrolls to, the blocks a reply draws
// (charts, tables, views, none of them with Play), Mermaid diagrams, callouts and a brand guide's blocks; and under it
// all, the live pages that link here.

import { For, Match, Show, Switch, createMemo, createSignal, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from "@ui-sdk/solid/collapsible";
import { Words } from "../md/Words";
import { TONES, slots, split } from "../md/split";
import type { Piece, Slotted, Tone } from "../md/split";
import { Chart } from "../viz/Chart";
import { Table } from "../viz/Table";
import { HtmlView } from "../viz/HtmlView";
import { go } from "../route";
import { sameScope, scopeKey, wikiPlace } from "./scope";
import type { WikiScope } from "./scope";
import { Ic, str } from "../ui";
import { GalleryBlock, PaletteBlock, TypographyBlock } from "./brandBlocks";
import { MermaidBlock } from "./Mermaid";
import { backlinks, headingId, hrefTarget, linkify, markHeadings, pageHref, sameOutline } from "./wikiLinks";
import type { LinkMemo, OutlineEntry } from "./wikiLinks";
import { lessMotion } from "../appearance/motion";

type Slot = Slotted<Piece>;

/**
 * The five callouts' icons (UNIFIED_SPEC 7.9, slice Wiki 3): an outline icon in the second colour beside the kind's
 * name, Caution's too (ruling 46; `wiki.css`).
 */
export const CALLOUT_ICON: Readonly<Record<Tone, string>> = { note: "i-note", tip: "i-tip", important: "i-flag", warning: "i-warn", caution: "i-fault" };
type Of<K extends Piece["kind"]> = Extract<Piece, { kind: K }>;

/** A heading to scroll to once its page is drawn: set as a link to another page's heading is followed. */
let pending: { scope: WikiScope; slug: string; anchor: string } | null = null;

/**
 * Every page's links, read once per body: one entry a page (`scopeKey\0slug`), replaced in place as its words change and
 * let go once it is archived or gone; shared by every page drawn, and emptied should it ever hold more pages than this.
 */
const linkMemo: LinkMemo = new Map();
const LINK_MEMO_MOST = 4000;

/** Scrolls to the heading an anchor names under `root`, and gives it the focus; false when there is none. */
function scrollTo(root: HTMLElement, anchor: string): boolean {
  const id = headingId(anchor);
  const h = [...root.querySelectorAll<HTMLElement>("[data-anchor]")].find((e) => e.dataset.anchor === id);
  if (!h) return false;
  h.scrollIntoView({ behavior: lessMotion() ? "auto" : "smooth", block: "start" });
  h.focus({ preventScroll: true });
  return true;
}

/**
 * The parts of a page's words, one after another: Markdown, or a block drawn for it. Also a callout's words, cut the
 * same way (a callout in a callout too, down to `CALLOUT_DEPTH_MOST` deep: `depth` is how many callouts this sits in;
 * deeper quotes stay Markdown). `text` is already linkified.
 */
function Pieces(props: { text: string; scope: WikiScope; id: string; depth?: number; onPaint: () => void }): JSX.Element {
  let was = new Map<string, Slot>();
  const pieces = createMemo<Slot[]>(() => {
    const { out, kept } = slots(split(props.text, { wiki: true, calloutDepth: props.depth ?? 0 }), was);
    was = kept;
    return out;
  });
  return (
    <For each={pieces()} keyed={(p) => p.key}>
      {(p, i) => {
        const id = `${props.id}-${untrack(i)}`;
        return (
          <Switch>
            <Match when={p().kind === "md"}>
              <Words text={(p() as Of<"md">).text} id={id} class="wk-md" wiki={scopeKey(props.scope)} onPaint={props.onPaint} />
            </Match>
            <Match when={p().kind === "callout" && (p() as Of<"callout">)}>
              {(c) => (
                <aside class="wk-co" data-tone={c().tone} role="note" aria-labelledby={`${id}-t`}>
                  <Ic i={CALLOUT_ICON[c().tone]} class="ic wk-coi" />
                  <div class="wk-coc">
                    <div class="wk-cot" id={`${id}-t`}>
                      {/* A title of its own is Markdown, its links already made the app's (`linkify`): drawn as words are,
                          after the kind, which is read first. */}
                      <Show when={c().title !== TONES[c().tone] && c().title} fallback={<span>{TONES[c().tone]}</span>}>
                        {(t) => (
                          <>
                            <span class="u-sr">{TONES[c().tone]}: </span>
                            <Words text={t()} id={`${id}-t`} class="wk-md wk-cotw" wiki={scopeKey(props.scope)} onPaint={props.onPaint} />
                          </>
                        )}
                      </Show>
                    </div>
                    <Show when={c().body.trim()}>
                      <div class="wk-cob">
                        <Pieces text={c().body} scope={props.scope} id={id} depth={(props.depth ?? 0) + 1} onPaint={props.onPaint} />
                      </div>
                    </Show>
                  </div>
                </aside>
              )}
            </Match>
            <Match when={p().kind === "chart"}>
              <Chart spec={(p() as Of<"chart">).spec} raw={(p() as Of<"chart">).raw} />
            </Match>
            <Match when={p().kind === "table"}>
              <Table spec={(p() as Of<"table">).spec} raw={(p() as Of<"table">).raw} />
            </Match>
            <Match when={p().kind === "view"}>
              {/* No thread: nothing is sent from it and no note is taken on it, only viewed. */}
              <HtmlView spec={(p() as Of<"view">).spec} raw={(p() as Of<"view">).raw} thread="" messageable={false} to={null} />
            </Match>
            <Match when={p().kind === "mermaid"}>
              <MermaidBlock source={(p() as Of<"mermaid">).source} />
            </Match>
            <Match when={p().kind === "palette"}>
              <PaletteBlock body={(p() as Of<"palette">).body} />
            </Match>
            <Match when={p().kind === "typography"}>
              <TypographyBlock body={(p() as Of<"typography">).body} />
            </Match>
            <Match when={p().kind === "gallery"}>
              <GalleryBlock body={(p() as Of<"gallery">).body} wiki={scopeKey(props.scope)} />
            </Match>
          </Switch>
        );
      }}
    </For>
  );
}

/**
 * A page's words. `scope`: the wiki it is in (a project's or a contact's). `pages`: the wiki's pages, archived ones too (a link to one is not broken); `onCreate`: a broken
 * link's page made, at the slug it names. `backlinks`: whether the pages that link here are listed under it (not for
 * an old version).
 */
export function WikiBody(props: {
  scope: WikiScope;
  slug: string;
  body: string;
  pages: () => readonly Row[];
  onCreate?: (slug: string) => void;
  id: string;
  backlinks?: boolean;
  /** "On this doc": the doc's own headings as drawn, with the anchors they carry, each time they change. */
  onHeadings?: (outline: OutlineEntry[]) => void;
}): JSX.Element {
  let root: HTMLDivElement | undefined;
  let published: OutlineEntry[] | null = null;
  const titles = createMemo(() => {
    const m = new Map<string, string>();
    for (const p of props.pages()) m.set(str(p.slug), str(p.title) || str(p.slug));
    return m;
  });
  const text = createMemo(() => linkify(props.body, props.slug, props.scope, (s) => titles().get(s) ?? null));

  // A page opened at a heading (`#/p/<project>/wiki/<slug>/<heading>`, a contact's `#/assistant/wiki/<contact>/…`, or
  // a link followed in the app): scrolled to
  // once it is drawn.
  const at = hrefTarget(typeof location !== "undefined" ? location.hash : "");
  let want: string | null =
    pending && sameScope(pending.scope, props.scope) && pending.slug === props.slug
      ? pending.anchor
      : at?.kind === "page" && sameScope(at.scope, props.scope) && at.slug === props.slug && at.heading
        ? at.heading
        : null;
  pending = null;

  let frame = 0;
  /** After any part is drawn: every heading's anchor in page order, every link marked by where it goes. */
  const mark = () => {
    if (frame || !root) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      if (!root) return;
      const hs = [...root.querySelectorAll<HTMLElement>(".wk-md :is(h1,h2,h3,h4,h5,h6)")];
      const { ids, outline } = markHeadings(
        hs.map((h) => ({ text: h.textContent ?? "", level: Number(h.tagName.slice(1)) || 6, quoted: !!h.closest(".wk-co, blockquote, [data-markdown=blockquote]") })),
      );
      if (props.onHeadings && (!published || !sameOutline(published, outline))) {
        published = outline;
        props.onHeadings(outline);
      }
      hs.forEach((h, i) => {
        const id = ids[i]!;
        if (h.dataset.anchor !== id) {
          h.dataset.anchor = id;
          h.id = `wk-h-${id}`;
        }
        if (!h.hasAttribute("tabindex")) h.tabIndex = -1;
      });
      for (const a of root.querySelectorAll<HTMLAnchorElement>(".wk-md a[href]")) {
        const t = hrefTarget(a.getAttribute("href") ?? "");
        const missing = t?.kind === "missing";
        if (missing !== a.hasAttribute("data-missing")) a.toggleAttribute("data-missing", missing);
        if (t && !a.classList.contains("wk-lnk")) a.classList.add("wk-lnk");
        if (missing) {
          // Where no page can be made (an old version), a link to a page not there is only words: no "+", no tap.
          const said = props.onCreate ? "Doc not made yet. Opens a new doc" : "Doc not made yet";
          if (a.getAttribute("aria-description") !== said) a.setAttribute("aria-description", said);
          if (!props.onCreate && a.getAttribute("aria-disabled") !== "true") {
            a.setAttribute("aria-disabled", "true");
            a.tabIndex = -1;
          }
        }
        if (t) a.removeAttribute("target");
      }
      if (want && scrollTo(root, want)) want = null;
    });
  };
  onSettled(() => () => {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
  });

  /** A link in the words followed in the app: a page, a heading on this page, or a page to make. */
  const onClick = (e: MouseEvent) => {
    const a = (e.target as Element | null)?.closest?.("a[href]") as HTMLAnchorElement | null;
    if (!a || !root?.contains(a)) return;
    const t = hrefTarget(a.getAttribute("href") ?? "");
    if (!t) return;
    // A new tab or window takes the address as it is.
    if (t.kind === "page" && (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0)) return;
    e.preventDefault();
    if (t.kind === "anchor") return void scrollTo(root, t.heading);
    if (t.kind === "missing") return void props.onCreate?.(t.slug);
    if (t.slug === props.slug && sameScope(t.scope, props.scope)) {
      if (t.heading) scrollTo(root, t.heading);
      return;
    }
    if (t.heading) pending = { scope: t.scope, slug: t.slug, anchor: t.heading };
    // A link in a doc is a jump across the app: Back returns to this doc (the sidebar's on a desktop, #38479).
    go(wikiPlace(t.scope, { slug: t.slug }), { via: "jump" });
  };

  const linked = createMemo(() => {
    if (props.backlinks === false) return [];
    if (linkMemo.size > LINK_MEMO_MOST) linkMemo.clear();
    return backlinks(props.pages(), props.slug, linkMemo, scopeKey(props.scope));
  });
  const [open, setOpen] = createSignal(true, { ownedWrite: true });
  const open_ = (slug: string) => go(wikiPlace(props.scope, { slug }), { via: "jump" });

  return (
    <div class="wk-body" ref={(el) => (root = el)} onClick={onClick}>
      <Pieces text={text()} scope={props.scope} id={props.id} onPaint={mark} />
      <Show when={linked().length}>
        <section class="wk-bl" aria-labelledby={`${props.id}-bl`}>
          <Collapsible open={open()} onOpenChange={(o: boolean) => setOpen(o)}>
            <CollapsibleTrigger class="wk-blh">
              <Ic i="i-chev" class="ic wk-chv" />
              <span id={`${props.id}-bl`}>Referenced by</span>
              <span class="wk-blc num">{linked().length}</span>
            </CollapsibleTrigger>
            <CollapsiblePanel class="wk-blp">
              <ul class="wk-bls">
                <For each={linked()} keyed={(p) => str(p.id) || str(p.slug)}>
                  {(p) => (
                    <li>
                      <a
                        class="wk-blr"
                        href={pageHref(props.scope, str(p().slug), null)}
                        onClick={(e) => {
                          if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
                          e.preventDefault();
                          e.stopPropagation();
                          open_(str(p().slug));
                        }}
                      >
                        <span class="wk-bln">{str(p().title) || str(p().slug)}</span>
                        <Show when={str(p().summary)}>
                          <span class="wk-bls-s">
                            <bdi>{str(p().summary)}</bdi>
                          </span>
                        </Show>
                      </a>
                    </li>
                  )}
                </For>
              </ul>
            </CollapsiblePanel>
          </Collapsible>
        </section>
      </Show>
    </div>
  );
}
