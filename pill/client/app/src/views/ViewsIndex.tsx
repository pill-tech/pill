// All views (Sidebar Pages S4, Surface 2), at `#/views` (Home's) and `#/p/<project>/views`: every View, pinned
// Deliverable and pinned Wiki doc of one sidebar as a flat ledger, each row opening it, with its actions in its own menu.
// Its groups say what the sidebar draws: the rows on it (every pinned one), suggested by an agent, hidden. A
// pinned row moves by its menu or Alt+Arrow, and one off the sidebar is pinned by one press. A row dragged is a reference
// (`viewDrag.ts`): dropped on a composer, a project or Home it is attached there; it is never put in order here.
// Past a handful of rows there is a field to find one and a switch by kind. New view offers a few shapes to start from;
// each opens an unsent brief, never a send.

import { For, Show, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Page } from "../kit/Page";
import { Btn, IconBtn } from "../kit/Button";
import { Menu, type MenuLine } from "../kit/Menu";
import { Confirm } from "../kit/Sheet";
import { Search } from "../kit/Search";
import { Seg } from "../kit/Field";
import { Empty, Skeleton } from "../kit/States";
import { toast } from "../kit/Toast";
import { copyText } from "../clipboard";
import { hasFeature } from "../features";
import { useModel } from "../model";
import { discussBrief, hashOf, phone } from "../route";
import { ScreenTrail } from "../shell/ScreenTrail";
import { Ic, now, str } from "../ui";
import { ICON_NAMES } from "../sidebar-pages/icons";
import { ViewBadge, ViewIcon, viewBadges } from "./ViewIcon";
import { RenameSheet } from "./RenameSheet";
import { MoveSheet } from "./MoveSheet";
import { newViewBrief } from "./briefs";
import { onAction, pointerRefDrag } from "../attach/drag";
import { endViewDrag, refOfView, startViewDrag } from "./viewDrag";
import { NewViewSheet, Starters } from "./NewViewSheet";
import { announce } from "../shell/Announcer";
import { deleteView, hideView, pinView, reorderView, unpinDeliverable } from "./commands";
import type { Done } from "./commands";
import { followMoves } from "./followMoves";
import { openView, useViewsLoaded, useWikiDocState, useWikiSlugs, viewPlace, wikiDocBlocksPin } from "./data";
import { takeUpdate, stockUpdateToast, useStockUpdates } from "./stockUpdates";
import { openCustomize } from "./openCustomize";
import { allIn, canCustomize, freshnessOf, groupsOf, iconOf, isPin, isWikiPin, kindOf, kindWord, pinnedIn, reorderOf, stepOf, titleOf, viewMatches, wikiPinMenu, type ViewGroup, type ViewKind, type ViewRow } from "./model";
import "../i18n/catalogs/en/views";
import "../i18n/catalogs/en/viewRows";
import { t } from "../i18n/t";
import "./icon-choice.css";

const GROUP_TITLE: Record<ViewGroup, string> = { get sidebar() { return t("views.list.onTheSidebar"); }, get draft() { return t("viewRows.list.suggested"); }, get archived() { return t("viewRows.list.hidden"); } };
const KINDS: ReadonlyArray<{ value: ViewKind; name: string }> = [
  { value: "view", get name() { return t("views.list.views"); } },
  { value: "deliverable", get name() { return t("views.list.deliverables"); } },
  { value: "wiki", get name() { return t("views.list.wikiDocs"); } },
];
/** From how many rows the list has a field to find one in: fewer are read at a glance. */
const FIND_FROM = 8;

/**
 * Says a View command at once (OPT-1): `@pill/sync` draws it before the hub answers. A refusal turns the same toast to
 * a fault, in plain words, as the View goes back as it was.
 */
function said(done: Promise<Done>, text: string): void {
  const id = toast(text);
  void done.then((d) => {
    if (!d.ok) toast({ id, text: d.why, tone: "fault" });
  });
}

/** The bar's counts, each kind its own: `5 views, 3 deliverables, 2 wiki docs` (a pin is no View; the copy floor allows no mid-dot in words). */
export function countsOf(rows: readonly ViewRow[]): string {
  const views = rows.filter((v) => !isPin(v)).length;
  const docs = rows.filter((v) => isWikiPin(v)).length;
  const pins = rows.length - views - docs;
  return [
    views && t(views === 1 ? "views.list.viewOne" : "views.list.viewMany", { n: String(views) }),
    pins && t(pins === 1 ? "views.list.pinOne" : "views.list.pinMany", { n: String(pins) }),
    docs && t(docs === 1 ? "views.list.docOne" : "views.list.docMany", { n: String(docs) }),
  ]
    .filter(Boolean)
    .join(t("views.list.join"));
}

// A finger's bar (an iPad held either way): New view is its plus, a 44px glyph with no face, so the bar's edge stays
// clear (a filled 44px button there runs flush to the window's top).
const COARSE = typeof window !== "undefined" ? window.matchMedia("(pointer: coarse)") : null;
const [coarse, setCoarse] = createSignal(!!COARSE?.matches);
COARSE?.addEventListener("change", () => setCoarse(!!COARSE?.matches));

export function ViewsIndex(props: { project: string | null }): JSX.Element {
  const m = useModel();
  const { views, loaded } = useViewsLoaded();
  const rows = createMemo(() => allIn(views(), props.project));
  // The built-in Views here with a newer version to take.
  const updates = useStockUpdates(rows);
  // A pinned Wiki doc opens its doc in the Wiki, at the doc's live slug.
  const slugs = useWikiSlugs(() => props.project);
  // A doc is put back on the sidebar only once known live (#36990): never while its project's docs are still being read.
  const docs = useWikiDocState(() => props.project);
  const open = (v: ViewRow) => openView(v, slugs());
  const projectName = () => (props.project ? str(m.projects().find((p) => p.id === props.project)?.name) || null : null);
  const [sheet, setSheet] = createSignal<{ kind: "rename" | "move" | "delete"; view: ViewRow } | null>(null);
  // The shapes a new View may start from: only on a hub that offers them; else New view is the plain brief.
  const shapes = createMemo(() => hasFeature("views_ux_v2"));
  const blank = () => discussBrief(newViewBrief(props.project, projectName()));
  const [starting, setStarting] = createSignal(false);
  const newView = () => (shapes() ? void setStarting(true) : blank());
  const [typed, setTyped] = createSignal("");
  const [kind, setKind] = createSignal<ViewKind | "all">("all");
  const kinds = createMemo(() => KINDS.filter((k) => rows().some((v) => kindOf(v) === k.value)));
  // What narrows the list is only ever what its field and switch show: with either gone, nothing stays hidden by it.
  const finding = () => rows().length >= FIND_FROM;
  const typedNow = () => (finding() ? typed() : "");
  const kindNow = () => (finding() && kinds().length > 1 && kinds().some((k) => k.value === kind()) ? kind() : "all");
  // The groups are the sidebar's own (which rows it draws never changes with what is typed), then narrowed.
  const groups = createMemo(() =>
    groupsOf(rows(), props.project)
      .map((g) => ({ ...g, rows: g.rows.filter((v) => viewMatches(v, typedNow(), kindNow())) }))
      .filter((g) => g.rows.length),
  );
  const order = createMemo(() => pinnedIn(rows(), props.project).map((v) => v.id));
  // By a key or by its menu (whose button has the focus back as it closes): either way the row holds the focus as it goes.
  const follow = followMoves(order, (id) => document.querySelector<HTMLElement>(`.vw-index [data-row="${CSS.escape(id)}"]`));
  const moved = async (v: ViewRow, step: ReturnType<typeof stepOf>) => {
    if (!step) return;
    const over = follow(v.id);
    const done = await reorderView(step);
    if (!done.ok) return over(), void toast(done.why);
    const at = order().indexOf(v.id);
    if (at >= 0) announce(t("viewRows.slot.moved", { title: titleOf(v), at: String(at + 1), total: String(order().length) }));
    requestAnimationFrame(over);
  };
  const onKey = (e: KeyboardEvent, v: ViewRow) => {
    if (!e.altKey || v.status !== "pinned" || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    void moved(v, stepOf(order(), v.id, e.key === "ArrowUp" ? -1 : 1));
  };
  /** Whether a row off the sidebar may be pinned now: a Wiki doc only once known live. */
  const canPin = (v: ViewRow) => v.status !== "pinned" && !(isWikiPin(v) && wikiDocBlocksPin(docs(), v.wiki_page));
  /** A pinned row's ways to move: straight to the sidebar's top (where a step up is not the same), or a step at a time. */
  const moves = (v: ViewRow): MenuLine[] => {
    const at = order().indexOf(v.id);
    if (v.status !== "pinned" || at < 0) return [];
    return [
      ...(at > 1 ? [{ value: "top", label: t("views.list.moveToTop"), icon: "i-v-top" }] : []),
      ...(at > 0 ? [{ value: "up", label: t("views.list.moveUp"), icon: "i-up" }] : []),
      ...(at < order().length - 1 ? [{ value: "down", label: t("views.list.moveDown"), icon: "i-arrow-d" }] : []),
    ];
  };

  const items = (v: ViewRow): MenuLine[] => (isWikiPin(v) ? wikiItems(v) : viewItems(v));
  // A pinned Wiki doc: opened, put back when hidden or suggested, and unpinned. Never renamed into a View, moved off
  // its project's sidebar or deleted as one: the doc is the Wiki's.
  const WIKI_ITEM: Record<ReturnType<typeof wikiPinMenu>[number], MenuLine> = {
    open: { value: "open", label: t("views.draft.open"), icon: "i-open" },
    pin: { value: "pin", label: t("views.draft.pinToSidebar"), icon: "i-pin" },
    unpin: { value: "unpin", label: t("views.pinned.unpinFromSidebar"), danger: true },
    remove: { value: "unpin", label: t("views.icon.remove"), danger: true },
  };
  const wikiItems = (v: ViewRow): MenuLine[] => {
    const acts = wikiPinMenu(v, wikiDocBlocksPin(docs(), v.wiki_page));
    return acts.flatMap((a) => (a === "unpin" || a === "remove" ? [...moves(v), "-" as const, WIKI_ITEM[a]] : [WIKI_ITEM[a]]));
  };
  const viewItems = (v: ViewRow): MenuLine[] => [
    { value: "open", label: t("views.draft.open"), icon: "i-open" },
    ...(hasFeature("view_customize") && canCustomize(v) ? [{ value: "customize", label: t("views.customize.customize"), icon: "i-edit" }] : []),
    ...(updates(v) ? [{ value: "update", label: t("views.screen.updateTo", { version: updates(v)!.to }), icon: "i-up" }] : []),
    ...moves(v),
    v.status === "pinned" ? { value: "hide", label: t("views.screen.hideFromSidebar"), icon: "i-minus" } : { value: "pin", label: t("views.draft.pinToSidebar"), icon: "i-pin" },
    { value: "rename", label: t("views.pinned.rename"), icon: "i-words" },
    { value: "move", label: t("views.pinned.moveTo"), icon: "i-swap" },
    { value: "copy", label: t("views.screen.copyLink"), icon: "i-link" },
    "-",
    // A pin row on the sidebar is unpinned; one hidden or only suggested is removed (never the Deliverable itself).
    v.deliverable ? { value: "unpin", label: v.status === "pinned" ? t("views.pinned.unpinFromSidebar") : t("views.icon.remove"), danger: true } : { value: "delete", label: t("views.screen.deleteView"), danger: true },
  ];
  const onItem = async (v: ViewRow, value: string) => {
    if (value === "open") return open(v);
    if (value === "customize") return openCustomize(v);
    if (value === "update") {
      const to = updates(v);
      if (!to) return;
      return void toast(stockUpdateToast(to, await takeUpdate(to)));
    }
    if (value === "rename" || value === "move" || value === "delete") return setSheet({ kind: value, view: v });
    if (value === "copy") {
      const url = `${location.origin}${location.pathname}${location.search}${hashOf(viewPlace(v))}`;
      return toast((await copyText(url)) ? t("views.pinned.linkCopied") : t("views.copyFailed"));
    }
    if (value === "up" || value === "down") return void moved(v, stepOf(order(), v.id, value === "up" ? -1 : 1));
    if (value === "top") return void moved(v, reorderOf(order(), v.id, 0));
    if (value === "pin") return said(pinView(v.id), t("views.pinned.pinnedToSidebar"));
    if (value === "hide") return said(hideView(v.id), t("views.screen.hiddenFromSidebar"));
    if (value === "unpin") return said(unpinDeliverable(v.id), v.status === "pinned" ? t("views.pinned.unpinnedFromSidebar") : t("views.list.removed"));
  };
  const remove = () => {
    const s = sheet();
    if (!s) return;
    setSheet(null);
    said(deleteView(s.view.id), t("views.screen.viewDeleted"));
  };

  return (
    <div class="main vw-host">
    <Page
      class="vw-index"
      layout="wide"
      title={t("views.list.views")}
      trail={<ScreenTrail />}
      // With no View yet the empty state holds the ways to start one: never two of them.
      tools={
        <Show when={rows().length}>
          {/* A phone's bar keeps its room for the title: New view is its plus there, named for a screen reader. */}
          <Show when={!phone() && !coarse()} fallback={<IconBtn icon="i-plus" label={t("views.create.newView")} onClick={newView} />}>
            <Btn icon="i-plus" onClick={newView}>
              {t("views.create.newView")}
            </Btn>
          </Show>
        </Show>
      }
    >
      <Show when={loaded() || rows().length} fallback={<Skeleton lines={5} />}>
        <Show
          when={rows().length}
          fallback={
            <Show
              when={shapes()}
              fallback={
                <Empty
                  icon="i-layers"
                  title={t("views.list.noViewsYet")}
                  text={t("views.list.emptyAsk")}
                  actions={
                    <Btn kind="pri" icon="i-plus" onClick={blank}>
                      {t("views.create.newView")}
                    </Btn>
                  }
                />
              }
            >
              <div class="vw-first">
                <Empty icon="i-layers" title={t("views.list.noViewsYet")} text={t("views.list.emptyPick")} />
                <Starters onPick={(s) => discussBrief(newViewBrief(props.project, projectName(), s))} />
                <Btn onClick={blank}>{t("views.create.startBlank")}</Btn>
              </div>
            </Show>
          }
        >
          <Show when={finding()}>
            <div class="vw-find">
              <Search
                value={typed()}
                onInput={setTyped}
                label={t("views.list.findAView")}
                controls="vw-groups"
                onEnter={() => {
                  const first = groups()[0]?.rows[0];
                  if (first && typed().trim()) open(first);
                }}
              />
              <Show when={kinds().length > 1}>
                <Seg label={t("views.list.kind")} value={kindNow()} options={[{ value: "all" as const, name: t("views.list.all") }, ...kinds()]} onChange={setKind} />
              </Show>
            </div>
          </Show>
          <div id="vw-groups" class="vw-groups">
            <For each={groups()} keyed={(g) => g.group} fallback={<p class="vw-quiet">{t("views.list.noViewsFound")}</p>}>
              {(g) => (
                <section class="u-sec vw-group" aria-labelledby={`vw-g-${g().group}`}>
                  <h2 id={`vw-g-${g().group}`}>
                    {GROUP_TITLE[g().group]} <span class="vw-gn">{g().rows.length}</span>
                  </h2>
                  <ul class="u-list vw-ledger">
                    <For each={g().rows} keyed={(v) => v.id}>
                      {(v) => (
                        <li
                          class="vw-lrow vw-irow"
                          draggable={!phone() && refOfView(v()) ? "true" : "false"}
                          ref={(li: HTMLLIElement) => {
                            // Where the press began: `dragstart` names the row itself, so its own actions are told apart here.
                            const onItsActions = (e: Event) => onAction(e.target) && !(e.target as Element).closest(".vw-open");
                            let fromActions = false;
                            li.addEventListener("pointerdown", (e) => void (fromActions = onItsActions(e)), true);
                            li.addEventListener("dragstart", (e) => (fromActions ? e.preventDefault() : startViewDrag(e, v())));
                            li.addEventListener("dragend", endViewDrag);
                            // Never on a phone: this list is all its screen shows, with nowhere to drop a row.
                            pointerRefDrag(li, { ref: () => refOfView(v()), off: (e) => phone() || onItsActions(e) });
                          }}
                        >
                          <button type="button" class="vw-open" data-row={v().id} aria-keyshortcuts={v().status === "pinned" ? "Alt+ArrowUp Alt+ArrowDown" : undefined} onClick={() => open(v())} onKeyDown={(e) => onKey(e, v())}>
                            <span class="vw-lead" aria-hidden="true">
                              <ViewIcon name={iconOf(v(), ICON_NAMES)} own={v().own} />
                            </span>
                            <span class="vw-lt">
                              <span class="vw-ln">{titleOf(v())}</span>
                              <span class="vw-ls">
                                <span class="vw-kind">{kindWord(v())}</span>
                                {/* A phone's row that says Update has no room for its version too: 360px holds the date and the badge. */}
                                <span class="vw-ver">{isPin(v()) || !v().version || (phone() && updates(v())) ? "" : `v${v().version}`}</span>
                                <span class="vw-when">{isPin(v()) || !v().updated_at ? "" : freshnessOf(v().updated_at, now())}</span>
                              </span>
                            </span>
                            <Show when={updates(v())}>
                              {/* A phone's row has no room for more: an older date beside it would take a second line. */}
                              <span class="u-chip vw-up">{phone() ? t("views.screen.update") : t("views.list.updateAvailable")}</span>
                            </Show>
                            <Show when={viewBadges()}>
                              <span class="vw-bslot">
                                <ViewBadge badge={v().badge} />
                              </span>
                            </Show>
                          </button>
                          <span class="vw-le">
                            <Show when={canPin(v())}>
                              <Btn icon="i-pin" class="vw-pin1" aria-label={t("views.list.pinTitled", { title: titleOf(v()) })} onClick={() => said(pinView(v().id), t("views.pinned.pinnedToSidebar"))}>
                                {t("views.list.pin")}
                              </Btn>
                            </Show>
                            <Menu label={t("views.list.actionsFor", { title: titleOf(v()) })} trigger={<Ic i="i-more" class="u-ic" />} items={items(v())} onSelect={(value) => void onItem(v(), value)} align="end" />
                          </span>
                        </li>
                      )}
                    </For>
                  </ul>
                </section>
              )}
            </For>
          </div>
        </Show>
      </Show>
      <NewViewSheet open={starting() && shapes()} project={props.project} projectName={projectName()} onClose={() => setStarting(false)} />
      <Show when={sheet()?.kind === "rename" ? sheet()!.view : null} keyed>
        {(view) => <RenameSheet open view={view} onClose={() => setSheet(null)} />}
      </Show>
      <Show when={sheet()?.kind === "move" ? sheet()!.view : null} keyed>
        {(view) => <MoveSheet open view={view} onClose={() => setSheet(null)} />}
      </Show>
      <Confirm
        open={sheet()?.kind === "delete"}
        title={t("views.screen.deleteThisView")}
        lead={t("views.screen.deleteText")}
        ok={t("views.screen.deleteView")}
        danger
        onOk={remove}
        onCancel={() => setSheet(null)}
      />
    </Page>
    </div>
  );
}
