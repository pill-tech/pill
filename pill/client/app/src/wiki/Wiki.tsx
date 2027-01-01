// A project's wiki (UNIFIED_SPEC 7.9; slices Wiki 4 to 7 and 9): what is true now about the project, one doc a topic.
// The same screen is a contact's wiki (the owner's `You` among them; `#/assistant/wiki/<contact>`): what the assistant
// keeps about that person. A contact's wiki has no Hive Review, no Playbooks, no watched paths and no fixed Rules page
// (its `rules` is a doc like any other); its trail goes through the contact's page.
//
// Desktop. The bar stands on the body's edges: its first part is as wide as the list's rows ("Wiki", "Hive Review" and
// the "New doc" icon button, which ends where the rows end), then, for the open doc, "On this doc", "Edit" and "More",
// which ends on the reading column's last letter (Wiki 4). The bar names the doc, from the column's first letter, only
// while the pane's own heading is scrolled out of sight; the name is its one flexible part, so no action moves as it
// comes. The body is the 264px list, then the doc in one 760px reading column: its title, its summary, then "Updated
// 2 h ago" and who by. Under 720px of the Wiki's pane the list, tree and all, goes behind a "Docs" icon button, Hive
// Review to the foot of the "Docs" sheet; under 480px "Edit" goes into "More". "On this doc" is a 200px column in the
// margin when the pane is 1520px or wider, and the reading column does not move for it; else it is a menu in the bar
// (Wiki 5).
//
// Phone (Wiki 6; rulings 9 and 51). The bar is the screen's one name and no screen says it again in a large title. The
// list is a root: "Wiki", "Hive Review" and "New doc", over a 44px search field and the sub-wikis as sections. A doc
// is a pushed screen that keeps the dock: its trail (the sub-wikis over it, or the list), its title, "On this doc" and
// "More", where "Edit" is first; the body opens with the summary and ends with "About this doc".
//
// The list (Wiki 7; A19): the pages at the top first under no heading (Rules first), then one section a top-level
// sub-wiki (Playbooks first); inside, sub-wikis first, then pages. Every sub-wiki, a section's heading and a nested
// one's row alike, has two controls: its name opens its screen, and a chevron at the row's end opens or closes it in
// place; on a phone only a section's heading does, and a nested one is one row that pushes its screen. All start
// closed except those on the way to what is on show, and what the member opens or closes is kept on the device for
// each wiki. A section's rows sit 12px in from its heading, and a nested name steps in 12px a level for
// four levels more while every row's box stays on the heading's edge (B9). Search replaces the tree with one
// flat list of sub-wikis then pages, and keeps the typed text while hits are opened.
//
// A page is read, edited in place (compare-and-set on its version), pinned, flagged out of date or marked checked,
// moved (`WikiMove.tsx`), archived, and its history read. Hive Review is the wiki's one control (`HiveReviewModal.tsx`).

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import { Menu } from "../kit/Menu";
import type { MenuLine } from "../kit/Menu";
import { Sheet } from "../kit/Sheet";
import { WikiBody } from "./WikiBody";
import { beforeFlow, go, hashOf, phone, place } from "../route";
import { shownPlace, shownScreen } from "../shell/shownPlace";
import { sayAbove } from "../shell/breadcrumbs";
import { ScreenTrail } from "../shell/ScreenTrail";
import type { Place } from "../route";
import { read, send, status, useRow, useRows, useRowsLoaded } from "../sync";
import { Ic, ago, now, str } from "../ui";
import { HiveReviewButton, openHiveReview } from "./HiveReviewModal";
import {
  PLAYBOOKS,
  SLUG_MOST,
  SUMMARY_MOST,
  TITLE_MOST,
  folderAt,
  folderFacts,
  folderName,
  folderStays,
  folderIndex,
  isOverview,
  addressChanged,
  freshness,
  isRules,
  listedPages,
  nestOpen,
  onWay,
  openKey,
  opened,
  placeWords,
  hitPlace,
  plain,
  readKept,
  readShut,
  searchWiki,
  slugFrom,
  slugProblem,
  stepOf,
  subName,
  subWikiMore,
  holdsWords,
  toggled,
  topicTree,
  treeOrder,
  wantsLook,
  when,
  whoWrote,
  wikiLayout,
  withoutTitle,
  writeKept,
  writeShut,
} from "./words";
import { folderOf } from "./wikiLinks";
import { isGroup as hubGroup } from "../chat/group";
import type { OutlineEntry } from "./wikiLinks";
import type { Folder, FolderFacts, Freshness } from "./words";
import { MarkdownField } from "./WikiEditor";
import { hasFiles } from "./editing";
import { FolderLink, Marks, PaneHead, SubWiki } from "./WikiFolder";
import type { OnHead } from "./WikiFolder";
import { land, openMove, wikiRows } from "./WikiMove";
import { contactPagePlace, projectOnly, scopeArgs, scopeKey, wikiPlace } from "./scope";
import type { WikiScope } from "./scope";
import { useViews } from "../views/data";
import { WikiFindBar, WikiFindOpen, useWikiFind } from "./WikiFindBar";
import { wikiPinOf, wikiPinState } from "../views/model";
import { toggleWikiPin } from "../views/pins";
import { lessMotion } from "../appearance/motion";
import { useWikiPages } from "./pages";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/wiki";
import { joinFacts, nameGap } from "../i18n/join";

export { useWikiPages };

/** Who wrote a version, by name: never their id; empty when the record names no one. */
function useWho(actor: () => unknown): () => string {
  const a = () => (actor() ?? {}) as Row;
  const member = useRow("member", () => (a().kind === "member" ? str(a().member) : null));
  const thread = useRow("thread", () => (a().kind === "thread" ? str(a().thread) : null));
  const routine = useRow("routine", () => (a().kind === "routine" ? str(a().routine) : null));
  return () => whoWrote(a(), { member: () => str(member()?.name), thread: () => str(thread()?.title), routine: () => str(routine()?.name) });
}

function Who(props: { actor: unknown }): JSX.Element {
  const who = useWho(() => props.actor);
  return <>{who()}</>;
}

/** When a page was last written, in words; empty when the record holds no time. */
const updatedAt = (page: Row): string => when(ago(Number(page.updated_at), now()));

/**
 * A doc's one quiet line under its summary: when it was last written and who by, a part with no value left out. The
 * dot between them is the stylesheet's. Find passes over it: its words are not the doc's.
 */
function Updated(props: { page: Row }): JSX.Element {
  const at = () => updatedAt(props.page);
  const who = useWho(() => props.page.updated_by);
  return (
    <Show when={at() || who()}>
      <p class="wk-dm" data-find-skip="">
        <Show when={at()}>
          <span class="wk-dma">
            {t("wiki.updated")}{nameGap(t("wiki.updated"), at())}<span class="num">{at()}</span>
          </span>
        </Show>{" "}
        <Show when={who()}>
          <bdi class="wk-dmw" title={who()}>
            {who()}
          </bdi>
        </Show>
      </p>
    </Show>
  );
}

/** A command a page's control sends, awaited: a refusal is said in place. */
function useSend(fallback: string) {
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const [busy, setBusy] = createSignal(false, { ownedWrite: true });
  const act = async (name: string, args: Record<string, unknown>): Promise<boolean> => {
    setWhy("");
    setBusy(true);
    try {
      const a = await send(name, args).answer;
      if (!a.ok) setWhy(plain(a.reason, fallback));
      return a.ok;
    } catch {
      setWhy(fallback);
      return false;
    } finally {
      setBusy(false);
    }
  };
  return { why, setWhy, busy, act };
}

/** The device's store; none in private browsing that refuses it. */
const store = (): Storage | null => {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
};

// ------------------------------------------------------------------ the editor

/**
 * A page made or rewritten whole: new (`page` null) or at the version it was opened at. `pages`: the project's pages,
 * archived ones too, so a new page's slug that an archived page holds is caught before it is sent. `at`: a new page's
 * whole slug, already chosen (a link to a page not made yet): its folder is said before its name, and its title starts
 * from its name.
 */
function Editor(props: { scope: WikiScope; page: Row | null; pages?: () => readonly Row[]; folder?: string; at?: string; onHead: OnHead; onDone: (slug: string) => void; onCancel: () => void }): JSX.Element {
  const isNew = untrack(() => !props.page);
  const at = untrack(() => (isNew ? (props.at ?? "") : ""));
  // The folder a new page is made in (`playbooks`): said before the slug, never typed.
  const folder = untrack(() => (isNew ? (at ? folderOf(at) : (props.folder ?? "")) : ""));
  const heading = isNew ? (projectOnly(untrack(() => props.scope)) && folder === PLAYBOOKS ? t("wiki.newPlaybook") : t("wiki.newDoc")) : t("wiki.editDoc");
  // A picture still uploading into the body: the page waits for it before it is saved.
  const [uploading, setUploading] = createSignal(false, { ownedWrite: true });
  const from = untrack(() => props.page ?? {}) as Row;
  const name = at ? at.slice(folder ? folder.length + 1 : 0) : "";
  const [title, setTitle] = createSignal(name ? folderName(name) : str(from.title), { ownedWrite: true });
  const [slug, setSlug] = createSignal(name || str(from.slug), { ownedWrite: true });
  const [slugTyped, setSlugTyped] = createSignal(!!name, { ownedWrite: true });
  const [summary, setSummary] = createSignal(str(from.summary), { ownedWrite: true });
  const [body, setBody] = createSignal(str(from.body), { ownedWrite: true });
  const [change, setChange] = createSignal("", { ownedWrite: true });
  const [replaces, setReplaces] = createSignal("", { ownedWrite: true });
  // The version this draft is written over: the one opened, or the newer one the member chose to write over.
  const [base, setBase] = createSignal(Number(from.version ?? 0), { ownedWrite: true });
  const [refused, setRefused] = createSignal<Row | null>(null, { ownedWrite: true });
  // The archived page the slug names, as the record refused it.
  const [refusedArchived, setRefusedArchived] = createSignal<Row | null>(null, { ownedWrite: true });
  const [tried, setTried] = createSignal(false, { ownedWrite: true });
  // What the editor opened with (or loaded since, `loadLatest`): a draft that differs from it is lost by a reload.
  const [openedWith, setOpenedWith] = createSignal(untrack(() => ({ title: title(), slug: slug(), summary: summary(), body: body() })), { ownedWrite: true });
  /**
   * Something a reload would lose (`shell/unsaved.ts` reads `data-unsaved`): a picture still uploading, or a change not
   * saved. A picture's Markdown put in while the body isn't focused fires no `input`, so it is read from the draft.
   */
  const unsavedNow = () => {
    if (uploading()) return true;
    const o = openedWith();
    return title() !== o.title || slug() !== o.slug || summary() !== o.summary || body() !== o.body || change() !== "" || replaces() !== "";
  };
  const s = useSend(t("wiki.docNotSaved"));
  const uid = `wke-${Math.random().toString(36).slice(2, 8)}`;
  /** The page's whole slug, its folder included. */
  const full = () => (folder ? `${folder}/${slug()}` : slug());

  // The page as it is now, when it is past the version this draft started from: refused with it, or seen arrive.
  const newer = createMemo<Row | null>(() => {
    const r = refused();
    if (r && Number(r.version) > base()) return r;
    const p = props.page;
    return !isNew && p && Number(p.version) > base() ? p : null;
  });

  // An archived page that holds this slug: a new page's, seen in the project's pages, or one the record refused.
  const archivedPage = createMemo<Row | null>(() => {
    const r = refusedArchived();
    if (r && str(r.slug) === full()) return r;
    if (!isNew) return null;
    return (props.pages?.() ?? []).find((p) => p.archived === true && str(p.slug) === full()) ?? null;
  });

  const problems = createMemo(() => ({
    slug: isNew ? slugProblem(slug(), folder) : "",
    title: title().trim() ? "" : t("wiki.needTitle"),
    summary: summary().trim() ? "" : t("wiki.needSummary"),
    change: isNew || change().trim() ? "" : t("wiki.needChange"),
  }));
  const show = (k: keyof ReturnType<typeof problems>) => (tried() || (k === "slug" && slugTyped() && slug() !== "") ? problems()[k] : "");

  /**
   * `over`: the version to write over, when it was just chosen; `unarchived`: the page was just brought back. A signal
   * written now reads its old value until the next flush, so both are passed in.
   */
  const save = async (over?: number, unarchived = false) => {
    setTried(true);
    const p = problems();
    if (p.slug || p.title || p.summary || p.change || (!unarchived && archivedPage())) return;
    if (uploading()) return s.setWhy(t("wiki.stillUploading"));
    const args: Record<string, unknown> = {
      ...scopeArgs(props.scope),
      slug: full(),
      title: title().trim(),
      summary: summary().trim(),
      body: body(),
      expected_version: isNew ? 0 : (over ?? base()),
      change_summary: isNew ? t("wiki.newDoc") : change().trim(),
      ...(replaces().trim() ? { superseded: replaces().trim() } : {}),
    };
    s.setWhy("");
    try {
      const a = await send("wiki.write", args).answer;
      if (a.ok) return props.onDone(full());
      const r = (a.rejected ?? {}) as Row;
      if (r.why === "wiki_archived") return setRefusedArchived(r);
      if (r.why === "wiki_conflict") {
        if (isNew) return s.setWhy(t("wiki.slugTaken"));
        setRefused(r);
        return;
      }
      if (r.why === "exists") return s.setWhy(t("wiki.slugTaken"));
      s.setWhy(plain(a.reason, t("wiki.docNotSaved")));
    } catch {
      s.setWhy(t("wiki.docNotSaved"));
    }
  };
  /** Whether a new page has words of its own that unarchiving would drop. */
  const drafted = () => isNew && !!(summary().trim() || body().trim());
  /** The archived page back in the wiki: a new page's draft gives way to it; an edit is saved once it is back. */
  const unarchive = async () => {
    const ok = await s.act("wiki.unarchive", { ...scopeArgs(props.scope), slug: full() });
    if (!ok) return;
    setRefusedArchived(null);
    if (isNew) props.onDone(full());
    else void save(undefined, true);
  };
  /** The newer version into the editor: the draft is dropped. */
  const loadLatest = () => {
    const n = newer();
    if (!n) return;
    const t = str(n.title) || title();
    setTitle(t);
    setSummary(str(n.summary));
    setBody(str(n.body));
    setOpenedWith({ title: t, slug: slug(), summary: str(n.summary), body: str(n.body) });
    setBase(Number(n.version));
    setRefused(null);
    setChange("");
  };
  /** The draft, written over the newer version. */
  const keepMine = () => {
    const n = newer();
    if (!n) return;
    const v = Number(n.version);
    setBase(v);
    setRefused(null);
    void save(v);
  };

  return (
    <form
      class="wk-ed"
      data-unsaved={unsavedNow() ? "" : undefined}
      aria-label={isNew ? heading : t("wiki.editWhat", { title: str(from.title) })}
      novalidate
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
      // A file dropped anywhere else on the form (its title, slug, summary, what changed) is never opened by the
      // browser in the tab, which would leave the draft behind. The body's own field takes its files first.
      onDragOver={(e) => {
        if (e.defaultPrevented || !hasFiles(e.dataTransfer)) return;
        e.preventDefault();
        if (e.dataTransfer) e.dataTransfer.dropEffect = "none";
      }}
      onDrop={(e) => {
        if (!e.defaultPrevented && hasFiles(e.dataTransfer)) e.preventDefault();
      }}
    >
      <PaneHead class="wk-edt" onHead={props.onHead}>
        {heading}
      </PaneHead>
      <Show when={archivedPage()}>
        {(a) => (
          <div class="wk-conf wk-archd" role="alert">
            <p>{isNew ? t("wiki.archivedTaken", { title: str(a().title) || full() }) : t("wiki.wasArchived")}</p>
            <div class="wk-acts">
              <button type="button" class="wk-btn sec wk-unarch" disabled={s.busy()} onClick={() => void unarchive()}>
                {drafted() ? t("wiki.unarchiveDrop") : t("wiki.unarchive")}
              </button>
            </div>
          </div>
        )}
      </Show>
      <Show when={newer()}>
        {(n) => (
          <div class="wk-conf" role="alert">
            <p>{t("wiki.changedTo", { n: String(Number(n().version)) })}</p>
            <div class="wk-acts">
              <button type="button" class="wk-btn sec wk-load" onClick={loadLatest}>
                {t("wiki.loadLatest")}
              </button>
              <button type="button" class="wk-btn sec wk-keep" onClick={keepMine}>
                {t("wiki.keepMine")}
              </button>
            </div>
          </div>
        )}
      </Show>
      <label class="wk-fld">
        <span class="wk-lb">{t("wiki.title")}</span>
        <input
          name="title"
          autocomplete="off"
          maxlength={TITLE_MOST}
          value={title()}
          aria-invalid={show("title") ? "true" : "false"}
          aria-describedby={`${uid}-t`}
          onInput={(e) => {
            const v = e.currentTarget.value;
            setTitle(v);
            if (isNew && !slugTyped()) setSlug(slugFrom(v));
          }}
        />
        <span id={`${uid}-t`} class="wk-err" aria-live="polite">
          {show("title")}
        </span>
      </label>
      <Show when={isNew}>
        <label class="wk-fld">
          <span class="wk-lb">{t("wiki.slug")}</span>
          <span class={{ "wk-slug": !!folder }}>
            <Show when={folder}>
              <span id={`${uid}-f`} class="wk-sp">
                {folder}/
              </span>
            </Show>
            <input
              name="slug"
              class="wk-mono"
              autocomplete="off"
              autocorrect="off"
              spellcheck="false"
              autocapitalize="off"
              maxlength={folder ? SLUG_MOST - folder.length - 1 : SLUG_MOST}
              value={slug()}
              aria-invalid={show("slug") ? "true" : "false"}
              aria-describedby={folder ? `${uid}-f ${uid}-s` : `${uid}-s`}
              onInput={(e) => {
                const v = e.currentTarget.value.toLowerCase();
                if (v !== e.currentTarget.value) e.currentTarget.value = v;
                setSlugTyped(true);
                setSlug(v);
                setRefusedArchived(null);
                s.setWhy("");
              }}
            />
          </span>
          <span id={`${uid}-s`} class="wk-err" aria-live="polite">
            {show("slug")}
          </span>
        </label>
      </Show>
      <label class="wk-fld">
        <span class="wk-lb">
          {t("wiki.summary")}
          <span class="wk-count num" aria-hidden="true">
            {summary().length}/{SUMMARY_MOST}
          </span>
        </span>
        <input
          name="summary"
          autocomplete="off"
          maxlength={SUMMARY_MOST}
          value={summary()}
          aria-invalid={show("summary") ? "true" : "false"}
          aria-describedby={`${uid}-m`}
          onInput={(e) => setSummary(e.currentTarget.value)}
        />
        <span id={`${uid}-m`} class="wk-err" aria-live="polite">
          {show("summary")}
        </span>
      </label>
      <div class="wk-fld">
        <span class="wk-lb" aria-hidden="true">
          {t("wiki.body")}
        </span>
        <MarkdownField
          scope={props.scope}
          slug={() => (isNew ? full() : str(from.slug))}
          pages={() => props.pages?.() ?? []}
          value={body}
          onInput={(v) => {
            setBody(v);
            if (uploading()) s.setWhy("");
          }}
          onBusy={setUploading}
          id={uid}
        />
      </div>
      <Show when={!isNew}>
        <label class="wk-fld">
          <span class="wk-lb">{t("wiki.whatChanged")}</span>
          <input
            name="change"
            autocomplete="off"
            value={change()}
            aria-invalid={show("change") ? "true" : "false"}
            aria-describedby={`${uid}-c`}
            onInput={(e) => setChange(e.currentTarget.value)}
          />
          <span id={`${uid}-c`} class="wk-err" aria-live="polite">
            {show("change")}
          </span>
        </label>
        <label class="wk-fld">
          <span class="wk-lb">
            {t("wiki.replaces")}
            <span class="wk-opt">{t("wiki.optional")}</span>
          </span>
          <input name="replaces" autocomplete="off" placeholder={t("wiki.replacesHint")} value={replaces()} onInput={(e) => setReplaces(e.currentTarget.value)} />
        </label>
      </Show>
      <Show when={s.why()}>
        <p class="wk-why" role="alert">
          {s.why()}
        </p>
      </Show>
      <div class="wk-acts end">
        <button type="button" class="wk-btn sec" onClick={() => props.onCancel()}>
          {t("wiki.w.cancel")}
        </button>
        <button type="submit" class="wk-btn pri wk-save">
          {t("wiki.w.save")}
        </button>
      </div>
    </form>
  );
}

// ------------------------------------------------------------------ history

function History(props: { scope: WikiScope; slug: string; version: () => number; pages: () => readonly Row[] }): JSX.Element {
  const [revs, setRevs] = createSignal<Row[] | null>(null, { ownedWrite: true });
  const [failed, setFailed] = createSignal(false, { ownedWrite: true });
  const [open, setOpen] = createSignal<number | null>(null, { ownedWrite: true });
  createEffect(
    () => props.version(),
    () => {
      let live = true;
      setFailed(false);
      read<{ revisions?: Row[] }>("wiki.history", { ...scopeArgs(props.scope), slug: props.slug, limit: 50, bodies: true })
        .then((r) => live && setRevs(r.revisions ?? []))
        .catch(() => live && setFailed(true));
      return () => {
        live = false;
      };
    },
  );
  return (
    <section class="wk-hist" aria-labelledby="wk-ht">
      <h3 id="wk-ht">{t("wiki.history")}</h3>
      <Show when={!failed()} fallback={<p class="wk-nil">{t("wiki.historyFailed")}</p>}>
        <ol class="wk-revs">
          <For each={revs() ?? []} keyed={(r) => Number(r.version)}>
            {(r) => {
              const v = () => Number(r().version);
              return (
                <li>
                  <button type="button" class="wk-rev" aria-expanded={open() === v() ? "true" : "false"} onClick={() => setOpen((o) => (o === v() ? null : v()))}>
                    <span class="wk-v num">v{v()}</span>
                    <span class="wk-rc">{str(r().change_summary)}</span>
                    <span class="wk-rm">
                      <span class="wk-rw">
                        <Who actor={r().updated_by} />
                      </span>
                      <Show when={Number(r().created_at)}>
                        {" "}
                        <span class="num">{when(ago(Number(r().created_at), now()))}</span>
                      </Show>
                    </span>
                    <Ic i="i-chev" class="ic wk-chv" />
                  </button>
                  <Show when={str(r().superseded)}>
                    <p class="wk-sup">
                      <b>{t("wiki.replaced")}</b> {str(r().superseded)}
                    </p>
                  </Show>
                  <Show when={open() === v()}>
                    <div class="wk-old">
                      <p class="wk-sum">
                        <bdi>{str(r().summary)}</bdi>
                      </p>
                      <WikiBody scope={props.scope} slug={props.slug} body={str(r().body)} pages={props.pages} id={`wk-h${v()}`} backlinks={false} />
                    </div>
                  </Show>
                </li>
              );
            }}
          </For>
        </ol>
      </Show>
    </section>
  );
}

// ------------------------------------------------------------------ a page

/** The one note line a page that is not fresh shows under its title. */
const NOTE: Readonly<Record<Freshness, string>> = {
  fresh: "",
  get aging() { return t("wiki.note.aging"); },
  get stale() { return t("wiki.note.stale"); },
  get needs_review() { return t("wiki.note.review"); },
};

/** What a page's controls share with the bar: its mode, the flag form, and the line a refusal is said in. */
interface PageState {
  mode: () => "read" | "edit" | "history" | "about";
  setMode: (m: "read" | "edit" | "history" | "about") => void;
  flagging: () => boolean;
  setFlagging: (on: boolean) => void;
  acts: ReturnType<typeof useSend>;
}

/** The focus back on the bar's "More" once the flag form closes, else the page's title (ruling 11). */
function focusMore(): void {
  requestAnimationFrame(() => {
    const to = document.querySelector<HTMLElement>(".wk .wk-bar .wk-more") ?? document.getElementById("wk-dt") ?? document.getElementById("wk-ovt");
    to?.focus();
  });
}

/** The one note line of a page that is archived or not fresh (a sub-wiki's overview says it on the sub-wiki's screen). */
function Notes(props: { page: Row; of?: string; paths?: boolean }): JSX.Element {
  const f = () => freshness(props.page, now());
  return (
    <>
      <Show when={props.page.archived}>
        <p class="wk-note">
          <Ic i="i-book" class="ic" />
          <span>
            <Show when={props.of}>
              <span class="wk-nof">{props.of} </span>
            </Show>
            {t("wiki.archivedNote")}
          </span>
        </p>
      </Show>
      <Show when={!props.page.archived && NOTE[f()]}>
        <div class="wk-note" data-f={f()}>
          <Ic i={f() === "aging" ? "i-clock" : f() === "stale" ? "i-flag" : "i-diff"} class="ic" />
          <div>
            <p>
              <Show when={props.of}>
                <span class="wk-nof">{props.of} </span>
              </Show>
              {NOTE[f()]}
            </p>
            <Show when={str(props.page.stale_reason)}>
              <p class="wk-nr">{str(props.page.stale_reason)}</p>
            </Show>
            {/* The watched paths that changed: a project's wiki watches its files; a contact's watches none. */}
            <Show when={props.paths !== false && props.page.needs_review && ((props.page.review_paths as string[] | undefined) ?? []).length}>
              <ul class="wk-paths">
                <For each={(props.page.review_paths as string[] | undefined) ?? []}>{(path) => <li class="wk-mono">{path}</li>}</For>
              </ul>
            </Show>
          </div>
        </div>
      </Show>
    </>
  );
}

/** "Flag as out of date": what is out of date, sent with the page's slug; Escape or a flag sends the focus back. */
function FlagForm(props: { scope: WikiScope; slug: string; state: PageState }): JSX.Element {
  const [reason, setReason] = createSignal("", { ownedWrite: true });
  const s = props.state.acts;
  const close = () => {
    props.state.setFlagging(false);
    focusMore();
  };
  const flag = async () => {
    const why = reason().trim();
    if (!why) return s.setWhy(t("wiki.sayOutdated"));
    if (await s.act("wiki.flag_stale", { ...scopeArgs(props.scope), slug: props.slug, reason: why })) {
      setReason("");
      close();
    }
  };
  return (
    <form
      id="wk-ff"
      class="wk-ff"
      aria-label={t("wiki.flagLabel")}
      onSubmit={(e) => {
        e.preventDefault();
        void flag();
      }}
    >
      <input
        name="reason"
        autocomplete="off"
        aria-label={t("wiki.whatOutdated")}
        placeholder={t("wiki.whatOutdatedAsk")}
        value={reason()}
        ref={(el) => queueMicrotask(() => el.focus())}
        onInput={(e) => {
          setReason(e.currentTarget.value);
          s.setWhy("");
        }}
        onKeyDown={(e) => {
          if (e.key !== "Escape") return;
          e.preventDefault();
          e.stopPropagation();
          close();
        }}
      />
      <button type="submit" class="wk-btn pri" disabled={s.busy()}>
        {t("wiki.flag")}
      </button>
    </form>
  );
}

/** "About this doc": what the desktop says round a title (the phone's page end, and a sub-wiki's overview). */
function About(props: { page: Row; title?: string; rules?: boolean }): JSX.Element {
  const slug = () => str(props.page.slug);
  const at = () => updatedAt(props.page);
  const who = useWho(() => props.page.updated_by);
  return (
    <section class="wk-about" aria-labelledby="wk-abt">
      <h3 id="wk-abt">{props.title ?? t("wiki.about")}</h3>
      <dl>
        <div>
          <dt>{t("wiki.place")}</dt>
          <dd aria-label={placeWords(folderOf(slug())).whole}>{placeWords(folderOf(slug())).shown}</dd>
        </div>
        <Show when={at()}>
          <div>
            <dt>{t("wiki.updated")}</dt>
            <dd class="num">{at()}</dd>
          </div>
        </Show>
        <Show when={who()}>
          <div class="wk-abr">
            <dt>{t("wiki.updatedBy")}</dt>
            <dd class="wk-abw">
              <bdi>{who()}</bdi>
            </dd>
          </div>
        </Show>
        <Show when={props.page.pinned || (props.rules !== false && isRules(slug()))}>
          <div>
            <dt>{t("wiki.pinned")}</dt>
            <dd>{t("wiki.w.yes")}</dd>
          </div>
        </Show>
      </dl>
    </section>
  );
}

function Page(props: {
  scope: WikiScope;
  page: () => Row | null;
  pages: () => readonly Row[];
  loaded: () => boolean;
  onCreate: (slug: string) => void;
  onHeadings: (outline: OutlineEntry[]) => void;
  onHead: OnHead;
  state: PageState;
  phone: boolean;
  onSearch: () => void;
}): JSX.Element {
  const s = props.state.acts;
  // The page as last seen: a row the copy drops for a moment while it reloads leaves the page, and an edit with its
  // draft, where they are rather than closing them.
  let last: Row | null = null;
  const seen = createMemo<Row | null>(() => {
    const now = props.page();
    if (now) last = now;
    return now ?? last;
  });
  const p = () => seen() ?? ({} as Row);
  const slug = () => str(p().slug);
  const body = () => withoutTitle(str(p().body), str(p().title));

  return (
    <Show
      when={seen()}
      fallback={
        // Said only once the wiki has loaded: never while its rows are still on their way (Review 1 P2-3).
        <Show when={props.loaded()}>
          <div class="wk-gone" role="status">
            <p>{t("wiki.noDocHere")}</p>
            <button type="button" class="wk-btn sec" onClick={() => props.onSearch()}>
              {props.phone ? t("wiki.allDocs") : t("wiki.searchDocs")}
            </button>
          </div>
        </Show>
      }
    >
      <Show
        when={props.state.mode() !== "edit"}
        fallback={<Editor scope={props.scope} page={seen()} pages={props.pages} onHead={props.onHead} onDone={() => props.state.setMode("read")} onCancel={() => props.state.setMode("read")} />}
      >
        <article class="wk-doc" aria-labelledby="wk-dt">
          <header class="wk-dh">
            {/* On the phone the bar holds the title (ruling 51). */}
            <Show when={!props.phone}>
              <PaneHead id="wk-dt" onHead={props.onHead}>
                {str(p().title)}
              </PaneHead>
            </Show>
            <p class="wk-sum">
              <bdi>{str(p().summary)}</bdi>
            </p>
            {/* On the phone "About this doc" says it, at the doc's end. */}
            <Show when={!props.phone}>
              <Updated page={p()} />
            </Show>
          </header>
          <Notes page={p()} paths={projectOnly(props.scope)} />
          <Show when={props.state.flagging() && !p().archived}>
            <FlagForm scope={props.scope} slug={slug()} state={props.state} />
          </Show>
          <Show when={s.why()}>
            <p class="wk-why" role="alert">
              {s.why()}
            </p>
          </Show>
          <Show
            when={props.state.mode() === "history"}
            fallback={
              <WikiBody
                scope={props.scope}
                slug={slug()}
                body={body()}
                pages={props.pages}
                onCreate={props.onCreate}
                onHeadings={props.onHeadings}
                id={`wk-${slug().replaceAll("/", "-").replaceAll(".", "_")}`}
              />
            }
          >
            <History scope={props.scope} slug={slug()} version={() => Number(p().version)} pages={props.pages} />
          </Show>
          {/* The phone says at the page's end what the desktop says round its title. */}
          <Show when={props.phone}>
            <About page={p()} rules={projectOnly(props.scope)} />
          </Show>
        </article>
      </Show>
    </Show>
  );
}

/** "On this doc": the doc's headings, as a 200px column in the margin or as a menu in the bar (slice Wiki 5). */
function goToHeading(id: string): void {
  const h = [...document.querySelectorAll<HTMLElement>(".wk .wk-pane [data-anchor]")].find((e) => e.dataset.anchor === id);
  if (!h) return;
  const reduced = lessMotion();
  h.scrollIntoView({ behavior: reduced ? "auto" : "smooth", block: "start" });
  h.focus({ preventScroll: true });
}

// ------------------------------------------------------------------ the list

/** A page's row: 32px on the desktop, the title and its ending; on the phone 56px, the title over the summary. */
function PageRow(props: { scope: WikiScope; page: Row; current: boolean; depth: number; phone: boolean; onPick: (slug: string) => void }): JSX.Element {
  const slug = () => str(props.page.slug);
  return (
    <a
      class="wk-row"
      href={hashOf(wikiPlace(props.scope, { slug: slug() }))}
      style={{ "--wk-step": String(stepOf(props.depth)) }}
      data-fixed={projectOnly(props.scope) && isRules(slug()) ? "" : undefined}
      aria-current={props.current ? "page" : undefined}
      title={str(props.page.title)}
      onClick={(e) => {
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
        e.preventDefault();
        props.onPick(slug());
      }}
    >
      <span class="wk-rt">
        <span class="wk-rn">{str(props.page.title)}</span>
        <Show when={props.phone}>
          <span class="wk-rs">
            <bdi>{str(props.page.summary)}</bdi>
          </span>
        </Show>
      </span>
      <Marks page={props.page} word={props.phone} rules={projectOnly(props.scope)} />
    </a>
  );
}

/** What the list's parts share. */
interface ListCtx {
  scope: WikiScope;
  current: () => string | null;
  isOpen: (path: string) => boolean;
  toggle: (path: string, on: boolean) => void;
  facts: () => ReadonlyMap<string, FolderFacts>;
  pageOn: (p: Row) => boolean;
  onPick: (slug: string) => void;
  onFolder: () => void;
  phone: boolean;
}

/**
 * A nested sub-wiki (desktop): its name, the row itself, opens its screen and opens it in place; a 32px chevron at the
 * row's end only opens or closes it. No folder icon, no count, no guide lines. A closed one that holds what is on show
 * has its name in the name weight.
 */
function Nest(props: { folder: Folder<Row>; depth: number; ctx: ListCtx }): JSX.Element {
  const path = () => props.folder.path;
  const on = () => props.ctx.isOpen(path());
  const holds = () => !!props.ctx.current() && (props.ctx.current()! + "/").startsWith(path() + "/");
  const here = () => props.ctx.current() === path();
  return (
    <li class="wk-nest" data-open={on() ? "" : undefined}>
      <div class="wk-nr" style={{ "--wk-step": String(stepOf(props.depth)) }} data-holds={holds() && !on() ? "" : undefined} data-current={here() ? "" : undefined}>
        <FolderLink scope={props.ctx.scope} folder={path()} class="wk-nn" title={props.folder.name} current={here()} onOpen={() => (props.ctx.toggle(path(), true), props.ctx.onFolder())}>
          <span class="wk-nt">{props.folder.name}</span>
        </FolderLink>
        <button type="button" class="wk-nc" aria-expanded={on() ? "true" : "false"} data-tip={on() ? t("wiki.w.close") : t("wiki.w.open")} aria-label={`${on() ? t("wiki.w.close") : t("wiki.w.open")} ${props.folder.name}`} onClick={() => props.ctx.toggle(path(), !on())}>
          <Ic i="i-chev" class="ic wk-chv" />
        </button>
      </div>
      <Show when={on()}>
        <ul class="wk-list">
          <Inside folder={props.folder} depth={props.depth + 1} ctx={props.ctx} />
        </ul>
      </Show>
    </li>
  );
}

/** What a sub-wiki holds, as rows: its sub-wikis first, then its pages. */
function Inside(props: { folder: Folder<Row>; depth: number; ctx: ListCtx }): JSX.Element {
  return (
    <>
      <For each={props.folder.folders} keyed={(f) => f.path}>
        {(f) =>
          props.ctx.phone ? (
            <li>
              <FolderLink scope={props.ctx.scope} folder={f().path} class="wk-row wk-prow" title={f().name} onOpen={props.ctx.onFolder}>
                <span class="wk-rt">
                  <span class="wk-rn">{f().name}</span>
                  <span class="wk-rs">{holdsWords(props.ctx.facts().get(f().path))}</span>
                </span>
                <Ic i="i-chev" class="ic wk-chv" />
              </FolderLink>
            </li>
          ) : (
            <Nest folder={f()} depth={props.depth} ctx={props.ctx} />
          )
        }
      </For>
      <For each={listedPages(props.folder)} keyed={(p) => str(p.id)}>
        {(p) => (
          <li>
            <PageRow scope={props.ctx.scope} page={p()} current={props.ctx.pageOn(p())} depth={props.depth} phone={props.ctx.phone} onPick={props.ctx.onPick} />
          </li>
        )}
      </For>
    </>
  );
}

/**
 * A top-level sub-wiki's section: its heading row is the link to its screen and, at its end, a chevron of the tap size
 * that opens or closes it in place (as a nested one's, `Nest`). Every section starts closed, except one on the way to
 * what is on show; the member's opens and closes are kept on the device (`nestOpen`, `pill.wiki.open/shut.<scope>`).
 */
function Section(props: { folder: Folder<Row>; ctx: ListCtx }): JSX.Element {
  const path = () => props.folder.path;
  const id = () => `wk-s-${path().replace(/[^a-z0-9]+/gi, "-")}`;
  const listId = () => `${id()}-l`;
  const on = () => props.ctx.isOpen(path());
  const holds = () => onWay(path(), props.ctx.current());
  const here = () => props.ctx.current() === path();
  const empty = () => !props.folder.folders.length && !listedPages(props.folder).length;
  return (
    <section class="wk-sec" aria-labelledby={id()} data-open={on() ? "" : undefined}>
      <div class="wk-shr" data-holds={holds() && !on() ? "" : undefined} data-current={here() ? "" : undefined}>
        <h2 class="wk-sh">
          <FolderLink id={id()} scope={props.ctx.scope} folder={path()} class="wk-shl" current={here()} title={props.folder.name} onOpen={() => {
              // On a phone the name pushes the sub-wiki's screen: the list behind it stays as the member left it.
              if (!props.ctx.phone) props.ctx.toggle(path(), true);
              props.ctx.onFolder();
            }}>
            <span class="wk-nt">{props.folder.name}</span>
          </FolderLink>
        </h2>
        <button type="button" class="wk-nc" aria-expanded={on() ? "true" : "false"} aria-controls={on() ? listId() : undefined} data-tip={on() ? t("wiki.w.close") : t("wiki.w.open")} aria-label={`${on() ? t("wiki.w.close") : t("wiki.w.open")} ${props.folder.name}`} onClick={() => props.ctx.toggle(path(), !on())}>
          <Ic i="i-chev" class="ic wk-chv" />
        </button>
      </div>
      <Show when={on()}>
        <Show when={!empty()} fallback={<p id={listId()} class="wk-nil">{t("wiki.noDocs")}</p>}>
          <ul id={listId()} class="wk-list">
            <Inside folder={props.folder} depth={0} ctx={props.ctx} />
          </ul>
        </Show>
      </Show>
    </section>
  );
}

// ------------------------------------------------------------------ the screen

/**
 * A wiki's screen: a project's (`scope.kind === "project"`), or a contact's (`"contact"`), the same engine. What only a
 * project's wiki has (Hive Review, Playbooks, watched paths, the fixed Rules page) is left out of a contact's, which
 * stands under the contact's page in the Assistant.
 */
export function Wiki(props: { scope: WikiScope }): JSX.Element {
  // What only a project's wiki has: Hive Review, the Playbooks folder, watched paths and the fixed Rules page.
  const isProject = () => projectOnly(props.scope);
  const hiveProject = () => (props.scope.kind === "project" ? props.scope.project : null);
  const contactId = () => (props.scope.kind === "contact" ? props.scope.contact : null);
  const contactRow = useRow("contact", contactId);
  // The contact's own page in the Assistant, and its name as the trail says it: "You" for the owner.
  const owner = () => str((contactRow()?.access as Row | undefined)?.tier) === "owner";
  const contactName = () => (owner() ? t("wiki.w.you") : str(contactRow()?.name) || t("wiki.contact"));
  /**
   * The contact's page this wiki was opened from, kept while the wiki is walked (a doc, a link, a sub-wiki): theirs by
   * id, or (yours) the channel's page it came from (`you-<n>`). Read from the tab's Back stack, past every screen of this
   * wiki behind the one shown (`beforeFlow`): a reload keeps the stack (`hydrate`, route.ts), so a doc any number of
   * screens into the wiki still goes back to that page. None for a wiki opened by its address (a new tab, a link from
   * outside): the contact's own page then stands above it.
   */
  const origin = createMemo<{ key: string; place: Place } | null>((prev) => {
    const id = contactId();
    if (!id) return null;
    const p = beforeFlow((at) => at.screen.kind === "wiki" && at.screen.contact === id);
    const sel = p?.screen.kind === "assistant" && p.screen.tab === "approved" ? (p.screen.sel ?? "") : null;
    if (p && sel !== null && (sel === id || (owner() && /^you-\d+$/.test(sel)))) return { key: id, place: p };
    return prev?.key === id ? prev : null;
    // Equal while it is the same page: read anew on every move inside the wiki, and the trail is not said again for it.
  }, { equals: (a, b) => a?.key === b?.key && (a && hashOf(a.place)) === (b && hashOf(b.place)) });
  const contactPage = () => origin()?.place ?? contactPagePlace(contactId() ?? "", owner());
  /** The bar's name for a contact's wiki: "Your wiki", "Mara Lind’s wiki", as a group's member rows name it. */
  const wikiTitle = () => (owner() ? t("wiki.yourWiki") : t("wiki.wikiOf", { name: contactName() }));
  /**
   * Why a contact's address has no wiki to show, once the copy has caught up: no such contact, a blocked one, or a group
   * (it uses its people's wikis); the hub refuses every write and read there. Empty while there is a wiki.
   */
  const unavailable = (): string => {
    if (isProject() || !status()?.caughtUp) return "";
    const c = contactRow();
    // `undefined`: the row is not read yet (never a missing contact); `null`: there is none.
    if (c === undefined) return "";
    if (c === null) return t("wiki.noContact");
    // A group first: blocked or not, it has no wiki of its own to unblock (S2 Polish M1).
    if (hubGroup(c)) return t("wiki.groupsUse");
    // Their docs stay until they are removed: unblocking opens them again (the hub says it so too).
    if (str((c.access as Row | undefined)?.tier) === "blocked") return t("wiki.unblockTo", { name: contactName() });
    return "";
  };
  const loadedList = useRowsLoaded("wiki_page", () => wikiRows(props.scope));
  const all = loadedList.rows;
  // `loaded`: there is something to draw. `settled`: the copy has caught up, so a missing page or sub-wiki is really
  // missing; a not-found state waits for it and never flashes while the rows come in (Review 1 P2-3).
  const loaded = () => loadedList.loaded() || all().length > 0;
  const settled = () => loadedList.loaded();
  const online = () => status()?.line === "open";
  const [query, setQuery] = createSignal("", { ownedWrite: true });
  const [archived, setArchived] = createSignal(false, { ownedWrite: true });
  // A new page being made: at the top, in a sub-wiki (`into`), or a playbook; `at`: the slug a link to a page not made
  // yet named.
  const [making, setMaking] = createSignal<"" | "page" | "playbook">("", { ownedWrite: true });
  const [at, setAt] = createSignal("", { ownedWrite: true });
  const [into, setInto] = createSignal("", { ownedWrite: true });
  // The nested sub-wikis the member closed and opened, kept on this device for each wiki (A19 point 14): a project's by
  // its id as ever, a contact's by `contact:<id>`, so the two never share.
  const key = () => scopeKey(props.scope);
  const [shut, setShut] = createSignal<ReadonlySet<string>>(readShut(store(), untrack(key)), { ownedWrite: true });
  const [opens, setOpens] = createSignal<ReadonlySet<string>>(readKept(store(), openKey(untrack(key))), { ownedWrite: true });
  let keptFor = untrack(key);
  createEffect(
    key,
    (p) => {
      if (p === keptFor) return;
      keptFor = p;
      setShut(readShut(store(), p));
      setOpens(readKept(store(), openKey(p)));
    },
  );
  const keep = (next: { open: ReadonlySet<string>; shut: ReadonlySet<string> }) => {
    setShut(next.shut);
    setOpens(next.open);
    writeShut(store(), key(), next.shut);
    writeKept(store(), openKey(key()), next.open);
  };

  // The Wiki's own pane, measured: its breakpoints are the pane's, not the window's (slices Wiki 4 and 5).
  const [paneW, setPaneW] = createSignal(0, { ownedWrite: true });
  let ro: ResizeObserver | undefined;
  onCleanup(() => ro?.disconnect());
  const measure = (el: HTMLElement) => {
    if (typeof ResizeObserver !== "function") return;
    (ro = new ResizeObserver(([e]) => e && setPaneW(Math.floor(e.contentRect.width)))).observe(el);
  };
  const layout = createMemo(() => wikiLayout(paneW()));
  const narrow = () => !phone() && !layout().list;
  const tocColumn = () => !phone() && layout().tocColumn;
  const [pagesOpen, setPagesOpen] = createSignal(false, { ownedWrite: true });

  // A sub-wiki's overview page (`runbooks/index`) has no screen of its own: its address opens the sub-wiki's
  // (UNIFIED_SPEC 7.9, Addresses: "The overview page's address opens the same screen").
  const slug = () => {
    const s = shownScreen();
    return s.kind === "wiki" && s.slug && !isOverview(s.slug) ? s.slug : null;
  };
  // The sub-wiki whose screen is open (`""`: the top of the wiki), or null.
  const folder = () => {
    const s = shownScreen();
    if (s.kind !== "wiki") return null;
    if (s.slug) return isOverview(s.slug) ? folderOf(s.slug) : null;
    return s.folder !== undefined ? s.folder : null;
  };
  const searching = () => !!query().trim();
  const visible = createMemo(() => all().filter((p) => archived() || !p.archived));
  const archivedCount = () => all().filter((p) => p.archived).length;
  const tree = createMemo(() => topicTree(visible(), isProject(), isProject()));
  const listed = createMemo(() => treeOrder(tree()));
  const facts = createMemo(() => folderFacts(tree(), (p) => wantsLook(freshness(p, now()))));
  const found = createMemo(() => searchWiki(visible(), query()));
  // The page beside the list: the one in the address, else (not on a phone) the first listed.
  const open = createMemo<Row | null>(() => {
    const s = slug();
    if (s) return all().find((p) => p.slug === s) ?? null;
    if (phone() || folder() !== null) return null;
    return listed()[0] ?? (isProject() ? all().find((p) => isRules(p.slug)) : undefined) ?? all().find((p) => !p.archived) ?? null;
  });
  /** What is on show: the page's slug or the sub-wiki's path. */
  const current = () => (making() ? null : (slug() ?? folder() ?? (open() ? str(open()!.slug) : null)));
  const empty = () => loaded() && all().length === 0 && !making();
  const pane = () => !phone() || !!making() || !!slug() || folder() !== null;

  // What the open page's controls share with the bar; put back to reading when another page opens.
  const [mode, setMode] = createSignal<"read" | "edit" | "history" | "about">("read", { ownedWrite: true });
  const [flagging, setFlagging] = createSignal(false, { ownedWrite: true });
  const acts = useSend(t("wiki.notDone"));
  const state: PageState = { mode, setMode, flagging, setFlagging, acts };
  const page = () => open();
  // The open page as the bar reads it: the last one while it goes (its contact removed with its docs, or it archived
  // away), so what the bar computes in that same flush never reads a `<Show>` gone false, which throws and halts every
  // later redraw (Review 2, n4). Never another page's start: the bar draws one only while `page()` is a row, and then
  // this is it.
  const barPage = createMemo<Row | null>((prev) => page() ?? prev ?? null);
  const bp = () => barPage() ?? ({} as Row);
  // "On this doc": the headings the open doc's body drew, as it publishes them (Review 1 P1-4, P2-2).
  const [heads, setHeads] = createSignal<OutlineEntry[]>([], { ownedWrite: true });
  const toc = () => (page() && mode() === "read" ? heads() : []);
  // The open sub-wiki's overview page, when it has one: its own actions sit in the sub-wiki's "More" (Hive, P2-4).
  const overview = createMemo<Row | null>(() => {
    const f = folder();
    return f ? folderIndex(all(), f) : null;
  });
  // The overview page however it stands, archived too (Review 2, M-a): an archived overview's history and "Unarchive
  // the overview" stay in the sub-wiki's More, and its note on the screen. Its words (the lead, the editor) read the
  // live one alone (`overview`).
  const overviewPage = createMemo<Row | null>(() => {
    const f = folder();
    return f ? (all().find((p) => str(p.slug) === `${f}/index`) ?? null) : null;
  });

  /** The bar's name for what the pane shows: the doc's title, the sub-wiki's name, or what is being made. */
  const barName = () => {
    if (making()) return making() === "playbook" ? t("wiki.newPlaybook") : t("wiki.newDoc");
    const f = folder();
    return f === null ? str(bp().title) : f ? subName(f) : t("wiki.allDocs");
  };
  // The pane's own heading, and the one the pane has scrolled past. The bar says the name only then: while the heading
  // is on screen it is the title, so the name is never said twice.
  const [head, setHead] = createSignal<HTMLElement | null>(null, { ownedWrite: true });
  const [past, setPast] = createSignal<{ head: HTMLElement; of: string } | null>(null, { ownedWrite: true });
  // The heading drawn now: read at once, where the signal says its old value until the next flush. An old doc's heading
  // and the new one's swap in one flush, in either order, so one that goes clears this only while it is still its own.
  let headNow: HTMLElement | null = null;
  const onHead: OnHead = (el, drawn) => {
    if (!drawn && headNow !== el) return;
    headNow = drawn ? el : null;
    setHead(headNow);
  };
  // What the heading names: a sub-wiki's screen opened from another keeps the element and changes the name in it.
  const shownNow = createMemo(() => `${key()}\u0000${making()}\u0000${current() ?? ""}`);
  createEffect(
    () => [head(), shownNow()] as const,
    ([el, of]) => {
      if (!el || typeof IntersectionObserver !== "function") return undefined;
      const io = new IntersectionObserver(
        (es) => {
          const e = es[es.length - 1];
          if (e) setPast(!e.isIntersecting && e.boundingClientRect.top < (e.rootBounds?.top ?? 0) ? { head: el, of } : null);
        },
        { root: el.closest(".wk-pane"), rootMargin: "-8px 0px 0px 0px" },
      );
      io.observe(el);
      return () => io.disconnect();
    },
  );
  /** Whether the pane's heading is on show: true from a new one's first frame, so opening a doc never flashes its name. */
  const headSeen = () => {
    const el = head();
    if (!el || typeof IntersectionObserver !== "function") return false;
    const p = past();
    return !(p && p.head === el && p.of === shownNow());
  };

  let paneEl: HTMLElement | undefined;
  /** The Wiki's own root (`.main.wk`): the screen ⌘F is asked of (kit/findInDoc.ts). */
  let wkEl: HTMLElement | undefined;
  /**
   * Find in doc (Wave N9a): while a doc, its history or a sub-wiki's screen is read; never while one is being written,
   * on the phone's list, or under the Docs sheet. As it stops, an open Find closes (WikiFindBar.tsx).
   */
  const canFindInDoc = () => pane() && !making() && !empty() && !unavailable() && mode() !== "edit" && !(narrow() && pagesOpen());
  const find = useWikiFind({
    root: () => wkEl,
    pane: () => paneEl,
    can: canFindInDoc,
    doc: () => `${key()}\u0000${current() ?? ""}`,
  });
  const top = () => paneEl?.scrollTo?.({ top: 0 });
  const pick = (s: string) => {
    setMaking("");
    setPagesOpen(false);
    go(wikiPlace(props.scope, { slug: s }));
    // Picking a page moves the focus to its title on both frames (ruling 11): an overview's is its sub-wiki's screen,
    // titled `#wk-ovt` (Review 2, M-d).
    land(isOverview(s) ? "wk-ovt" : "wk-dt");
  };
  const toList = () => {
    setMaking("");
    go(wikiPlace(props.scope));
  };
  // A contact's wiki stands under the contact's page it was opened from, which its address alone does not say (yours: `origin`).
  createEffect(
    () => (contactId() ? { at: wikiPlace(props.scope), up: contactPage(), name: contactName() } : null),
    (x) => (x ? sayAbove(x.at, [{ to: x.up, label: x.name }]) : undefined),
  );
  /** The screens above: the list stands beside a doc while the pane has the room for it. A doc being written has no address. */
  const Trail = (bar: { shape: "inline" | "stacked"; room?: "tight" }) => (
    <Show
      when={making()}
      fallback={<ScreenTrail shape={bar.shape} room={bar.room} frame={() => ({ wiki: !phone() && !narrow() })} />}
    >
      <ScreenTrail shape={bar.shape} room={bar.room} at={() => wikiPlace(props.scope)} here={() => [{ to: wikiPlace(props.scope), run: () => (phone() ? toList() : setMaking("")) }]} />
    </Show>
  );
  const startNew = (kind: "page" | "playbook", target = "", inFolder = "") => {
    setAt(target);
    setInto(kind === "playbook" ? PLAYBOOKS : inFolder);
    setMaking(kind);
    setPagesOpen(false);
    if ((slug() || folder() !== null) && phone()) go(wikiPlace(props.scope));
    queueMicrotask(top);
  };
  /** New doc: in the sub-wiki whose screen is open, else at the top. A playbook only in a project's Playbooks. */
  const newPage = () => {
    const f = folder();
    return isProject() && f === PLAYBOOKS ? startNew("playbook") : startNew("page", "", f ?? "");
  };
  const newIn = (f: string) => (isProject() && f === PLAYBOOKS ? startNew("playbook") : startNew("page", "", f));
  /** A link to a page not made yet, followed: that page, made at the slug it names. */
  const createAt = (s: string) => startNew("page", s);
  const searchPages = () => {
    if (phone()) return toList();
    if (narrow()) setPagesOpen(true);
    queueMicrotask(() => document.querySelector<HTMLInputElement>(".wk-search input")?.focus());
  };

  /** The page on show, by its slug: the one in the address, or the wiki's default page beside the list. */
  const shownSlug = () => slug() ?? (folder() === null && !phone() && open() ? str(open()!.slug) : null);
  // Another page or sub-wiki opened leaves the editor and the flag form; opened by its address, the sub-wikis it sits
  // in open (a member's close of one is undone by opening something inside it). `go()` hands over a new place even for
  // the same address, and an effect runs on every set: re-picking the page being edited (its own row, or the default
  // page's) must not drop the draft (Review 1 P1-3), so it acts only when what is shown changed.
  createEffect(
    () => [shownSlug(), folder()] as const,
    (v, was) => {
      if (!addressChanged(v, was)) return;
      const [s, f] = v;
      if (untrack(making) && (s || f !== null)) setMaking("");
      setMode("read");
      setFlagging(false);
      setHeads([]);
      acts.setWhy("");
      // What opens starts at its own top: the pane stays from doc to doc, and with it how far down the last one was read.
      // A link to a heading goes there after this, in a frame of its own (WikiBody.tsx).
      top();
      if (s || f) {
        const next = opened(untrack(shut), s ?? f ?? "", !s);
        if (next) keep({ open: untrack(opens), shut: next });
      }
    },
  );

  const ctx: ListCtx = {
    get scope() {
      return props.scope;
    },
    current,
    isOpen: (path) => nestOpen(path, current(), opens(), shut()),
    toggle: (path, on) => keep(toggled(path, on, opens(), shut())),
    facts,
    pageOn: (p) => !making() && !phone() && str(open()?.id) === str(p.id),
    onPick: pick,
    onFolder: () => setPagesOpen(false),
    get phone() {
      return phone();
    },
  };

  // The open doc's pin on its project's sidebar (a project's wiki alone): apart from its prompt pin ("Pin to top of
  // Wiki", `wiki.pin`) and from `fixed`, so Rules pins to the sidebar freely.
  const views = useViews();
  const sidebarPin = createMemo(() => {
    const p = page();
    const project = hiveProject();
    return p && project && str(p.id) ? wikiPinOf(views(), str(p.id), project) : null;
  });
  /** "Pin to sidebar" or "Unpin from sidebar" for the open doc, when its wiki is a project's and it may show. */
  const sidebarItem = (p: Row, off: boolean): MenuLine | null => {
    if (!isProject() || !str(p.id)) return null;
    const state = wikiPinState(sidebarPin(), p.archived === true);
    if (!state.shown) return null;
    return { value: "sidebar", label: state.pinned ? t("wiki.unpinSide") : t("wiki.pinSide"), disabled: off };
  };

  /** The page's "More" (desktop: a menu; phone: a sheet of rows). "Edit" is first where the bar has no room for it. */
  const moreItems = (): MenuLine[] => {
    const p = page();
    if (!p) return [];
    const s = str(p.slug);
    const fixed = isProject() && isRules(s);
    const off = !online();
    const items: MenuLine[] = [];
    if ((phone() || !layout().edit) && !p.archived) items.push({ value: "edit", label: t("wiki.w.edit"), disabled: off });
    items.push({ value: "history", label: mode() === "history" ? t("wiki.hideHistory") : t("wiki.history"), sub: t("wiki.version", { n: String(Number(p.version)) }) });
    const onSidebar = sidebarItem(p, off);
    // An archived doc is never pinned to the sidebar anew; one pinned already is still unpinned.
    if (p.archived) return [...items, ...(onSidebar ? [onSidebar] : []), "-", { value: "unarchive", label: t("wiki.unarchive"), disabled: off }] satisfies MenuLine[];
    items.push({ value: "pin", label: p.pinned || fixed ? t("wiki.unpinTop") : t("wiki.pinTop"), disabled: off || fixed });
    if (onSidebar) items.push(onSidebar);
    items.push("-");
    if (phone() && folderOf(s)) items.push({ value: "show", label: t("wiki.showIn", { place: subName(folderOf(s)) }) });
    items.push({ value: "move", label: t("wiki.moveTo"), sub: fixed ? t("wiki.rulesTop") : undefined, disabled: off || fixed }, "-");
    items.push({ value: "verify", label: t("wiki.markChecked"), disabled: off }, { value: "flag", label: t("wiki.flagLabel"), disabled: off });
    items.push("-", { value: "archive", label: t("wiki.w.archive"), disabled: off || fixed });
    return items;
  };
  const onMore = (v: string) => {
    const p = page();
    if (!p) return;
    const on = { ...scopeArgs(props.scope), slug: str(p.slug) };
    if (v === "edit") setMode("edit");
    else if (v === "history") setMode(mode() === "history" ? "read" : "history");
    else if (v === "pin") void acts.act("wiki.pin", { ...on, pinned: !p.pinned });
    else if (v === "sidebar") {
      const project = hiveProject();
      if (project && str(p.id)) void toggleWikiPin(views, str(p.id), project, sidebarPin()?.status !== "pinned");
    }
    else if (v === "show") go(wikiPlace(props.scope, { folder: folderOf(str(p.slug)) }));
    else if (v === "move") openMove({ scope: props.scope, from: str(p.slug), folder: false, title: str(p.title) || str(p.slug) });
    else if (v === "verify") void acts.act("wiki.verify", on);
    else if (v === "flag") {
      acts.setWhy("");
      setFlagging(true);
    } else if (v === "archive") void acts.act("wiki.archive", on);
    else if (v === "unarchive") void acts.act("wiki.unarchive", on);
  };
  /** A sub-wiki's "More": "Move folder" and "Write an overview" (A19 point 13). */
  const folderItems = (): MenuLine[] => {
    const f = folder();
    if (f === null || !f) return [];
    return subWikiMore({ folder: f, movable: !folderStays(f, isProject()) && !!folderAt(tree(), f), overview: overviewPage(), online: online(), history: mode() === "history", about: mode() === "about", playbooks: isProject() });
  };
  const onFolderMore = (v: string) => {
    const f = folder();
    if (!f) return;
    const ov = overviewPage();
    const on = ov ? { ...scopeArgs(props.scope), slug: str(ov.slug) } : null;
    if (v === "move") openMove({ scope: props.scope, from: f, folder: true, title: subName(f) });
    else if (v === "overview") createAt(`${f}/index`);
    else if (v === "new") newIn(f);
    else if (!on) return;
    else if (v === "ov-edit") setMode("edit");
    else if (v === "ov-history") setMode(mode() === "history" ? "read" : "history");
    else if (v === "ov-about") setMode(mode() === "about" ? "read" : "about");
    else if (v === "ov-verify") void acts.act("wiki.verify", on);
    else if (v === "ov-flag") {
      acts.setWhy("");
      setFlagging(true);
    } else if (v === "ov-archive") void acts.act("wiki.archive", on);
    else if (v === "ov-unarchive") void acts.act("wiki.unarchive", on);
  };

  const TocMenu = () => (
    <Show when={toc().length}>
      <Menu
        label={t("wiki.onThisDoc")}
        trigger={phone() ? <Ic i="i-list" class="ic" /> : <span class="wk-tocb">{t("wiki.onThisDoc")}</span>}
        triggerClass={phone() ? "wk-ib wk-toc-m" : "wk-btn sec wk-toc-m"}
        align="end"
        // A level-3 heading steps in by an em space, which white space never collapses (M7).
        items={toc().map((h) => ({ value: h.id, label: h.level === 3 ? `\u2003${h.text}` : h.text }))}
        onSelect={goToHeading}
      />
    </Show>
  );
  const More = () => (
    <Show when={page() && mode() !== "edit"}>
      <Menu label={t("wiki.moreFor", { title: str(barPage()?.title) })} trigger={<Ic i="i-more" class="ic" />} triggerClass="wk-ib wk-more" align="end" items={moreItems()} onSelect={onMore} />
    </Show>
  );

  /** The list: search, the tree or the hits, and (under 720px of pane, in "Docs") Hive Review at its foot. */
  const List = (lp: { inSheet?: boolean }) => (
    <nav class="wk-nav" aria-label={t("wiki.docs")}>
      <div class="wk-tools">
        <label class="wk-search">
          <Ic i="i-search" class="ic" />
          <input type="search" autocorrect="off" spellcheck="false" aria-label={t("wiki.searchDocs")} placeholder={t("wiki.w.search")} autocomplete="off" value={query()} onInput={(e) => setQuery(e.currentTarget.value)} />
        </label>
        <Show when={lp.inSheet}>
          <button type="button" class="wk-ib wk-new" aria-label={t("wiki.newDoc")} title={t("wiki.newDoc")} disabled={!online()} onClick={newPage}>
            <Ic i="i-plus" class="ic" />
          </button>
        </Show>
      </div>
      <p class="wk-st" role="status" aria-live="polite">
        {found().status}
      </p>
      <Show
        when={!searching()}
        fallback={
          <ul class="wk-list wk-hits">
            <For each={found().hits} keyed={(h) => (h.kind === "folder" ? `f:${h.path}` : `p:${str(h.page.id)}`)}>
              {(h) => {
                // A key holds one kind for its life; what it says is read through the accessor, so a title or a mark
                // that changes while it is listed follows (M6).
                if (untrack(h).kind === "folder") {
                  const path = () => {
                    const v = h();
                    return v.kind === "folder" ? v.path : "";
                  };
                  const name = () => subName(path());
                  const where = () => hitPlace(path(), true);
                  return (
                    <li>
                      <FolderLink scope={props.scope} folder={path()} class="wk-row wk-hit" label={joinFacts([name(), where().whole])} onOpen={() => setPagesOpen(false)}>
                        <span class="wk-rt">
                          <span class="wk-rn">{name()}</span>
                          <span class="wk-rs">{where().shown}</span>
                        </span>
                        <Ic i="i-chev" class="ic wk-chv" />
                      </FolderLink>
                    </li>
                  );
                }
                const pg = (): Row => {
                  const v = h();
                  return v.kind === "page" ? v.page : ({} as Row);
                };
                const where = () => hitPlace(str(pg().slug), false);
                return (
                  <li>
                    <a
                      class="wk-row wk-hit"
                      href={hashOf(wikiPlace(props.scope, { slug: str(pg().slug) }))}
                      aria-label={joinFacts([str(pg().title), where().whole])}
                      aria-current={ctx.pageOn(pg()) ? "page" : undefined}
                      onClick={(e) => {
                        if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return;
                        e.preventDefault();
                        pick(str(pg().slug));
                      }}
                    >
                      <span class="wk-rt">
                        <span class="wk-rn">{str(pg().title)}</span>
                        <span class="wk-rs">{where().shown}</span>
                      </span>
                      <Marks page={pg()} word={phone()} rules={isProject()} />
                    </a>
                  </li>
                );
              }}
            </For>
          </ul>
        }
      >
        <Show when={tree().rules || tree().pages.length}>
          {/* A lone "Docs" heading, for screen readers only (A19 point 22). */}
          <h2 class="sr">{t("wiki.docs")}</h2>
          <ul class="wk-list wk-top">
            <Show when={tree().rules}>
              {(r) => (
                <li>
                  <PageRow scope={props.scope} page={r()} current={ctx.pageOn(r())} depth={0} phone={phone()} onPick={pick} />
                </li>
              )}
            </Show>
            <For each={tree().pages} keyed={(p) => str(p.id)}>
              {(p) => (
                <li>
                  <PageRow scope={props.scope} page={p()} current={ctx.pageOn(p())} depth={0} phone={phone()} onPick={pick} />
                </li>
              )}
            </For>
          </ul>
        </Show>
        <For each={tree().folders} keyed={(f) => f.path}>
          {(f) => <Section folder={f()} ctx={ctx} />}
        </For>
      </Show>
      <Show when={archivedCount() > 0}>
        <div class="wk-arch">
          <span id="wk-arch-l">{t("wiki.showArchived")}</span>
          <Toggle class="u-switch" checked={archived()} aria-labelledby="wk-arch-l" onCheckedChange={(on: boolean) => setArchived(on)}>
            <i />
          </Toggle>
        </div>
      </Show>
      <Show when={lp.inSheet && loaded() && !empty() && hiveProject()}>
        {(id) => (
          <div class="wk-foot">
            <HiveReviewButton
              project={id()}
              onOpen={() => {
                // A way on from the list: "Docs" closes, Hive Review opens, and its focus comes back to "Docs".
                setPagesOpen(false);
                requestAnimationFrame(() => openHiveReview(id()));
              }}
            />
          </div>
        )}
      </Show>
    </nav>
  );

  /**
   * The page part of the bar: on the reading column's two edges. The name keeps its room and its words while hidden, so
   * nothing moves as it comes; the pane's heading, always there, is what a screen reader is told. Another doc's is an
   * element of its own, hidden from its first frame: the last one's, on show, would fade out saying the new name.
   */
  const PagePart = () => (
    <div class="wk-bp">
      <Show when={(!!making() || folder() !== null || !!page()) && shownNow()} keyed>
        {(_of) => (
          <p class="wk-bn" aria-hidden="true" title={barName()} data-off={headSeen() ? "" : undefined}>
            {barName()}
          </p>
        )}
      </Show>
      <Show when={!making() && folder() !== null}>
        <Show when={canFindInDoc()}>
          <WikiFindOpen find={find} />
        </Show>
        <Show when={folderItems().length && mode() !== "edit"}>
          <Menu label={t("wiki.moreFor", { title: subName(folder()!) })} trigger={<Ic i="i-more" class="ic" />} triggerClass="wk-ib wk-more" align="end" items={folderItems()} onSelect={onFolderMore} />
        </Show>
      </Show>
      <Show when={!making() && folder() === null && page()}>
        <>
          <Show when={canFindInDoc()}>
            <WikiFindOpen find={find} />
          </Show>
          <Show when={!tocColumn()}>
            <TocMenu />
          </Show>
          {/* Under 480px of pane both are in "More" alone, so the name keeps its room. */}
          <Show when={mode() !== "edit" && layout().edit}>
            <Show
              when={!bp().archived}
              fallback={
                <button type="button" class="wk-btn sec wk-unarch" disabled={acts.busy() || !online()} onClick={() => void acts.act("wiki.unarchive", { ...scopeArgs(props.scope), slug: str(bp().slug) })}>
                  {t("wiki.unarchive")}
                </button>
              }
            >
              <button type="button" class="wk-btn sec wk-edit" disabled={!online()} onClick={() => setMode("edit")}>
                {t("wiki.w.edit")}
              </button>
            </Show>
          </Show>
          <More />
        </>
      </Show>
    </div>
  );

  /** The phone's bar: the list's (a root) or a pushed screen's. */
  const PhoneBar = () => (
    <Show
      when={pane()}
      fallback={
        <>
          <Trail shape="inline" />
          <h1 class="wk-pushn">
            {t("wiki.name")}
            <Show when={!isProject()}>
              <span class="sr">, {wikiTitle()}</span>
            </Show>
          </h1>
          <span class="wk-grow" />
          <Show when={loaded() && !empty() && hiveProject()}>{(id) => <HiveReviewButton project={id()} class="wk-btn wk-hive wk-quiet" />}</Show>
          <button type="button" class="wk-ib wk-new" aria-label={t("wiki.newDoc")} title={t("wiki.newDoc")} disabled={!online()} onClick={newPage}>
            <Ic i="i-plus" class="ic" />
          </button>
        </>
      }
    >
      <Trail shape="inline" />
      <h1 class="wk-pushn" id={making() ? undefined : folder() !== null ? "wk-ovt" : "wk-dt"} tabindex="-1">
        {making() ? (making() === "playbook" ? t("wiki.newPlaybook") : t("wiki.newDoc")) : folder() !== null ? (folder() ? subName(folder()!) : t("wiki.allDocs")) : str(page()?.title)}
      </h1>
      <span class="wk-grow" />
      <Show when={!making() && folder() !== null}>
        {/* A sub-wiki's screen is found in on a phone too, as on a desktop or a tablet. */}
        <Show when={canFindInDoc()}>
          <WikiFindOpen find={find} />
        </Show>
        <button type="button" class="wk-ib wk-new" aria-label={t("wiki.newDoc")} title={t("wiki.newDoc")} disabled={!online()} onClick={() => newIn(folder()!)}>
          <Ic i="i-plus" class="ic" />
        </button>
      </Show>
      <Show when={!making() && folder() === null}>
        <Show when={canFindInDoc()}>
          <WikiFindOpen find={find} />
        </Show>
        <TocMenu />
        <More />
      </Show>
    </Show>
  );

  return (
    <Show
      when={!unavailable()}
      fallback={
        <div class={{ main: true, wk: true, "wk-ph": phone() }}>
          <header class="wk-bar">
            <div class="wk-barl">
              <Trail shape="inline" room="tight" />
              <h1 class={phone() ? "wk-pushn" : undefined}>{t("wiki.name")}</h1>
            </div>
          </header>
          <div class="wk-gone wk-unav" role="status">
            <p>{unavailable()}</p>
          </div>
        </div>
      }
    >
    <div
      ref={(el) => {
        wkEl = el;
        measure(el);
      }}
      class={{ main: true, wk: true, "wk-ph": phone(), "wk-narrow": narrow(), "wk-tocc": tocColumn() }} data-pane={paneW() || undefined}
      data-find-host=""
      data-find-active={canFindInDoc() ? undefined : "false"}
    >
      <header class="wk-bar">
        <Show when={!phone()} fallback={<PhoneBar />}>
          <Show
            when={!narrow()}
            fallback={
              <div class="wk-barl">
                {/* As beside the list: the first doc stands open at the wiki's own address, with no trail over its title. */}
                <Show when={!slug() && folder() === null && !making()}>
                  <Trail shape="inline" room="tight" />
                </Show>
                <h1 class="sr">{isProject() ? t("wiki.name") : wikiTitle()}</h1>
                <button type="button" class="wk-ib wk-pages" aria-label={t("wiki.docs")} title={t("wiki.docs")} aria-haspopup="dialog" aria-expanded={pagesOpen() ? "true" : "false"} onClick={() => setPagesOpen(true)}>
                  <Ic i="i-list" class="ic" />
                </button>
              </div>
            }
          >
            <div class="wk-barl">
              {/* What stands above the wiki, while no doc is open: a doc's trail is over its own title. A row of its own over
                  the name: the list's column has no room for both on one. */}
              <Show when={!slug() && folder() === null && !making()}>
                <Trail shape="stacked" room="tight" />
              </Show>
              <h1>
                {t("wiki.name")}
                <Show when={!isProject()}>
                  <span class="sr">, {wikiTitle()}</span>
                </Show>
              </h1>
              <span class="wk-grow" />
              {/* Not shown until the wiki has loaded; on an empty wiki it stands beside "New doc" in the body. */}
              <Show when={loaded() && !empty() && hiveProject()}>{(id) => <HiveReviewButton project={id()} />}</Show>
              <button type="button" class="wk-ib wk-new" aria-label={t("wiki.newDoc")} title={t("wiki.newDoc")} aria-pressed={making() === "page" ? "true" : "false"} disabled={!online()} onClick={newPage}>
                <Ic i="i-plus" class="ic" />
              </button>
            </div>
          </Show>
          <Show when={!empty()}>
            <PagePart />
          </Show>
        </Show>
      </header>
      <Show
        when={!empty()}
        fallback={
          <div class="wk-empty">
            <Ic i="i-book" class="ic wk-eic" />
            <p>{t("wiki.noDocs")}</p>
            <div class="wk-acts">
              <button type="button" class="wk-btn pri wk-new" disabled={!online()} onClick={newPage}>
                <Ic i="i-plus" class="ic" />
                {t("wiki.newDoc")}
              </button>
              <Show when={hiveProject()}>{(id) => <HiveReviewButton project={id()} />}</Show>
            </div>
          </div>
        }
      >
        <div class="wk-app">
          <Show when={phone() ? !pane() : !narrow()}>
            <List />
          </Show>
          <Show when={pane()}>
            <section
              ref={(el) => (paneEl = el)}
              class="wk-pane"
              data-wk-find-open={find.open() ? "" : undefined}
              aria-label={making() === "playbook" ? t("wiki.newPlaybook") : making() ? t("wiki.newDoc") : folder() !== null ? (folder() ? subName(folder()!) : t("wiki.allDocs")) : str(open()?.title) || t("wiki.doc")}
            >
              <Show when={find.open()}>
                <WikiFindBar find={find} />
              </Show>
              <div class="wk-read">
                <Show when={!phone() && (slug() || folder() !== null || making())}>
                  <Trail shape="stacked" />
                </Show>
                <Show
                  when={!making()}
                  fallback={
                    <Show when={making() && `${making()}\u0000${into()}\u0000${at()}`} keyed>
                      {(k) => (
                        <Editor
                          scope={props.scope}
                          page={null}
                          pages={all}
                          folder={k.split("\u0000")[1] || undefined}
                          at={k.split("\u0000")[2] || undefined}
                          onHead={onHead}
                          onDone={(s) => pick(s)}
                          onCancel={() => (phone() ? toList() : setMaking(""))}
                        />
                      )}
                    </Show>
                  }
                >
                  <Show
                    when={folder() === null}
                    fallback={
                      <Show
                        when={!(mode() === "edit" && overview())}
                        fallback={<Editor scope={props.scope} page={overview()} pages={all} onHead={onHead} onDone={() => setMode("read")} onCancel={() => setMode("read")} />}
                      >
                        <SubWiki
                          scope={props.scope}
                          path={folder() ?? ""}
                          folder={folderAt(tree(), folder() ?? "")}
                          facts={facts()}
                          pages={all}
                          loaded={settled}
                          phone={phone()}
                          // The overview's own state and actions, said on the sub-wiki's screen under its header (Hive's
                          // ruling on P2-4; Review 2, M-b).
                          status={
                            <Show when={overviewPage()}>
                              {(ov) => (
                                <div class="wk-ovst">
                                  <Notes page={ov()} of={t("wiki.theOverview")} paths={isProject()} />
                                  <Show when={flagging() && !ov().archived}>
                                    <FlagForm scope={props.scope} slug={str(ov().slug)} state={state} />
                                  </Show>
                                  <Show when={acts.why()}>
                                    <p class="wk-why" role="alert">
                                      {acts.why()}
                                    </p>
                                  </Show>
                                  <Show when={mode() === "about"}>
                                    <About page={ov()} title={t("wiki.aboutOverview")} rules={isProject()} />
                                  </Show>
                                  <Show when={mode() === "history"}>
                                    <History scope={props.scope} slug={str(ov().slug)} version={() => Number(ov().version)} pages={all} />
                                  </Show>
                                </div>
                              )}
                            </Show>
                          }
                          onHead={onHead}
                          onNew={newIn}
                          onCreate={createAt}
                          onPick={pick}
                          onSearch={searchPages}
                        />
                      </Show>
                    }
                  >
                    {/* Keyed by the page in the address, so the page (and an edit under way) stays while its row reloads. */}
                    <Show when={slug() ?? (open() ? str(open()!.slug) : null)} keyed fallback={<Show when={loaded() && !slug()}><p class="wk-nil">{t("wiki.pickDoc")}</p></Show>}>
                      {(s) => (
                        <Page
                          scope={props.scope}
                          page={() => all().find((p) => p.slug === s) ?? null}
                          pages={all}
                          loaded={settled}
                          onCreate={createAt}
                          onHeadings={setHeads}
                          onHead={onHead}
                          state={state}
                          phone={phone()}
                          onSearch={searchPages}
                        />
                      )}
                    </Show>
                  </Show>
                </Show>
                {/* "On this doc" in the margin beside the reading column, from 1520px of pane: the column does not move. */}
                <Show when={tocColumn() && folder() === null && !making() && toc().length}>
                  <nav class="wk-toc" aria-label={t("wiki.onThisDoc")} data-find-skip="">
                    <p class="wk-toch">{t("wiki.onThisDoc")}</p>
                    <ul>
                      <For each={toc()} keyed={(h) => h.id}>
                        {(h) => (
                          <li data-level={h().level}>
                            <button type="button" class="wk-tocl" onClick={() => goToHeading(h().id)}>
                              {h().text}
                            </button>
                          </li>
                        )}
                      </For>
                    </ul>
                  </nav>
                </Show>
              </div>
            </section>
          </Show>
        </div>
      </Show>
      <Sheet open={narrow() && pagesOpen()} title={t("wiki.docs")} onClose={() => setPagesOpen(false)} class="wk-pagesheet" initialFocus=".wk-search input">
        <div class="wk wk-insheet">
          <List inSheet />
        </div>
      </Sheet>
    </div>
    </Show>
  );
}
