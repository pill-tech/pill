// Where a page or a sub-wiki sits (`Trail`), a row's ending marks (`Marks`), and a sub-wiki's own screen
// (`SubWiki`), drawn to UNIFIED_SPEC 7.9 (slice Wiki 7; A5, A8, A19). A sub-wiki is a folder in a page's address and no
// record of its own: the client builds its name ("Reports and findings" for `reports-and-findings`) and counts (pages
// at any depth, the overview page left out) from the slugs it holds.
//
// The trail: one link for each sub-wiki from the top down, a 16px chevron between them, each part 24px high; it wraps,
// cuts a part only where it alone is wider than the column (its full name under the pointer), and past four parts
// folds the middle ones into one "…" button that opens them as a menu. A page at the top has none; the phone draws
// none (Back says it).
//
// The sub-wiki's screen: the trail, the name as the title, the overview page's summary, then "Sub-wikis" (rows 48px:
// the name over what it holds and a chevron) and "Docs" (rows 48px: the title over the summary, the marks at the
// end), then, under a 1px rule, the overview page's words. On the phone the bar names it, so the body starts with the
// summary and no rule stands over the overview's words; rows are 56px.

import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Menu } from "../kit/Menu";
import { go, hashOf } from "../route";
import { projectOnly, wikiPlace } from "./scope";
import type { WikiScope } from "./scope";
import { Ic, now, str } from "../ui";
import { WikiBody } from "./WikiBody";
import { land } from "./WikiMove";
import { FOLDER_INDEX, FRESHNESS_WORDS, PLAYBOOKS, folderIndex, freshness, holdsWords, isRules, listedPages, subName, trailOf, withoutTitle } from "./words";
import type { Folder, FolderFacts, Freshness } from "./words";

/** A link that opens a sub-wiki's screen: an address (so a new tab opens it too), and in place. */
export function FolderLink(props: { scope: WikiScope; folder: string; class?: string; children: JSX.Element; current?: boolean; title?: string; label?: string; onOpen?: () => void; id?: string }): JSX.Element {
  return (
    <a
      id={props.id}
      class={props.class}
      href={hashOf(wikiPlace(props.scope, { folder: props.folder }))}
      aria-current={props.current ? "page" : undefined}
      aria-label={props.label}
      title={props.title}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
        e.preventDefault();
        props.onOpen?.();
        go(wikiPlace(props.scope, { folder: props.folder }));
        // Opening a sub-wiki moves the focus to its name, as picking a page does (ruling 11; Review 1 M3).
        land("wk-ovt");
      }}
    >
      {props.children}
    </a>
  );
}

/**
 * A row's ending (UNIFIED_SPEC 7.9, Desktop): a pin for a pinned page (Rules too), else the freshness word ("Aging",
 * "Stale", "Needs review"); a fresh page shows no word; an archived one says so. `word`: the phone's rows end in the
 * freshness word alone. `rules`: the wiki's Rules page is fixed and pinned (a project's; a contact's `rules` is not).
 */
export function Marks(props: { page: Row; word?: boolean; rules?: boolean }): JSX.Element {
  const f = (): Freshness => freshness(props.page, now());
  const pinned = () => !!props.page.pinned || (props.rules !== false && isRules(props.page.slug));
  return (
    <span class="wk-rk">
      <Show
        when={!props.page.archived}
        fallback={
          <span class="wk-fr" data-f="archived">
            Archived
          </span>
        }
      >
        {/* A pinned page that is not fresh shows both: its pin never hides its freshness (Review 1 M9). */}
        <Show when={pinned() && !props.word}>
          <Ic i="i-pin" class="ic wk-pi" />
          <span class="sr">, pinned</span>
        </Show>
        <Show when={f() !== "fresh"}>
          <span class="wk-fr" data-f={f()}>
            {FRESHNESS_WORDS[f()]}
          </span>
        </Show>
      </Show>
    </span>
  );
}

/** The trail above a page (`path` its slug) or a sub-wiki (its path): the sub-wikis it sits in, from the top down. */
export function Trail(props: { scope: WikiScope; path: string }): JSX.Element {
  const t = () => trailOf(props.path);
  const Part = (p: { name: string; folder: string; first?: boolean }) => (
    <li class="wk-tp">
      <Show when={!p.first}>
        <Ic i="i-chev" class="ic wk-tc" />
      </Show>
      <FolderLink scope={props.scope} folder={p.folder} class="wk-tl" title={p.name}>
        <span class="wk-tt">{p.name}</span>
      </FolderLink>
    </li>
  );
  return (
    <Show when={t().head.length}>
      <nav class="wk-trail" aria-label="Sub-wikis above">
        <ol>
          <For each={t().head}>{(p, i) => <Part name={p.name} folder={p.folder} first={i() === 0} />}</For>
          <Show when={t().folded.length}>
            <li class="wk-tp">
              <Ic i="i-chev" class="ic wk-tc" />
              <Menu
                label={`${t().folded.length} more sub-wikis`}
                trigger={<span aria-hidden="true">…</span>}
                triggerClass="wk-tl wk-tf"
                items={t().folded.map((p) => ({ value: p.folder, label: p.name }))}
                onSelect={(f) => go(wikiPlace(props.scope, { folder: f }))}
              />
            </li>
          </Show>
          <For each={t().tail}>{(p) => <Part name={p.name} folder={p.folder} />}</For>
        </ol>
      </nav>
    </Show>
  );
}

/** A page's row on a sub-wiki's screen: the title over the summary, its marks at the end. */
function PageLine(props: { scope: WikiScope; page: Row; phone: boolean; onPick: (slug: string) => void }): JSX.Element {
  const slug = () => str(props.page.slug);
  return (
    <a
      class="wk-sr"
      href={hashOf(wikiPlace(props.scope, { slug: slug() }))}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
        e.preventDefault();
        props.onPick(slug());
      }}
    >
      <span class="wk-srt">
        <span class="wk-srn">{str(props.page.title)}</span>
        <span class="wk-srs">
          <bdi>{str(props.page.summary)}</bdi>
        </span>
      </span>
      <Marks page={props.page} word={props.phone} rules={projectOnly(props.scope)} />
    </a>
  );
}

/**
 * A sub-wiki's own screen. `folder`: the sub-wiki as the list has it (null when no page sits there now); `path` its
 * path (`""`: the top of the wiki); `facts`: every sub-wiki's count; `pages`: the wiki's pages.
 */
export function SubWiki(props: {
  scope: WikiScope;
  path: string;
  folder: Folder<Row> | null;
  facts: ReadonlyMap<string, FolderFacts>;
  pages: () => readonly Row[];
  /** Whether the copy has caught up: an address with no sub-wiki is said to be one only then (Review 1 P2-3). */
  loaded: () => boolean;
  phone: boolean;
  /** The overview page's own state (its note, its history or About), drawn under the header. */
  status?: JSX.Element;
  onNew: (folder: string) => void;
  onCreate: (slug: string) => void;
  onPick: (slug: string) => void;
  onSearch: () => void;
}): JSX.Element {
  const name = () => (props.path ? subName(props.path) : "All docs");
  const index = () => folderIndex(props.pages(), props.path);
  const subs = () => props.folder?.folders ?? [];
  const listed = () => (props.folder ? listedPages(props.folder) : []);
  // Only a project's Playbooks can be there with nothing in it; any other path with no page is an old address.
  // A sub-wiki whose only page is its archived overview is still one: its overview's History and Unarchive are under
  // More, so the screen never says there is nothing at this address.
  const known = () =>
    !!props.folder || (projectOnly(props.scope) && props.path === PLAYBOOKS) || !props.path || !props.loaded() || props.pages().some((p) => p.slug === `${props.path}/${FOLDER_INDEX}`);
  const empty = () => !subs().length && !listed().length;

  return (
    <Show
      when={known()}
      fallback={
        <div class="wk-gone" role="status">
          <p>No sub-wiki at this address</p>
          <button type="button" class="wk-btn sec" onClick={() => props.onSearch()}>
            {props.phone ? "All docs" : "Search docs"}
          </button>
        </div>
      }
    >
      <article class="wk-doc wk-ov" aria-labelledby="wk-ovt">
        <Show when={!props.phone}>
          <header class="wk-dh">
            <Trail scope={props.scope} path={props.path} />
            <h2 id="wk-ovt" tabindex="-1">
              {name()}
            </h2>
          </header>
        </Show>
        {props.status}
        <Show when={str(index()?.summary)}>
          <p class="wk-sum">
            <bdi>{str(index()!.summary)}</bdi>
          </p>
        </Show>
        {/* Only once the copy has caught up: a deep link never flashes "No docs here yet" while it loads (Review 2, M-c). */}
        <Show when={props.loaded() && empty() && props.path}>
          <div class="wk-empty wk-sempty">
            <p>No docs here yet</p>
            <p class="wk-eh">Add a doc, or move one here.</p>
            <button type="button" class="wk-btn pri wk-fnew" onClick={() => props.onNew(props.path)}>
              <Ic i="i-plus" class="ic" />
              New doc
            </button>
          </div>
        </Show>
        <Show when={subs().length}>
          <section class="wk-ovs" aria-labelledby="wk-ovf">
            <h3 id="wk-ovf">Sub-wikis</h3>
            <ul class="wk-list">
              <For each={subs()} keyed={(f) => f.path}>
                {(f) => (
                  <li>
                    <FolderLink scope={props.scope} folder={f().path} class="wk-sr" title={f().name}>
                      <span class="wk-srt">
                        <span class="wk-srn">{f().name}</span>
                        <span class="wk-srs">{holdsWords(props.facts.get(f().path))}</span>
                      </span>
                      <Ic i="i-chev" class="ic wk-chv" />
                    </FolderLink>
                  </li>
                )}
              </For>
            </ul>
          </section>
        </Show>
        <Show when={listed().length || (!props.path && props.folder)}>
          <section class="wk-ovs" aria-labelledby="wk-ovp">
            <h3 id="wk-ovp">Docs</h3>
            <ul class="wk-list">
              <For each={listed()} keyed={(p) => str(p.id)}>
                {(p) => (
                  <li>
                    <PageLine scope={props.scope} page={p()} phone={props.phone} onPick={props.onPick} />
                  </li>
                )}
              </For>
            </ul>
          </section>
        </Show>
        <Show when={index()}>
          {(ix) => (
            <section class="wk-ovi" aria-label="Overview">
              <WikiBody scope={props.scope} slug={str(ix().slug)} body={withoutTitle(str(ix().body), str(ix().title))} pages={props.pages} onCreate={props.onCreate} id="wk-ovb" backlinks={false} />
            </section>
          )}
        </Show>
      </article>
    </Show>
  );
}
